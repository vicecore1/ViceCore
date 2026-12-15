//! Runtime Arabic translation injector (`LAR1` -> `0DRP` string tables)
//! with live telemetry and silent-failure reporting.
//!
//! Reads a user-supplied `LAR1` packed string binary (`VICTORY_ARABIC_PACK`)
//! and patches English `0DRP` string tables as DirectStorage delivers them.
//! Nothing from the game is embedded here (see `docs/asset-policy.md`).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

const LAR1_MAGIC: &[u8; 4] = b"LAR1";
const LAR1_VERSION: u32 = 1;
const LAR1_HEADER_SIZE: usize = 16;
const LAR1_ENTRY_SIZE: usize = 12;
const LAF1_MAGIC: &[u8; 4] = b"LAF1";
const LAF1_VERSION: u32 = 1;
const LAF1_HEADER_SIZE: usize = 16;
const LAF1_CHUNK_SIZE: usize = 16;
const MAX_SAMPLES: usize = 25;

/// How Arabic text injection operates at runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArabicMode {
    /// Intercept text lookups (`GetTextString` + widget resolver) and return
    /// full-length NUL-terminated UTF-8 strings from `LAR1` without `0DRP` truncation.
    Hook,
    /// Patch exact-fit strings and safely truncate untagged overflows on UTF-8
    /// char boundaries so every menu item can be visually tested.
    Probe,
    /// Lossless strict mode: only replace strings whose UTF-8 Arabic byte
    /// length is `<=` the original English slot.
    Fit,
    /// Font-isolation diagnostic mode: replace untagged English slots with a
    /// short 2-3 byte basic Arabic marker (`"ع!"` / `"ع"`).
    Canary,
}

impl ArabicMode {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "probe" => Self::Probe,
            "fit" => Self::Fit,
            "canary" => Self::Canary,
            _ => Self::Hook,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Hook => "hook",
            Self::Probe => "probe",
            Self::Fit => "fit",
            Self::Canary => "canary",
        }
    }
}

#[derive(Debug, Clone)]
pub struct LarEntry {
    pub hash: u32,
    pub offset: u32,
    pub len: u32,
}

/// Verified in-memory `LAR1` lookup table (`hash -> NUL-terminated UTF-8`).
#[derive(Debug)]
pub struct LarPack {
    pub shape_rtl: bool,
    pub entries: Vec<LarEntry>,
    blob: Vec<u8>,
}

impl LarPack {
    pub fn from_bytes(data: Vec<u8>) -> Result<Self, String> {
        if data.len() < LAR1_HEADER_SIZE {
            return Err(format!("LAR1 shorter than {LAR1_HEADER_SIZE} bytes"));
        }
        if &data[0..4] != LAR1_MAGIC {
            return Err("unexpected LAR1 magic".to_owned());
        }
        let version = u32::from_le_bytes(data[4..8].try_into().unwrap());
        if version != LAR1_VERSION {
            return Err(format!("unsupported LAR1 version: {version}"));
        }
        let count = u32::from_le_bytes(data[8..12].try_into().unwrap()) as usize;
        let flags = u32::from_le_bytes(data[12..16].try_into().unwrap());
        let index_bytes = count
            .checked_mul(LAR1_ENTRY_SIZE)
            .ok_or_else(|| "LAR1 entry count overflow".to_owned())?;
        let blob_start = LAR1_HEADER_SIZE
            .checked_add(index_bytes)
            .ok_or_else(|| "LAR1 header+index overflow".to_owned())?;
        if blob_start > data.len() {
            return Err("LAR1 truncated inside index table".to_owned());
        }

        let mut entries = Vec::with_capacity(count);
        let mut prev_hash: Option<u32> = None;
        let blob_len = data.len() - blob_start;
        for i in 0..count {
            let base = LAR1_HEADER_SIZE + i * LAR1_ENTRY_SIZE;
            let hash = u32::from_le_bytes(data[base..base + 4].try_into().unwrap());
            let offset = u32::from_le_bytes(data[base + 4..base + 8].try_into().unwrap());
            let len = u32::from_le_bytes(data[base + 8..base + 12].try_into().unwrap());

            if let Some(prev) = prev_hash
                && hash <= prev
            {
                return Err(format!(
                    "LAR1 index not strictly ascending at slot {i}: {prev:#x} -> {hash:#x}"
                ));
            }
            let end = (offset as usize)
                .checked_add(len as usize)
                .ok_or_else(|| format!("LAR1 span overflow at slot {i}"))?;
            if end >= blob_len || data[blob_start + end] != 0 {
                return Err(format!("LAR1 missing NUL terminator at slot {i}"));
            }
            prev_hash = Some(hash);
            entries.push(LarEntry { hash, offset, len });
        }

        let blob = data[blob_start..].to_vec();
        Ok(Self {
            shape_rtl: (flags & 1) != 0,
            entries,
            blob,
        })
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let bytes = std::fs::read(path)
            .map_err(|e| format!("reading LAR1 pack {}: {e}", path.display()))?;
        Self::from_bytes(bytes)
    }

    pub fn lookup(&self, hash: u32) -> Option<&[u8]> {
        let idx = self.entries.binary_search_by_key(&hash, |e| e.hash).ok()?;
        let entry = &self.entries[idx];
        let start = entry.offset as usize;
        let end = start + entry.len as usize;
        self.blob.get(start..end)
    }

    /// Returns a NUL-terminated UTF-8 string pointer and byte length inside
    /// `self.blob` for zero-allocation runtime hook substitution.
    pub fn lookup_cstr(&self, hash: u32) -> Option<(*const u8, usize)> {
        let idx = self.entries.binary_search_by_key(&hash, |e| e.hash).ok()?;
        let entry = &self.entries[idx];
        let start = entry.offset as usize;
        let len = entry.len as usize;
        let slice = self.blob.get(start..start + len + 1)?;
        if slice[len] != 0 {
            return None;
        }
        Some((slice.as_ptr(), len))
    }
}

#[derive(Debug, Clone, Copy)]
pub struct FontChunk {
    pub rpf_offset: u64,
    pub gfx_offset: usize,
    pub chunk_len: usize,
}

/// Verified in-memory `LAF1` Scaleform GFx font patch (`gfxfontlib_efigs`).
#[derive(Debug)]
pub struct LarFontPack {
    pub chunks: Vec<FontChunk>,
    pub gfx: Vec<u8>,
}

impl LarFontPack {
    pub fn from_bytes(data: Vec<u8>) -> Result<Self, String> {
        if data.len() < LAF1_HEADER_SIZE {
            return Err(format!("LAF1 shorter than {LAF1_HEADER_SIZE} bytes"));
        }
        if &data[0..4] != LAF1_MAGIC {
            return Err("unexpected LAF1 magic".to_owned());
        }
        let version = u32::from_le_bytes(data[4..8].try_into().unwrap());
        if version != LAF1_VERSION {
            return Err(format!("unsupported LAF1 version: {version}"));
        }
        let chunk_count = u32::from_le_bytes(data[8..12].try_into().unwrap()) as usize;
        let gfx_len = u32::from_le_bytes(data[12..16].try_into().unwrap()) as usize;
        let table_bytes = chunk_count
            .checked_mul(LAF1_CHUNK_SIZE)
            .ok_or_else(|| "LAF1 chunk count overflow".to_owned())?;
        let payload_start = LAF1_HEADER_SIZE
            .checked_add(table_bytes)
            .ok_or_else(|| "LAF1 header+table overflow".to_owned())?;
        let total_expected = payload_start
            .checked_add(gfx_len)
            .ok_or_else(|| "LAF1 payload overflow".to_owned())?;
        if total_expected != data.len() {
            return Err(format!(
                "LAF1 size mismatch: expected {total_expected}, got {}",
                data.len()
            ));
        }

        let mut chunks = Vec::with_capacity(chunk_count);
        for i in 0..chunk_count {
            let base = LAF1_HEADER_SIZE + i * LAF1_CHUNK_SIZE;
            let rpf_offset = u64::from_le_bytes(data[base..base + 8].try_into().unwrap());
            let gfx_offset = u32::from_le_bytes(data[base + 8..base + 12].try_into().unwrap()) as usize;
            let chunk_len = u32::from_le_bytes(data[base + 12..base + 16].try_into().unwrap()) as usize;
            let end = gfx_offset
                .checked_add(chunk_len)
                .ok_or_else(|| format!("LAF1 chunk {i} span overflow"))?;
            if end > gfx_len {
                return Err(format!("LAF1 chunk {i} out of bounds"));
            }
            chunks.push(FontChunk {
                rpf_offset,
                gfx_offset,
                chunk_len,
            });
        }

        let gfx = data[payload_start..].to_vec();
        if !gfx.starts_with(b"GFX") {
            return Err("LAF1 payload missing GFX magic".to_owned());
        }
        Ok(Self { chunks, gfx })
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let bytes = std::fs::read(path)
            .map_err(|e| format!("reading LAF1 font pack {}: {e}", path.display()))?;
        Self::from_bytes(bytes)
    }

    pub fn chunk_for_offset(&self, rpf_offset: u64, len: usize) -> Option<&[u8]> {
        let chunk = self
            .chunks
            .iter()
            .find(|c| c.rpf_offset == rpf_offset && c.chunk_len == len)?;
        self.gfx.get(chunk.gfx_offset..chunk.gfx_offset + chunk.chunk_len)
    }
}

#[derive(Debug, Clone)]
pub struct PatchSample {
    pub hash: String,
    pub mode: &'static str,
    pub en_bytes: usize,
    pub ar_bytes: usize,
    pub written_bytes: usize,
    pub en_preview: String,
    pub ar_preview: String,
}

#[derive(Debug, Default)]
pub struct Telemetry {
    pub hooks_installed: AtomicU64,
    pub hook_calls_total: AtomicU64,
    pub hook_hits_get: AtomicU64,
    pub hook_hits_widget: AtomicU64,
    pub hook_misses_fallback: AtomicU64,
    pub dstorage_requests_seen: AtomicU64,
    pub odrp_buffers_seen: AtomicU64,
    pub descriptors_found: AtomicU64,
    pub tables_english: AtomicU64,
    pub tables_other_lang: AtomicU64,
    pub tables_undecided_xx: AtomicU64,
    pub tables_multi_stream_skipped: AtomicU64,
    pub strings_seen: AtomicU64,
    pub strings_matched_pack: AtomicU64,
    pub strings_unmatched: AtomicU64,
    pub patched_exact: AtomicU64,
    pub patched_truncated: AtomicU64,
    pub patched_canary: AtomicU64,
    pub skipped_overflow_fit: AtomicU64,
    pub skipped_tagged_overflow: AtomicU64,
    pub invalid_utf8_guarded: AtomicU64,
    samples_recorded: AtomicU64,
    pub font_chunks_expected: AtomicU64,
    pub font_chunks_patched: AtomicU64,
    pub font_bytes_patched: AtomicU64,
    hook_error: Mutex<Option<String>>,
    samples: Mutex<Vec<PatchSample>>,
    last_write_ms: AtomicU64,
}

impl Telemetry {
    fn record_sample(&self, sample: PatchSample) {
        if self.samples_recorded.load(Ordering::Relaxed) >= MAX_SAMPLES as u64 {
            return;
        }
        let mut guard = self.samples.lock().unwrap_or_else(|e| e.into_inner());
        if guard.len() < MAX_SAMPLES {
            guard.push(sample);
            self.samples_recorded
                .store(guard.len() as u64, Ordering::Relaxed);
        }
    }

    pub fn set_hook_error(&self, err: impl Into<String>) {
        let mut guard = self.hook_error.lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some(err.into());
    }

    pub fn hook_hits_total(&self) -> u64 {
        self.hook_hits_get.load(Ordering::Relaxed) + self.hook_hits_widget.load(Ordering::Relaxed)
    }

    pub fn total_patched(&self) -> u64 {
        self.patched_exact.load(Ordering::Relaxed)
            + self.patched_truncated.load(Ordering::Relaxed)
            + self.patched_canary.load(Ordering::Relaxed)
    }

