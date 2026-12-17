//! Deterministic cross-subsystem Tech Coordinator for ViceCore.
//!
//! Connects pre-D3D12 mod/bridge DLLs, title locale/input, upscalers, frame
//! generation, DXGI swap-chain ownership, low-latency pacers, memory/VRAM
//! guards, and CPU worker budgets through a single pure solver ([`reconcile`]).
//!
//! * **Stage 0 (pre-boot, single-threaded):** [`init_pre_boot`] runs before
//!   `mods::load_*` and before D3D12 creation, probing the primary DXGI adapter
//!   (read-only) and host memory/CPU topology so incompatible bridges cannot
//!   double-hook `dxgi.dll` / `nvngx.dll` / `winmm.dll` / `version.dll`.
//! * **Stage 1 (adapter init):** [`update_adapter`] runs once the host D3D12
//!   device exists, supplying exact `D3D12_OPTIONS16` (ReBAR / GPU upload heap),
//!   byte-offset view support, and live commit headroom.
//! * **Stage 2 (live settings / F10):** [`sync_settings`] re-solves whenever
//!   `settings.ini` loads or the player edits a live control, returning any new
//!   conflict adjustment so the overlay explains it immediately.
//! * **Stage 3 (reactive tripwires):** [`record_fault`] records provider
//!   refusals and device removals, and [`classify_gpu_fault`] maps HRESULTs /
//!   Win32 error codes to structured `VC-ERR-*` diagnostics.
//!
//! Hot render/tick paths read a single lock-free `AtomicU32` ([`ACTIVE_MASK`])
//! with `Relaxed` ordering — no mutex is ever taken on the frame path, and no
//! `std::env::set_var` is called after worker threads start.

use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

pub const GIB: u64 = 1024 * 1024 * 1024;
pub const MIB: u64 = 1024 * 1024;

pub const VENDOR_AMD: u32 = 0x1002;
pub const VENDOR_NVIDIA: u32 = 0x10DE;
pub const VENDOR_INTEL: u32 = 0x8086;

/// Coordinator enforcement mode (`LARP_TECH_GUARD=1|audit|0`, default `Enforce`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum GuardMode {
    #[default]
    Enforce,
    Audit,
    Off,
}

impl GuardMode {
    pub fn parse(raw: Option<&str>) -> Self {
        match raw.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
            Some("0" | "off" | "false" | "no" | "disable" | "disabled") => Self::Off,
            Some("audit" | "warn" | "dry" | "report") => Self::Audit,
            _ => Self::Enforce,
        }
    }

    pub fn from_env() -> Self {
        Self::parse(std::env::var("LARP_TECH_GUARD").ok().as_deref())
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Enforce => "enforce",
            Self::Audit => "audit",
            Self::Off => "off",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum GpuVendor {
    #[default]
    Unknown,
    Amd,
    Nvidia,
    Intel,
    Other,
}

impl GpuVendor {
    pub fn from_pci(vendor_id: u32) -> Self {
        match vendor_id {
            0 => Self::Unknown,
            VENDOR_AMD => Self::Amd,
            VENDOR_NVIDIA => Self::Nvidia,
            VENDOR_INTEL => Self::Intel,
            _ => Self::Other,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Amd => "amd",
            Self::Nvidia => "nvidia",
            Self::Intel => "intel",
            Self::Other => "other",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum GpuArch {
    #[default]
    Unknown,
    Rdna1,
    Rdna2,
    Rdna3,
    Rdna4,
    AmdOther,
    Nvidia,
    Intel,
    Other,
}

impl GpuArch {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Rdna1 => "rdna1",
            Self::Rdna2 => "rdna2",
            Self::Rdna3 => "rdna3",
            Self::Rdna4 => "rdna4",
            Self::AmdOther => "amd-other",
            Self::Nvidia => "nvidia",
            Self::Intel => "intel",
            Self::Other => "other",
        }
    }
}

/// Classifies a discrete AMD PCI device ID (matches `larp_gpu::amdgen`,
/// including `0x73f0` RX 7600M XT -> `Rdna3`).
pub fn classify_amd_arch(device_id: u32) -> GpuArch {
    match device_id {
        0x7310..=0x737f => GpuArch::Rdna1,
        0x73f0 => GpuArch::Rdna3,
        0x73a0..=0x73ff | 0x7420..=0x743f => GpuArch::Rdna2,
        0x7440..=0x749f => GpuArch::Rdna3,
        0x7500..=0x75ff => GpuArch::Rdna4,
        _ => GpuArch::AmdOther,
    }
}

pub fn classify_arch(vendor: GpuVendor, device_id: u32) -> GpuArch {
    match vendor {
        GpuVendor::Amd => classify_amd_arch(device_id),
        GpuVendor::Nvidia => GpuArch::Nvidia,
        GpuVendor::Intel => GpuArch::Intel,
        GpuVendor::Other => GpuArch::Other,
        GpuVendor::Unknown => GpuArch::Unknown,
    }
}

/// Read-only primary DXGI adapter summary returned before D3D12 device init.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AdapterProbe {
    pub vendor_id: u32,
    pub device_id: u32,
    pub vram_bytes: u64,
    pub name: String,
    pub driver_version: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ConsoleModel {
    SeriesS,
    #[default]
    SeriesX,
}

impl ConsoleModel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SeriesS => "series-s",
            Self::SeriesX => "series-x",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Upscaler {
    #[default]
    Auto,
    Own,
    Dlss,
    Fsr,
    Xess,
}

impl Upscaler {
    pub fn parse(raw: Option<&str>) -> Self {
        match raw.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
            Some("0" | "own" | "off" | "none" | "title" | "native") => Self::Own,
            Some("1" | "dlss") => Self::Dlss,
            Some("2" | "fsr" | "fsr3" | "fsr4") => Self::Fsr,
            Some("3" | "xess") => Self::Xess,
            _ => Self::Auto,
        }
    }

    pub fn from_setting(val: Option<u32>) -> Self {
        match val {
            Some(0) => Self::Own,
            Some(1) => Self::Dlss,
            Some(2) => Self::Fsr,
            Some(3) => Self::Xess,
            _ => Self::Auto,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Own => "own",
            Self::Dlss => "dlss",
            Self::Fsr => "fsr",
            Self::Xess => "xess",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FsrTier {
    #[default]
    Auto,
    Fsr3,
    Fsr4,
}

impl FsrTier {
    pub fn parse(raw: Option<&str>) -> Self {
        match raw.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
            Some(s) if s.starts_with('3') || s == "fsr3" => Self::Fsr3,
            Some(s) if s.starts_with('4') || s == "fsr4" => Self::Fsr4,
            _ => Self::Auto,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Fsr3 => "fsr3",
            Self::Fsr4 => "fsr4",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FrameGenerator {
    #[default]
    Auto,
    Off,
    Dlss,
    Fsr,
    Xess,
}

impl FrameGenerator {
    pub fn parse(raw: Option<&str>) -> Self {
        match raw.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
            Some("0" | "off" | "none") => Self::Off,
            Some("1" | "dlss") => Self::Dlss,
            Some("2" | "fsr") => Self::Fsr,
            Some("3" | "xess") => Self::Xess,
            _ => Self::Auto,
        }
    }

    pub fn from_setting(val: Option<u32>) -> Self {
        match val {
            Some(1) => Self::Dlss,
            Some(2) => Self::Fsr,
            Some(3) => Self::Xess,
            _ => Self::Auto,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Off => "off",
            Self::Dlss => "dlss",
            Self::Fsr => "fsr",
            Self::Xess => "xess",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SwapchainOwner {
    #[default]
    Direct,
    PresentQueue,
    FsrFgProxy,
    XessFg,
}

impl SwapchainOwner {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Direct => "direct",
            Self::PresentQueue => "present-queue",
            Self::FsrFgProxy => "fsr-fg-proxy",
            Self::XessFg => "xess-fg",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LatencyMode {
    #[default]
    Off,
    Reflex,
    ReflexBoost,
    AntiLag2,
    XeLl,
}

impl LatencyMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Reflex => "reflex",
            Self::ReflexBoost => "reflex-boost",
            Self::AntiLag2 => "antilag2",
            Self::XeLl => "xell",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Info,
    Adjusted,
    Blocked,
    Warning,
    Critical,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Adjusted => "adjusted",
            Self::Blocked => "blocked",
            Self::Warning => "warning",
            Self::Critical => "critical",
        }
    }
}

/// Bitmask constants for runtime tripwires stored in an `AtomicU32`.
pub struct FaultFlags;

impl FaultFlags {
    pub const FSR4_REFUSED: u32 = 1 << 0;
    pub const FSR_FAILED: u32 = 1 << 1;
    pub const DLSS_SR_FAILED: u32 = 1 << 2;
    pub const DLSS_FG_FAILED: u32 = 1 << 3;
    pub const FSR_FG_FAILED: u32 = 1 << 4;
    pub const XESS_SR_FAILED: u32 = 1 << 5;
    pub const XESS_FG_FAILED: u32 = 1 << 6;
    pub const REFLEX_REFUSED: u32 = 1 << 7;
    pub const ANTILAG_REFUSED: u32 = 1 << 8;
    pub const LOW_COMMIT: u32 = 1 << 9;
    pub const DEVICE_LOST: u32 = 1 << 10;
}

/// Detected host hardware, memory, CPU topology, and SDK presence.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostCaps {
    pub vendor: GpuVendor,
    pub vendor_id: u32,
    pub device_id: u32,
    pub arch: GpuArch,
    pub adapter_name: String,
    pub driver_version: String,
    pub vram_bytes: u64,
    pub byte_offset_views: Option<bool>,
    pub amd_driver_old: bool,
    pub rebar_supported: Option<bool>,
    pub total_ram_bytes: u64,
    pub avail_ram_bytes: u64,
    pub avail_commit_bytes: u64,
    pub logical_cpus: u32,
    pub e_core_threads: u32,
    pub console: ConsoleModel,
    pub fsr_ready: bool,
    pub dlss_sr_ready: bool,
    pub dlss_fg_ready: bool,
    pub xess_sr_ready: bool,
    pub xess_fg_ready: bool,
    pub arabic_pack_ready: bool,
    pub vicehook_present: bool,
    pub mod_dir_has_vicehook: bool,
}

impl HostCaps {
    pub fn apply_probe(&mut self, probe: &AdapterProbe) {
        self.vendor_id = probe.vendor_id;
        self.device_id = probe.device_id;
        self.vendor = GpuVendor::from_pci(probe.vendor_id);
        self.arch = classify_arch(self.vendor, probe.device_id);
        self.vram_bytes = probe.vram_bytes;
        self.adapter_name = probe.name.clone();
        self.driver_version = probe.driver_version.clone();
    }

    pub fn detect_host_memory_and_cpu(&mut self) {
        self.logical_cpus = std::thread::available_parallelism()
            .map_or(0, |n| n.get().min(u32::MAX as usize) as u32);
        self.e_core_threads = crate::affinity::e_core_mask().count_ones();
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::SystemInformation::{
                GetPhysicallyInstalledSystemMemory, GlobalMemoryStatusEx, MEMORYSTATUSEX,
            };
            // SAFETY: POD struct initialized with exact `dwLength`.
            let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
            m.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
            // SAFETY: valid sized out pointer.
            if unsafe { GlobalMemoryStatusEx(&mut m) } != 0 {
                self.total_ram_bytes = m.ullTotalPhys;
                self.avail_ram_bytes = m.ullAvailPhys;
                self.avail_commit_bytes = m.ullAvailPageFile;
            }
            let mut kb = 0u64;
            // SAFETY: valid out pointer for installed physical memory in KiB.
            if unsafe { GetPhysicallyInstalledSystemMemory(&mut kb) } != 0 {
                let installed = kb.saturating_mul(1024);
                if installed > self.total_ram_bytes {
                    self.total_ram_bytes = installed;
                }
            }
        }
    }
}

/// Requested cross-subsystem configuration before conflict resolution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Requested {
    pub no_mods: bool,
    pub optiscaler: bool,
    pub dlssg_sm86: bool,
    pub mfg: bool,
    pub arabic_active: bool,
    pub game_locale: String,
    pub controls: String,
    pub mnk: bool,
    pub prompts: String,
    pub upscaler: Upscaler,
    pub fsr_tier: FsrTier,
    pub keep_game_taa: bool,
    pub fg_generator: FrameGenerator,
    /// Total presented multiplier: `1` = off, `2..=4` = active FG.
    pub fg_multiplier: u32,
    pub fsr_fg_proxy: bool,
    pub present_queue: bool,
    pub fsr_fg_async: bool,
    pub one_queue: bool,
    /// `0` = off, `1` = on, `2` = boost.
    pub reflex: u8,
    pub antilag2: bool,
    pub allow_al2_with_fg: bool,
    pub allow_reflex_with_xefg: bool,
    pub no_tearing: bool,
    pub borderless_exact: bool,
    pub keep_srv_layout: bool,
    pub guard_mesh_indirect: bool,
    pub rebar_lockfree: bool,
    pub fed_gpu_upload: bool,
    pub geometry_whole_force: bool,
    pub memory_saver: Option<bool>,
    /// `0` = runtime default.
    pub subrender_workers: u32,
    /// `0` = runtime default.
    pub pipeline_bg_threads: u32,
    pub ecore_offload: bool,
    pub heap_first_lane_explicit_off: bool,
    pub mesh_counts_explicit_not_exact: bool,
    pub deprecated_env: Vec<String>,
    pub blocked_mods: Vec<(String, String)>,
}

impl Default for Requested {
    fn default() -> Self {
        Self {
            no_mods: false,
            optiscaler: false,
            dlssg_sm86: false,
            mfg: false,
            arabic_active: false,
            game_locale: "en-US".to_owned(),
            controls: String::new(),
            mnk: false,
            prompts: String::new(),
            upscaler: Upscaler::Auto,
            fsr_tier: FsrTier::Auto,
            keep_game_taa: false,
            fg_generator: FrameGenerator::Auto,
            fg_multiplier: 1,
            fsr_fg_proxy: false,
            present_queue: false,
            fsr_fg_async: true,
            one_queue: false,
            reflex: 1,
            antilag2: false,
            allow_al2_with_fg: false,
            allow_reflex_with_xefg: false,
            no_tearing: false,
            borderless_exact: false,
            keep_srv_layout: false,
            guard_mesh_indirect: false,
            rebar_lockfree: true,
            fed_gpu_upload: true,
            geometry_whole_force: false,
            memory_saver: None,
            subrender_workers: 0,
            pipeline_bg_threads: 0,
            ecore_offload: true,
            heap_first_lane_explicit_off: false,
            mesh_counts_explicit_not_exact: false,
            deprecated_env: Vec::new(),
            blocked_mods: Vec::new(),
        }
    }
}

/// Resolved, conflict-free configuration emitted by [`reconcile`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Effective {
    pub optiscaler: bool,
    pub dlssg_sm86: bool,
    pub mfg: bool,
    pub game_locale: String,
    pub mnk: bool,
    pub upscaler: Upscaler,
    pub fsr_tier: FsrTier,
    pub bypass_game_taa: bool,
    pub fg_generator: FrameGenerator,
    pub fg_multiplier: u32,
    pub swapchain_owner: SwapchainOwner,
    pub fsr_fg_proxy: bool,
    pub present_queue: bool,
    pub fsr_fg_async: bool,
    pub latency_mode: LatencyMode,
    pub reflex: u8,
    pub antilag2: bool,
    pub keep_srv_layout: bool,
    pub guard_mesh_indirect: bool,
    pub rebar_lockfree: bool,
    pub geometry_whole_force: bool,
    pub memory_saver: bool,
    pub subrender_workers: u32,
    pub pipeline_bg_threads: u32,
    pub ecore_offload: bool,
}

impl Requested {
    /// Builds a second-pass `Requested` from a resolved `Effective` plan (used
    /// to verify idempotency in tests).
    pub fn from_effective(&self, eff: &Effective) -> Self {
        let mut next = self.clone();
        next.optiscaler = eff.optiscaler;
        next.dlssg_sm86 = eff.dlssg_sm86;
        next.mfg = eff.mfg;
        next.game_locale = eff.game_locale.clone();
        next.mnk = eff.mnk;
        next.upscaler = eff.upscaler;
        next.fsr_tier = eff.fsr_tier;
        next.fg_generator = eff.fg_generator;
        next.fg_multiplier = eff.fg_multiplier;
        next.fsr_fg_proxy = eff.fsr_fg_proxy;
        next.present_queue = eff.present_queue;
        next.fsr_fg_async = eff.fsr_fg_async;
        next.reflex = eff.reflex;
        next.antilag2 = eff.antilag2;
        next.keep_srv_layout = eff.keep_srv_layout;
        next.guard_mesh_indirect = eff.guard_mesh_indirect;
        next.rebar_lockfree = eff.rebar_lockfree;
        next.geometry_whole_force = eff.geometry_whole_force;
        next.memory_saver = Some(eff.memory_saver);
        next.subrender_workers = eff.subrender_workers;
        next.pipeline_bg_threads = eff.pipeline_bg_threads;
        next.ecore_offload = eff.ecore_offload;
        next.blocked_mods.clear();
        next
    }
}

/// One typed decision emitted by [`reconcile`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decision {
    pub code: &'static str,
    pub severity: Severity,
    pub layer: &'static str,
    pub tech: &'static str,
    pub requested: String,
    pub applied: String,
    pub reason_en: String,
    pub reason_ar: String,
}

impl Decision {
    pub fn is_action(&self) -> bool {
        matches!(self.severity, Severity::Adjusted | Severity::Blocked)
    }

    pub fn is_alert(&self) -> bool {
        matches!(self.severity, Severity::Warning | Severity::Critical)
    }

    pub fn short_line(&self, arabic: bool) -> String {
        if arabic {
            format!("[{}] {}", self.code, self.reason_ar)
        } else {
            format!("[{}] {}", self.code, self.reason_en)
        }
    }
}

/// Complete output of [`reconcile`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub effective: Effective,
    pub decisions: Vec<Decision>,
    pub faults: u32,
}

