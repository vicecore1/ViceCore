//! The warm manifest: for each title pipeline made in an earlier run of the
//! same build, the name of its blob on disk (`super::blobs::name`), so that a
//! start after the first passes over a pipeline made only for its blob
//! (`super::make`, `Pending::make`) without translating its shaders or
//! describing its host pipeline (`HostPipeline::new`) to learn that name.
//!
//! Ported from LarpCity (`larpcity/larp` `pipeline/manifest.rs`) / `vodka`
//! v0.5.5 (GPL-3.0-or-later) and adapted to our host translation identity.
//!
//! `LARP_WARM_MANIFEST`: unset, empty, `1`, `on`, `true`, `yes` -> On;
//! `0`, `off`, `false`, `no` -> Off; `verify` -> checks every entry and
//! repairs mismatches.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

const FILE: &str = "warm-manifest-v1.bin";
const MAGIC: &[u8; 8] = b"VCMANF01";
const VERSION: &[u8] = b"warm-manifest-v1";
const IDENTITY: usize = 32;
const HEADER: usize = MAGIC.len() + IDENTITY;
const RECORD: usize = 32;

const RUNTIME_ONLY: &[&str] = &[
    "LARP_AL2_FG",
    "LARP_ALIAS_OVERLAP_LIMIT",
    "LARP_ALIAS_SHARE",
    "LARP_ANTILAG2",
    "LARP_APU_ASYNC",
    "LARP_APU_THREADS",
    "LARP_ARENA_KEEP",
    "LARP_AUDIO_CORES",
    "LARP_AUDIO_LOCK",
    "LARP_AUDIO_MMCSS",
    "LARP_BLAS_FAST_TRACE",
    "LARP_BORDERLESS",
    "LARP_BORDERLESS_COMPOSED",
    "LARP_BORDERLESS_EXACT",
    "LARP_CACHE_DIR",
    "LARP_CARD_TIMES",
    "LARP_CATALOG_MMAP",
    "LARP_CLOSE_RECOVER",
    "LARP_COMPILER_GUARD",
    "LARP_CONSOLE_SHOWN",
    "LARP_CONTROLS",
    "LARP_CONTROLS_INI",
    "LARP_COPY_SLAB",
    "LARP_COPY_SPARES",
    "LARP_CORES",
    "LARP_CRASH_DUMP_DIR",
    "LARP_CRASH_LOG",
    "LARP_DARK_TITLE",
    "LARP_DATA_DIR",
    "LARP_DEFER_ECORE",
    "LARP_DEFER_LISTS",
    "LARP_DEFER_THREADS",
    "LARP_DENORMALS",
    "LARP_DIAGNOSTIC",
    "LARP_DISABLE_ECOQOS",
    "LARP_DISPLAY_MODE",
    "LARP_DLSSG_SM86",
    "LARP_DLSSG_SM86_DLL",
    "LARP_DLSS_NR",
    "LARP_DLSS_NR_SCALE",
    "LARP_DLSS_PATH",
    "LARP_DLSS_PRESET",
    "LARP_DPI_AWARE",
    "LARP_DSP_ASYNC",
    "LARP_DSP_REVERB",
    "LARP_DSP_THREADS",
    "LARP_DSTORAGE_CACHE_CHECK",
    "LARP_DSTORAGE_CACHE_GB",
    "LARP_DSTORAGE_PRIORITY",
    "LARP_DSTORAGE_STAGING_MB",
    "LARP_DSTORAGE_WORKERS",
    "LARP_DS_LIGHTBAR",
    "LARP_DS_TRIGGERS",
    "LARP_DUALSENSE",
    "LARP_ECORE_OFFLOAD",
    "LARP_EVEN_PACING",
    "LARP_EXPOSURE",
    "LARP_FAST_HEAP_TABLES",
    "LARP_FED_GPU_UPLOAD",
    "LARP_FEED_OUTSIDE_LOCK",
    "LARP_FEED_SHARDS",
    "LARP_FG_FLICK_DEG",
    "LARP_FG_HUDLESS",
    "LARP_FIRST_PERSON",
    "LARP_FRAME_GENERATION",
    "LARP_FRAME_GENERATOR",
    "LARP_FRAME_RATE",
    "LARP_FSR_FG_ASYNC",
    "LARP_FSR_FG_PROXY",
    "LARP_FSR_FG_VERSION",
    "LARP_FSR_PATH",
    "LARP_FSR_SWAPCHAIN_VERSION",
    "LARP_FSR_VERSION",
    "LARP_GAME_DIR",
    "LARP_GAME_LANGUAGE",
    "LARP_GAME_LOCALE",
    "LARP_GEOMETRY_WHOLE",
    "LARP_GPU_TIMING",
    "LARP_GUARD_MESH_INDIRECT",
    "LARP_HEAP_PASS_HELPERS",
    "LARP_HEAP_SPARE_SECS",
    "LARP_HEAP_TRIM",
    "LARP_HIDE_PIPELINE_BANNER",
    "LARP_IMAGE_LARGE_PAGES",
    "LARP_JOBPOOL_SCALE",
    "LARP_JOIN_WAKE",
    "LARP_KEEP_DRAWN",
    "LARP_KEEP_DRAWN_PIPELINES",
    "LARP_KEEP_GAME_TAA",
    "LARP_KEEP_GRAPHICS_PIPELINES",
    "LARP_KEEP_SRV_LAYOUT",
    "LARP_KEEP_WORLD_LOAD",
    "LARP_KEPT_MIPS_MB",
    "LARP_KEY_STICK_MENU",
    "LARP_LANGUAGE",
    "LARP_LOAD_RESET",
    "LARP_LOG",
    "LARP_MAP_DRAG_INVERT",
    "LARP_MAP_DRAG_SENS",
    "LARP_MEMORY_SAVER",
    "LARP_MENU_MOUSE",
    "LARP_MFG_UNLOCKER",
    "LARP_MFG_UNLOCKER_DLL",
    "LARP_MNK",
    "LARP_MODS_DIR",
    "LARP_MOUSE_INVERT_Y",
    "LARP_MOUSE_RAW_THREAD",
    "LARP_MOUSE_SENS",
    "LARP_NATIVE_MOUSE",
    "LARP_NO_ADVISOR",
    "LARP_NO_DOF",
    "LARP_NO_MODS",
    "LARP_NO_TEARING",
    "LARP_ONE_QUEUE",
    "LARP_OPTISCALER",
    "LARP_OPTISCALER_DLL",
    "LARP_OPT_COPY_BATCH",
    "LARP_OPT_FENCE_WAIT",
    "LARP_OPT_LIST_REUSE",
    "LARP_OPT_RELEASE_HELD",
    "LARP_OPT_SKIP_UNTOUCHED_LISTS",
    "LARP_OPT_VIEW_MIRROR",
    "LARP_PERF_OVERLAY",
    "LARP_PIPELINE_BACKGROUND_THREADS",
    "LARP_PIPELINE_BLOBS_MEMORY_MB",
    "LARP_PIPELINE_HOLD",
    "LARP_PIPELINE_HOLD_PRIORITY",
    "LARP_PIPELINE_IDLE_S",
    "LARP_PIPELINE_WAIT_MS",
    "LARP_PRELOAD",
    "LARP_PRESENT_QUEUE",
    "LARP_PROMPTS",
    "LARP_QUAD_PREWARM",
    "LARP_QUAD_VARIANT_WAIT",
    "LARP_RAW_MOUSE_THREAD",
    "LARP_REBAR_LOCKFREE",
    "LARP_RECORD_PRIORITY",
    "LARP_REFLEX",
    "LARP_REFLEX_WITH_XEFG",
    "LARP_RESIDENCY_ALIAS_POOL",
    "LARP_RESIDENCY_PRIORITY",
    "LARP_RESOLUTION",
    "LARP_RT_DEFER_UNMAP",
    "LARP_SCREENSHOTS_DIR",
    "LARP_SDL_PATH",
    "LARP_SHARPENING",
    "LARP_STACKS",
    "LARP_STACKS_AT_KILL",
    "LARP_STAGING_IDLE_MS",
    "LARP_STALL_S",
    "LARP_STREAM_LOAN",
    "LARP_STRETCH",
    "LARP_SUBRENDER_WORKERS",
    "LARP_SWAPCHAIN_MATCH_OUTPUT",
    "LARP_SWEEP_STALE_KEPT",
    "LARP_SYNC_LOG",
    "LARP_TEARING",
    "LARP_TEXEVENT_THREADS",
    "LARP_TEXTURE_AT_CACHE",
    "LARP_TEXTURE_DETAIL",
    "LARP_TEX_BLOCK_MB",
    "LARP_THIN_THREADS",
    "LARP_TIGHT_ALIGNMENT",
    "LARP_TITLE_WATCHDOG",
    "LARP_TRACY_FINE",
    "LARP_TRACY_WAIT",
    "LARP_UPSCALER",
    "LARP_UPSCALER_SCALE",
    "LARP_VEHICLE_AUTO_CENTER",
    "LARP_VEH_FREELIST_GUARD",
    "LARP_VEH_REALLOC_FREE",
    "LARP_VIEW_STRIPES",
    "LARP_VSYNC",
    "LARP_WAIT_SPIN_US",
    "LARP_WARM_MANIFEST",
    "LARP_WEATHER_FIX",
    "LARP_WHEEL_HOLD",
    "LARP_WHEEL_SCROLL_INVERT",
    "LARP_WHEEL_SENS",
    "LARP_WINDOW_PRIORITY",
    "LARP_WORKER_STACK_MB",
    "LARP_XESS_FG",
    "LARP_XESS_PATH",
];
const RUNTIME_ONLY_PREFIXES: &[&str] = &["LARP_PRELOAD_", "LARP_LOG_", "LARP_ARABIC_", "LARP_TECH_"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Off,
    On,
    Verify,
}