    fn to_json(
        &self,
        status: &str,
        reason: &str,
        mode: ArabicMode,
        pack_path: &str,
        pack_entries: usize,
        shape_rtl: bool,
        error: Option<&str>,
        font_pack_path: &str,
        font_load_error: Option<&str>,
    ) -> String {
        let samples = self.samples.lock().unwrap_or_else(|e| e.into_inner());
        let hook_error = self
            .hook_error
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let mut out = String::with_capacity(2048);
        let now_s = now_millis() / 1000;
        let total_patched = self.total_patched();
        let hook_hits_get = self.hook_hits_get.load(Ordering::Relaxed);
        let hook_hits_widget = self.hook_hits_widget.load(Ordering::Relaxed);

        out.push_str("{\n");
        push_kv_str(&mut out, "status", status, true);
        push_kv_str(&mut out, "reason", reason, true);
        push_kv_u64(&mut out, "timestamp_unix", now_s, true);
        push_kv_str(&mut out, "mode", mode.as_str(), true);
        push_kv_str(&mut out, "pack_path", pack_path, true);
        push_kv_u64(&mut out, "pack_entries", pack_entries as u64, true);
        push_kv_bool(&mut out, "shape_rtl", shape_rtl, true);
        if let Some(err) = error {
            push_kv_str(&mut out, "error", err, true);
        } else {
            out.push_str("  \"error\": null,\n");
        }
        push_kv_u64(
            &mut out,
            "hooks_installed",
            self.hooks_installed.load(Ordering::Relaxed),
            true,
        );
        if let Some(ref herr) = hook_error {
            push_kv_str(&mut out, "hook_error", herr, true);
        } else {
            out.push_str("  \"hook_error\": null,\n");
        }
        push_kv_u64(
            &mut out,
            "hook_calls_total",
            self.hook_calls_total.load(Ordering::Relaxed),
            true,
        );
        push_kv_u64(&mut out, "hook_hits_get", hook_hits_get, true);
        push_kv_u64(&mut out, "hook_hits_widget", hook_hits_widget, true);
        push_kv_u64(&mut out, "hook_hits_total", hook_hits_get + hook_hits_widget, true);
        push_kv_u64(
            &mut out,
            "hook_misses_fallback",
            self.hook_misses_fallback.load(Ordering::Relaxed),
            true,
        );
        push_kv_str(&mut out, "font_pack_path", font_pack_path, true);
        if let Some(err) = font_load_error {
            push_kv_str(&mut out, "font_load_error", err, true);
        } else {
            out.push_str("  \"font_load_error\": null,\n");
        }
        push_kv_u64(
            &mut out,
            "font_chunks_expected",
            self.font_chunks_expected.load(Ordering::Relaxed),
            true,
        );
        push_kv_u64(
            &mut out,
            "font_chunks_patched",
            self.font_chunks_patched.load(Ordering::Relaxed),
            true,
        );
        push_kv_u64(
            &mut out,
            "font_bytes_patched",
            self.font_bytes_patched.load(Ordering::Relaxed),
            true,
        );
        push_kv_u64(
            &mut out,
            "dstorage_requests_seen",
            self.dstorage_requests_seen.load(Ordering::Relaxed),
            true,
        );
        push_kv_u64(
            &mut out,
            "odrp_buffers_seen",
            self.odrp_buffers_seen.load(Ordering::Relaxed),
            true,
        );
        push_kv_u64(
            &mut out,
            "descriptors_found",
            self.descriptors_found.load(Ordering::Relaxed),
            true,
        );
        push_kv_u64(
            &mut out,
            "tables_english",
            self.tables_english.load(Ordering::Relaxed),
            true,
        );
        push_kv_u64(
            &mut out,
            "tables_other_lang",
            self.tables_other_lang.load(Ordering::Relaxed),
            true,
        );
        push_kv_u64(
            &mut out,
            "tables_undecided_xx",
            self.tables_undecided_xx.load(Ordering::Relaxed),
            true,
        );
        push_kv_u64(
            &mut out,
            "tables_multi_stream_skipped",
            self.tables_multi_stream_skipped.load(Ordering::Relaxed),
            true,
        );
        push_kv_u64(
            &mut out,
            "strings_seen",
            self.strings_seen.load(Ordering::Relaxed),
            true,
        );
        push_kv_u64(
            &mut out,
            "strings_matched_pack",
            self.strings_matched_pack.load(Ordering::Relaxed),
            true,
        );
        push_kv_u64(
            &mut out,
            "strings_unmatched",
            self.strings_unmatched.load(Ordering::Relaxed),
            true,
        );
        push_kv_u64(&mut out, "patched_total", total_patched, true);
        push_kv_u64(
            &mut out,
            "patched_exact",
            self.patched_exact.load(Ordering::Relaxed),
            true,
        );
        push_kv_u64(
            &mut out,
            "patched_truncated",
            self.patched_truncated.load(Ordering::Relaxed),
            true,
        );
        push_kv_u64(
            &mut out,
            "patched_canary",
            self.patched_canary.load(Ordering::Relaxed),
            true,
        );
        push_kv_u64(
            &mut out,
            "skipped_overflow_fit",
            self.skipped_overflow_fit.load(Ordering::Relaxed),
            true,
        );
        push_kv_u64(
            &mut out,
            "skipped_tagged_overflow",
            self.skipped_tagged_overflow.load(Ordering::Relaxed),
            true,
        );
        push_kv_u64(
            &mut out,
            "invalid_utf8_guarded",
            self.invalid_utf8_guarded.load(Ordering::Relaxed),
            true,
        );

        out.push_str("  \"samples\": [\n");
        for (i, s) in samples.iter().enumerate() {
            out.push_str("    {\n");
            out.push_str(&format!("      \"hash\": \"{}\",\n", json_escape(&s.hash)));
            out.push_str(&format!("      \"mode\": \"{}\",\n", s.mode));
            out.push_str(&format!("      \"en_bytes\": {},\n", s.en_bytes));
            out.push_str(&format!("      \"ar_bytes\": {},\n", s.ar_bytes));
            out.push_str(&format!("      \"written_bytes\": {},\n", s.written_bytes));
            out.push_str(&format!(
                "      \"en_preview\": \"{}\",\n",
                json_escape(&s.en_preview)
            ));
            out.push_str(&format!(
                "      \"ar_preview\": \"{}\"\n",
                json_escape(&s.ar_preview)
            ));
            if i + 1 < samples.len() {
                out.push_str("    },\n");
            } else {
                out.push_str("    }\n");
            }
        }
        out.push_str("  ]\n}\n");
        out
    }
}

#[derive(Debug)]
pub struct ArabicConfig {
    pub mode: ArabicMode,
    pub include_xx: bool,
    pub pack_path: String,
    pub font_pack_path: String,
    pub report_path: Option<PathBuf>,
}

#[derive(Debug)]
pub struct ArabicRuntime {
    pub config: ArabicConfig,
    pub pack: Option<LarPack>,
    pub load_error: Option<String>,
    pub font_pack: Option<LarFontPack>,
    pub font_load_error: Option<String>,
    pub telemetry: Telemetry,
}

static RUNTIME: OnceLock<Option<ArabicRuntime>> = OnceLock::new();

fn env_os_pair(primary: &str, legacy: &str) -> Option<std::ffi::OsString> {
    std::env::var_os(primary)
        .filter(|v| !v.is_empty())
        .or_else(|| std::env::var_os(legacy).filter(|v| !v.is_empty()))
}

fn env_str_pair(primary: &str, legacy: &str) -> Option<String> {
    std::env::var(primary)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .or_else(|| std::env::var(legacy).ok().filter(|v| !v.trim().is_empty()))
}

fn default_report_path() -> Option<PathBuf> {
    if let Some(p) = env_os_pair("LARP_ARABIC_REPORT", "VICTORY_ARABIC_REPORT") {
        return Some(PathBuf::from(p));
    }
    std::env::var_os("LOCALAPPDATA")
        .filter(|v| !v.is_empty())
        .map(|base| PathBuf::from(base).join("larp").join("arabic_report.json"))
}

fn build_runtime_from_env() -> Option<ArabicRuntime> {
    let pack_path_buf = env_os_pair("LARP_ARABIC_PACK", "VICTORY_ARABIC_PACK").map(PathBuf::from);
    let font_path_buf = env_os_pair("LARP_ARABIC_FONT", "VICTORY_ARABIC_FONT").map(PathBuf::from);
    if pack_path_buf.is_none() && font_path_buf.is_none() {
        return None;
    }

    let pack_path = pack_path_buf
        .as_ref()
        .map_or_else(String::new, |p| p.to_string_lossy().into_owned());
    let font_pack_path = font_path_buf
        .as_ref()
        .map_or_else(String::new, |p| p.to_string_lossy().into_owned());
    let mode = env_str_pair("LARP_ARABIC_MODE", "VICTORY_ARABIC_MODE")
        .map(|v| ArabicMode::parse(&v))
        .unwrap_or(ArabicMode::Hook);
    let include_xx = env_str_pair("LARP_ARABIC_INCLUDE_XX", "VICTORY_ARABIC_INCLUDE_XX")
        .is_some_and(|v| v.trim() == "1" || v.trim().eq_ignore_ascii_case("true"));
    let report_path = default_report_path();

    let config = ArabicConfig {
        mode,
        include_xx,
        pack_path,
        font_pack_path,
        report_path,
    };

    let (pack, load_error) = match pack_path_buf {
        Some(ref p) => match LarPack::load(p) {
            Ok(loaded) => {
                tracing::info!(
                    entries = loaded.entries.len(),
                    shape_rtl = loaded.shape_rtl,
                    mode = config.mode.as_str(),
                    pack = %config.pack_path,
                    report = ?config.report_path,
                    "arabic: runtime translation pack loaded"
                );
                (Some(loaded), None)
            }
            Err(err) => {
                tracing::error!(error = %err, pack = %config.pack_path, "arabic: failed to load LAR1 pack");
                (None, Some(err))
            }
        },
        None => (None, None),
    };

    let (font_pack, font_load_error) = match font_path_buf {
        Some(ref p) => match LarFontPack::load(p) {
            Ok(loaded) => {
                tracing::info!(
                    chunks = loaded.chunks.len(),
                    gfx_bytes = loaded.gfx.len(),
                    font = %config.font_pack_path,
                    "arabic: runtime font patch loaded"
                );
                (Some(loaded), None)
            }
            Err(err) => {
                tracing::error!(error = %err, font = %config.font_pack_path, "arabic: failed to load LAF1 font patch");
                (None, Some(err))
            }
        },
        None => (None, None),
    };

    let telemetry = Telemetry::default();
    if let Some(ref fp) = font_pack {
        telemetry
            .font_chunks_expected
            .store(fp.chunks.len() as u64, Ordering::Relaxed);
    }

    let has_error = load_error.is_some() || font_load_error.is_some();
    let rt = ArabicRuntime {
        config,
        pack,
        load_error,
        font_pack,
        font_load_error,
        telemetry,
    };
    if has_error {
        write_report(&rt, "load_error", "init_failed", true);
    } else {
        write_report(&rt, "armed", "init", true);
    }
    Some(rt)
}

fn runtime() -> Option<&'static ArabicRuntime> {
    RUNTIME.get_or_init(build_runtime_from_env).as_ref()
}

/// Initializes the Arabic injector from `VICTORY_ARABIC_*` environment
/// variables and emits the initial `armed` or `load_error` report.
pub fn init_from_env() {
    let _ = runtime();
}