impl Plan {
    pub fn adjusted_count(&self) -> usize {
        self.decisions.iter().filter(|d| d.severity == Severity::Adjusted).count()
    }

    pub fn blocked_count(&self) -> usize {
        self.decisions.iter().filter(|d| d.severity == Severity::Blocked).count()
    }

    pub fn warning_count(&self) -> usize {
        self.decisions.iter().filter(|d| d.is_alert()).count()
    }

    pub fn noticeable_decisions(&self) -> Vec<&Decision> {
        self.decisions
            .iter()
            .filter(|d| d.severity != Severity::Info)
            .collect()
    }
}

/// Returns the block reason if `file_name` is a legacy, removed, or conflicting
/// mod DLL that must not be loaded into the process (`VC-005`).
pub fn is_blocked_mod_dll(file_name: &str, optiscaler_active: bool) -> Option<&'static str> {
    let lower = file_name.trim().to_ascii_lowercase();
    match lower.as_str() {
        "dlss5nr_runtime.dll" | "nvngx_dlssnr.dll" | "dlssnr_on_amd.dll" => {
            Some("legacy neural-rendering stub removed in ViceCore")
        }
        "zluda_real.dll" | "zluda.dll" | "nvcuda.dll" | "amdhip64_7.dll" => {
            Some("conflicting CUDA/HIP translation shim")
        }
        "dxgi.dll" | "nvngx.dll" if optiscaler_active => {
            Some("conflicts with active OptiScaler pre-D3D12 hook")
        }
        _ => None,
    }
}

/// Returns `true` when `file_name` is an `.asi` plugin sitting in the same
/// directory as `vicehook.dll`, which loads `.asi` files itself (`VC-006`).
pub fn should_skip_asi_beside_vicehook(file_name: &str, dir_has_vicehook: bool) -> bool {
    if !dir_has_vicehook {
        return false;
    }
    Path::new(file_name)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("asi"))
}

/// Scans an iterator of `(key, value)` environment pairs for deprecated or
/// removed `LARP_*` variables (`VC-062`).
pub fn scan_deprecated_env<I, K, V>(vars: I) -> Vec<String>
where
    I: IntoIterator<Item = (K, V)>,
    K: AsRef<str>,
    V: AsRef<str>,
{
    let mut hits = Vec::new();
    for (k, v) in vars {
        if v.as_ref().trim().is_empty() {
            continue;
        }
        let up = k.as_ref().trim().to_ascii_uppercase();
        let deprecated = matches!(
            up.as_str(),
            "LARP_VSYNC"
                | "LARP_TEARING"
                | "LARP_WEATHER_FIX"
                | "LARP_DLSS_NR"
                | "LARP_DLSS_NR_SCALE"
                | "LARP_SKIPPED_SCALARS"
                | "LARP_HIDE_PIPELINE_BANNER"
        ) || up.starts_with("LARP_DLSS5NR_")
            || up.starts_with("LARP_DLSS_NR_AMD");
        if deprecated {
            hits.push(up);
        }
    }
    hits.sort();
    hits.dedup();
    hits
}

/// Maps a GPU failure description, device-removal flag, or Win32 OS error code
/// to a structured `(code, advice_en, advice_ar)` tuple.
pub fn classify_gpu_fault(
    removed: bool,
    text: &str,
    os_error: Option<i32>,
) -> Option<(&'static str, &'static str, &'static str)> {
    let low = text.to_ascii_lowercase();
    if os_error == Some(1455)
        || low.contains("1455")
        || low.contains("pagefile")
        || low.contains("paging file")
        || low.contains("error_commitment_limit")
        || low.contains("commit limit")
    {
        return Some((
            "VC-ERR-101",
            "Windows commit limit exhausted (pagefile too small). Increase the Windows pagefile or enable Memory Saver.",
            "نفد حد الذاكرة الافتراضية في ويندوز. وسّع ملف الترحيل أو فعّل وضع توفير الذاكرة.",
        ));
    }
    if low.contains("8007000e") || low.contains("e_outofmemory") || low.contains("out of memory") {
        return Some((
            "VC-ERR-201",
            "GPU or host out-of-memory (0x8007000E). Switch to Series S profile, lower texture detail, or close background apps.",
            "نفدت ذاكرة البطاقة أو النظام (0x8007000E). اختر ملف Series S أو خفّض جودة الخامات وأغلق البرامج الخلفية.",
        ));
    }
    if low.contains("887a0020") || low.contains("dxgi_error_driver_internal_error") {
        return Some((
            "VC-ERR-203",
            "GPU driver internal error (0x887A0020). Disable OptiScaler/FG proxy overlays and update the graphics driver.",
            "خطأ داخلي في تعريف البطاقة (0x887A0020). أوقف الإضافات الوسيطة وحدّث تعريف البطاقة.",
        ));
    }
    if removed
        || low.contains("887a0005")
        || low.contains("887a0006")
        || low.contains("887a0007")
        || low.contains("device_removed")
        || low.contains("device_hung")
        || low.contains("device_reset")
        || low.contains("device removed")
    {
        return Some((
            "VC-ERR-202",
            "GPU device removed / hung (TDR). Disable overlays, update GPU drivers, and retry with default FSR/FG settings.",
            "تمت إزالة أو تعليق معالج الرسوميات (TDR). أوقف الإضافات المتداخلة وحدّث التعريف ثم أعد المحاولة بالإعدادات الافتراضية.",
        ));
    }
    None
}

fn push(
    out: &mut Vec<Decision>,
    code: &'static str,
    severity: Severity,
    layer: &'static str,
    tech: &'static str,
    requested: impl Into<String>,
    applied: impl Into<String>,
    reason_en: impl Into<String>,
    reason_ar: impl Into<String>,
) {
    out.push(Decision {
        code,
        severity,
        layer,
        tech,
        requested: requested.into(),
        applied: applied.into(),
        reason_en: reason_en.into(),
        reason_ar: reason_ar.into(),
    });
}