const WORDS: [&str; 9] = ["0", "off", "false", "no", "1", "on", "true", "yes", "verify"];

fn parse_mode(value: Option<&OsStr>) -> Mode {
    let Some(raw) = value else { return Mode::On };
    let lossy = raw.to_string_lossy();
    let said = lossy.trim();
    if said.is_empty() {
        return Mode::On;
    }
    match WORDS.iter().copied().find(|w| w.eq_ignore_ascii_case(said)) {
        Some("0" | "off" | "false" | "no") => Mode::Off,
        Some("verify") => Mode::Verify,
        Some(_) => Mode::On,
        None => {
            tracing::warn!(
                "LARP_WARM_MANIFEST: {raw:?} is none of {}; ignored",
                WORDS.join(", ")
            );
            Mode::On
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Warm {
    Normal,
    Skip,
    Verify,
}

pub(crate) fn warm_decision(mode: Mode, warming: bool, listed: bool, on_disk: bool) -> Warm {
    if !warming || !listed || !on_disk {
        return Warm::Normal;
    }
    match mode {
        Mode::Off => Warm::Normal,
        Mode::On => Warm::Skip,
        Mode::Verify => Warm::Verify,
    }
}

pub(crate) static SKIPPED: AtomicU64 = AtomicU64::new(0);
pub(crate) static MISMATCHED: AtomicU64 = AtomicU64::new(0);

type Entries = HashMap<[u8; 16], [u8; 16]>;

struct Loaded {
    mode: Mode,
    path: PathBuf,
    identity: [u8; IDENTITY],
    state: Mutex<State>,
}

struct State {
    entries: Entries,
    dirty: bool,
}

static MANIFEST: OnceLock<Loaded> = OnceLock::new();
static FLUSHING: Mutex<()> = Mutex::new(());

fn state(loaded: &Loaded) -> std::sync::MutexGuard<'_, State> {
    loaded.state.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn load() {
    if MANIFEST.get().is_some() {
        return;
    }
    let mode = parse_mode(std::env::var_os("LARP_WARM_MANIFEST").as_deref());
    if mode == Mode::Off {
        tracing::info!("pipeline warm manifest: off (LARP_WARM_MANIFEST)");
        return;
    }
    let Some(dir) = super::blobs::entries_dir() else {
        tracing::debug!("pipeline warm manifest: off, the pipelines' blobs are not kept on disk");
        return;
    };
    let began = std::time::Instant::now();
    let Some(identity) = identity_now(&dir) else { return };
    let path = dir.join(FILE);
    let (entries, found) = match std::fs::read(&path) {
        Ok(bytes) => match decode(&bytes, &identity) {
            Some(entries) => (entries, "this build's"),
            None => (Entries::new(), "another build's, replaced at the next save"),
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => (Entries::new(), "none"),
        Err(e) => {
            tracing::warn!(error = %e, path = %path.display(), "pipeline warm manifest: not read, written anew");
            (Entries::new(), "unreadable")
        }
    };
    let count = entries.len();
    let loaded = Loaded { mode, path, identity, state: Mutex::new(State { entries, dirty: false }) };
    if MANIFEST.set(loaded).is_err() {
        return;
    }
    let ms = began.elapsed().as_millis() as u64;
    if count > 0 {
        tracing::info!(
            entries = count,
            ?mode,
            ms,
            "pipeline warm manifest: loaded, pipelines with a blob on disk are passed over undescribed"
        );
    } else {
        tracing::debug!(file = found, ?mode, ms, "pipeline warm manifest: no entries");
    }
}

pub(crate) fn mode() -> Mode {
    MANIFEST.get().map_or(Mode::Off, |loaded| loaded.mode)
}

pub(crate) fn expected(key: &str) -> Option<String> {
    let loaded = MANIFEST.get()?;
    let key = hex16(key)?;
    let name = *state(loaded).entries.get(&key)?;
    Some(to_hex(&name))
}

pub(crate) fn note(key: &str, name: Option<String>) {
    let Some(loaded) = MANIFEST.get() else { return };
    let mut state = state(loaded);
    if name.as_deref().is_some_and(|n| note_into(&mut state.entries, key, n)) {
        state.dirty = true;
    }
}

fn note_into(entries: &mut Entries, key: &str, name: &str) -> bool {
    let (Some(key), Some(name)) = (hex16(key), hex16(name)) else { return false };
    entries.insert(key, name) != Some(name)
}

pub(crate) fn forget(key: &str) {
    let (Some(loaded), Some(key)) = (MANIFEST.get(), hex16(key)) else { return };
    let mut state = state(loaded);
    if state.entries.remove(&key).is_some() {
        state.dirty = true;
    }
}

pub(crate) fn verified(key: &str, expected: &str, actual: Option<&str>) -> bool {
    if actual == Some(expected) {
        return true;
    }
    let n = MISMATCHED.fetch_add(1, Ordering::Relaxed);
    if n < 16 {
        tracing::warn!(
            pipeline = key,
            expected,
            actual = actual.unwrap_or("none"),
            "pipeline warm manifest: an entry names another blob than the pipeline's (LARP_WARM_MANIFEST=verify), it is replaced"
        );
    }
    false
}

pub(crate) fn flush() -> Option<io::Result<usize>> {
    let loaded = MANIFEST.get()?;
    let _one = FLUSHING.lock().unwrap_or_else(|e| e.into_inner());
    let entries: Vec<([u8; 16], [u8; 16])> = {
        let mut state = state(loaded);
        if !state.dirty {
            return None;
        }
        state.dirty = false;
        state.entries.iter().map(|(k, v)| (*k, *v)).collect()
    };
    let count = entries.len();
    let bytes = encode(&loaded.identity, entries);
    match write_whole(&loaded.path, &bytes) {
        Ok(()) => {
            tracing::debug!(
                entries = count,
                skipped = SKIPPED.load(Ordering::Relaxed),
                mismatched = MISMATCHED.load(Ordering::Relaxed),
                "pipeline warm manifest: written"
            );
            Some(Ok(count))
        }
        Err(e) => {
            state(loaded).dirty = true;
            Some(Err(e))
        }
    }
}

fn decode(bytes: &[u8], identity: &[u8; IDENTITY]) -> Option<Entries> {
    if bytes.len() < HEADER || &bytes[..MAGIC.len()] != MAGIC || bytes[MAGIC.len()..HEADER] != identity[..] {
        return None;
    }
    let mut entries = Entries::new();
    for record in bytes[HEADER..].chunks_exact(RECORD) {
        let (key, name) = record.split_at(16);
        if let (Ok(key), Ok(name)) = (key.try_into(), name.try_into()) {
            entries.insert(key, name);
        }
    }
    Some(entries)
}

fn encode(identity: &[u8; IDENTITY], mut entries: Vec<([u8; 16], [u8; 16])>) -> Vec<u8> {
    entries.sort_unstable();
    let mut bytes = Vec::with_capacity(HEADER + entries.len() * RECORD);
    bytes.extend_from_slice(MAGIC);
    bytes.extend_from_slice(identity);
    for (key, name) in entries {
        bytes.extend_from_slice(&key);
        bytes.extend_from_slice(&name);
    }
    bytes
}

fn write_whole(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_file_name(format!("warm-manifest-v1.{}.tmp", std::process::id()));
    let written = File::create(&tmp)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_data()
        })
        .and_then(|()| std::fs::rename(&tmp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

fn hex16(text: &str) -> Option<[u8; 16]> {
    let digits = text.as_bytes();
    if digits.len() != 32 {
        return None;
    }
    let nibble = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    };
    let mut bytes = [0u8; 16];
    for (byte, pair) in bytes.iter_mut().zip(digits.chunks_exact(2)) {
        *byte = (nibble(pair[0])? << 4) | nibble(pair[1])?;
    }
    Some(bytes)
}

fn to_hex(bytes: &[u8; 16]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::with_capacity(32), |mut text, b| {
        let _ = write!(text, "{b:02x}");
        text
    })
}

#[derive(Clone)]
struct Parts {
    dir: Vec<u8>,
    exe: [u8; 32],
    translation: [u8; 32],
    diagnostics: bool,
    replacements: [u8; 32],
    modules: [Vec<u8>; 2],
    env: Vec<(Vec<u8>, Vec<u8>)>,
}

impl Parts {
    fn identity(&self) -> [u8; IDENTITY] {
        let mut hash = blake3::Hasher::new();
        let mut part = |bytes: &[u8]| {
            hash.update(&(bytes.len() as u64).to_le_bytes());
            hash.update(bytes);
        };
        part(VERSION);
        part(&self.dir);
        part(&self.exe);
        part(&self.translation);
        part(&[u8::from(self.diagnostics)]);
        part(&self.replacements);
        for module in &self.modules {
            part(module);
        }
        part(&(self.env.len() as u64).to_le_bytes());
        for (key, value) in &self.env {
            part(key);
            part(value);
        }
        *hash.finalize().as_bytes()
    }
}

fn identity_now(dir: &Path) -> Option<[u8; IDENTITY]> {
    let exe = match exe_hash() {
        Ok(exe) => exe,
        Err(e) => {
            tracing::warn!(error = %e, "pipeline warm manifest: off, the executable cannot be read");
            return None;
        }
    };
    let _ = crate::host::host();
    let parts = Parts {
        dir: dir.as_os_str().as_encoded_bytes().to_vec(),
        exe,
        translation: crate::shader_cache::translation_identity(),
        diagnostics: cfg!(feature = "diagnostics"),
        replacements: crate::shader_replace::identity(),
        modules: [module("d3d12.dll"), module("D3D12Core.dll")],
        env: blob_env(std::env::vars_os()),
    };
    Some(parts.identity())
}

fn exe_hash() -> io::Result<[u8; 32]> {
    let file = File::open(std::env::current_exe()?)?;
    let mut hash = blake3::Hasher::new();
    hash.update_reader(file)?;
    Ok(*hash.finalize().as_bytes())
}

fn module(name: &str) -> Vec<u8> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleW};
    const ROOM: usize = 32_768;
    let mut out = name.as_bytes().to_vec();
    let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    // SAFETY: terminated UTF-16 module name.
    let handle = unsafe { GetModuleHandleW(wide.as_ptr()) };
    if handle.is_null() {
        out.extend_from_slice(b": not loaded");
        return out;
    }
    let mut path = vec![0u16; ROOM];
    // SAFETY: live handle and owned buffer.
    let length = unsafe { GetModuleFileNameW(handle, path.as_mut_ptr(), ROOM as u32) } as usize;
    let Some(path) = path.get(..length).filter(|p| !p.is_empty() && p.len() < ROOM) else {
        out.extend_from_slice(b": no path");
        return out;
    };
    let path = PathBuf::from(OsString::from_wide(path));
    out.extend_from_slice(b": ");
    out.extend_from_slice(path.as_os_str().as_encoded_bytes());
    match module_bytes(&path) {
        Ok(identity) => {
            out.push(1);
            out.extend_from_slice(&identity);
        }
        Err(e) => {
            out.push(0);
            out.extend_from_slice(format!(" unreadable {:?}", e.kind()).as_bytes());
        }
    }
    out
}

fn module_bytes(path: &Path) -> io::Result<[u8; 32]> {
    let mut file = File::open(path)?;
    let mut hash = blake3::Hasher::new();
    hash.update_reader(&mut file)?;
    Ok(*hash.finalize().as_bytes())
}

fn affects_blobs(key: &OsStr) -> bool {
    let key = key.to_string_lossy().to_ascii_uppercase();
    (key.starts_with("LARP_") || key.starts_with("VKD3D_"))
        && !RUNTIME_ONLY.contains(&key.as_str())
        && !RUNTIME_ONLY_PREFIXES.iter().any(|prefix| key.starts_with(prefix))
}

fn blob_env(vars: impl Iterator<Item = (OsString, OsString)>) -> Vec<(Vec<u8>, Vec<u8>)> {
    let mut env: Vec<_> = vars
        .filter(|(key, _)| affects_blobs(key))
        .map(|(key, value)| (key.as_encoded_bytes().to_vec(), value.as_encoded_bytes().to_vec()))
        .collect();
    env.sort();
    env
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts() -> Parts {
        Parts {
            dir: b"F:/cache/pipelines/blobs".to_vec(),
            exe: [1; 32],
            translation: [2; 32],
            diagnostics: false,
            replacements: [3; 32],
            modules: [b"d3d12.dll: C:/w/d3d12.dll".to_vec(), b"D3D12Core.dll: not loaded".to_vec()],
            env: vec![(b"LARP_X".to_vec(), b"1".to_vec())],
        }
    }

    #[test]
    fn every_part_changes_the_identity() {
        type Flip = fn(&mut Parts);
        let flips: [(&str, Flip); 10] = [
            ("dir", |p| p.dir.push(b'2')),
            ("exe", |p| p.exe[31] ^= 1),
            ("translation settings", |p| p.translation[0] ^= 1),
            ("diagnostics", |p| p.diagnostics = true),
            ("replacements", |p| p.replacements[5] ^= 1),
            ("d3d12", |p| p.modules[0].push(b'!')),
            ("d3d12core", |p| p.modules[1] = b"D3D12Core.dll: C:/w/D3D12Core.dll".to_vec()),
            ("env value", |p| p.env[0].1 = b"2".to_vec()),
            ("env added", |p| p.env.push((b"VKD3D_CONFIG".to_vec(), b"fault".to_vec()))),
            ("env split", |p| p.env[0] = (b"LARP_X1".to_vec(), Vec::new())),
        ];
        let base = parts().identity();
        assert_eq!(base, parts().identity(), "deterministic");
        let mut seen = std::collections::HashSet::from([base]);
        for (name, flip) in flips {
            let mut p = parts();
            flip(&mut p);
            assert!(seen.insert(p.identity()), "{name} did not change the identity");
        }
    }

    #[test]
    fn launcher_runtime_knobs_never_bust_warm_manifest() {
        let vars = [
            "LARP_ARABIC_PACK",
            "LARP_ARABIC_FONT",
            "LARP_ARABIC_MODE",
            "LARP_ARABIC_REPORT",
            "LARP_MODS_DIR",
            "LARP_NO_MODS",
            "LARP_PERF_OVERLAY",
            "LARP_RESOLUTION",
            "LARP_DISPLAY_MODE",
            "LARP_UPSCALER",
            "LARP_FSR_VERSION",
            "LARP_FSR_FG_ASYNC",
            "LARP_PRESENT_QUEUE",
            "LARP_XESS_FG",
            "LARP_DLSS_NR",
            "LARP_DLSSG_SM86",
            "LARP_OPTISCALER",
            "LARP_NO_DOF",
            "LARP_KEEP_SRV_LAYOUT",
            "LARP_HEAP_PASS_HELPERS",
            "LARP_GUARD_MESH_INDIRECT",
            "LARP_DISABLE_ECOQOS",
            "LARP_VIEW_STRIPES",
            "LARP_SCREENSHOTS_DIR",
            "LARP_CONSOLE_SHOWN",
            "LARP_DPI_AWARE",
            "LARP_NO_TEARING",
            "LARP_TECH_GUARD",
            "LARP_TECH_REPORT",
            "LARP_MEMORY_SAVER",
            "LARP_FRAME_RATE",
            "LARP_REFLEX",
            "LARP_ANTILAG2",
            "LARP_ONE_QUEUE",
            "LARP_HEAP_FIRST_LANE",
            "LARP_MESH_COUNTS",
            "LARP_HDR_RT_32BIT",
            "LARP_SHADER_REPLACE",
        ];
        let env = blob_env(vars.iter().map(|k| (OsString::from(k), OsString::from("1"))));
        let names: Vec<&[u8]> = env.iter().map(|(k, _)| k.as_slice()).collect();
        assert_eq!(
            names,
            [
                &b"LARP_HDR_RT_32BIT"[..],
                b"LARP_HEAP_FIRST_LANE",
                b"LARP_MESH_COUNTS",
                b"LARP_SHADER_REPLACE",
            ]
        );
    }

    #[test]
    fn the_environment_leaves_out_runtime_knobs() {
        let vars = [
            "LARP_PRELOAD", "LARP_PRELOAD_FLUSH_S", "LARP_KEEP_GRAPHICS_PIPELINES", "LARP_KEEP_DRAWN_PIPELINES",
            "LARP_KEEP_WORLD_LOAD", "LARP_QUAD_PREWARM", "LARP_QUAD_VARIANT_WAIT", "LARP_PIPELINE_BLOBS_MEMORY_MB",
            "LARP_PIPELINE_WAIT_MS", "LARP_PIPELINE_HOLD_PRIORITY", "LARP_WORKER_STACK_MB", "LARP_LOG",
            "LARP_LOG_FILE", "LARP_CARD_TIMES", "LARP_WARM_MANIFEST", "LARP_HIDE_PIPELINE_BANNER",
            "LARP_GAME_LANGUAGE", "LARP_WEATHER_FIX", "LARP_VSYNC", "LARP_TEARING", "larp_log", "PATH", "LARPX",
            "LARP_SHADER_REPLACE", "VKD3D_CONFIG", "LARP_PRELOADX", "Larp_Pipeline_Blobs",
        ];
        let env = blob_env(vars.iter().rev().map(|k| (OsString::from(k), OsString::from("v"))));
        let names: Vec<&[u8]> = env.iter().map(|(k, _)| k.as_slice()).collect();
        assert_eq!(names, [&b"LARP_PRELOADX"[..], b"LARP_SHADER_REPLACE", b"Larp_Pipeline_Blobs", b"VKD3D_CONFIG"]);
    }

    #[test]
    fn runtime_knobs_never_name_a_description_input() {
        let inputs = larp_shader::SWITCHES.iter().copied().chain(["LARP_SHADER_REPLACE", "LARP_PIPELINE_BLOBS"]);
        for input in inputs {
            assert!(affects_blobs(OsStr::new(input)), "{input} is left out of the identity");
            assert!(!RUNTIME_ONLY.contains(&input), "{input} is listed as runtime-only");
        }
        for knob in RUNTIME_ONLY {
            assert!(!affects_blobs(OsStr::new(knob)), "{knob}");
        }
    }

    fn name(n: u8) -> [u8; 16] {
        [n; 16]
    }

    #[test]
    fn the_file_round_trips_and_reads_safely() {
        let identity = [7u8; IDENTITY];
        let entries = vec![(name(1), name(2)), (name(3), name(4)), (name(5), name(6))];
        let bytes = encode(&identity, entries.clone());
        assert_eq!(bytes.len(), HEADER + 3 * RECORD);
        let expected: Entries = entries.iter().copied().collect();
        assert_eq!(decode(&bytes, &identity), Some(expected.clone()));
        assert_eq!(bytes, encode(&identity, entries.iter().rev().copied().collect()));

        let mut torn = bytes.clone();
        torn.extend_from_slice(&[9; RECORD - 1]);
        assert_eq!(decode(&torn, &identity), Some(expected.clone()));

        assert_eq!(decode(&bytes, &[8u8; IDENTITY]), None);
        let mut magic = bytes.clone();
        magic[0] ^= 1;
        assert_eq!(decode(&magic, &identity), None);
        assert_eq!(decode(&bytes[..HEADER - 1], &identity), None);
        assert_eq!(decode(&bytes[..HEADER], &identity), Some(Entries::new()));

        let mut twice = bytes.clone();
        twice.extend_from_slice(&name(3));
        twice.extend_from_slice(&name(9));
        assert_eq!(decode(&twice, &identity).unwrap().get(&name(3)), Some(&name(9)));

        let nonce = std::time::UNIX_EPOCH.elapsed().unwrap_or_default().as_nanos();
        let dir = std::env::temp_dir().join(format!("larp-manifest-test-{}-{nonce}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE);
        write_whole(&path, &bytes).unwrap();
        write_whole(&path, &twice).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), twice);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "no temporary file left");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_32_hex_digit_keys_and_names_are_kept() {
        let key = "0123456789abcdef0123456789abcdef";
        let name = "fedcba9876543210fedcba9876543210";
        assert_eq!(hex16(key).map(|b| to_hex(&b)).as_deref(), Some(key));
        let mut entries = Entries::new();
        assert!(note_into(&mut entries, key, name));
        assert!(!note_into(&mut entries, key, name), "the same entry is no change");
        for bad in [
            "",
            "abc",
            "0123456789abcdef0123456789abcde",
            "0123456789abcdef0123456789abcdef0",
            "0123456789ABCDEF0123456789abcdef",
            "0123456789abcdef0123456789abcdeg",
        ] {
            assert_eq!(hex16(bad), None, "{bad:?}");
            assert!(!note_into(&mut entries, bad, name));
            assert!(!note_into(&mut entries, key, bad));
        }
        assert_eq!(entries.len(), 1);
    }

    #[test]
    fn the_decision_passes_over_only_a_listed_blob_only_pipeline_on_disk() {
        for mode in [Mode::Off, Mode::On, Mode::Verify] {
            for warming in [false, true] {
                for listed in [false, true] {
                    for on_disk in [false, true] {
                        let expected = match (mode, warming && listed && on_disk) {
                            (Mode::On, true) => Warm::Skip,
                            (Mode::Verify, true) => Warm::Verify,
                            _ => Warm::Normal,
                        };
                        assert_eq!(warm_decision(mode, warming, listed, on_disk), expected);
                    }
                }
            }
        }
    }

    #[test]
    fn the_switch_reads_off_verify_and_on() {
        let mode = |value: Option<&str>| parse_mode(value.map(OsStr::new));
        for off in ["0", "off", "OFF", " false ", "no", "No", "0\r"] {
            assert_eq!(mode(Some(off)), Mode::Off, "{off:?}");
        }
        assert_eq!(mode(Some("verify")), Mode::Verify);
        assert_eq!(mode(Some(" Verify")), Mode::Verify);
        for on in [None, Some("1"), Some(""), Some(" "), Some("on"), Some("TRUE"), Some("yes")] {
            assert_eq!(mode(on), Mode::On, "{on:?}");
        }
        for bogus in ["2", "disabled", "verify-all", "\"0\""] {
            assert_eq!(mode(Some(bogus)), Mode::On, "{bogus:?}");
        }
    }
}