/// Installs runtime text-lookup hooks (`VICTORY_ARABIC_MODE=hook`) into the mapped
/// title image before any title threads begin running. Returns how many hook
/// sites were installed.
///
/// # Safety
/// `image_base` must point to a mapped PE image of at least `image_size` bytes
/// with no concurrent threads executing code at the target RVAs.
pub unsafe fn install_text_hooks(build_hash_hex: &str, image_base: usize, image_size: usize) -> usize {
    #[cfg(all(windows, target_arch = "x86_64"))]
    {
        // SAFETY: caller guarantees mapped image and single-threaded startup window.
        unsafe { hooks::install(build_hash_hex, image_base, image_size) }
    }
    #[cfg(not(all(windows, target_arch = "x86_64")))]
    {
        let _ = (build_hash_hex, image_base, image_size);
        0
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
mod hooks {
    use super::*;
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, VirtualAlloc,
        VirtualProtect,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    const EXPECTED_BUILD_HASH: &str =
        "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

    const SITE_A_RVA: usize = 0x375D280;
    const SITE_A_STOLEN_LEN: usize = 7;
    const SITE_A_SIG: [u8; 12] = [
        0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x40, 0x45, 0x31, 0xC9, 0x31, 0xF6,
    ];

    const SITE_B_RVA: usize = 0x0C3F49E;
    const SITE_B_SIG_OFFSET: usize = 7;
    const SITE_B_SIG: [u8; 15] = [
        0xFF, 0x50, 0x08, 0x84, 0xC0, 0x74, 0x05, 0x48, 0x8B, 0x7C, 0x24, 0x40, 0x8A, 0x4E, 0x2F,
    ];

    const SITE_C_RVA: usize = 0x27F7A70;
    const SITE_C_STOLEN_LEN: usize = 5;
    const SITE_C_SIG: [u8; 12] = [
        0x56, 0x48, 0x83, 0xEC, 0x30, 0x48, 0x8D, 0x44, 0x24, 0x50, 0xBA, 0x00,
    ];
    const SITE_C_POST_RVA: usize = 0x54F9210;

    const CODE_PAGE_LEN: usize = 4096;

    static ORIG_GET_TEXT: AtomicUsize = AtomicUsize::new(0);
    static ORIG_SUBTITLE_FORMAT: AtomicUsize = AtomicUsize::new(0);
    static SUBTITLE_POST_FN: AtomicUsize = AtomicUsize::new(0);

    pub(super) fn rel32_jump(from: usize, to: usize) -> Result<[u8; 5], String> {
        let disp = to as i64 - (from as i64 + 5);
        let rel = i32::try_from(disp)
            .map_err(|_| format!("rel32 jump out of range: {from:#x} -> {to:#x}"))?;
        let [a, b, c, d] = rel.to_le_bytes();
        Ok([0xE9, a, b, c, d])
    }

    unsafe fn alloc_near_code_page(base: usize, anchor_a: usize, anchor_b: usize) -> Result<usize, String> {
        let aligned = base & !0xFFFF;
        let in_range = |cand: usize| -> bool {
            rel32_jump(anchor_a, cand).is_ok()
                && rel32_jump(anchor_b, cand).is_ok()
                && rel32_jump(cand + 64, anchor_a + 16).is_ok()
                && rel32_jump(cand + 128, anchor_b + 16).is_ok()
        };
        let found = (0x10_0000..0x7000_0000usize)
            .step_by(0x10_0000)
            .flat_map(|d| [aligned.checked_sub(d), aligned.checked_add(d)])
            .flatten()
            .filter(|&cand| in_range(cand))
            .find_map(|place| {
                // SAFETY: probing free address space near the target image with RWX page.
                let got = unsafe {
                    VirtualAlloc(
                        place as *const _,
                        CODE_PAGE_LEN,
                        MEM_COMMIT | MEM_RESERVE,
                        PAGE_EXECUTE_READWRITE,
                    )
                } as usize;
                (got != 0 && in_range(got)).then_some(got)
            });
        found.ok_or_else(|| {
            format!("failed allocating near RWX code page for {anchor_a:#x} and {anchor_b:#x}")
        })
    }

    pub(super) unsafe fn install_site_a_hook(
        target_addr: usize,
        expected_sig: &[u8],
        stolen_len: usize,
        stub_cursor: &mut usize,
        detour_fn: usize,
        orig_slot: &AtomicUsize,
    ) -> Result<(), String> {
        if stolen_len < 5 || expected_sig.len() < stolen_len {
            return Err("invalid stolen_len for Site A hook".to_owned());
        }
        // SAFETY: caller guarantees `target_addr` is readable within mapped image.
        let actual = unsafe { std::slice::from_raw_parts(target_addr as *const u8, expected_sig.len()) };
        if actual != expected_sig {
            return Err(format!(
                "Site A prologue mismatch at {target_addr:#x}: expected {:02x?}, found {:02x?}",
                expected_sig, actual
            ));
        }

        let tramp = *stub_cursor;
        let jmp_back = rel32_jump(tramp + stolen_len, target_addr + stolen_len)?;
        // SAFETY: `*stub_cursor` points inside freshly allocated executable page.
        unsafe {
            std::ptr::copy_nonoverlapping(expected_sig.as_ptr(), tramp as *mut u8, stolen_len);
            std::ptr::copy_nonoverlapping(
                jmp_back.as_ptr(),
                (tramp + stolen_len) as *mut u8,
                jmp_back.len(),
            );
        }
        orig_slot.store(tramp, Ordering::Release);
        *stub_cursor = (tramp + stolen_len + jmp_back.len()).next_multiple_of(16);

        let relay = *stub_cursor;
        let mut relay_bytes = [0u8; 12];
        relay_bytes[0] = 0x48;
        relay_bytes[1] = 0xB8;
        relay_bytes[2..10].copy_from_slice(&(detour_fn as u64).to_le_bytes());
        relay_bytes[10] = 0xFF;
        relay_bytes[11] = 0xE0;
        // SAFETY: writing 12-byte abs64 relay inside our code page.
        unsafe {
            std::ptr::copy_nonoverlapping(relay_bytes.as_ptr(), relay as *mut u8, relay_bytes.len());
        }
        *stub_cursor = (relay + relay_bytes.len()).next_multiple_of(16);

        let jmp_to_relay = rel32_jump(target_addr, relay)?;
        let mut old = 0u32;
        // SAFETY: modifying mapped prologue bytes under VirtualProtect while single-threaded.
        unsafe {
            if VirtualProtect(
                target_addr as *const _,
                stolen_len,
                PAGE_EXECUTE_READWRITE,
                &mut old,
            ) == 0
            {
                return Err(format!("VirtualProtect RWX failed at Site A {target_addr:#x}"));
            }
            std::ptr::write_bytes(target_addr as *mut u8, 0x90, stolen_len);
            std::ptr::copy_nonoverlapping(
                jmp_to_relay.as_ptr(),
                target_addr as *mut u8,
                jmp_to_relay.len(),
            );
            VirtualProtect(target_addr as *const _, stolen_len, old, &mut old);
            FlushInstructionCache(GetCurrentProcess(), target_addr as *const _, stolen_len);
        }
        Ok(())
    }

    pub(super) unsafe fn install_site_b_hook(
        patch_addr: usize,
        sig_addr: usize,
        expected_sig: &[u8],
        stub_cursor: &mut usize,
        detour_fn: usize,
    ) -> Result<(), String> {
        if patch_addr < sig_addr || patch_addr + 5 > sig_addr + expected_sig.len() {
            return Err("invalid Site B signature span".to_owned());
        }
        // SAFETY: caller guarantees `sig_addr` is readable within mapped image.
        let actual = unsafe { std::slice::from_raw_parts(sig_addr as *const u8, expected_sig.len()) };
        if actual != expected_sig {
            return Err(format!(
                "Site B pattern mismatch at {sig_addr:#x}: expected {:02x?}, found {:02x?}",
                expected_sig, actual
            ));
        }

        let stub_b = *stub_cursor;
        let jmp_back = rel32_jump(stub_b + 36, patch_addr + 5)?;
        let mut code = [0u8; 41];
        code[0..3].copy_from_slice(&[0x8B, 0x4E, 0x28]); // mov ecx, dword ptr [rsi+28h]
        code[3..8].copy_from_slice(&[0x48, 0x8B, 0x54, 0x24, 0x40]); // mov rdx, [rsp+40h]
        code[8..12].copy_from_slice(&[0x48, 0x83, 0xEC, 0x20]); // sub rsp, 20h
        code[12..14].copy_from_slice(&[0x48, 0xB8]); // mov rax, detour_fn
        code[14..22].copy_from_slice(&(detour_fn as u64).to_le_bytes());
        code[22..24].copy_from_slice(&[0xFF, 0xD0]); // call rax
        code[24..28].copy_from_slice(&[0x48, 0x83, 0xC4, 0x20]); // add rsp, 20h
        code[28..31].copy_from_slice(&[0x48, 0x89, 0xC7]); // mov rdi, rax
        code[31..36].copy_from_slice(&[0x48, 0x89, 0x44, 0x24, 0x40]); // mov [rsp+40h], rax
        code[36..41].copy_from_slice(&jmp_back); // jmp patch_addr + 5

        // SAFETY: writing Stub B bytes into our executable code page.
        unsafe {
            std::ptr::copy_nonoverlapping(code.as_ptr(), stub_b as *mut u8, code.len());
        }
        *stub_cursor = (stub_b + code.len()).next_multiple_of(16);

        let jmp_to_stub = rel32_jump(patch_addr, stub_b)?;
        let mut old = 0u32;
        // SAFETY: patching exact 5-byte instruction at `patch_addr` while single-threaded.
        unsafe {
            if VirtualProtect(patch_addr as *const _, 5, PAGE_EXECUTE_READWRITE, &mut old) == 0 {
                return Err(format!("VirtualProtect RWX failed at Site B {patch_addr:#x}"));
            }
            std::ptr::copy_nonoverlapping(
                jmp_to_stub.as_ptr(),
                patch_addr as *mut u8,
                jmp_to_stub.len(),
            );
            VirtualProtect(patch_addr as *const _, 5, old, &mut old);
            FlushInstructionCache(GetCurrentProcess(), patch_addr as *const _, 5);
        }
        Ok(())
    }

    unsafe fn read_cstr_preview(ptr: *const u8) -> String {
        if ptr.is_null() {
            return String::new();
        }
        let mut bytes = Vec::with_capacity(48);
        for i in 0..96 {
            // SAFETY: title returned valid NUL-terminated string pointer.
            let b = unsafe { ptr.add(i).read() };
            if b == 0 {
                break;
            }
            bytes.push(b);
        }
        preview_utf8(&bytes)
    }

    pub(super) unsafe fn resolve_string_with(
        pack: &LarPack,
        telemetry: &Telemetry,
        hash: u32,
        orig: *const u8,
        site_label: &'static str,
        is_widget: bool,
        rt_for_report: Option<&ArabicRuntime>,
    ) -> *const u8 {
        if orig.is_null() {
            return orig;
        }
        telemetry.hook_calls_total.fetch_add(1, Ordering::Relaxed);
        let Some((ptr, ar_len)) = pack.lookup_cstr(hash) else {
            telemetry
                .hook_misses_fallback
                .fetch_add(1, Ordering::Relaxed);
            return orig;
        };

        let hits = if is_widget {
            telemetry.hook_hits_widget.fetch_add(1, Ordering::Relaxed)
                + telemetry.hook_hits_get.load(Ordering::Relaxed)
                + 1
        } else {
            telemetry.hook_hits_get.fetch_add(1, Ordering::Relaxed)
                + telemetry.hook_hits_widget.load(Ordering::Relaxed)
                + 1
        };

        if telemetry.samples_recorded.load(Ordering::Relaxed) < MAX_SAMPLES as u64 {
            // SAFETY: `orig` is NUL-terminated; `ptr..ptr+ar_len` lives inside `'static` pack blob.
            let (en_preview, en_bytes, ar_slice) = unsafe {
                let mut len = 0usize;
                while len < 256 && orig.add(len).read() != 0 {
                    len += 1;
                }
                (
                    read_cstr_preview(orig),
                    len,
                    std::slice::from_raw_parts(ptr, ar_len),
                )
            };
            telemetry.record_sample(PatchSample {
                hash: format!("{hash:#010x}"),
                mode: site_label,
                en_bytes,
                ar_bytes: ar_len,
                written_bytes: ar_len,
                en_preview,
                ar_preview: preview_utf8(ar_slice),
            });
        }

        if let Some(rt) = rt_for_report
            && (hits == 1 || (hits & 0x3FF) == 0)
        {
            write_report(rt, "active", "hook_active", hits == 1);
        }

        ptr
    }

    unsafe extern "win64" fn detour_get_text(ctx: *mut u8, hash: u32, raw: u8) -> *const u8 {
        let tramp = ORIG_GET_TEXT.load(Ordering::Acquire);
        // SAFETY: `tramp` executes stolen prologue and jumps to `SITE_A + 7`.
        let orig_fn: unsafe extern "win64" fn(*mut u8, u32, u8) -> *const u8 =
            unsafe { std::mem::transmute(tramp) };
        // SAFETY: forwarding exact Win64 arguments to original function.
        let orig = unsafe { orig_fn(ctx, hash, raw) };
        let Some(rt) = runtime() else {
            return orig;
        };
        let Some(pack) = rt.pack.as_ref() else {
            return orig;
        };
        // SAFETY: `orig` is valid if non-null; `pack` lives in `'static` OnceLock.
        unsafe { resolve_string_with(pack, &rt.telemetry, hash, orig, "hook_get", false, Some(rt)) }
    }

    unsafe extern "win64" fn detour_widget_text(hash: u32, orig: *const u8) -> *const u8 {
        let Some(rt) = runtime() else {
            return orig;
        };
        let Some(pack) = rt.pack.as_ref() else {
            return orig;
        };
        // SAFETY: `orig` is valid if non-null; `pack` lives in `'static` OnceLock.
        unsafe { resolve_string_with(pack, &rt.telemetry, hash, orig, "hook_widget", true, Some(rt)) }
    }

    unsafe extern "win64" fn detour_subtitle_format(
        out_buf: *mut u8,
        arg2: u64,
        color: u32,
        speaker: *const u8,
        dialogue: *const u8,
    ) -> usize {
        let call_orig = || -> usize {
            let tramp = ORIG_SUBTITLE_FORMAT.load(Ordering::Acquire);
            let orig_fn: unsafe extern "win64" fn(*mut u8, u64, u32, *const u8, *const u8) -> usize =
                unsafe { std::mem::transmute(tramp) };
            unsafe { orig_fn(out_buf, arg2, color, speaker, dialogue) }
        };

        if out_buf.is_null() || speaker.is_null() || dialogue.is_null() {
            return call_orig();
        }
        let spk = unsafe { std::ffi::CStr::from_ptr(speaker.cast::<i8>()).to_bytes() };
        let dlg = unsafe { std::ffi::CStr::from_ptr(dialogue.cast::<i8>()).to_bytes() };
        if !spk.iter().any(|&b| b >= 0x80) && !dlg.iter().any(|&b| b >= 0x80) {
            return call_orig();
        }

        let nl_tilde = dlg.windows(3).position(|w| w == b"~n~");
        let nl_byte = dlg.iter().position(|&b| b == b'\n');
        let split_at = match (nl_tilde, nl_byte) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        };
        let (first_line, rest) = match split_at {
            Some(idx) => (&dlg[..idx], &dlg[idx..]),
            None => (dlg, &[][..]),
        };

        let mut buf = [0u8; 0x1800];
        let mut pos = 0usize;
        let mut push_bytes = |src: &[u8]| {
            let avail = (buf.len() - 1).saturating_sub(pos);
            let n = src.len().min(avail);
            buf[pos..pos + n].copy_from_slice(&src[..n]);
            pos += n;
        };

        push_bytes(first_line);
        if !spk.is_empty() {
            let tag = format!(" ~HC_0x{color:08x}~:");
            push_bytes(tag.as_bytes());
            push_bytes(spk);
            push_bytes(b"~s~");
        }
        push_bytes(rest);

        unsafe {
            std::ptr::copy_nonoverlapping(buf.as_ptr(), out_buf, pos + 1);
        }
        let post = SUBTITLE_POST_FN.load(Ordering::Acquire);
        if post != 0 {
            let post_fn: unsafe extern "win64" fn(*mut u8) -> usize =
                unsafe { std::mem::transmute(post) };
            return unsafe { post_fn(out_buf) };
        }
        pos
    }

    pub(super) unsafe fn install(build_hash_hex: &str, image_base: usize, image_size: usize) -> usize {
        let Some(rt) = runtime() else {
            return 0;
        };
        if rt.pack.is_none() || rt.config.mode != ArabicMode::Hook {
            return 0;
        }

        let fail = |msg: String| -> usize {
            tracing::error!(error = %msg, "arabic: failed installing text lookup hooks");
            rt.telemetry.set_hook_error(msg);
            write_report(rt, "hook_error", "hook_install_failed", true);
            0
        };

        if !build_hash_hex.eq_ignore_ascii_case(EXPECTED_BUILD_HASH) {
            return fail(format!(
                "unsupported executable build {build_hash_hex} (expected {EXPECTED_BUILD_HASH})"
            ));
        }
        if SITE_A_RVA + SITE_A_SIG.len() > image_size || SITE_B_RVA + 8 > image_size {
            return fail(format!("mapped image too small ({image_size:#x}) for hook RVAs"));
        }

        let site_a_addr = image_base + SITE_A_RVA;
        let site_b_patch_addr = image_base + SITE_B_RVA;
        let site_b_sig_addr = site_b_patch_addr - SITE_B_SIG_OFFSET;

        let page = match unsafe { alloc_near_code_page(image_base, site_a_addr, site_b_patch_addr) }
        {
            Ok(p) => p,
            Err(err) => return fail(err),
        };
        let mut cursor = page;

        if let Err(err) = unsafe {
            install_site_a_hook(
                site_a_addr,
                &SITE_A_SIG,
                SITE_A_STOLEN_LEN,
                &mut cursor,
                detour_get_text as *const () as usize,
                &ORIG_GET_TEXT,
            )
        } {
            return fail(err);
        }

        if let Err(err) = unsafe {
            install_site_b_hook(
                site_b_patch_addr,
                site_b_sig_addr,
                &SITE_B_SIG,
                &mut cursor,
                detour_widget_text as *const () as usize,
            )
        } {
            return fail(err);
        }

        let mut installed_count = 2usize;
        if SITE_C_RVA + SITE_C_SIG.len() <= image_size && SITE_C_POST_RVA < image_size {
            let site_c_addr = image_base + SITE_C_RVA;
            SUBTITLE_POST_FN.store(image_base + SITE_C_POST_RVA, Ordering::Release);
            match unsafe {
                install_site_a_hook(
                    site_c_addr,
                    &SITE_C_SIG,
                    SITE_C_STOLEN_LEN,
                    &mut cursor,
                    detour_subtitle_format as *const () as usize,
                    &ORIG_SUBTITLE_FORMAT,
                )
            } {
                Ok(()) => installed_count = 3,
                Err(err) => {
                    tracing::warn!(error = %err, "arabic: subtitle RTL hook skipped");
                }
            }
        }

        let mut old = 0u32;
        // SAFETY: locking our stub page RX and flushing instruction cache before title runs.
        unsafe {
            VirtualProtect(page as *const _, CODE_PAGE_LEN, PAGE_EXECUTE_READ, &mut old);
            FlushInstructionCache(GetCurrentProcess(), page as *const _, CODE_PAGE_LEN);
        }

        rt.telemetry.hooks_installed.store(installed_count as u64, Ordering::Relaxed);
        tracing::info!(
            site_a = format_args!("{site_a_addr:#x}"),
            site_b = format_args!("{site_b_patch_addr:#x}"),
            stub_page = format_args!("{page:#x}"),
            hooks_installed = installed_count,
            "arabic: installed full-length text lookup hooks"
        );
        write_report(rt, "armed", "hooks_installed", true);
        installed_count
    }
}

/// Writes the final telemetry report when the title exits.
pub fn flush_report(reason: &str) {
    if let Some(rt) = runtime() {
        let has_hook_err = rt
            .telemetry
            .hook_error
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some();
        let status = if rt.load_error.is_some() || rt.font_load_error.is_some() {
            "load_error"
        } else if has_hook_err {
            "hook_error"
        } else {
            "completed"
        };
        write_report(rt, status, reason, true);
        tracing::info!(
            status,
            reason,
            hooks_installed = rt.telemetry.hooks_installed.load(Ordering::Relaxed),
            hook_hits_get = rt.telemetry.hook_hits_get.load(Ordering::Relaxed),
            hook_hits_widget = rt.telemetry.hook_hits_widget.load(Ordering::Relaxed),
            hook_misses_fallback = rt.telemetry.hook_misses_fallback.load(Ordering::Relaxed),
            odrp_buffers = rt.telemetry.odrp_buffers_seen.load(Ordering::Relaxed),
            descriptors = rt.telemetry.descriptors_found.load(Ordering::Relaxed),
            english_tables = rt.telemetry.tables_english.load(Ordering::Relaxed),
            patched_total = rt.telemetry.total_patched(),
            patched_exact = rt.telemetry.patched_exact.load(Ordering::Relaxed),
            patched_truncated = rt.telemetry.patched_truncated.load(Ordering::Relaxed),
            patched_canary = rt.telemetry.patched_canary.load(Ordering::Relaxed),
            font_chunks_patched = rt.telemetry.font_chunks_patched.load(Ordering::Relaxed),
            font_chunks_expected = rt.telemetry.font_chunks_expected.load(Ordering::Relaxed),
            "arabic: final telemetry summary"
        );
    }
}

/// Inspects a newly filled DirectStorage buffer and applies either `LAF1`
/// font chunk replacement (`gfxfontlib_efigs`) or `0DRP` Arabic text injection.
pub fn maybe_patch_stream(is_data_rpf: bool, offset: u64, buf: &mut [u8]) {
    let Some(rt) = runtime() else {
        return;
    };
    maybe_patch_stream_with(rt, is_data_rpf, offset, buf);
}

fn maybe_patch_stream_with(rt: &ArabicRuntime, is_data_rpf: bool, offset: u64, buf: &mut [u8]) {
    rt.telemetry
        .dstorage_requests_seen
        .fetch_add(1, Ordering::Relaxed);

    if let Some(font_pack) = rt.font_pack.as_ref()
        && patch_font_stream(is_data_rpf, offset, buf, font_pack, &rt.telemetry)
    {
        let patched = rt.telemetry.font_chunks_patched.load(Ordering::Relaxed);
        let expected = rt.telemetry.font_chunks_expected.load(Ordering::Relaxed);
        tracing::info!(
            offset = format_args!("{offset:#x}"),
            bytes = buf.len(),
            patched,
            expected,
            "arabic: patched gfxfontlib_efigs stream"
        );
        let force = patched == 1 || (expected > 0 && patched >= expected);
        write_report(rt, "active", "font_patched", force);
        return;
    }

    if rt.config.mode == ArabicMode::Hook
        && rt.telemetry.hooks_installed.load(Ordering::Relaxed) > 0
    {
        return;
    }

    let Some(pack) = rt.pack.as_ref() else {
        return;
    };
    if !is_odrp_resource(buf) {
        return;
    }
    let before_patched = rt.telemetry.total_patched();
    let before_english = rt.telemetry.tables_english.load(Ordering::Relaxed);
    patch_odrp_buffer(
        buf,
        pack,
        rt.config.mode,
        rt.config.include_xx,
        &rt.telemetry,
    );
    let after_patched = rt.telemetry.total_patched();
    let after_english = rt.telemetry.tables_english.load(Ordering::Relaxed);
    if after_patched > before_patched || after_english > before_english {
        let force = before_patched == 0 && after_patched > 0;
        write_report(rt, "active", "odrp_patched", force);
    }
}

/// Inspects a newly filled DirectStorage destination buffer without file-offset
/// context and, if it holds an English `0DRP` string table, patches entries.
pub fn maybe_patch_odrp(buf: &mut [u8]) {
    maybe_patch_stream(false, 0, buf);
}

/// Replaces a `gfxfontlib_efigs` stream chunk (or whole GFX buffer) in-place
/// from `font_pack`. Returns `true` if a replacement occurred.
pub fn patch_font_stream(
    is_data_rpf: bool,
    offset: u64,
    buf: &mut [u8],
    font_pack: &LarFontPack,
    telemetry: &Telemetry,
) -> bool {
    if is_data_rpf && let Some(src) = font_pack.chunk_for_offset(offset, buf.len()) {
        buf.copy_from_slice(src);
        telemetry.font_chunks_patched.fetch_add(1, Ordering::Relaxed);
        telemetry
            .font_bytes_patched
            .fetch_add(buf.len() as u64, Ordering::Relaxed);
        return true;
    }
    if buf.len() == font_pack.gfx.len()
        && buf.starts_with(b"GFX")
        && buf.windows(16).any(|w| w == b"gfxfontlib_efigs")
    {
        buf.copy_from_slice(&font_pack.gfx);
        telemetry
            .font_chunks_patched
            .store(font_pack.chunks.len() as u64, Ordering::Relaxed);
        telemetry
            .font_bytes_patched
            .store(buf.len() as u64, Ordering::Relaxed);
        return true;
    }
    false
}

fn is_odrp_resource(buf: &[u8]) -> bool {
    buf.len() >= 0x48 && &buf[0x10..0x14] == b"0DRP"
}

/// Patches all English `0DRP` string tables inside `buf` using `pack` and
/// updates `telemetry`. Exposed publicly for unit and integration tests.
pub fn patch_odrp_buffer(
    buf: &mut [u8],
    pack: &LarPack,
    mode: ArabicMode,
    include_xx: bool,
    telemetry: &Telemetry,
) -> u64 {
    if !is_odrp_resource(buf) {
        return 0;
    }
    telemetry.odrp_buffers_seen.fetch_add(1, Ordering::Relaxed);

    let descriptors = find_descriptors(buf);
    if descriptors.is_empty() {
        return 0;
    }
    telemetry
        .descriptors_found
        .fetch_add(descriptors.len() as u64, Ordering::Relaxed);

    let mut total_patched_here = 0u64;
    let mut patched_spans: HashSet<(usize, usize)> = HashSet::new();

    for desc in descriptors {
        if desc.overflowed {
            telemetry
                .tables_multi_stream_skipped
                .fetch_add(1, Ordering::Relaxed);
            continue;
        }
        let entries = extract_table_entries(buf, &desc);
        if entries.is_empty() {
            continue;
        }
        let lang = detect_language(buf, &entries);
        match lang {
            TableLang::English => {
                telemetry.tables_english.fetch_add(1, Ordering::Relaxed);
            }
            TableLang::Undecided => {
                telemetry
                    .tables_undecided_xx
                    .fetch_add(1, Ordering::Relaxed);
                if !include_xx {
                    continue;
                }
            }
            TableLang::Other => {
                telemetry.tables_other_lang.fetch_add(1, Ordering::Relaxed);
                continue;
            }
        }

        for entry in entries {
            if !patched_spans.insert((entry.start, entry.end)) {
                continue;
            }
            telemetry.strings_seen.fetch_add(1, Ordering::Relaxed);
            let slot_len = entry.end - entry.start;
            let Some(ar_bytes) = pack.lookup(entry.hash) else {
                telemetry.strings_unmatched.fetch_add(1, Ordering::Relaxed);
                continue;
            };
            telemetry
                .strings_matched_pack
                .fetch_add(1, Ordering::Relaxed);

            let orig_bytes = &buf[entry.start..entry.end];
            match mode {
                ArabicMode::Hook => {}
                ArabicMode::Canary => {
                    if slot_len < 2 || has_markup(orig_bytes) {
                        telemetry
                            .skipped_tagged_overflow
                            .fetch_add(1, Ordering::Relaxed);
                        continue;
                    }
                    let marker: &[u8] = if slot_len >= 3 {
                        "ع!".as_bytes()
                    } else {
                        "ع".as_bytes()
                    };
                    let en_preview = preview_utf8(orig_bytes);
                    write_slot(&mut buf[entry.start..=entry.end], marker);
                    telemetry.patched_canary.fetch_add(1, Ordering::Relaxed);
                    total_patched_here += 1;
                    telemetry.record_sample(PatchSample {
                        hash: format!("{:#010x}", entry.hash),
                        mode: "canary",
                        en_bytes: slot_len,
                        ar_bytes: ar_bytes.len(),
                        written_bytes: marker.len(),
                        en_preview,
                        ar_preview: preview_utf8(marker),
                    });
                }
                ArabicMode::Fit => {
                    if ar_bytes.len() <= slot_len {
                        let en_preview = preview_utf8(orig_bytes);
                        write_slot(&mut buf[entry.start..=entry.end], ar_bytes);
                        telemetry.patched_exact.fetch_add(1, Ordering::Relaxed);
                        total_patched_here += 1;
                        telemetry.record_sample(PatchSample {
                            hash: format!("{:#010x}", entry.hash),
                            mode: "exact",
                            en_bytes: slot_len,
                            ar_bytes: ar_bytes.len(),
                            written_bytes: ar_bytes.len(),
                            en_preview,
                            ar_preview: preview_utf8(ar_bytes),
                        });
                    } else {
                        telemetry
                            .skipped_overflow_fit
                            .fetch_add(1, Ordering::Relaxed);
                    }
                }
                ArabicMode::Probe => {
                    if ar_bytes.len() <= slot_len {
                        let en_preview = preview_utf8(orig_bytes);
                        write_slot(&mut buf[entry.start..=entry.end], ar_bytes);
                        telemetry.patched_exact.fetch_add(1, Ordering::Relaxed);
                        total_patched_here += 1;
                        telemetry.record_sample(PatchSample {
                            hash: format!("{:#010x}", entry.hash),
                            mode: "exact",
                            en_bytes: slot_len,
                            ar_bytes: ar_bytes.len(),
                            written_bytes: ar_bytes.len(),
                            en_preview,
                            ar_preview: preview_utf8(ar_bytes),
                        });
                    } else if has_markup(orig_bytes) || has_markup(ar_bytes) {
                        telemetry
                            .skipped_tagged_overflow
                            .fetch_add(1, Ordering::Relaxed);
                    } else if slot_len < 3 {
                        telemetry
                            .skipped_overflow_fit
                            .fetch_add(1, Ordering::Relaxed);
                    } else {
                        let Some(slice) = truncate_utf8_for_slot(ar_bytes, slot_len, pack.shape_rtl)
                        else {
                            telemetry
                                .invalid_utf8_guarded
                                .fetch_add(1, Ordering::Relaxed);
                            continue;
                        };
                        let en_preview = preview_utf8(orig_bytes);
                        write_slot(&mut buf[entry.start..=entry.end], slice);
                        telemetry.patched_truncated.fetch_add(1, Ordering::Relaxed);
                        total_patched_here += 1;
                        telemetry.record_sample(PatchSample {
                            hash: format!("{:#010x}", entry.hash),
                            mode: "truncated",
                            en_bytes: slot_len,
                            ar_bytes: ar_bytes.len(),
                            written_bytes: slice.len(),
                            en_preview,
                            ar_preview: preview_utf8(slice),
                        });
                    }
                }
            }
        }
    }

    total_patched_here
}

fn write_slot(slot_with_nul: &mut [u8], payload: &[u8]) {
    let n = payload.len();
    slot_with_nul[..n].copy_from_slice(payload);
    slot_with_nul[n..].fill(0);
}

fn has_markup(bytes: &[u8]) -> bool {
    bytes
        .iter()
        .any(|&b| matches!(b, b'~' | b'%' | b'<' | b'{'))
}

fn truncate_utf8_for_slot(ar_bytes: &[u8], slot_len: usize, shape_rtl: bool) -> Option<&[u8]> {
    let s = std::str::from_utf8(ar_bytes).ok()?;
    let slice = if shape_rtl {
        // Shaped RTL text is visually reversed (right-to-left written left-to-right),
        // so keeping the rightmost UTF-8 bytes preserves the reading start.
        let mut best_start = ar_bytes.len();
        for (byte_idx, _) in s.char_indices().rev() {
            if ar_bytes.len() - byte_idx <= slot_len {
                best_start = byte_idx;
            } else {
                break;
            }
        }
        &ar_bytes[best_start..]
    } else {
        let mut best_end = 0;
        for (byte_idx, ch) in s.char_indices() {
            let next_end = byte_idx + ch.len_utf8();
            if next_end <= slot_len {
                best_end = next_end;
            } else {
                break;
            }
        }
        &ar_bytes[..best_end]
    };
    if slice.is_empty() || slice.len() > slot_len || std::str::from_utf8(slice).is_err() {
        return None;
    }
    Some(slice)
}

#[derive(Debug)]
struct Descriptor {
    index_off: usize,
    hashes_off: usize,
    hash_bytes: usize,
    chunks: Vec<(usize, usize)>,
    overflowed: bool,
}

fn read_res_ptr(buf: &[u8], at: usize) -> Option<usize> {
    let lo = u32::from_le_bytes(buf.get(at..at + 4)?.try_into().ok()?);
    let hi = u32::from_le_bytes(buf.get(at + 4..at + 8)?.try_into().ok()?);
    if hi == 0 && (lo >> 28) == 5 {
        Some((lo & 0x0FFF_FFFF) as usize)
    } else {
        None
    }
}

fn find_descriptors(buf: &[u8]) -> Vec<Descriptor> {
    let mut out = Vec::new();
    if buf.len() < 56 {
        return out;
    }
    let mut anchor = 24usize;
    while anchor + 32 <= buf.len() {
        if buf[anchor..anchor + 4] != [0x01, 0x01, 0x00, 0x00] {
            anchor += 1;
            continue;
        }
        let base = anchor - 24;
        let Some(index_off) = read_res_ptr(buf, base) else {
            anchor += 1;
            continue;
        };
        let tag_mid = u32::from_le_bytes(buf[base + 12..base + 16].try_into().unwrap());
        if tag_mid != 0x10 || read_res_ptr(buf, base + 16).is_none() {
            anchor += 1;
            continue;
        }
        let hash_bytes = u32::from_le_bytes(buf[base + 28..base + 32].try_into().unwrap()) as usize;
        let Some(hashes_off) = read_res_ptr(buf, base + 32) else {
            anchor += 1;
            continue;
        };
        let first_tag = u32::from_le_bytes(buf[base + 40..base + 44].try_into().unwrap());
        let first_size = u32::from_le_bytes(buf[base + 44..base + 48].try_into().unwrap()) as usize;
        let Some(first_start) = read_res_ptr(buf, base + 48) else {
            anchor += 1;
            continue;
        };
        if first_tag != 0x10 {
            anchor += 1;
            continue;
        }

        let mut overflowed = false;
        if hash_bytes == 0
            || hash_bytes >= buf.len()
            || hashes_off
                .checked_add(hash_bytes)
                .is_none_or(|e| e > buf.len())
            || first_start
                .checked_add(first_size)
                .is_none_or(|e| e > buf.len())
        {
            overflowed = true;
        }

        let mut chunks = Vec::new();
        let mut at = base + 40;
        while at + 16 <= buf.len() {
            let tag = u32::from_le_bytes(buf[at..at + 4].try_into().unwrap());
            let size = u32::from_le_bytes(buf[at + 4..at + 8].try_into().unwrap()) as usize;
            let Some(start) = read_res_ptr(buf, at + 8) else {
                break;
            };
            if tag == 0x10 {
                let Some(end) = start.checked_add(size) else {
                    overflowed = true;
                    break;
                };
                if end > buf.len() {
                    overflowed = true;
                    break;
                }
                chunks.push((start, end));
            }
            at += 16;
        }

        if chunks.is_empty() && !overflowed {
            anchor += 1;
            continue;
        }

        out.push(Descriptor {
            index_off,
            hashes_off,
            hash_bytes,
            chunks,
            overflowed,
        });
        anchor = at.max(anchor + 4);
    }
    out
}

#[derive(Debug, Clone, Copy)]
struct TableEntry {
    hash: u32,
    start: usize,
    end: usize,
}

fn extract_table_entries(buf: &[u8], desc: &Descriptor) -> Vec<TableEntry> {
    let mut entries = Vec::new();
    let end_hashes = desc.hashes_off + desc.hash_bytes;
    let mut o = desc.hashes_off;
    while o + 16 <= end_hashes {
        let hash = u32::from_le_bytes(buf[o..o + 4].try_into().unwrap());
        let zero = u32::from_le_bytes(buf[o + 4..o + 8].try_into().unwrap());
        if hash == 0 || zero != 0 || buf[o + 8] != 1 {
            o += 16;
            continue;
        }
        let idx = u32::from_le_bytes([buf[o + 11], buf[o + 12], buf[o + 13], 0]) as usize;
        let Some(at) = idx.checked_mul(16).and_then(|v| desc.index_off.checked_add(v + 8)) else {
            o += 16;
            continue;
        };
        if at + 8 > buf.len() {
            o += 16;
            continue;
        }
        let ref_word = u64::from_le_bytes(buf[at..at + 8].try_into().unwrap());
        let chunk_idx = (ref_word & 3) as usize;
        let Some(&(lo, hi)) = desc.chunks.get(chunk_idx) else {
            o += 16;
            continue;
        };
        let rel = (ref_word >> 20) as usize;
        let Some(start) = lo.checked_add(rel) else {
            o += 16;
            continue;
        };
        if start >= hi {
            o += 16;
            continue;
        }
        if let Some(nul_rel) = buf[start..hi].iter().position(|&b| b == 0) {
            entries.push(TableEntry {
                hash,
                start,
                end: start + nul_rel,
            });
        }
        o += 16;
    }
    entries
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TableLang {
    English,
    Undecided,
    Other,
}

fn detect_language(buf: &[u8], entries: &[TableEntry]) -> TableLang {
    let mut sample = String::new();
    for entry in entries.iter().take(400) {
        if !sample.is_empty() {
            sample.push(' ');
        }
        sample.push_str(&String::from_utf8_lossy(&buf[entry.start..entry.end]));
    }
    for ch in sample.chars() {
        let cp = ch as u32;
        if (0x3040..=0x30FF).contains(&cp)
            || (0xAC00..=0xD7AF).contains(&cp)
            || (0x4E00..=0x9FFF).contains(&cp)
            || (0x0400..=0x04FF).contains(&cp)
            || (0x0600..=0x06FF).contains(&cp)
        {
            return TableLang::Other;
        }
    }

    let low = sample.to_lowercase();
    let mut scores = [0usize; 7]; // 0=en, 1=es, 2=fr, 3=de, 4=it, 5=pt, 6=pl
    for word in split_latin_words(&low) {
        if matches!(
            word,
            "the"
                | "you"
                | "and"
                | "to"
                | "is"
                | "what"
                | "it"
                | "this"
                | "that"
                | "i"
                | "me"
                | "my"
                | "your"
                | "we"
                | "not"
        ) {
            scores[0] += 1;
        }
        if matches!(
            word,
            "que" | "el" | "la" | "de" | "no" | "y" | "es" | "lo" | "por" | "un" | "una" | "se"
                | "mi" | "te"
        ) {
            scores[1] += 1;
        }
        if matches!(
            word,
            "le" | "les" | "est" | "pas" | "je" | "vous" | "que" | "et" | "un" | "une" | "ce"
                | "tu"
        ) {
            scores[2] += 1;
        }
        if matches!(
            word,
            "der"
                | "die"
                | "und"
                | "ist"
                | "nicht"
                | "ich"
                | "du"
                | "das"
                | "ein"
                | "es"
                | "zu"
        ) {
            scores[3] += 1;
        }
        if matches!(
            word,
            "che" | "il" | "non" | "di" | "sono" | "un" | "la" | "ho" | "per" | "mi" | "ti"
        ) {
            scores[4] += 1;
        }
        if matches!(
            word,
            "que" | "não" | "você" | "é" | "o" | "de" | "um" | "uma" | "eu" | "isso"
        ) {
            scores[5] += 1;
        }
        if matches!(
            word,
            "nie" | "to" | "jest" | "się" | "co" | "ja" | "ty" | "na" | "tak"
        ) {
            scores[6] += 1;
        }
    }

    for ch in low.chars() {
        match ch {
            'ñ' | '¿' | '¡' => scores[1] += 2,
            'œ' | 'ê' | 'ë' | 'î' | 'ï' | 'û' | 'ù' => scores[2] += 2,
            'ä' | 'ö' | 'ü' | 'ß' => scores[3] += 2,
            'ì' | 'ò' => scores[4] += 2,
            'ã' | 'õ' => scores[5] += 2,
            'ą' | 'ć' | 'ę' | 'ł' | 'ń' | 'ś' | 'ź' | 'ż' => scores[6] += 2,
            _ => {}
        }
    }

    let max_score = scores.iter().copied().max().unwrap_or(0);
    if max_score == 0 {
        return TableLang::Undecided;
    }
    let winners = scores.iter().filter(|&&s| s == max_score).count();
    if winners > 1 {
        return TableLang::Undecided;
    }
    if scores[0] == max_score {
        TableLang::English
    } else {
        TableLang::Other
    }
}

fn split_latin_words(text: &str) -> Vec<&str> {
    let mut words = Vec::new();
    let mut start: Option<usize> = None;
    for (idx, ch) in text.char_indices() {
        let is_latin = ch.is_ascii_lowercase()
            || ('\u{00E0}'..='\u{00FF}').contains(&ch)
            || matches!(ch, 'ą' | 'ć' | 'ę' | 'ł' | 'ń' | 'ó' | 'ś' | 'ź' | 'ż');
        if is_latin {
            if start.is_none() {
                start = Some(idx);
            }
        } else if let Some(s) = start.take() {
            words.push(&text[s..idx]);
        }
    }
    if let Some(s) = start {
        words.push(&text[s..]);
    }
    words
}

fn preview_utf8(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).chars().take(48).collect()
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn write_report(rt: &ArabicRuntime, status: &str, reason: &str, force: bool) {
    let Some(report_path) = rt.config.report_path.as_ref() else {
        return;
    };
    let now = now_millis();
    if !force {
        let prev = rt.telemetry.last_write_ms.load(Ordering::Relaxed);
        if now.saturating_sub(prev) < 1000 {
            return;
        }
    }
    rt.telemetry.last_write_ms.store(now, Ordering::Relaxed);

    let pack_entries = rt.pack.as_ref().map_or(0, |p| p.entries.len());
    let shape_rtl = rt.pack.as_ref().is_some_and(|p| p.shape_rtl);
    let json = rt.telemetry.to_json(
        status,
        reason,
        rt.config.mode,
        &rt.config.pack_path,
        pack_entries,
        shape_rtl,
        rt.load_error.as_deref(),
        &rt.config.font_pack_path,
        rt.font_load_error.as_deref(),
    );

    if let Some(parent) = report_path.parent()
        && let Err(err) = std::fs::create_dir_all(parent)
    {
        tracing::warn!(error = %err, path = %report_path.display(), "arabic: failed creating report dir");
        return;
    }
    let tmp = report_path.with_extension("json.tmp");
    if let Err(err) = std::fs::write(&tmp, json.as_bytes()) {
        tracing::warn!(error = %err, path = %tmp.display(), "arabic: failed writing report");
        return;
    }
    if let Err(err) = std::fs::rename(&tmp, report_path) {
        let _ = std::fs::write(report_path, json.as_bytes());
        let _ = std::fs::remove_file(&tmp);
        tracing::debug!(error = %err, "arabic: fallback overwrite for report");
    }
}

fn json_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn push_kv_str(out: &mut String, key: &str, val: &str, comma: bool) {
    out.push_str(&format!("  \"{}\": \"{}\"", key, json_escape(val)));
    out.push_str(if comma { ",\n" } else { "\n" });
}

fn push_kv_u64(out: &mut String, key: &str, val: u64, comma: bool) {
    out.push_str(&format!("  \"{}\": {}", key, val));
    out.push_str(if comma { ",\n" } else { "\n" });
}

fn push_kv_bool(out: &mut String, key: &str, val: bool, comma: bool) {
    out.push_str(&format!("  \"{}\": {}", key, val));
    out.push_str(if comma { ",\n" } else { "\n" });
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn build_lar1(items: &[(u32, &str)], shape_rtl: bool) -> Vec<u8> {
        let mut sorted = items.to_vec();
        sorted.sort_by_key(|&(h, _)| h);

        let mut index = Vec::new();
        let mut blob = Vec::new();
        for (h, text) in &sorted {
            let off = blob.len() as u32;
            let raw = text.as_bytes();
            let ln = raw.len() as u32;
            index.extend_from_slice(&h.to_le_bytes());
            index.extend_from_slice(&off.to_le_bytes());
            index.extend_from_slice(&ln.to_le_bytes());
            blob.extend_from_slice(raw);
            blob.push(0);
        }

        let mut out = Vec::new();
        out.extend_from_slice(LAR1_MAGIC);
        out.extend_from_slice(&LAR1_VERSION.to_le_bytes());
        out.extend_from_slice(&(sorted.len() as u32).to_le_bytes());
        out.extend_from_slice(&(u32::from(shape_rtl)).to_le_bytes());
        out.extend_from_slice(&index);
        out.extend_from_slice(&blob);
        out
    }

    pub(crate) fn build_synthetic_odrp(items: &[(u32, &str)], extra_blob_bytes: usize) -> Vec<u8> {
        let ptr = |off: usize| -> [u8; 8] {
            let lo = 0x5000_0000_u32 | (off as u32 & 0x0FFF_FFFF);
            let mut b = [0u8; 8];
            b[0..4].copy_from_slice(&lo.to_le_bytes());
            b
        };

        let desc_off = 0x20usize;
        let desc_size = 56usize;
        let hashes_off = desc_off + desc_size;
        let hash_bytes = items.len() * 16;
        let index_off = hashes_off + hash_bytes;
        let index_bytes = items.len() * 16;
        let blob_off = index_off + index_bytes;

        let mut blob = Vec::new();
        let mut index = Vec::new();
        let mut hashes = Vec::new();

        for (i, (h, text)) in items.iter().enumerate() {
            let str_off = blob.len();
            blob.extend_from_slice(text.as_bytes());
            blob.push(0);

            let ref_word: u64 = ((str_off as u64) << 20) | 0b100;
            index.extend_from_slice(&0u64.to_le_bytes());
            index.extend_from_slice(&ref_word.to_le_bytes());

            let mut h_rec = [0u8; 16];
            h_rec[0..4].copy_from_slice(&h.to_le_bytes());
            h_rec[8] = 1;
            let idx_bytes = (i as u32).to_le_bytes();
            h_rec[11..14].copy_from_slice(&idx_bytes[..3]);
            hashes.extend_from_slice(&h_rec);
        }
        blob.resize(blob.len() + extra_blob_bytes, 0);

        let total_len = blob_off + blob.len();
        let mut buf = vec![0u8; total_len];
        buf[0x10..0x14].copy_from_slice(b"0DRP");

        // Descriptor at 0x20
        buf[desc_off..desc_off + 8].copy_from_slice(&ptr(index_off));
        buf[desc_off + 12..desc_off + 16].copy_from_slice(&0x10u32.to_le_bytes());
        buf[desc_off + 16..desc_off + 24].copy_from_slice(&ptr(desc_off));
        buf[desc_off + 24..desc_off + 28].copy_from_slice(&[1, 1, 0, 0]);
        buf[desc_off + 28..desc_off + 32].copy_from_slice(&(hash_bytes as u32).to_le_bytes());
        buf[desc_off + 32..desc_off + 40].copy_from_slice(&ptr(hashes_off));
        buf[desc_off + 40..desc_off + 44].copy_from_slice(&0x10u32.to_le_bytes());
        buf[desc_off + 44..desc_off + 48].copy_from_slice(&(blob.len() as u32).to_le_bytes());
        buf[desc_off + 48..desc_off + 56].copy_from_slice(&ptr(blob_off));

        buf[hashes_off..hashes_off + hash_bytes].copy_from_slice(&hashes);
        buf[index_off..index_off + index_bytes].copy_from_slice(&index);
        buf[blob_off..blob_off + blob.len()].copy_from_slice(&blob);
        buf
    }

    fn read_str_at_hash(buf: &[u8], target_hash: u32) -> Option<String> {
        let descs = find_descriptors(buf);
        for d in descs {
            for e in extract_table_entries(buf, &d) {
                if e.hash == target_hash {
                    return Some(String::from_utf8(buf[e.start..e.end].to_vec()).unwrap());
                }
            }
        }
        None
    }

    #[test]
    fn lar1_parse_valid_and_lookup() {
        let raw = build_lar1(&[(0x2000, "ب"), (0x1000, "أهلاً")], true);
        let pack = LarPack::from_bytes(raw).unwrap();
        assert!(pack.shape_rtl);
        assert_eq!(pack.entries.len(), 2);
        assert_eq!(pack.lookup(0x1000), Some("أهلاً".as_bytes()));
        assert_eq!(pack.lookup(0x2000), Some("ب".as_bytes()));
        assert_eq!(pack.lookup(0x9999), None);
    }

    #[test]
    fn lar1_rejects_bad_magic_unsorted_and_missing_nul() {
        let mut bad_magic = build_lar1(&[(1, "a")], false);
        bad_magic[0] = b'X';
        assert!(LarPack::from_bytes(bad_magic).is_err());

        let mut unsorted = build_lar1(&[(1, "a"), (2, "b")], false);
        // Overwrite second hash with 1 (not strictly ascending).
        unsorted[LAR1_HEADER_SIZE + LAR1_ENTRY_SIZE..LAR1_HEADER_SIZE + LAR1_ENTRY_SIZE + 4]
            .copy_from_slice(&1u32.to_le_bytes());
        assert!(LarPack::from_bytes(unsorted).is_err());

        let mut no_nul = build_lar1(&[(1, "a")], false);
        *no_nul.last_mut().unwrap() = b'Z';
        assert!(LarPack::from_bytes(no_nul).is_err());
    }

    #[test]
    fn odrp_fit_mode_patches_exact_and_skips_overflow() {
        // "Continue the story now" (22 bytes) -> "تابع" (8 bytes, fits)
        // "Play" (4 bytes) -> "العب الآن" (17 bytes, overflows in Fit mode)
        let pack = LarPack::from_bytes(build_lar1(
            &[(0x1111, "تابع"), (0x2222, "العب الآن")],
            false,
        ))
        .unwrap();
        let mut odrp = build_synthetic_odrp(
            &[(0x1111, "Continue the story now"), (0x2222, "Play")],
            0,
        );
        let tel = Telemetry::default();
        let patched = patch_odrp_buffer(&mut odrp, &pack, ArabicMode::Fit, false, &tel);
        assert_eq!(patched, 1);
        assert_eq!(tel.patched_exact.load(Ordering::Relaxed), 1);
        assert_eq!(tel.skipped_overflow_fit.load(Ordering::Relaxed), 1);
        assert_eq!(read_str_at_hash(&odrp, 0x1111).as_deref(), Some("تابع"));
        assert_eq!(read_str_at_hash(&odrp, 0x2222).as_deref(), Some("Play"));
    }

    #[test]
    fn odrp_probe_mode_truncates_rtl_utf8_safely_and_protects_tags() {
        // Visually reversed RTL string: "ابجدهوز" (14 bytes), slot is 9 bytes ("Settings!" = 9 bytes)
        // Keeping rightmost <= 9 bytes preserves the visual right-edge ("دهوز" = 8 bytes).
        let shaped_ar = "ابجدهوز";
        let pack = LarPack::from_bytes(build_lar1(
            &[
                (0x1111, shaped_ar),
                (0x2222, "اضغط ~INPUT_ACCEPT~ للبدء"),
                (0x3333, "مرحبا"),
            ],
            true,
        ))
        .unwrap();
        let mut odrp = build_synthetic_odrp(
            &[
                (0x1111, "Settings!"),             // 9 bytes, untagged -> truncated cleanly
                (0x2222, "Press ~INPUT_ACCEPT~"),  // 20 bytes, tagged & ar=35 bytes -> skipped safely
                (0x3333, "Hello the world today"), // 21 bytes -> exact fit
            ],
            0,
        );
        let tel = Telemetry::default();
        let patched = patch_odrp_buffer(&mut odrp, &pack, ArabicMode::Probe, false, &tel);
        assert_eq!(patched, 2);
        assert_eq!(tel.patched_truncated.load(Ordering::Relaxed), 1);
        assert_eq!(tel.patched_exact.load(Ordering::Relaxed), 1);
        assert_eq!(tel.skipped_tagged_overflow.load(Ordering::Relaxed), 1);
        assert_eq!(tel.invalid_utf8_guarded.load(Ordering::Relaxed), 0);

        assert_eq!(read_str_at_hash(&odrp, 0x1111).as_deref(), Some("دهوز"));
        assert_eq!(
            read_str_at_hash(&odrp, 0x2222).as_deref(),
            Some("Press ~INPUT_ACCEPT~")
        );
        assert_eq!(read_str_at_hash(&odrp, 0x3333).as_deref(), Some("مرحبا"));
    }

    #[test]
    fn odrp_canary_mode_writes_basic_arabic_marker() {
        let pack = LarPack::from_bytes(build_lar1(
            &[(0x1111, "الإعدادات"), (0x2222, "تأكيد")],
            true,
        ))
        .unwrap();
        let mut odrp = build_synthetic_odrp(
            &[(0x1111, "Settings in the menu"), (0x2222, "OK")],
            0,
        );
        let tel = Telemetry::default();
        let patched = patch_odrp_buffer(&mut odrp, &pack, ArabicMode::Canary, false, &tel);
        assert_eq!(patched, 2);
        assert_eq!(tel.patched_canary.load(Ordering::Relaxed), 2);
        assert_eq!(read_str_at_hash(&odrp, 0x1111).as_deref(), Some("ع!"));
        assert_eq!(read_str_at_hash(&odrp, 0x2222).as_deref(), Some("ع"));
    }

    #[test]
    fn odrp_skips_non_english_tables_and_counts_telemetry() {
        let pack = LarPack::from_bytes(build_lar1(&[(0x1111, "القائمة")], false)).unwrap();
        let mut french_odrp = build_synthetic_odrp(
            &[(0x1111, "Vous êtes dans le menu et pas ailleurs")],
            0,
        );
        let tel = Telemetry::default();
        let patched = patch_odrp_buffer(&mut french_odrp, &pack, ArabicMode::Probe, false, &tel);
        assert_eq!(patched, 0);
        assert_eq!(tel.tables_other_lang.load(Ordering::Relaxed), 1);
        assert_eq!(tel.tables_english.load(Ordering::Relaxed), 0);
        assert_eq!(
            read_str_at_hash(&french_odrp, 0x1111).as_deref(),
            Some("Vous êtes dans le menu et pas ailleurs")
        );
    }

    #[test]
    fn odrp_skips_truncated_multistream_safely() {
        let pack = LarPack::from_bytes(build_lar1(&[(0x1111, "نعم")], false)).unwrap();
        let mut odrp = build_synthetic_odrp(&[(0x1111, "This is the English text")], 0);
        // Truncate the buffer inside the blob so the chunk overflows buf.len().
        odrp.truncate(odrp.len() - 8);
        let tel = Telemetry::default();
        let patched = patch_odrp_buffer(&mut odrp, &pack, ArabicMode::Probe, false, &tel);
        assert_eq!(patched, 0);
        assert_eq!(tel.tables_multi_stream_skipped.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn telemetry_writes_valid_json_report_with_samples() {
        let dir = std::env::temp_dir().join(format!("larp_arabic_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let report_path = dir.join("arabic_report.json");
        let _ = std::fs::remove_file(&report_path);
        let pack = LarPack::from_bytes(build_lar1(&[(0x1111, "القائمة")], true)).unwrap();
        let mut odrp = build_synthetic_odrp(&[(0x1111, "This is the main menu")], 0);

        let rt = ArabicRuntime {
            config: ArabicConfig {
                mode: ArabicMode::Probe,
                include_xx: false,
                pack_path: "test_pack.bin".to_owned(),
                font_pack_path: "test_font.bin".to_owned(),
                report_path: Some(report_path.clone()),
            },
            pack: Some(pack),
            load_error: None,
            font_pack: None,
            font_load_error: None,
            telemetry: Telemetry::default(),
        };
        patch_odrp_buffer(
            &mut odrp,
            rt.pack.as_ref().unwrap(),
            rt.config.mode,
            false,
            &rt.telemetry,
        );
        write_report(&rt, "completed", "unit_test", true);

        let content = std::fs::read_to_string(&report_path).unwrap();
        let _ = std::fs::remove_file(&report_path);
        let _ = std::fs::remove_dir(&dir);
        assert!(content.contains("\"status\": \"completed\""));
        assert!(content.contains("\"patched_total\": 1"));
        assert!(content.contains("\"tables_english\": 1"));
        assert!(content.contains("\"font_chunks_patched\": 0"));
        assert!(content.contains("0x00001111"));
        assert!(content.contains("القائمة"));
    }

    fn build_laf1(chunks: &[(u64, &[u8])]) -> Vec<u8> {
        let mut gfx = Vec::new();
        let mut table = Vec::new();
        for &(rpf_off, payload) in chunks {
            let gfx_off = gfx.len() as u32;
            let chunk_len = payload.len() as u32;
            table.extend_from_slice(&rpf_off.to_le_bytes());
            table.extend_from_slice(&gfx_off.to_le_bytes());
            table.extend_from_slice(&chunk_len.to_le_bytes());
            gfx.extend_from_slice(payload);
        }
        let mut out = Vec::new();
        out.extend_from_slice(LAF1_MAGIC);
        out.extend_from_slice(&LAF1_VERSION.to_le_bytes());
        out.extend_from_slice(&(chunks.len() as u32).to_le_bytes());
        out.extend_from_slice(&(gfx.len() as u32).to_le_bytes());
        out.extend_from_slice(&table);
        out.extend_from_slice(&gfx);
        out
    }

    #[test]
    fn laf1_parse_valid_and_patch_chunks() {
        let c0 = b"GFX*gfxfontlib_efigs_chunk0";
        let c1 = b"_chunk1_tail";
        let raw = build_laf1(&[(0xADF3000, c0), (0xADFC1F0, c1)]);
        let fp = LarFontPack::from_bytes(raw).unwrap();
        assert_eq!(fp.chunks.len(), 2);

        let tel = Telemetry::default();
        let mut buf0 = vec![0u8; c0.len()];
        assert!(patch_font_stream(true, 0xADF3000, &mut buf0, &fp, &tel));
        assert_eq!(&buf0, c0);

        let mut wrong_rpf = vec![0u8; c0.len()];
        assert!(!patch_font_stream(false, 0xADF3000, &mut wrong_rpf, &fp, &tel));

        let mut buf1 = vec![0u8; c1.len()];
        assert!(patch_font_stream(true, 0xADFC1F0, &mut buf1, &fp, &tel));
        assert_eq!(&buf1, c1);
        assert_eq!(tel.font_chunks_patched.load(Ordering::Relaxed), 2);
        assert_eq!(
            tel.font_bytes_patched.load(Ordering::Relaxed),
            (c0.len() + c1.len()) as u64
        );
    }

    #[test]
    fn laf1_rejects_corrupt_magic_and_oob_chunks() {
        let mut bad = build_laf1(&[(0x1000, b"GFX*1234")]);
        bad[0] = b'X';
        assert!(LarFontPack::from_bytes(bad).is_err());

        let mut oob = build_laf1(&[(0x1000, b"GFX*1234")]);
        // Set chunk_len past gfx_len.
        oob[16 + 12..16 + 16].copy_from_slice(&999u32.to_le_bytes());
        assert!(LarFontPack::from_bytes(oob).is_err());
    }

    #[test]
    fn mode_parsing_defaults_to_hook_and_preserves_fallbacks() {
        assert_eq!(ArabicMode::parse("hook"), ArabicMode::Hook);
        assert_eq!(ArabicMode::parse(""), ArabicMode::Hook);
        assert_eq!(ArabicMode::parse("unknown"), ArabicMode::Hook);
        assert_eq!(ArabicMode::parse("probe"), ArabicMode::Probe);
        assert_eq!(ArabicMode::parse("fit"), ArabicMode::Fit);
        assert_eq!(ArabicMode::parse("canary"), ArabicMode::Canary);
    }

    #[test]
    fn hook_mode_skips_odrp_when_hooks_installed_but_patches_font() {
        let pack = LarPack::from_bytes(build_lar1(&[(0x1111, "القائمة")], true)).unwrap();
        let font_chunk = b"GFX*gfxfontlib_efigs_hook_mode";
        let fp = LarFontPack::from_bytes(build_laf1(&[(0xADF3000, font_chunk)])).unwrap();
        let rt = ArabicRuntime {
            config: ArabicConfig {
                mode: ArabicMode::Hook,
                include_xx: false,
                pack_path: String::new(),
                font_pack_path: String::new(),
                report_path: None,
            },
            pack: Some(pack),
            load_error: None,
            font_pack: Some(fp),
            font_load_error: None,
            telemetry: Telemetry::default(),
        };
        rt.telemetry.hooks_installed.store(2, Ordering::Relaxed);

        let mut odrp = build_synthetic_odrp(&[(0x1111, "This is the main menu")], 0);
        maybe_patch_stream_with(&rt, true, 0x1000, &mut odrp);
        assert_eq!(
            read_str_at_hash(&odrp, 0x1111).as_deref(),
            Some("This is the main menu")
        );
        assert_eq!(rt.telemetry.total_patched(), 0);

        let mut font_buf = vec![0u8; font_chunk.len()];
        maybe_patch_stream_with(&rt, true, 0xADF3000, &mut font_buf);
        assert_eq!(&font_buf, font_chunk);
        assert_eq!(rt.telemetry.font_chunks_patched.load(Ordering::Relaxed), 1);
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn install_text_hooks_detours_synthetic_get_and_widget_sites() {
        use std::ffi::CStr;
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree,
        };

        static TEST_PACK: OnceLock<LarPack> = OnceLock::new();
        static TEST_TEL: OnceLock<Telemetry> = OnceLock::new();
        static TEST_ORIG_A: AtomicUsize = AtomicUsize::new(0);

        let full_arabic = "إعدادات العرض والرسوميات المتقدمة الكاملة بدون أي قص نهائياً";
        assert!(full_arabic.len() > 80);
        let _ = TEST_PACK.get_or_init(|| {
            LarPack::from_bytes(build_lar1(&[(0xC399_A717, full_arabic)], true)).unwrap()
        });
        let tel = TEST_TEL.get_or_init(Telemetry::default);

        unsafe extern "win64" fn test_detour_a(ctx: *mut u8, hash: u32, raw: u8) -> *const u8 {
            let tramp = TEST_ORIG_A.load(Ordering::Acquire);
            let orig_fn: unsafe extern "win64" fn(*mut u8, u32, u8) -> *const u8 =
                unsafe { std::mem::transmute(tramp) };
            let orig = unsafe { orig_fn(ctx, hash, raw) };
            if orig.is_null() {
                return orig;
            }
            let pack = TEST_PACK.get().unwrap();
            let t = TEST_TEL.get().unwrap();
            unsafe { hooks::resolve_string_with(pack, t, hash, orig, "hook_get", false, None) }
        }

        unsafe extern "win64" fn test_detour_b(hash: u32, orig: *const u8) -> *const u8 {
            let pack = TEST_PACK.get().unwrap();
            let t = TEST_TEL.get().unwrap();
            unsafe { hooks::resolve_string_with(pack, t, hash, orig, "hook_widget", true, None) }
        }

        #[repr(C)]
        struct FakeResolver {
            vtable: *const [usize; 2],
            should_resolve: u8,
        }

        #[repr(C)]
        struct FakeWidget {
            pad: [u8; 0x28],
            hash: u32,
            flags: u8,
            _pad2: [u8; 3],
            captured_stack_slot: *const u8,
        }

        unsafe extern "win64" fn fake_resolve(obj: *const FakeResolver) -> u8 {
            unsafe { (*obj).should_resolve }
        }

        // SAFETY: synthetic executable buffer isolated to this test and released at the end.
        unsafe {
            let page = VirtualAlloc(
                std::ptr::null(),
                0x10000,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_EXECUTE_READWRITE,
            ) as usize;
            assert_ne!(page, 0);

            // Synthetic Site A function matching the exact 12-byte prologue at 0x375D280.
            let site_a_code: [u8; 35] = [
                0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x40, 0x45, 0x31, 0xC9, 0x31, 0xF6, // sig
                0x81, 0xFA, 0xAD, 0xDE, 0x00, 0x00, // cmp edx, 0xDEAD
                0x74, 0x05, // je +5
                0x48, 0x89, 0xC8, // mov rax, rcx
                0xEB, 0x02, // jmp +2
                0x31, 0xC0, // xor eax, eax
                0x48, 0x83, 0xC4, 0x40, 0x5B, 0x5F, 0x5E, 0xC3, // add rsp,40h; pop..; ret
            ];
            let site_a_addr = page;
            std::ptr::copy_nonoverlapping(site_a_code.as_ptr(), site_a_addr as *mut u8, site_a_code.len());

            // Synthetic Site B wrapper containing the exact 15-byte sequence from 0x0C3F497.
            let site_b_code: &[u8] = &[
                0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x50, // +0..+10 prolog
                0x48, 0x89, 0xCE, // +10: mov rsi, rcx
                0x48, 0x89, 0xD7, // +13: mov rdi, rdx
                0x4C, 0x89, 0x44, 0x24, 0x40, // +16: mov [rsp+40h], r8
                0x4D, 0x89, 0xCE, // +21: mov r14, r9
                0x49, 0x8B, 0x06, // +24: mov rax, [r14]
                0x4C, 0x89, 0xF1, // +27: mov rcx, r14
                0xFF, 0x50, 0x08, // +30: call [rax+8]  <-- sig_addr
                0x84, 0xC0, // +33: test al, al
                0x74, 0x05, // +35: je +5
                0x48, 0x8B, 0x7C, 0x24, 0x40, // +37: mov rdi, [rsp+40h] <-- patch_addr
                0x8A, 0x4E, 0x2F, // +42: mov cl, [rsi+2Fh]
                0x48, 0x8B, 0x44, 0x24, 0x40, // +45: mov rax, [rsp+40h]
                0x48, 0x89, 0x46, 0x30, // +50: mov [rsi+30h], rax
                0x48, 0x89, 0xF8, // +54: mov rax, rdi
                0x48, 0x83, 0xC4, 0x50, 0x5B, 0x5D, 0x5F, // epilog
                0x5E, 0x41, 0x5E, 0xC3, // pop rsi; pop r14; ret
            ];
            let site_b_addr = page + 0x100;
            std::ptr::copy_nonoverlapping(site_b_code.as_ptr(), site_b_addr as *mut u8, site_b_code.len());

            // Verify signature-mismatch guard rejects bad bytes cleanly before mutating anything.
            let mut cursor = page + 0x2000;
            let mut bad_sig_a = [
                0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x40, 0x45, 0x31, 0xC9, 0x31, 0xF6,
            ];
            bad_sig_a[11] = 0xFF;
            assert!(hooks::install_site_a_hook(
                site_a_addr,
                &bad_sig_a,
                7,
                &mut cursor,
                test_detour_a as *const () as usize,
                &TEST_ORIG_A,
            ).is_err());

            let mut bad_sig_b = [
                0xFF, 0x50, 0x08, 0x84, 0xC0, 0x74, 0x05, 0x48, 0x8B, 0x7C, 0x24, 0x40, 0x8A, 0x4E, 0x2F,
            ];
            bad_sig_b[0] = 0x90;
            assert!(hooks::install_site_b_hook(
                site_b_addr + 37,
                site_b_addr + 30,
                &bad_sig_b,
                &mut cursor,
                test_detour_b as *const () as usize,
            ).is_err());

            // Now install both real hooks onto the synthetic functions.
            let sig_a = [
                0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x40, 0x45, 0x31, 0xC9, 0x31, 0xF6,
            ];
            let sig_b = [
                0xFF, 0x50, 0x08, 0x84, 0xC0, 0x74, 0x05, 0x48, 0x8B, 0x7C, 0x24, 0x40, 0x8A, 0x4E, 0x2F,
            ];
            hooks::install_site_a_hook(
                site_a_addr,
                &sig_a,
                7,
                &mut cursor,
                test_detour_a as *const () as usize,
                &TEST_ORIG_A,
            ).unwrap();
            hooks::install_site_b_hook(
                site_b_addr + 37,
                site_b_addr + 30,
                &sig_b,
                &mut cursor,
                test_detour_b as *const () as usize,
            ).unwrap();

            let en_short = b"Disp\0";
            let en_fallback = b"Fallback\0";

            // Test Site A: matched hash returns FULL >80-byte Arabic string; unmatched returns English; 0xDEAD returns NULL.
            let fn_a: unsafe extern "win64" fn(*mut u8, u32, u8) -> *const u8 =
                std::mem::transmute(site_a_addr);
            let out_ar = fn_a(en_short.as_ptr().cast_mut(), 0xC399_A717, 1);
            assert_eq!(CStr::from_ptr(out_ar.cast()).to_str().unwrap(), full_arabic);

            let out_miss = fn_a(en_short.as_ptr().cast_mut(), 0x1234_5678, 1);
            assert_eq!(out_miss, en_short.as_ptr());

            let out_null = fn_a(en_short.as_ptr().cast_mut(), 0xDEAD, 1);
            assert!(out_null.is_null());

            // Test Site B: matched widget returns full Arabic (and updates [rsp+40h]); unmatched returns orig; flag=0 skips hook.
            let vtable: [usize; 2] = [0, fake_resolve as *const () as usize];
            let mut resolver = FakeResolver {
                vtable: &vtable,
                should_resolve: 1,
            };
            let mut widget = FakeWidget {
                pad: [0u8; 0x28],
                hash: 0xC399_A717,
                flags: 0,
                _pad2: [0; 3],
                captured_stack_slot: std::ptr::null(),
            };
            let fn_b: unsafe extern "win64" fn(
                *mut FakeWidget,
                *const u8,
                *const u8,
                *const FakeResolver,
            ) -> *const u8 = std::mem::transmute(site_b_addr);

            let w_ar = fn_b(&mut widget, en_fallback.as_ptr(), en_short.as_ptr(), &resolver);
            assert_eq!(CStr::from_ptr(w_ar.cast()).to_str().unwrap(), full_arabic);
            assert_eq!(widget.captured_stack_slot, w_ar);

            widget.hash = 0x7777_8888;
            let w_miss = fn_b(&mut widget, en_fallback.as_ptr(), en_short.as_ptr(), &resolver);
            assert_eq!(w_miss, en_short.as_ptr());

            resolver.should_resolve = 0;
            widget.hash = 0xC399_A717;
            let w_skip = fn_b(&mut widget, en_fallback.as_ptr(), en_short.as_ptr(), &resolver);
            assert_eq!(w_skip, en_fallback.as_ptr());

            assert_eq!(tel.hook_hits_get.load(Ordering::Relaxed), 1);
            assert_eq!(tel.hook_hits_widget.load(Ordering::Relaxed), 1);
            assert_eq!(tel.hook_misses_fallback.load(Ordering::Relaxed), 2);
            assert_eq!(tel.hook_calls_total.load(Ordering::Relaxed), 4);

            VirtualFree(page as *mut _, 0, MEM_RELEASE);
        }
    }

    #[test]
    fn real_lar1_pack_loads_when_env_set() {
        let Some(path) = std::env::var_os("VICTORY_ARABIC_PACK").filter(|v| !v.is_empty()) else {
            return;
        };
        let pack = LarPack::load(Path::new(&path)).unwrap();
        assert!(pack.entries.len() > 100_000);
        println!(
            "verified real LAR1 pack: entries={}, shape_rtl={}",
            pack.entries.len(),
            pack.shape_rtl
        );
    }

    #[test]
    fn real_laf1_font_pack_loads_when_env_set() {
        let Some(path) = std::env::var_os("VICTORY_ARABIC_FONT").filter(|v| !v.is_empty()) else {
            return;
        };
        let fp = LarFontPack::load(Path::new(&path)).unwrap();
        assert_eq!(fp.chunks.len(), 15);
        assert_eq!(fp.gfx.len(), 926_563);
        println!(
            "verified real LAF1 font pack: chunks={}, gfx_bytes={}",
            fp.chunks.len(),
            fp.gfx.len()
        );
    }
}