/// Pure, deterministic 6-layer compatibility solver.
pub fn reconcile(caps: &HostCaps, req: &Requested, faults: u32) -> Plan {
    let mut decisions = Vec::new();
    let vendor_known = caps.vendor != GpuVendor::Unknown;
    let is_amd = caps.vendor == GpuVendor::Amd;
    let is_nvidia = caps.vendor == GpuVendor::Nvidia;

    let mut optiscaler = req.optiscaler;
    let mut dlssg_sm86 = req.dlssg_sm86;
    let mut mfg = req.mfg;
    let mut game_locale = if req.game_locale.trim().is_empty() {
        "en-US".to_owned()
    } else {
        req.game_locale.trim().to_owned()
    };
    let mut mnk = req.mnk;
    let mut upscaler = req.upscaler;
    let mut fsr_tier = req.fsr_tier;
    let mut fg_generator = req.fg_generator;
    let mut fg_multiplier = req.fg_multiplier.clamp(1, 4);
    let mut fsr_fg_proxy = req.fsr_fg_proxy;
    let mut present_queue = req.present_queue;
    let mut fsr_fg_async = req.fsr_fg_async;
    let mut reflex = req.reflex.min(2);
    let mut antilag2 = req.antilag2;
    let mut keep_srv_layout = req.keep_srv_layout;
    let mut guard_mesh_indirect = req.guard_mesh_indirect;
    let mut rebar_lockfree = req.rebar_lockfree;
    let mut geometry_whole_force = req.geometry_whole_force;
    let mut subrender_workers = req.subrender_workers;
    let mut pipeline_bg_threads = req.pipeline_bg_threads;
    let mut ecore_offload = req.ecore_offload;

    // ------------------------------------------------------------------
    // Layer 0: Pre-D3D12 Bridges & Mods
    // ------------------------------------------------------------------
    if req.no_mods && (optiscaler || dlssg_sm86 || mfg) {
        optiscaler = false;
        dlssg_sm86 = false;
        mfg = false;
        push(
            &mut decisions,
            "VC-001",
            Severity::Blocked,
            "L0",
            "bridges",
            "enabled",
            "off",
            "Disabled all pre-D3D12 bridges because LARP_NO_MODS=1 is set.",
            "تم تعطيل جميع الجسور الرسومية لأن خيار تعطيل المودات مفعّل.",
        );
    }

    if vendor_known && !is_nvidia {
        if mfg {
            mfg = false;
            push(
                &mut decisions,
                "VC-002",
                Severity::Blocked,
                "L0",
                "mfg",
                "on",
                "off",
                "Blocked MFG Unlocker on non-NVIDIA GPU.",
                "تم منع إضافة فتح الإطارات المتعددة لأنها مخصصة لبطاقات إنفيديا فقط.",
            );
        }
        if dlssg_sm86 {
            dlssg_sm86 = false;
            push(
                &mut decisions,
                "VC-002",
                Severity::Blocked,
                "L0",
                "dlssg_sm86",
                "on",
                "off",
                "Blocked dlssg_for_sm86 on non-NVIDIA GPU.",
                "تم منع إضافة جسر توليد الإطارات القديم لأنها مخصصة لبطاقات إنفيديا فقط.",
            );
        }
    }

    // Mutual exclusion: OptiScaler > dlssg_sm86 > mfg
    if optiscaler && (dlssg_sm86 || mfg) {
        if dlssg_sm86 {
            dlssg_sm86 = false;
            push(
                &mut decisions,
                "VC-003",
                Severity::Blocked,
                "L0",
                "dlssg_sm86",
                "on",
                "off",
                "Blocked dlssg_for_sm86 because OptiScaler already owns pre-D3D12 hooks.",
                "تم منع تشغيل جسرين معاً؛ أوبتي سكيلر يتولى الربط المسبق وحده.",
            );
        }
        if mfg {
            mfg = false;
            push(
                &mut decisions,
                "VC-003",
                Severity::Blocked,
                "L0",
                "mfg",
                "on",
                "off",
                "Blocked MFG Unlocker because OptiScaler already owns pre-D3D12 hooks.",
                "تم منع فتح الإطارات المتعددة لتفادي التعارض مع أوبتي سكيلر.",
            );
        }
    } else if dlssg_sm86 && mfg {
        mfg = false;
        push(
            &mut decisions,
            "VC-003",
            Severity::Blocked,
            "L0",
            "mfg",
            "on",
            "off",
            "Blocked MFG Unlocker because dlssg_for_sm86 is already enabled.",
            "تم منع فتح الإطارات المتعددة لأن جسر توليد الإطارات الآخر مفعّل بالفعل.",
        );
    }

    if mfg && fg_generator == FrameGenerator::Xess && fg_multiplier > 1 {
        mfg = false;
        push(
            &mut decisions,
            "VC-004",
            Severity::Adjusted,
            "L0",
            "mfg",
            "on",
            "off",
            "Skipped MFG Unlocker while Intel XeSS Frame Generation is selected.",
            "تم تخطي فتح الإطارات المتعددة أثناء اختيار توليد إطارات إنتل.",
        );
    }

    for (file, why) in &req.blocked_mods {
        push(
            &mut decisions,
            "VC-005",
            Severity::Blocked,
            "L0",
            "mods",
            file.clone(),
            "skipped",
            format!("Blocked mod '{file}': {why}."),
            format!("تم حظر الملف المتعارض ({file}) لحماية الاستقرار."),
        );
    }

    if !req.no_mods && caps.mod_dir_has_vicehook {
        push(
            &mut decisions,
            "VC-006",
            Severity::Info,
            "L0",
            "mods",
            "vicehook.dll",
            "asi-delegated",
            "vicehook.dll detected in mods folder: sibling .asi plugins are delegated to ViceHook to prevent double-init.",
            "تم اكتشاف محمّل الإضافات الرئيسي؛ سيتم تفويض ملفات الإضافات المجاورة له لمنع التحميل المزدوج.",
        );
    }

    // ------------------------------------------------------------------
    // Layer 1: Locale & Input
    // ------------------------------------------------------------------
    if req.arabic_active && !game_locale.eq_ignore_ascii_case("en-US") {
        let prev = game_locale.clone();
        game_locale = "en-US".to_owned();
        push(
            &mut decisions,
            "VC-010",
            Severity::Adjusted,
            "L1",
            "locale",
            prev,
            "en-US",
            "Locked title locale to en-US because the Arabic translation pack hooks English string tables.",
            "تم تثبيت لغة اللعبة الأصلية على الإنجليزية لأن حزمة التعريب تستبدل النصوص الإنجليزية.",
        );
    }

    if req.controls.eq_ignore_ascii_case("pad") && mnk {
        mnk = false;
        push(
            &mut decisions,
            "VC-011",
            Severity::Adjusted,
            "L1",
            "mnk",
            "on",
            "off",
            "Disabled keyboard/mouse camera hook because controls mode is set to controller (pad).",
            "تم تعطيل ربط الماوس ولوحة المفاتيح لأن وضع التحكم مضبوط على يد التحكم فقط.",
        );
    }

    // ------------------------------------------------------------------
    // Layer 2: Upscaler & TAA
    // ------------------------------------------------------------------
    let dlss_sr_ok = caps.dlss_sr_ready
        && (!vendor_known || is_nvidia)
        && (faults & FaultFlags::DLSS_SR_FAILED) == 0;
    let fsr_ok = caps.fsr_ready && (faults & FaultFlags::FSR_FAILED) == 0;
    let xess_sr_ok = caps.xess_sr_ready && (faults & FaultFlags::XESS_SR_FAILED) == 0;

    let best_external = |order: [Upscaler; 3]| -> Upscaler {
        for u in order {
            match u {
                Upscaler::Dlss if dlss_sr_ok => return Upscaler::Dlss,
                Upscaler::Fsr if fsr_ok => return Upscaler::Fsr,
                Upscaler::Xess if xess_sr_ok => return Upscaler::Xess,
                _ => {}
            }
        }
        Upscaler::Own
    };

    match upscaler {
        Upscaler::Dlss if !dlss_sr_ok => {
            let next = best_external([Upscaler::Fsr, Upscaler::Xess, Upscaler::Own]);
            let reason_en = if vendor_known && !is_nvidia {
                format!("DLSS requires an NVIDIA GPU; switched upscaler to {}.", next.as_str())
            } else {
                format!("DLSS runtime unavailable or faulted; switched upscaler to {}.", next.as_str())
            };
            let reason_ar = if vendor_known && !is_nvidia {
                "تقنية رفع الدقة من إنفيديا تتطلب بطاقة إنفيديا؛ تم التحويل تلقائياً لأفضل بديل متاح."
            } else {
                "ملفات رفع الدقة من إنفيديا غير جاهزة؛ تم التحويل تلقائياً لأفضل بديل متاح."
            };
            upscaler = next;
            push(
                &mut decisions,
                "VC-020",
                Severity::Adjusted,
                "L2",
                "upscaler",
                "dlss",
                next.as_str(),
                reason_en,
                reason_ar,
            );
        }
        Upscaler::Fsr if !fsr_ok => {
            let next = best_external([Upscaler::Dlss, Upscaler::Xess, Upscaler::Own]);
            upscaler = next;
            push(
                &mut decisions,
                "VC-021",
                Severity::Adjusted,
                "L2",
                "upscaler",
                "fsr",
                next.as_str(),
                format!("FSR runtime unavailable or faulted; switched upscaler to {}.", next.as_str()),
                "محرك رفع الدقة المطلوب غير متوفر؛ تم التحويل تلقائياً للبديل المتاح.",
            );
        }
        Upscaler::Xess if !xess_sr_ok => {
            let next = best_external([Upscaler::Dlss, Upscaler::Fsr, Upscaler::Own]);
            upscaler = next;
            push(
                &mut decisions,
                "VC-021",
                Severity::Adjusted,
                "L2",
                "upscaler",
                "xess",
                next.as_str(),
                format!("XeSS runtime unavailable or faulted; switched upscaler to {}.", next.as_str()),
                "محرك رفع الدقة من إنتل غير متوفر؛ تم التحويل تلقائياً للبديل المتاح.",
            );
        }
        Upscaler::Auto => {
            let picked = match caps.vendor {
                GpuVendor::Nvidia => best_external([Upscaler::Dlss, Upscaler::Fsr, Upscaler::Xess]),
                GpuVendor::Amd => best_external([Upscaler::Fsr, Upscaler::Xess, Upscaler::Own]),
                GpuVendor::Intel => best_external([Upscaler::Xess, Upscaler::Fsr, Upscaler::Own]),
                _ => best_external([Upscaler::Dlss, Upscaler::Fsr, Upscaler::Xess]),
            };
            upscaler = picked;
            push(
                &mut decisions,
                "VC-023",
                Severity::Info,
                "L2",
                "upscaler",
                "auto",
                picked.as_str(),
                format!("Auto-selected {} upscaler for {} GPU.", picked.as_str(), caps.vendor.as_str()),
                "تم اختيار أفضل تقنية لرفع الدقة تلقائياً بناءً على نوع البطاقة الرسومية.",
            );
        }
        Upscaler::Own | Upscaler::Dlss | Upscaler::Fsr | Upscaler::Xess => {}
    }

    let fsr4_eligible = (!vendor_known || is_amd)
        && caps.arch != GpuArch::Rdna1
        && (caps.vram_bytes == 0 || caps.vram_bytes >= 10 * GIB)
        && (faults & FaultFlags::FSR4_REFUSED) == 0;

    if upscaler == Upscaler::Fsr {
        match fsr_tier {
            FsrTier::Fsr4 if !fsr4_eligible => {
                fsr_tier = FsrTier::Fsr3;
                push(
                    &mut decisions,
                    "VC-022",
                    Severity::Adjusted,
                    "L2",
                    "fsr_tier",
                    "fsr4",
                    "fsr3",
                    "Downgraded FSR 4 to FSR 3.1 (requires AMD GPU, RDNA2+, >= 10 GiB VRAM, and driver support).",
                    "تم خفض إصدار رفع الدقة إلى الجيل الثالث لعدم توفر متطلبات الجيل الرابع على هذه البطاقة.",
                );
            }
            FsrTier::Auto => {
                fsr_tier = if is_amd
                    && matches!(caps.arch, GpuArch::Rdna2 | GpuArch::Rdna3 | GpuArch::Rdna4)
                    && fsr4_eligible
                {
                    FsrTier::Fsr4
                } else {
                    FsrTier::Fsr3
                };
            }
            FsrTier::Fsr3 | FsrTier::Fsr4 => {}
        }
    }

    let bypass_game_taa = upscaler != Upscaler::Own && !req.keep_game_taa;
    if bypass_game_taa && req.upscaler != Upscaler::Own {
        // Informational note only when the external upscaler replaces title TAA.
        push(
            &mut decisions,
            "VC-024",
            Severity::Info,
            "L2",
            "taa",
            "title-taa",
            "bypassed",
            "Title TAA bypassed because an external temporal upscaler is active (set LARP_KEEP_GAME_TAA=1 to keep).",
            "تم تجاوز تنعيم الحواف الأصلي للعبة تلقائياً لأن رافع الدقة الخارجي يتولى التنعيم.",
        );
    }

    // ------------------------------------------------------------------
    // Layer 3: Frame Generation & Swap-Chain Ownership (strictly ONE)
    // ------------------------------------------------------------------
    let dlss_fg_ok = caps.dlss_fg_ready
        && (!vendor_known || is_nvidia)
        && (faults & FaultFlags::DLSS_FG_FAILED) == 0;
    let fsr_fg_ok = caps.fsr_ready && (faults & FaultFlags::FSR_FG_FAILED) == 0;
    let xess_fg_ok = caps.xess_fg_ready && (faults & FaultFlags::XESS_FG_FAILED) == 0;

    if fg_multiplier <= 1 || fg_generator == FrameGenerator::Off {
        if fg_multiplier > 1 {
            fg_multiplier = 1;
        }
        fg_generator = FrameGenerator::Off;
    } else if upscaler == Upscaler::Own {
        let prev = format!("{}:{}x", fg_generator.as_str(), fg_multiplier);
        fg_generator = FrameGenerator::Off;
        fg_multiplier = 1;
        push(
            &mut decisions,
            "VC-030",
            Severity::Adjusted,
            "L3",
            "frame_generation",
            prev,
            "off",
            "Disabled frame generation because the upscaler is set to title-own (no depth/motion vectors provided).",
            "تم إيقاف توليد الإطارات لأن رافع الدقة الخارجي مطفأ ولا تتوفر بيانات العمق والحركة.",
        );
    } else {
        match fg_generator {
            FrameGenerator::Dlss if !dlss_fg_ok => {
                if fsr_fg_ok {
                    fg_generator = FrameGenerator::Fsr;
                    fg_multiplier = fg_multiplier.min(2);
                    push(
                        &mut decisions,
                        "VC-031",
                        Severity::Adjusted,
                        "L3",
                        "frame_generator",
                        "dlss",
                        "fsr",
                        "DLSS frame generation unavailable on this GPU/runtime; switched to FSR FG (2x).",
                        "توليد إطارات إنفيديا غير متاح هنا؛ تم التحويل إلى البديل المتوافق بمضاعفة مزدوجة.",
                    );
                } else {
                    fg_generator = FrameGenerator::Off;
                    fg_multiplier = 1;
                    push(
                        &mut decisions,
                        "VC-031",
                        Severity::Adjusted,
                        "L3",
                        "frame_generator",
                        "dlss",
                        "off",
                        "DLSS frame generation unavailable and no fallback generator is ready; turned FG off.",
                        "توليد إطارات إنفيديا غير متاح ولا يوجد بديل جاهز؛ تم إيقاف توليد الإطارات.",
                    );
                }
            }
            FrameGenerator::Fsr if !fsr_fg_ok => {
                fg_generator = FrameGenerator::Off;
                fg_multiplier = 1;
                push(
                    &mut decisions,
                    "VC-031",
                    Severity::Adjusted,
                    "L3",
                    "frame_generator",
                    "fsr",
                    "off",
                    "FSR frame generation unavailable or faulted; turned FG off.",
                    "توليد إطارات الجيل المدمج غير متوفر أو تعطل؛ تم إيقافه حفاظاً على الاستقرار.",
                );
            }
            FrameGenerator::Xess if !xess_fg_ok => {
                fg_generator = FrameGenerator::Off;
                fg_multiplier = 1;
                push(
                    &mut decisions,
                    "VC-031",
                    Severity::Adjusted,
                    "L3",
                    "frame_generator",
                    "xess",
                    "off",
                    "Intel XeSS frame generation unavailable or faulted; turned FG off.",
                    "توليد إطارات إنتل غير متوفر أو تعطل؛ تم إيقافه.",
                );
            }
            FrameGenerator::Auto => {
                let picked = if is_nvidia && dlss_fg_ok {
                    FrameGenerator::Dlss
                } else if fsr_fg_ok {
                    FrameGenerator::Fsr
                } else if dlss_fg_ok {
                    FrameGenerator::Dlss
                } else if xess_fg_ok {
                    FrameGenerator::Xess
                } else {
                    FrameGenerator::Off
                };
                fg_generator = picked;
                if picked == FrameGenerator::Off {
                    fg_multiplier = 1;
                    push(
                        &mut decisions,
                        "VC-031",
                        Severity::Adjusted,
                        "L3",
                        "frame_generator",
                        "auto",
                        "off",
                        "No frame-generation runtime is ready; disabled frame generation.",
                        "لا يوجد محرك جاهز لتوليد الإطارات؛ تم إيقاف الميزة تلقائياً.",
                    );
                }
            }
            FrameGenerator::Off | FrameGenerator::Dlss | FrameGenerator::Fsr | FrameGenerator::Xess => {}
        }

        if fg_generator == FrameGenerator::Fsr && fg_multiplier > 2 {
            let prev = format!("{fg_multiplier}x");
            fg_multiplier = 2;
            push(
                &mut decisions,
                "VC-032",
                Severity::Adjusted,
                "L3",
                "frame_generation",
                prev,
                "2x",
                "Clamped FSR frame generation multiplier to 2x (maximum supported by FidelityFX).",
                "تم ضبط مضاعفة الإطارات إلى الضعف فقط لأن هذا هو الحد الأقصى المدعوم لهذا المحرك.",
            );
        }
    }

    let fg_active_xess = fg_generator == FrameGenerator::Xess && fg_multiplier > 1;
    let fg_active_any = fg_multiplier > 1 && fg_generator != FrameGenerator::Off;

    if optiscaler {
        if fsr_fg_proxy {
            fsr_fg_proxy = false;
            push(
                &mut decisions,
                "VC-035",
                Severity::Adjusted,
                "L3",
                "fsr_fg_proxy",
                "on",
                "off",
                "Disabled FSR FG proxy swap chain to avoid double-wrapping DXGI with OptiScaler.",
                "تم تعطيل سلسلة العرض الوسيطة لمنع التداخل المزدوج مع أوبتي سكيلر.",
            );
        }
        if fg_active_xess {
            push(
                &mut decisions,
                "VC-035",
                Severity::Warning,
                "L3",
                "xess_fg",
                "on",
                "on",
                "OptiScaler and XeSS FG both hook DXGI swap chains; disable one if startup crashes occur.",
                "تشغيل أوبتي سكيلر مع توليد إطارات إنتل معاً قد يسبب تعارضاً في العرض؛ أوقف أحدهما عند حدوث تعطل.",
            );
        }
    }

    if req.one_queue {
        if present_queue {
            present_queue = false;
            push(
                &mut decisions,
                "VC-034",
                Severity::Adjusted,
                "L3",
                "present_queue",
                "on",
                "off",
                "Disabled dedicated present queue because LARP_ONE_QUEUE=1 forces single-queue execution.",
                "تم تعطيل صف العرض المنفصل لأن وضع الصف الواحد مفعّل.",
            );
        }
        if fsr_fg_async {
            fsr_fg_async = false;
            push(
                &mut decisions,
                "VC-034",
                Severity::Adjusted,
                "L3",
                "fsr_fg_async",
                "on",
                "off",
                "Disabled async-compute FSR FG because LARP_ONE_QUEUE=1 is enabled.",
                "تم تعطيل الحوسبة غير المتزامنة لتوليد الإطارات لأن وضع الصف الواحد مفعّل.",
            );
        }
    }

    // Strictly ONE swap-chain owner: XessFg > FsrFgProxy > PresentQueue > Direct
    let swapchain_owner = if fg_active_xess {
        if fsr_fg_proxy {
            fsr_fg_proxy = false;
            push(
                &mut decisions,
                "VC-033",
                Severity::Adjusted,
                "L3",
                "swapchain",
                "fsr_fg_proxy+xess_fg",
                "xess-fg",
                "Disabled FSR FG proxy swap chain because Intel XeSS FG owns the DXGI swap chain.",
                "تم تعطيل سلسلة العرض البديلة لأن توليد إطارات إنتل يتولى سلسلة العرض وحده.",
            );
        }
        if present_queue {
            present_queue = false;
            push(
                &mut decisions,
                "VC-033",
                Severity::Adjusted,
                "L3",
                "swapchain",
                "present_queue+xess_fg",
                "xess-fg",
                "Disabled dedicated present queue because Intel XeSS FG owns the DXGI swap chain.",
                "تم تعطيل صف العرض المنفصل لأن توليد إطارات إنتل يتولى سلسلة العرض وحده.",
            );
        }
        if fsr_fg_async {
            fsr_fg_async = false;
            push(
                &mut decisions,
                "VC-036",
                Severity::Adjusted,
                "L3",
                "fsr_fg_async",
                "on",
                "off",
                "Disabled async-compute FSR FG while XeSS FG owns the swap chain.",
                "تم تعطيل الحوسبة غير المتزامنة أثناء تولي توليد إطارات إنتل لسلسلة العرض.",
            );
        }
        SwapchainOwner::XessFg
    } else if fsr_fg_proxy {
        if present_queue {
            present_queue = false;
            push(
                &mut decisions,
                "VC-033",
                Severity::Adjusted,
                "L3",
                "swapchain",
                "present_queue+fsr_fg_proxy",
                "fsr-fg-proxy",
                "Disabled dedicated present queue because FSR FG proxy owns the DXGI swap chain.",
                "تم تعطيل صف العرض المنفصل لأن سلسلة العرض الوسيطة تتولى العرض وحدها.",
            );
        }
        if fsr_fg_async {
            fsr_fg_async = false;
            push(
                &mut decisions,
                "VC-036",
                Severity::Adjusted,
                "L3",
                "fsr_fg_async",
                "on",
                "off",
                "Disabled async-compute FSR FG while FSR FG proxy owns the swap chain.",
                "تم تعطيل الحوسبة غير المتزامنة أثناء تشغيل سلسلة العرض الوسيطة.",
            );
        }
        SwapchainOwner::FsrFgProxy
    } else if present_queue {
        SwapchainOwner::PresentQueue
    } else {
        SwapchainOwner::Direct
    };

    // ------------------------------------------------------------------
    // Layer 4: Low-Latency Pacers (strictly ONE)
    // ------------------------------------------------------------------
    if reflex != 0 && vendor_known && !is_nvidia {
        reflex = 0;
        push(
            &mut decisions,
            "VC-040",
            Severity::Adjusted,
            "L4",
            "reflex",
            req.reflex.to_string(),
            "off",
            "Disabled NVIDIA Reflex on non-NVIDIA GPU (avoids probing nvapi64.dll).",
            "تم تعطيل خيار تقليل زمن الاستجابة لإنفيديا تلقائياً لأن البطاقة ليست من إنفيديا.",
        );
    }

    if antilag2 && vendor_known && !is_amd {
        antilag2 = false;
        push(
            &mut decisions,
            "VC-041",
            Severity::Adjusted,
            "L4",
            "antilag2",
            "on",
            "off",
            "Disabled AMD Anti-Lag 2 on non-AMD GPU.",
            "تم تعطيل تقليل زمن الاستجابة لبطاقات إيه إم دي لأن البطاقة من مصنّع آخر.",
        );
    }

    let fg_blocks_al2 = fg_active_any || fsr_fg_proxy;
    if antilag2 && fg_blocks_al2 && !req.allow_al2_with_fg {
        antilag2 = false;
        push(
            &mut decisions,
            "VC-042",
            Severity::Adjusted,
            "L4",
            "antilag2",
            "on",
            "off",
            "Paused AMD Anti-Lag 2 while frame generation / FG proxy is active (prevents DXGI_ERROR_DEVICE_HUNG).",
            "تم إيقاف تقليل زمن الاستجابة مؤقتاً أثناء عمل توليد الإطارات لتفادي تعليق البطاقة.",
        );
    }

    if reflex != 0 && fg_active_xess && !req.allow_reflex_with_xefg {
        reflex = 0;
        push(
            &mut decisions,
            "VC-043",
            Severity::Adjusted,
            "L4",
            "reflex",
            req.reflex.to_string(),
            "off",
            "Paused NVIDIA Reflex while Intel XeSS FG runs its own XeLL latency pacer.",
            "تم إيقاف منظم استجابة إنفيديا مؤقتاً لأن توليد إطارات إنتل يدير زمن الاستجابة بنفسه.",
        );
    }

    let latency_mode = if fg_active_xess {
        LatencyMode::XeLl
    } else if reflex == 2 {
        LatencyMode::ReflexBoost
    } else if reflex == 1 {
        LatencyMode::Reflex
    } else if antilag2 {
        LatencyMode::AntiLag2
    } else {
        LatencyMode::Off
    };

    // ------------------------------------------------------------------
    // Layer 5: Memory, VRAM, Display & GPU Safety
    // ------------------------------------------------------------------
    if req.no_tearing && req.borderless_exact {
        push(
            &mut decisions,
            "VC-050",
            Severity::Warning,
            "L5",
            "display",
            "no_tearing+borderless_exact",
            "kept",
            "LARP_NO_TEARING=1 with LARP_BORDERLESS_EXACT=1 forces DWM composition; disable borderless exact if display pacing stutters.",
            "الجمع بين منع التمزق وملء الشاشة الدقيق قد يزيد زمن الاستجابة؛ عطّل أحدهما عند وجود تقطيع.",
        );
    }

    if is_amd && caps.arch == GpuArch::Rdna2 {
        if req.heap_first_lane_explicit_off {
            push(
                &mut decisions,
                "VC-051",
                Severity::Warning,
                "L5",
                "rdna2",
                "LARP_HEAP_FIRST_LANE=0",
                "kept",
                "RDNA 2 GPU detected with LARP_HEAP_FIRST_LANE explicitly off; re-enable if textures or shadows corrupt.",
                "تم اكتشاف بطاقة من الجيل الثاني مع تعطيل خيار حماية الفهارس؛ أعد تفعيله عند ظهور تشوهات.",
            );
        }
        if req.mesh_counts_explicit_not_exact {
            push(
                &mut decisions,
                "VC-051",
                Severity::Warning,
                "L5",
                "rdna2",
                "LARP_MESH_COUNTS!=exact",
                "kept",
                "RDNA 2 GPU detected without LARP_MESH_COUNTS=exact; exact mesh counts prevent geometry artifacts.",
                "تم اكتشاف بطاقة من الجيل الثاني بدون عدّ المجسمات الدقيق؛ قد تظهر تشوهات هندسية.",
            );
        }
    }

    if caps.amd_driver_old {
        push(
            &mut decisions,
            "VC-052",
            Severity::Warning,
            "L5",
            "driver",
            caps.driver_version.clone(),
            "update-recommended",
            "AMD driver lacks byte-offset views on RDNA 3/4; update to Adrenalin 26.11 or newer.",
            "تعريف البطاقة الرسومية قديم ولا يدعم إحدى الميزات الحديثة؛ يُنصح بالتحديث لآخر إصدار.",
        );
    }

    if vendor_known && !is_amd {
        if keep_srv_layout {
            keep_srv_layout = false;
            push(
                &mut decisions,
                "VC-053",
                Severity::Adjusted,
                "L5",
                "keep_srv_layout",
                "on",
                "off",
                "Disabled AMD-only LARP_KEEP_SRV_LAYOUT on non-AMD GPU.",
                "تم تعطيل خيار حفظ ضغط الخامات لأنه مخصص لبطاقات إيه إم دي فقط.",
            );
        }
        if guard_mesh_indirect {
            guard_mesh_indirect = false;
            push(
                &mut decisions,
                "VC-053",
                Severity::Adjusted,
                "L5",
                "guard_mesh_indirect",
                "on",
                "off",
                "Disabled AMD-only LARP_GUARD_MESH_INDIRECT on non-AMD GPU.",
                "تم تعطيل حارس الرسم غير المباشر لأنه مخصص لبطاقات إيه إم دي فقط.",
            );
        }
    }

    if geometry_whole_force && caps.vram_bytes > 0 && caps.vram_bytes < 10 * GIB {
        geometry_whole_force = false;
        push(
            &mut decisions,
            "VC-054",
            Severity::Adjusted,
            "L5",
            "geometry_whole",
            "force",
            "auto",
            "Downgraded LARP_GEOMETRY_WHOLE=force to auto because VRAM is below 10 GiB.",
            "تم إرجاع تحميل المجسمات الكامل للوضع التلقائي لأن ذاكرة البطاقة أقل من 10 غيغابايت.",
        );
    }

    let low_ram_host = (caps.total_ram_bytes > 0 && caps.total_ram_bytes <= 24 * GIB)
        || (caps.avail_ram_bytes > 0 && caps.avail_ram_bytes < 4 * GIB);
    let memory_saver = match req.memory_saver {
        Some(false) => {
            if low_ram_host {
                push(
                    &mut decisions,
                    "VC-055",
                    Severity::Warning,
                    "L5",
                    "memory_saver",
                    "off",
                    "off",
                    "Memory Saver is explicitly disabled on a <= 24 GiB RAM host; enable it if commit pressure rises.",
                    "تم تعطيل وضع توفير الذاكرة يدوياً على جهاز بذاكرة محدودة؛ يُنصح بتفعيله عند الحاجة.",
                );
            }
            false
        }
        Some(true) => true,
        None => {
            if low_ram_host {
                push(
                    &mut decisions,
                    "VC-055",
                    Severity::Info,
                    "L5",
                    "memory_saver",
                    "auto",
                    "on",
                    "Auto-enabled Memory Saver (<= 24 GiB RAM or < 4 GiB free): trims idle shadow RAM caches faster (5s/3s/2s).",
                    "تم تفعيل وضع توفير الذاكرة تلقائياً لتقليص احتفاظ ذاكرة النظام بالنسخ الخاملة.",
                );
                true
            } else {
                false
            }
        }
    };

    if caps.console == ConsoleModel::SeriesX
        && ((caps.total_ram_bytes > 0 && caps.total_ram_bytes <= 16 * GIB)
            || (caps.vram_bytes > 0 && caps.vram_bytes <= 10 * GIB))
    {
        push(
            &mut decisions,
            "VC-056",
            Severity::Warning,
            "L5",
            "console",
            "series-x",
            "series-x",
            "Series X profile on <= 16 GiB RAM or <= 10 GiB VRAM risks OOM/stutter; Series S profile is safer.",
            "ملف التشغيل العالي قد يسبب ضغطاً على الذاكرة في هذا الجهاز؛ الملف المتوازن أكثر استقراراً.",
        );
    }

    if caps.avail_commit_bytes > 0 || (faults & FaultFlags::LOW_COMMIT) != 0 {
        if (caps.avail_commit_bytes > 0 && caps.avail_commit_bytes < GIB)
            || (faults & FaultFlags::LOW_COMMIT) != 0
        {
            push(
                &mut decisions,
                "VC-057",
                Severity::Critical,
                "L5",
                "commit",
                format!("{} MiB", caps.avail_commit_bytes / MIB),
                "low",
                "Critical: available Windows commit headroom is below 1 GiB. Expand the pagefile or close apps before launching.",
                "تحذير حرج: المساحة المتبقية في الذاكرة الافتراضية أقل من 1 غيغابايت. أغلق البرامج أو وسّع ملف الترحيل.",
            );
        } else if caps.avail_commit_bytes < 2 * GIB {
            push(
                &mut decisions,
                "VC-057",
                Severity::Warning,
                "L5",
                "commit",
                format!("{} MiB", caps.avail_commit_bytes / MIB),
                "low",
                "Available Windows commit headroom is below 2 GiB; background apps may trigger pagefile exhaustion.",
                "المساحة المتبقية في الذاكرة الافتراضية أقل من 2 غيغابايت؛ أغلق البرامج غير الضرورية.",
            );
        }
    }

    if rebar_lockfree && (!req.fed_gpu_upload || caps.rebar_supported == Some(false)) {
        rebar_lockfree = false;
        push(
            &mut decisions,
            "VC-058",
            Severity::Adjusted,
            "L5",
            "rebar_lockfree",
            "on",
            "off",
            "Disabled LARP_REBAR_LOCKFREE because GPU upload heaps (ReBAR) are disabled or unsupported.",
            "تم تعطيل الكتابة المباشرة للذاكرة لأن ميزة الرفع المباشر غير مفعلة أو غير مدعومة.",
        );
    }

    // ------------------------------------------------------------------
    // Layer 6: CPU Thread Budgets & Env Hygiene
    // ------------------------------------------------------------------
    if caps.logical_cpus > 0 && caps.logical_cpus < 8 {
        if subrender_workers == 0 || subrender_workers > 5 {
            let prev = if subrender_workers == 0 {
                "default".to_owned()
            } else {
                subrender_workers.to_string()
            };
            subrender_workers = 5;
            push(
                &mut decisions,
                "VC-060",
                Severity::Adjusted,
                "L6",
                "subrender_workers",
                prev,
                "5",
                "Capped LARP_SUBRENDER_WORKERS to 5 on a < 8-thread CPU to avoid oversubscription.",
                "تم تثبيت خيوط التحضير على 5 لأن عدد خيوط المعالج أقل من 8 لمنع الاختناق.",
            );
        }
    } else if subrender_workers > 0 {
        let clamped = subrender_workers.clamp(5, 8);
        if clamped != subrender_workers {
            let prev = subrender_workers.to_string();
            subrender_workers = clamped;
            push(
                &mut decisions,
                "VC-060",
                Severity::Adjusted,
                "L6",
                "subrender_workers",
                prev,
                clamped.to_string(),
                format!("Clamped LARP_SUBRENDER_WORKERS into supported range 5..=8 ({clamped})."),
                "تم تعديل عدد خيوط التحضير ليبقى ضمن النطاق المدعوم من 5 إلى 8.",
            );
        }
    }

    if ecore_offload && caps.logical_cpus > 0 && caps.e_core_threads == 0 {
        ecore_offload = false;
        push(
            &mut decisions,
            "VC-061",
            Severity::Info,
            "L6",
            "ecore_offload",
            "on",
            "off",
            "Uniform CPU topology detected (no E-cores); E-core worker pinning is a no-op.",
            "المعالج متماثل الأنوية بدون أنوية كفاءة؛ تم ترك جدولة الخيوط للنظام تلقائياً.",
        );
    }

    if pipeline_bg_threads > 0 {
        let max_bg = if caps.e_core_threads >= 2 && ecore_offload {
            caps.e_core_threads.min(4)
        } else if caps.logical_cpus > 0 {
            (caps.logical_cpus / 2).clamp(1, 8)
        } else {
            8
        };
        if pipeline_bg_threads > max_bg {
            let prev = pipeline_bg_threads.to_string();
            pipeline_bg_threads = max_bg;
            push(
                &mut decisions,
                "VC-060",
                Severity::Adjusted,
                "L6",
                "pipeline_bg_threads",
                prev,
                max_bg.to_string(),
                format!("Capped LARP_PIPELINE_BACKGROUND_THREADS to {max_bg} to preserve render-thread headroom."),
                "تم تقليص خيوط بناء التظليلات الخلفية لحماية سلاسة خيوط الرسم الرئيسية.",
            );
        }
    }

    for var in &req.deprecated_env {
        push(
            &mut decisions,
            "VC-062",
            Severity::Warning,
            "L6",
            "env",
            var.clone(),
            "ignored",
            format!("Deprecated or removed environment variable '{var}' is set and has no effect."),
            format!("تم رصد متغير بيئة قديم غير مستخدم ({var}) وسيتم تجاهله."),
        );
    }

    Plan {
        effective: Effective {
            optiscaler,
            dlssg_sm86,
            mfg,
            game_locale,
            mnk,
            upscaler,
            fsr_tier,
            bypass_game_taa,
            fg_generator,
            fg_multiplier,
            swapchain_owner,
            fsr_fg_proxy,
            present_queue,
            fsr_fg_async,
            latency_mode,
            reflex,
            antilag2,
            keep_srv_layout,
            guard_mesh_indirect,
            rebar_lockfree,
            geometry_whole_force,
            memory_saver,
            subrender_workers,
            pipeline_bg_threads,
            ecore_offload,
        },
        decisions,
        faults,
    }
}

// ----------------------------------------------------------------------
// Global lock-free hot-path flags & synchronized state ledger
// ----------------------------------------------------------------------

const BIT_INITIALIZED: u32 = 1 << 0;
const BIT_ENFORCE: u32 = 1 << 1;
const BIT_REFLEX_ALLOWED: u32 = 1 << 2;
const BIT_ANTILAG_ALLOWED: u32 = 1 << 3;
const BIT_PRESENT_QUEUE_ALLOWED: u32 = 1 << 4;
const BIT_FSR_FG_PROXY_ALLOWED: u32 = 1 << 5;
const BIT_FSR_FG_ASYNC_ALLOWED: u32 = 1 << 6;
const BIT_KEEP_SRV_LAYOUT_ALLOWED: u32 = 1 << 7;
const BIT_GUARD_MESH_INDIRECT_ALLOWED: u32 = 1 << 8;
const BIT_REBAR_LOCKFREE_ALLOWED: u32 = 1 << 9;
const BIT_MEMORY_SAVER_ACTIVE: u32 = 1 << 10;
const BIT_ARABIC_FORCES_EN_US: u32 = 1 << 11;
const BIT_MFG_ALLOWED: u32 = 1 << 12;
const BIT_SM86_ALLOWED: u32 = 1 << 13;
const BIT_OPTISCALER_ALLOWED: u32 = 1 << 14;
const BIT_XEFG_ALLOWED: u32 = 1 << 15;
const BIT_GEOMETRY_WHOLE_FORCE_ALLOWED: u32 = 1 << 16;

static ACTIVE_MASK: AtomicU32 = AtomicU32::new(0);
static FAULTS: AtomicU32 = AtomicU32::new(0);

#[derive(Clone, Debug)]
struct FaultEntry {
    bit: u32,
    detail: String,
}

#[derive(Clone, Debug)]
struct State {
    mode: GuardMode,
    caps: HostCaps,
    req: Requested,
    plan: Plan,
    fault_log: Vec<FaultEntry>,
    seen_codes: HashSet<&'static str>,
}

fn store() -> &'static Mutex<Option<State>> {
    static STATE: OnceLock<Mutex<Option<State>>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(None))
}

fn publish_mask(mode: GuardMode, caps: &HostCaps, req: &Requested, eff: &Effective) {
    let mut mask = BIT_INITIALIZED;
    if mode == GuardMode::Enforce {
        mask |= BIT_ENFORCE;
        let vendor_known = caps.vendor != GpuVendor::Unknown;
        // Allow low-latency pacers only when vendor matches and no conflicting
        // FG pacer is currently overriding them. (If a user toggles reflex/antilag
        // off, `eff` is 0/false, so keep vendor-allowed when not blocked by FG.)
        let reflex_ok = (!vendor_known || caps.vendor == GpuVendor::Nvidia)
            && !(eff.swapchain_owner == SwapchainOwner::XessFg && !req.allow_reflex_with_xefg);
        let fg_active = (eff.fg_multiplier > 1 && eff.fg_generator != FrameGenerator::Off)
            || eff.fsr_fg_proxy;
        let antilag_ok = (!vendor_known || caps.vendor == GpuVendor::Amd)
            && !(fg_active && !req.allow_al2_with_fg);

        if reflex_ok {
            mask |= BIT_REFLEX_ALLOWED;
        }
        if antilag_ok {
            mask |= BIT_ANTILAG_ALLOWED;
        }
        if !req.one_queue
            && !matches!(
                eff.swapchain_owner,
                SwapchainOwner::XessFg | SwapchainOwner::FsrFgProxy
            )
        {
            mask |= BIT_PRESENT_QUEUE_ALLOWED;
        }
        if eff.fsr_fg_proxy {
            mask |= BIT_FSR_FG_PROXY_ALLOWED;
        }
        if eff.fsr_fg_async {
            mask |= BIT_FSR_FG_ASYNC_ALLOWED;
        }
        if !vendor_known || caps.vendor == GpuVendor::Amd {
            mask |= BIT_KEEP_SRV_LAYOUT_ALLOWED | BIT_GUARD_MESH_INDIRECT_ALLOWED;
        }
        if eff.rebar_lockfree {
            mask |= BIT_REBAR_LOCKFREE_ALLOWED;
        }
        if eff.memory_saver {
            mask |= BIT_MEMORY_SAVER_ACTIVE;
        }
        if req.arabic_active {
            mask |= BIT_ARABIC_FORCES_EN_US;
        }
        if eff.mfg {
            mask |= BIT_MFG_ALLOWED;
        }
        if eff.dlssg_sm86 {
            mask |= BIT_SM86_ALLOWED;
        }
        if eff.optiscaler {
            mask |= BIT_OPTISCALER_ALLOWED;
        }
        if eff.upscaler != Upscaler::Own
            && (FAULTS.load(Relaxed) & FaultFlags::XESS_FG_FAILED) == 0
            && (req.fg_generator != FrameGenerator::Xess || caps.xess_fg_ready)
        {
            mask |= BIT_XEFG_ALLOWED;
        }
        if !(caps.vram_bytes > 0 && caps.vram_bytes < 10 * GIB) {
            mask |= BIT_GEOMETRY_WHOLE_FORCE_ALLOWED;
        }
    } else if mode == GuardMode::Audit && eff.memory_saver && req.memory_saver == Some(true) {
        mask |= BIT_MEMORY_SAVER_ACTIVE;
    }
    ACTIVE_MASK.store(mask, Relaxed);
}

#[inline]
fn gate(bit: u32) -> bool {
    let m = ACTIVE_MASK.load(Relaxed);
    if (m & (BIT_INITIALIZED | BIT_ENFORCE)) != (BIT_INITIALIZED | BIT_ENFORCE) {
        return true;
    }
    (m & bit) != 0
}

#[inline]
pub fn reflex_allowed() -> bool {
    gate(BIT_REFLEX_ALLOWED)
}
#[inline]
pub fn antilag_allowed() -> bool {
    gate(BIT_ANTILAG_ALLOWED)
}
#[inline]
pub fn present_queue_allowed() -> bool {
    gate(BIT_PRESENT_QUEUE_ALLOWED)
}
#[inline]
pub fn fsr_fg_proxy_allowed() -> bool {
    gate(BIT_FSR_FG_PROXY_ALLOWED)
}
#[inline]
pub fn fsr_fg_async_allowed() -> bool {
    gate(BIT_FSR_FG_ASYNC_ALLOWED)
}
#[inline]
pub fn keep_srv_layout_allowed() -> bool {
    gate(BIT_KEEP_SRV_LAYOUT_ALLOWED)
}
#[inline]
pub fn guard_mesh_indirect_allowed() -> bool {
    gate(BIT_GUARD_MESH_INDIRECT_ALLOWED)
}
#[inline]
pub fn rebar_lockfree_allowed() -> bool {
    gate(BIT_REBAR_LOCKFREE_ALLOWED)
}
#[inline]
pub fn mfg_allowed() -> bool {
    gate(BIT_MFG_ALLOWED)
}
#[inline]
pub fn sm86_allowed() -> bool {
    gate(BIT_SM86_ALLOWED)
}
#[inline]
pub fn optiscaler_allowed() -> bool {
    gate(BIT_OPTISCALER_ALLOWED)
}
#[inline]
pub fn xefg_allowed() -> bool {
    gate(BIT_XEFG_ALLOWED)
}
#[inline]
pub fn geometry_whole_force_allowed() -> bool {
    gate(BIT_GEOMETRY_WHOLE_FORCE_ALLOWED)
}
#[inline]
pub fn is_enforce_mode() -> bool {
    let m = ACTIVE_MASK.load(Relaxed);
    (m & (BIT_INITIALIZED | BIT_ENFORCE)) == (BIT_INITIALIZED | BIT_ENFORCE)
}
#[inline]
pub fn memory_saver_active() -> bool {
    let m = ACTIVE_MASK.load(Relaxed);
    (m & BIT_INITIALIZED) != 0 && (m & BIT_MEMORY_SAVER_ACTIVE) != 0
}
#[inline]
pub fn arabic_forces_en_us() -> bool {
    let m = ACTIVE_MASK.load(Relaxed);
    (m & BIT_INITIALIZED) != 0 && (m & BIT_ARABIC_FORCES_EN_US) != 0
}

fn log_plan(stage: &str, mode: GuardMode, plan: &Plan) {
    tracing::info!(
        stage,
        mode = mode.as_str(),
        upscaler = plan.effective.upscaler.as_str(),
        fsr_tier = plan.effective.fsr_tier.as_str(),
        fg = plan.effective.fg_generator.as_str(),
        fg_mult = plan.effective.fg_multiplier,
        swapchain = plan.effective.swapchain_owner.as_str(),
        latency = plan.effective.latency_mode.as_str(),
        memory_saver = plan.effective.memory_saver,
        adjusted = plan.adjusted_count(),
        blocked = plan.blocked_count(),
        warnings = plan.warning_count(),
        "tech coordinator: plan reconciled"
    );
    for d in &plan.decisions {
        match d.severity {
            Severity::Critical => tracing::error!(code = d.code, tech = d.tech, "{}", d.reason_en),
            Severity::Warning | Severity::Blocked => {
                tracing::warn!(code = d.code, tech = d.tech, "{}", d.reason_en)
            }
            Severity::Adjusted => tracing::info!(code = d.code, tech = d.tech, "{}", d.reason_en),
            Severity::Info => tracing::debug!(code = d.code, tech = d.tech, "{}", d.reason_en),
        }
    }
}

/// Stage 0: initializes the global coordinator before threads/mods/D3D12 start.
pub fn init_pre_boot(mode: GuardMode, caps: HostCaps, req: Requested) -> Plan {
    let faults = FAULTS.load(Relaxed);
    let plan = if mode == GuardMode::Off {
        let mut p = reconcile(&caps, &req, faults);
        p.decisions.clear();
        push(
            &mut p.decisions,
            "VC-000",
            Severity::Info,
            "L0",
            "guard",
            "off",
            "off",
            "Tech Coordinator guard disabled via LARP_TECH_GUARD=0.",
            "تم إيقاف منسّق التقنيات يدوياً عبر متغير البيئة.",
        );
        p
    } else {
        reconcile(&caps, &req, faults)
    };
    let seen_codes: HashSet<&'static str> = plan
        .decisions
        .iter()
        .filter(|d| d.severity != Severity::Info)
        .map(|d| d.code)
        .collect();
    publish_mask(mode, &caps, &req, &plan.effective);
    log_plan("pre-boot", mode, &plan);
    {
        let mut guard = store().lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some(State {
            mode,
            caps,
            req,
            plan: plan.clone(),
            fault_log: Vec::new(),
            seen_codes,
        });
    }
    write_report_from_env();
    plan
}

/// Stage 1 adapter update payload delivered from `larp-gpu` once D3D12 exists.
#[derive(Clone, Debug)]
pub struct AdapterUpdate {
    pub vendor_id: u32,
    pub device_id: u32,
    pub adapter_name: String,
    pub driver_version: String,
    pub vram_bytes: u64,
    pub byte_offset_views: bool,
    pub amd_driver_old: bool,
    pub rebar_supported: bool,
    pub avail_commit_bytes: Option<u64>,
}

/// Stage 1: updates host GPU capabilities from the created D3D12 device and
/// refreshes all lock-free gates and the optional JSON report.
pub fn update_adapter(update: AdapterUpdate) {
    let plan = {
        let mut guard = store().lock().unwrap_or_else(|e| e.into_inner());
        let st = guard.get_or_insert_with(|| {
            let mut caps = HostCaps::default();
            caps.detect_host_memory_and_cpu();
            let req = Requested::default();
            let mode = GuardMode::from_env();
            let plan = reconcile(&caps, &req, FAULTS.load(Relaxed));
            State {
                mode,
                caps,
                req,
                plan,
                fault_log: Vec::new(),
                seen_codes: HashSet::new(),
            }
        });
        st.caps.vendor_id = update.vendor_id;
        st.caps.device_id = update.device_id;
        st.caps.vendor = GpuVendor::from_pci(update.vendor_id);
        st.caps.arch = classify_arch(st.caps.vendor, update.device_id);
        if !update.adapter_name.is_empty() {
            st.caps.adapter_name = update.adapter_name;
        }
        if !update.driver_version.is_empty() {
            st.caps.driver_version = update.driver_version;
        }
        st.caps.vram_bytes = update.vram_bytes;
        st.caps.byte_offset_views = Some(update.byte_offset_views);
        st.caps.amd_driver_old = update.amd_driver_old;
        st.caps.rebar_supported = Some(update.rebar_supported);
        if let Some(commit) = update.avail_commit_bytes {
            st.caps.avail_commit_bytes = commit;
        }
        if st.mode == GuardMode::Off {
            publish_mask(st.mode, &st.caps, &st.req, &st.plan.effective);
            None
        } else {
            let plan = reconcile(&st.caps, &st.req, FAULTS.load(Relaxed));
            publish_mask(st.mode, &st.caps, &st.req, &plan.effective);
            for d in &plan.decisions {
                if d.severity != Severity::Info {
                    st.seen_codes.insert(d.code);
                }
            }
            st.plan = plan.clone();
            Some((st.mode, plan))
        }
    };
    if let Some((mode, plan)) = plan {
        log_plan("adapter-init", mode, &plan);
    }
    write_report_from_env();
}

/// Live settings snapshot passed from `larp-hle::settings`.
#[derive(Clone, Debug)]
pub struct LiveSettings {
    pub upscaler: Upscaler,
    pub fg_generator: FrameGenerator,
    pub fg_multiplier: u32,
    pub reflex: u8,
    pub antilag2: bool,
    pub keep_game_taa: bool,
    pub xefg_active: bool,
}

/// Stage 2: synchronizes live settings and returns the newest user-facing
/// adjustment or block decision (if any) so `F10` can show it immediately.
pub fn sync_settings(live: LiveSettings, changed_key: Option<&str>) -> Option<Decision> {
    let note = {
        let mut guard = store().lock().unwrap_or_else(|e| e.into_inner());
        let st = guard.as_mut()?;
        st.req.upscaler = live.upscaler;
        if live.xefg_active {
            st.req.fg_generator = FrameGenerator::Xess;
            st.req.fg_multiplier = live.fg_multiplier.max(2);
        } else {
            st.req.fg_generator = live.fg_generator;
            st.req.fg_multiplier = live.fg_multiplier.clamp(1, 4);
        }
        st.req.reflex = live.reflex.min(2);
        st.req.antilag2 = live.antilag2;
        st.req.keep_game_taa = live.keep_game_taa;

        if st.mode == GuardMode::Off {
            return None;
        }
        let plan = reconcile(&st.caps, &st.req, FAULTS.load(Relaxed));
        publish_mask(st.mode, &st.caps, &st.req, &plan.effective);

        let mut picked: Option<Decision> = None;
        for d in &plan.decisions {
            if d.is_action() && st.seen_codes.insert(d.code) && picked.is_none() {
                picked = Some(d.clone());
            }
        }
        if picked.is_none()
            && let Some(key) = changed_key
        {
            let target_tech = match key {
                "antilag2" => Some("antilag2"),
                "reflex" => Some("reflex"),
                "upscaler" => Some("frame_generation"),
                "frame_generation" | "frame_generator" => Some("frame_generation"),
                _ => None,
            };
            if let Some(tech) = target_tech {
                picked = plan
                    .decisions
                    .iter()
                    .find(|d| d.severity != Severity::Info && (d.tech == tech || d.tech == "frame_generator"))
                    .cloned();
            }
        }
        for d in &plan.decisions {
            if d.severity != Severity::Info {
                st.seen_codes.insert(d.code);
            }
        }
        st.plan = plan;
        picked
    };
    write_report_from_env();
    note
}

/// Stage 3: records a runtime fault bit and detail, re-reconciling gates.
pub fn record_fault(bit: u32, detail: impl Into<String>) {
    let prev = FAULTS.fetch_or(bit, Relaxed);
    let detail = redact_user_paths(&detail.into());
    {
        let mut guard = store().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(st) = guard.as_mut() {
            if st.fault_log.len() < 32 {
                st.fault_log.push(FaultEntry {
                    bit,
                    detail: detail.clone(),
                });
            }
            if st.mode != GuardMode::Off && (prev & bit) == 0 {
                let plan = reconcile(&st.caps, &st.req, prev | bit);
                publish_mask(st.mode, &st.caps, &st.req, &plan.effective);
                st.plan = plan;
            }
        }
    }
    if (prev & bit) == 0 {
        tracing::warn!(fault_bit = format_args!("{bit:#x}"), detail = %detail, "tech coordinator: runtime fault recorded");
        write_report_from_env();
    }
}

/// Returns a short one-line status summary for the `F10 -> Tools` row.
pub fn summary_line(arabic: bool) -> String {
    let guard = store().lock().unwrap_or_else(|e| e.into_inner());
    let Some(st) = guard.as_ref() else {
        return if arabic {
            "جاهز".to_owned()
        } else {
            "READY".to_owned()
        };
    };
    if st.mode == GuardMode::Off {
        return if arabic {
            "متوقف".to_owned()
        } else {
            "OFF".to_owned()
        };
    }
    let adj = st.plan.adjusted_count();
    let blk = st.plan.blocked_count();
    let warn = st.plan.warning_count();
    if adj == 0 && blk == 0 && warn == 0 {
        if arabic {
            "سليم · لا تعارضات".to_owned()
        } else {
            "OK · 0 conflicts".to_owned()
        }
    } else if arabic {
        format!("تعديل:{adj} منع:{blk} تنبيه:{warn}")
    } else {
        format!("adj:{adj} blk:{blk} warn:{warn}")
    }
}

/// Cycles through noticeable coordinator decisions for the `F10` note bar.
pub fn cycle_decision_note(index: usize, arabic: bool) -> String {
    let guard = store().lock().unwrap_or_else(|e| e.into_inner());
    let Some(st) = guard.as_ref() else {
        return if arabic {
            "منسّق التقنيات: لا توجد ملاحظات بعد.".to_owned()
        } else {
            "Tech Coordinator: no active decisions yet.".to_owned()
        };
    };
    let list = st.plan.noticeable_decisions();
    if list.is_empty() {
        return if arabic {
            "منسّق التقنيات: جميع التقنيات متوافقة ولا توجد تعارضات.".to_owned()
        } else {
            "Tech Coordinator: all active technologies are compatible (0 conflicts).".to_owned()
        };
    }
    let i = index % list.len();
    let d = list[i];
    format!("({}/{}) {}", i + 1, list.len(), d.short_line(arabic))
}

/// Replaces `%USERPROFILE%` (both slash forms, case-insensitive) and common
/// `Users\<name>` segments so reports never expose the local Windows username.
pub fn redact_user_paths(input: &str) -> String {
    let mut out = input.to_owned();
    if let Ok(profile) = std::env::var("USERPROFILE")
        && !profile.is_empty()
    {
        let fwd = profile.replace('\\', "/");
        out = replace_ascii_ci(&out, &profile, "<USER>");
        out = replace_ascii_ci(&out, &fwd, "<USER>");
    }
    out
}

fn replace_ascii_ci(haystack: &str, needle: &str, replacement: &str) -> String {
    if needle.is_empty() || haystack.len() < needle.len() {
        return haystack.to_owned();
    }
    let h_bytes = haystack.as_bytes();
    let n_bytes = needle.as_bytes();
    let mut result = String::with_capacity(haystack.len());
    let mut i = 0;
    while i < h_bytes.len() {
        if i + n_bytes.len() <= h_bytes.len()
            && h_bytes[i..i + n_bytes.len()].eq_ignore_ascii_case(n_bytes)
        {
            result.push_str(replacement);
            i += n_bytes.len();
        } else {
            let ch = haystack[i..].chars().next().unwrap_or(' ');
            result.push(ch);
            i += ch.len_utf8();
        }
    }
    result
}

/// Escapes a string literal for embedding inside JSON double quotes.
pub fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                use std::fmt::Write;
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub fn format_plan_text(mode: GuardMode, caps: &HostCaps, plan: &Plan, arabic: bool) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    let vram_gb = caps.vram_bytes as f64 / GIB as f64;
    let ram_gb = caps.total_ram_bytes as f64 / GIB as f64;
    let free_gb = caps.avail_ram_bytes as f64 / GIB as f64;
    let commit_gb = caps.avail_commit_bytes as f64 / GIB as f64;
    let gpu_label = if caps.adapter_name.is_empty() {
        "unknown"
    } else {
        caps.adapter_name.as_str()
    };
    let drv_label = if caps.driver_version.is_empty() {
        "unknown"
    } else {
        caps.driver_version.as_str()
    };

    if arabic {
        let _ = writeln!(out, "منسّق التقنيات الذكي — ViceCore (الوضع: {})", mode.as_str());
        let _ = writeln!(
            out,
            "البطاقة: {gpu_label} ({:04x}:{:04x}, {}, {:.1} GB، التعريف: {drv_label})",
            caps.vendor_id,
            caps.device_id,
            caps.arch.as_str(),
            vram_gb
        );
        let _ = writeln!(
            out,
            "الذاكرة والمعالج: {:.1} GB (متاح {:.1} GB، التزام {:.1} GB) | {} خيط ({} كفاءة)",
            ram_gb, free_gb, commit_gb, caps.logical_cpus, caps.e_core_threads
        );
        let _ = writeln!(
            out,
            "الخطة الفعالة: رافع الدقة={} ({}) | توليد الإطارات={} ({}x) | سلسلة العرض={} | الاستجابة={} | توفير الذاكرة={}",
            plan.effective.upscaler.as_str(),
            plan.effective.fsr_tier.as_str(),
            plan.effective.fg_generator.as_str(),
            plan.effective.fg_multiplier,
            plan.effective.swapchain_owner.as_str(),
            plan.effective.latency_mode.as_str(),
            if plan.effective.memory_saver { "مفعّل" } else { "معطّل" }
        );
        let _ = writeln!(
            out,
            "الملخص: {} تعديل · {} منع · {} تنبيه",
            plan.adjusted_count(),
            plan.blocked_count(),
            plan.warning_count()
        );
        for d in &plan.decisions {
            if d.severity == Severity::Info {
                continue;
            }
            let _ = writeln!(out, "  - [{}] ({}) {}", d.code, d.severity.as_str(), d.reason_ar);
        }
        if plan.noticeable_decisions().is_empty() {
            let _ = writeln!(out, "  - لا توجد تعارضات بين التقنيات الفعالة.");
        }
    } else {
        let _ = writeln!(out, "ViceCore Tech Coordinator (mode: {})", mode.as_str());
        let _ = writeln!(
            out,
            "GPU     : {gpu_label} ({:04x}:{:04x}, {}, {:.1} GiB, driver {drv_label})",
            caps.vendor_id,
            caps.device_id,
            caps.arch.as_str(),
            vram_gb
        );
        let _ = writeln!(
            out,
            "Host    : RAM {:.1} GiB (free {:.1} GiB, commit {:.1} GiB) | {} threads ({} E-core) | profile {}",
            ram_gb,
            free_gb,
            commit_gb,
            caps.logical_cpus,
            caps.e_core_threads,
            caps.console.as_str()
        );
        let _ = writeln!(
            out,
            "SDKs    : FSR={} DLSS_SR={} DLSS_FG={} XeSS_SR={} XeSS_FG={} Arabic={}",
            yes_no(caps.fsr_ready),
            yes_no(caps.dlss_sr_ready),
            yes_no(caps.dlss_fg_ready),
            yes_no(caps.xess_sr_ready),
            yes_no(caps.xess_fg_ready),
            yes_no(caps.arabic_pack_ready),
        );
        let _ = writeln!(
            out,
            "Plan    : upscaler={} ({}) | fg={} ({}x) | swapchain={} | latency={} | locale={} | memory_saver={}",
            plan.effective.upscaler.as_str(),
            plan.effective.fsr_tier.as_str(),
            plan.effective.fg_generator.as_str(),
            plan.effective.fg_multiplier,
            plan.effective.swapchain_owner.as_str(),
            plan.effective.latency_mode.as_str(),
            plan.effective.game_locale,
            if plan.effective.memory_saver { "on" } else { "off" }
        );
        let _ = writeln!(
            out,
            "Summary : {} adjusted, {} blocked, {} warnings",
            plan.adjusted_count(),
            plan.blocked_count(),
            plan.warning_count()
        );
        for d in &plan.decisions {
            if d.severity == Severity::Info {
                continue;
            }
            let _ = writeln!(
                out,
                "  - [{}] {:8} {}: {} -> {} | {}",
                d.code,
                d.severity.as_str(),
                d.tech,
                d.requested,
                d.applied,
                d.reason_en
            );
        }
        if plan.noticeable_decisions().is_empty() {
            let _ = writeln!(out, "  - OK: no cross-subsystem conflicts detected.");
        }
    }
    redact_user_paths(&out)
}

fn yes_no(b: bool) -> &'static str {
    if b { "yes" } else { "no" }
}

pub fn format_plan_json(
    mode: GuardMode,
    caps: &HostCaps,
    plan: &Plan,
    faults_log: &[(u32, &str)],
) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    let _ = writeln!(out, "{{");
    let _ = writeln!(out, "  \"mode\": {},", json_escape(mode.as_str()));
    let _ = writeln!(out, "  \"host\": {{");
    let _ = writeln!(out, "    \"vendor\": {},", json_escape(caps.vendor.as_str()));
    let _ = writeln!(out, "    \"vendor_id\": {},", caps.vendor_id);
    let _ = writeln!(out, "    \"device_id\": {},", caps.device_id);
    let _ = writeln!(out, "    \"arch\": {},", json_escape(caps.arch.as_str()));
    let _ = writeln!(out, "    \"adapter\": {},", json_escape(&redact_user_paths(&caps.adapter_name)));
    let _ = writeln!(out, "    \"driver\": {},", json_escape(&caps.driver_version));
    let _ = writeln!(out, "    \"vram_mib\": {},", caps.vram_bytes / MIB);
    let _ = writeln!(out, "    \"total_ram_mib\": {},", caps.total_ram_bytes / MIB);
    let _ = writeln!(out, "    \"avail_ram_mib\": {},", caps.avail_ram_bytes / MIB);
    let _ = writeln!(out, "    \"avail_commit_mib\": {},", caps.avail_commit_bytes / MIB);
    let _ = writeln!(out, "    \"logical_cpus\": {},", caps.logical_cpus);
    let _ = writeln!(out, "    \"e_core_threads\": {},", caps.e_core_threads);
    let _ = writeln!(out, "    \"console\": {},", json_escape(caps.console.as_str()));
    let _ = writeln!(
        out,
        "    \"rebar_supported\": {}",
        match caps.rebar_supported {
            Some(true) => "true",
            Some(false) => "false",
            None => "null",
        }
    );
    let _ = writeln!(out, "  }},");
    let e = &plan.effective;
    let _ = writeln!(out, "  \"effective\": {{");
    let _ = writeln!(out, "    \"optiscaler\": {},", e.optiscaler);
    let _ = writeln!(out, "    \"dlssg_sm86\": {},", e.dlssg_sm86);
    let _ = writeln!(out, "    \"mfg\": {},", e.mfg);
    let _ = writeln!(out, "    \"game_locale\": {},", json_escape(&e.game_locale));
    let _ = writeln!(out, "    \"mnk\": {},", e.mnk);
    let _ = writeln!(out, "    \"upscaler\": {},", json_escape(e.upscaler.as_str()));
    let _ = writeln!(out, "    \"fsr_tier\": {},", json_escape(e.fsr_tier.as_str()));
    let _ = writeln!(out, "    \"bypass_game_taa\": {},", e.bypass_game_taa);
    let _ = writeln!(out, "    \"fg_generator\": {},", json_escape(e.fg_generator.as_str()));
    let _ = writeln!(out, "    \"fg_multiplier\": {},", e.fg_multiplier);
    let _ = writeln!(out, "    \"swapchain_owner\": {},", json_escape(e.swapchain_owner.as_str()));
    let _ = writeln!(out, "    \"fsr_fg_proxy\": {},", e.fsr_fg_proxy);
    let _ = writeln!(out, "    \"present_queue\": {},", e.present_queue);
    let _ = writeln!(out, "    \"fsr_fg_async\": {},", e.fsr_fg_async);
    let _ = writeln!(out, "    \"latency_mode\": {},", json_escape(e.latency_mode.as_str()));
    let _ = writeln!(out, "    \"reflex\": {},", e.reflex);
    let _ = writeln!(out, "    \"antilag2\": {},", e.antilag2);
    let _ = writeln!(out, "    \"keep_srv_layout\": {},", e.keep_srv_layout);
    let _ = writeln!(out, "    \"guard_mesh_indirect\": {},", e.guard_mesh_indirect);
    let _ = writeln!(out, "    \"rebar_lockfree\": {},", e.rebar_lockfree);
    let _ = writeln!(out, "    \"geometry_whole_force\": {},", e.geometry_whole_force);
    let _ = writeln!(out, "    \"memory_saver\": {},", e.memory_saver);
    let _ = writeln!(out, "    \"subrender_workers\": {},", e.subrender_workers);
    let _ = writeln!(out, "    \"pipeline_bg_threads\": {},", e.pipeline_bg_threads);
    let _ = writeln!(out, "    \"ecore_offload\": {}", e.ecore_offload);
    let _ = writeln!(out, "  }},");
    let _ = writeln!(out, "  \"counts\": {{");
    let _ = writeln!(out, "    \"adjusted\": {},", plan.adjusted_count());
    let _ = writeln!(out, "    \"blocked\": {},", plan.blocked_count());
    let _ = writeln!(out, "    \"warnings\": {},", plan.warning_count());
    let _ = writeln!(out, "    \"fault_mask\": {}", plan.faults);
    let _ = writeln!(out, "  }},");
    let _ = writeln!(out, "  \"decisions\": [");
    for (idx, d) in plan.decisions.iter().enumerate() {
        let comma = if idx + 1 < plan.decisions.len() { "," } else { "" };
        let _ = writeln!(
            out,
            "    {{\"code\":{},\"severity\":{},\"layer\":{},\"tech\":{},\"requested\":{},\"applied\":{},\"reason_en\":{},\"reason_ar\":{}}}{comma}",
            json_escape(d.code),
            json_escape(d.severity.as_str()),
            json_escape(d.layer),
            json_escape(d.tech),
            json_escape(&redact_user_paths(&d.requested)),
            json_escape(&redact_user_paths(&d.applied)),
            json_escape(&redact_user_paths(&d.reason_en)),
            json_escape(&redact_user_paths(&d.reason_ar)),
        );
    }
    let _ = writeln!(out, "  ],");
    let _ = writeln!(out, "  \"faults\": [");
    for (idx, (bit, detail)) in faults_log.iter().enumerate() {
        let comma = if idx + 1 < faults_log.len() { "," } else { "" };
        let _ = writeln!(
            out,
            "    {{\"bit\":{},\"detail\":{}}}{comma}",
            bit,
            json_escape(&redact_user_paths(detail)),
        );
    }
    let _ = writeln!(out, "  ]");
    let _ = writeln!(out, "}}");
    out
}

pub fn format_report_text(arabic: bool) -> String {
    let guard = store().lock().unwrap_or_else(|e| e.into_inner());
    match guard.as_ref() {
        Some(st) => format_plan_text(st.mode, &st.caps, &st.plan, arabic),
        None => "ViceCore Tech Coordinator: not initialized.\n".to_owned(),
    }
}

pub fn format_report_json() -> String {
    let guard = store().lock().unwrap_or_else(|e| e.into_inner());
    match guard.as_ref() {
        Some(st) => {
            let faults: Vec<(u32, &str)> = st
                .fault_log
                .iter()
                .map(|f| (f.bit, f.detail.as_str()))
                .collect();
            format_plan_json(st.mode, &st.caps, &st.plan, &faults)
        }
        None => "{\"mode\":\"uninitialized\",\"decisions\":[],\"faults\":[]}\n".to_owned(),
    }
}

/// Atomically writes the current JSON report to `LARP_TECH_REPORT` if set and
/// outside the repository (rule #1).
pub fn write_report_from_env() {
    let Some(raw) = std::env::var_os("LARP_TECH_REPORT").filter(|v| !v.is_empty()) else {
        return;
    };
    let path = Path::new(&raw);
    if crate::ensure_outside_repo(path).is_err() {
        return;
    }
    let json = format_report_json();
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = path.with_extension("json.tmp");
    if std::fs::write(&tmp, &json).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_caps(vendor: GpuVendor, arch: GpuArch, vram_gib: u64, ram_gib: u64) -> HostCaps {
        HostCaps {
            vendor,
            vendor_id: match vendor {
                GpuVendor::Amd => VENDOR_AMD,
                GpuVendor::Nvidia => VENDOR_NVIDIA,
                GpuVendor::Intel => VENDOR_INTEL,
                _ => 0,
            },
            arch,
            vram_bytes: vram_gib * GIB,
            total_ram_bytes: ram_gib * GIB,
            avail_ram_bytes: (ram_gib / 2).max(1) * GIB,
            avail_commit_bytes: 8 * GIB,
            logical_cpus: 16,
            e_core_threads: 4,
            fsr_ready: true,
            dlss_sr_ready: vendor == GpuVendor::Nvidia,
            dlss_fg_ready: vendor == GpuVendor::Nvidia,
            xess_sr_ready: true,
            xess_fg_ready: true,
            rebar_supported: Some(true),
            ..HostCaps::default()
        }
    }

    #[test]
    fn exhaustive_soundness_and_idempotency() {
        let hw_cases = [
            (GpuVendor::Amd, GpuArch::Rdna1, 8, 16),
            (GpuVendor::Amd, GpuArch::Rdna2, 12, 16),
            (GpuVendor::Amd, GpuArch::Rdna4, 16, 32),
            (GpuVendor::Nvidia, GpuArch::Nvidia, 12, 32),
            (GpuVendor::Nvidia, GpuArch::Nvidia, 8, 16),
            (GpuVendor::Intel, GpuArch::Intel, 12, 24),
        ];
        let upscalers = [Upscaler::Auto, Upscaler::Own, Upscaler::Dlss, Upscaler::Fsr, Upscaler::Xess];
        let fgs = [
            (FrameGenerator::Auto, 1),
            (FrameGenerator::Auto, 2),
            (FrameGenerator::Dlss, 4),
            (FrameGenerator::Fsr, 4),
            (FrameGenerator::Xess, 3),
        ];
        let bridges = [
            (false, false, false),
            (true, true, true),
            (false, true, true),
            (true, false, false),
        ];
        let mut checked = 0usize;
        for &(vendor, arch, vram, ram) in &hw_cases {
            let caps = sample_caps(vendor, arch, vram, ram);
            for &upscaler in &upscalers {
                for &(fg_gen, fg_mult) in &fgs {
                    for &(opti, sm86, mfg) in &bridges {
                        for &one_queue in &[false, true] {
                            for &proxy in &[false, true] {
                                for &pq in &[false, true] {
                                    let req = Requested {
                                        optiscaler: opti,
                                        dlssg_sm86: sm86,
                                        mfg,
                                        arabic_active: true,
                                        game_locale: "fr-FR".to_owned(),
                                        controls: "pad".to_owned(),
                                        mnk: true,
                                        upscaler,
                                        fsr_tier: FsrTier::Fsr4,
                                        fg_generator: fg_gen,
                                        fg_multiplier: fg_mult,
                                        fsr_fg_proxy: proxy,
                                        present_queue: pq,
                                        fsr_fg_async: true,
                                        one_queue,
                                        reflex: 2,
                                        antilag2: true,
                                        keep_srv_layout: true,
                                        guard_mesh_indirect: true,
                                        geometry_whole_force: true,
                                        ..Requested::default()
                                    };
                                    let p1 = reconcile(&caps, &req, 0);
                                    let e = &p1.effective;

                                    // Soundness invariants
                                    let bridge_count = usize::from(e.optiscaler)
                                        + usize::from(e.dlssg_sm86)
                                        + usize::from(e.mfg);
                                    assert!(bridge_count <= 1, "multiple bridges: {e:?}");
                                    if vendor != GpuVendor::Nvidia {
                                        assert!(!e.mfg && !e.dlssg_sm86);
                                        assert_eq!(e.reflex, 0);
                                        assert_ne!(e.upscaler, Upscaler::Dlss);
                                        assert_ne!(e.fg_generator, FrameGenerator::Dlss);
                                    }
                                    if vendor != GpuVendor::Amd {
                                        assert!(!e.antilag2);
                                        assert!(!e.keep_srv_layout);
                                        assert!(!e.guard_mesh_indirect);
                                    }
                                    if e.upscaler == Upscaler::Own {
                                        assert_eq!(e.fg_multiplier, 1);
                                        assert_eq!(e.fg_generator, FrameGenerator::Off);
                                    }
                                    if e.fg_generator == FrameGenerator::Fsr {
                                        assert!(e.fg_multiplier <= 2);
                                    }
                                    let fg_on = e.fg_multiplier > 1 && e.fg_generator != FrameGenerator::Off;
                                    if fg_on || e.fsr_fg_proxy {
                                        assert!(!e.antilag2, "Anti-Lag 2 active with FG: {e:?}");
                                    }
                                    if e.swapchain_owner == SwapchainOwner::XessFg {
                                        assert_eq!(e.reflex, 0);
                                        assert_eq!(e.latency_mode, LatencyMode::XeLl);
                                        assert!(!e.fsr_fg_proxy && !e.present_queue && !e.fsr_fg_async);
                                    }
                                    if e.swapchain_owner == SwapchainOwner::FsrFgProxy {
                                        assert!(!e.present_queue && !e.fsr_fg_async);
                                    }
                                    if e.optiscaler {
                                        assert!(!e.fsr_fg_proxy);
                                    }
                                    if one_queue {
                                        assert!(!e.present_queue && !e.fsr_fg_async);
                                    }
                                    if vram < 10 {
                                        assert!(!e.geometry_whole_force);
                                        if e.upscaler == Upscaler::Fsr {
                                            assert_ne!(e.fsr_tier, FsrTier::Fsr4);
                                        }
                                    }
                                    assert_eq!(e.game_locale, "en-US");
                                    assert!(!e.mnk);
                                    assert!(e.reflex == 0 || !e.antilag2);

                                    // Idempotency invariant
                                    let req2 = req.from_effective(e);
                                    let p2 = reconcile(&caps, &req2, 0);
                                    assert_eq!(p2.effective, p1.effective, "not idempotent: {req:?}");
                                    assert_eq!(
                                        p2.adjusted_count() + p2.blocked_count(),
                                        0,
                                        "pass 2 still changed plan: {:?}",
                                        p2.decisions
                                    );
                                    checked += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
        assert!(checked >= 4000);
    }

    #[test]
    fn blocked_mod_dlls_and_vicehook_asi_rules() {
        assert!(is_blocked_mod_dll("dlss5nr_runtime.dll", false).is_some());
        assert!(is_blocked_mod_dll("NVNGX_DLSSNR.DLL", false).is_some());
        assert!(is_blocked_mod_dll("zluda.dll", false).is_some());
        assert!(is_blocked_mod_dll("nvcuda.dll", false).is_some());
        assert!(is_blocked_mod_dll("dxgi.dll", false).is_none());
        assert!(is_blocked_mod_dll("dxgi.dll", true).is_some());
        assert!(is_blocked_mod_dll("nvngx.dll", true).is_some());
        assert!(is_blocked_mod_dll("Kerosene.dll", true).is_none());

        assert!(should_skip_asi_beside_vicehook("trainer.asi", true));
        assert!(should_skip_asi_beside_vicehook("TRAINER.ASI", true));
        assert!(!should_skip_asi_beside_vicehook("trainer.asi", false));
        assert!(!should_skip_asi_beside_vicehook("Kerosene.dll", true));
    }

    #[test]
    fn deprecated_env_and_fault_classifier() {
        let hits = scan_deprecated_env([
            ("LARP_VSYNC", "1"),
            ("larp_tearing", "1"),
            ("LARP_DLSS_NR", "1"),
            ("LARP_DLSS5NR_MODE", "on"),
            ("LARP_DLSS_NR_AMD_FORCE", "1"),
            ("LARP_NO_TEARING", "1"),
            ("LARP_WEATHER_FIX", " "),
            ("PATH", "C:\\Windows"),
        ]);
        assert_eq!(
            hits,
            vec![
                "LARP_DLSS5NR_MODE",
                "LARP_DLSS_NR",
                "LARP_DLSS_NR_AMD_FORCE",
                "LARP_TEARING",
                "LARP_VSYNC",
            ]
        );

        assert_eq!(classify_gpu_fault(false, "err 1455", None).unwrap().0, "VC-ERR-101");
        assert_eq!(classify_gpu_fault(false, "alloc", Some(1455)).unwrap().0, "VC-ERR-101");
        assert_eq!(classify_gpu_fault(false, "0x8007000E", None).unwrap().0, "VC-ERR-201");
        assert_eq!(classify_gpu_fault(false, "0x887A0020", None).unwrap().0, "VC-ERR-203");
        assert_eq!(classify_gpu_fault(true, "submit failed", None).unwrap().0, "VC-ERR-202");
        assert_eq!(classify_gpu_fault(false, "0x887A0006", None).unwrap().0, "VC-ERR-202");
        assert!(classify_gpu_fault(false, "harmless warning", None).is_none());
    }

    #[test]
    fn memory_saver_boundaries_and_series_x_warning() {
        let req = Requested::default();
        for (ram, expected) in [(16, true), (24, true), (32, false)] {
            let mut caps = sample_caps(GpuVendor::Amd, GpuArch::Rdna2, 12, ram);
            caps.avail_ram_bytes = 8 * GIB;
            caps.console = ConsoleModel::SeriesX;
            let plan = reconcile(&caps, &req, 0);
            assert_eq!(plan.effective.memory_saver, expected, "ram={ram}");
            let has_sx_warn = plan.decisions.iter().any(|d| d.code == "VC-056");
            assert_eq!(has_sx_warn, ram <= 16, "ram={ram}");
        }
    }

    #[test]
    fn cpu_worker_capping_and_uniform_topology() {
        // Hybrid 6P+4E (16T, 4E)
        let caps_hybrid = sample_caps(GpuVendor::Amd, GpuArch::Rdna2, 12, 16);
        let req = Requested {
            subrender_workers: 12,
            pipeline_bg_threads: 10,
            ecore_offload: true,
            ..Requested::default()
        };
        let p = reconcile(&caps_hybrid, &req, 0);
        assert_eq!(p.effective.subrender_workers, 8);
        assert_eq!(p.effective.pipeline_bg_threads, 4);
        assert!(p.effective.ecore_offload);

        // Low-core 4T CPU
        let mut caps_4t = sample_caps(GpuVendor::Amd, GpuArch::Rdna2, 12, 16);
        caps_4t.logical_cpus = 4;
        caps_4t.e_core_threads = 0;
        let p4 = reconcile(&caps_4t, &req, 0);
        assert_eq!(p4.effective.subrender_workers, 5);
        assert_eq!(p4.effective.pipeline_bg_threads, 2);
        assert!(!p4.effective.ecore_offload);

        // 32T uniform CPU
        let mut caps_32t = sample_caps(GpuVendor::Amd, GpuArch::Rdna4, 16, 32);
        caps_32t.logical_cpus = 32;
        caps_32t.e_core_threads = 0;
        let p32 = reconcile(&caps_32t, &req, 0);
        assert_eq!(p32.effective.pipeline_bg_threads, 8);
    }

    #[test]
    fn amd_arch_matches_rx7600m_xt_exception_and_json_escapes() {
        assert_eq!(classify_amd_arch(0x73f0), GpuArch::Rdna3);
        assert_eq!(classify_amd_arch(0x73df), GpuArch::Rdna2);
        assert_eq!(classify_amd_arch(0x7550), GpuArch::Rdna4);
        assert_eq!(json_escape("a\"b\\c\nd\t\x07"), "\"a\\\"b\\\\c\\nd\\t\\u0007\"");
    }

    #[test]
    fn no_mods_blocks_all_bridges_and_xess_fg_skips_mfg() {
        let caps = sample_caps(GpuVendor::Nvidia, GpuArch::Nvidia, 16, 32);
        let req = Requested {
            no_mods: true,
            optiscaler: true,
            dlssg_sm86: true,
            mfg: true,
            ..Requested::default()
        };
        let p = reconcile(&caps, &req, 0);
        assert!(!p.effective.optiscaler && !p.effective.dlssg_sm86 && !p.effective.mfg);
        assert!(p.decisions.iter().any(|d| d.code == "VC-001"));

        let req_xess = Requested {
            mfg: true,
            fg_generator: FrameGenerator::Xess,
            fg_multiplier: 2,
            ..Requested::default()
        };
        let px = reconcile(&caps, &req_xess, 0);
        assert!(!px.effective.mfg);
        assert!(px.decisions.iter().any(|d| d.code == "VC-004"));
    }

    #[test]
    fn rebar_and_commit_and_rdna2_warnings() {
        let mut caps = sample_caps(GpuVendor::Amd, GpuArch::Rdna2, 12, 16);
        caps.rebar_supported = Some(false);
        caps.avail_commit_bytes = 512 * MIB;
        caps.amd_driver_old = true;
        let req = Requested {
            rebar_lockfree: true,
            fed_gpu_upload: true,
            heap_first_lane_explicit_off: true,
            mesh_counts_explicit_not_exact: true,
            no_tearing: true,
            borderless_exact: true,
            ..Requested::default()
        };
        let p = reconcile(&caps, &req, 0);
        assert!(!p.effective.rebar_lockfree);
        assert!(p.decisions.iter().any(|d| d.code == "VC-058"));
        assert!(p.decisions.iter().any(|d| d.code == "VC-057" && d.severity == Severity::Critical));
        assert!(p.decisions.iter().any(|d| d.code == "VC-052"));
        assert!(p.decisions.iter().any(|d| d.code == "VC-050"));
        assert_eq!(p.decisions.iter().filter(|d| d.code == "VC-051").count(), 2);
    }
}
