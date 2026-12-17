//! Optional native FFI backend for AMD DLSS 5 Neural Rendering via
//! `RedDukeDev/dlss5-nr-amd-custom`'s MIT-licensed C API (`dlss5nr_runtime.dll`,
//! `runtime/include/dlss5nr.h`, v1.4.1 / `DLSS5NR_VERSION == 1`).
//!
//! Zero proprietary binaries are bundled or redistributed here: the user supplies
//! `dlss5nr_runtime.dll`, `nvngx_dlssnr.dll`, `zluda\`, `kernels\`, and the
//! pre-built `cache\ComputeCache` locally, plus AMD HIP SDK 7.x (`amdhip64_7.dll`).
//!
//! Supports both:
//! - **Asynchronous mode** (`LARP_DLSS5NR_ASYNC=1`, default): records capture &
//!   motion-reprojected composition into our D3D12 command list via `dlss5nr_process`
//!   and signals the graphics queue immediately after submission via `dlss5nr_present`.
//!   Keeps gameplay frame rates responsive on RDNA2 (e.g. RX 6700 XT).
//! - **Linear mode** (`LARP_DLSS5NR_ASYNC=0`): runs every frame synchronously on the
//!   graphics queue via `dlss5nr_process_queue` (zero async trailing, GPU-bound).
//!
//! Threading: `Session` is created, configured, invoked, and dropped under `nr::STATE`
//! on the presenter thread (and `dlss5nr_destroy` is only called after `nr`'s D3D12
//! fence confirms all lists touching `dlss5nr` have completed). `dlss5nr_runtime.dll`
//! itself is kept resident for the lifetime of the process, matching ZLUDA/HIP rules.

use std::ffi::{CStr, OsStr, c_char, c_int, c_void};
use std::mem::{offset_of, size_of};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::{
    ID3D12CommandQueue, ID3D12Device, ID3D12GraphicsCommandList, ID3D12Resource,
};
use windows::core::Interface;

use super::Tuning;

pub(super) const VENDOR_AMD: u32 = 0x1002;
pub(super) const STATE_NONE: i32 = -1;
pub(super) const STATE_STARTING: i32 = 0;
pub(super) const STATE_RUNNING: i32 = 1;
pub(super) const STATE_FAILED: i32 = 2;

const ENCODING_DISPLAY: i32 = 2;
const COMPOSITION_RATIO: i32 = 0;
const LOAD_WITH_ALTERED_SEARCH_PATH: u32 = 0x0000_0008;

/// Default frame age limit before an async result fades out.
/// On RDNA2 (e.g. RX 6700 XT, `gfx1031`), the 37 native `.hsaco` kernels only target
/// RDNA3/4 (`gfx11`/`gfx12`), so `dlss5nr` runs via ZLUDA's `gfx10-3-generic` cache at
/// ~0.77 evals/s (~1.3 s/eval at 960x536). A 180-frame (~3 s at 60 FPS) fade ceiling
/// keeps the motion-reprojected result continuous with zero pulsing on RDNA2 without
/// affecting fast RDNA3/4 GPUs that refresh every few frames.
const DEFAULT_MAX_AGE: i32 = 180;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
    fn GetModuleHandleW(name: *const u16) -> *mut c_void;
    fn GetModuleFileNameW(module: *mut c_void, buf: *mut u16, size: u32) -> u32;
    fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
    fn SetEnvironmentVariableW(name: *const u16, value: *const u16) -> i32;
    fn SearchPathW(
        path: *const u16,
        file: *const u16,
        ext: *const u16,
        buf_len: u32,
        buf: *mut u16,
        file_part: *mut *mut u16,
    ) -> u32;
    fn GetLastError() -> u32;
}

#[repr(C)]
pub(super) struct Dlss5NrContext {
    _private: [u8; 0],
}

type LogFn = unsafe extern "C" fn(user: *mut c_void, level: c_int, message: *const c_char);

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Dlss5NrCreateInfo {
    pub struct_size: u32,
    pub device: *mut c_void,
    pub runtime_dir: *const u16,
    pub snippet_path: *const u16,
    pub data_dir: *const u16,
    pub log: Option<LogFn>,
    pub log_user: *mut c_void,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Dlss5NrSettings {
    pub struct_size: u32,
    pub enabled: i32,
    pub resolution_scale: f32,
    pub style: i32,
    pub intensity: f32,
    pub local_tone: f32,
    pub local_structure: f32,
    pub skin_structure: f32,
    pub detail_strength: f32,
    pub max_ratio: f32,
    pub max_age: i32,
    pub encoding: i32,
    pub colour_strength: f32,
    pub exposure_mode: i32,
    pub exposure: f32,
    pub composition: i32,
    pub follow_motion: i32,
    pub network_history: i32,
    pub show_tracking: i32,
    pub passes: i32,
    pub keep_local_tone: i32,
    pub blend_frames: i32,
    pub network_preset: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Dlss5NrFrame {
    pub struct_size: u32,
    pub command_list: *mut c_void,
    pub input: *mut c_void,
    pub input_state: u32,
    pub output: *mut c_void,
    pub output_state: u32,
    pub width: u32,
    pub height: u32,
    pub depth: *mut c_void,
    pub depth_state: u32,
    pub motion: *mut c_void,
    pub motion_state: u32,
    pub depth_width: u32,
    pub depth_height: u32,
    pub motion_width: u32,
    pub motion_height: u32,
    pub motion_scale_x: f32,
    pub motion_scale_y: f32,
    pub depth_inverted: i32,
    pub exposure: *mut c_void,
    pub exposure_state: u32,
    pub pre_exposure: f32,
    pub hdr: i32,
    pub reset: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Dlss5NrStatus {
    pub struct_size: u32,
    pub state: i32,
    pub message: [u8; 256],
    pub network_width: u32,
    pub network_height: u32,
    pub evaluation_ms: f32,
    pub evaluations_per_second: f32,
    pub result_age: u32,
    pub native_kernels: u32,
    pub results: u32,
    pub result_latency: u32,
}

impl Default for Dlss5NrStatus {
    fn default() -> Self {
        // SAFETY: `Dlss5NrStatus` is plain-old-data; all-zero is valid.
        let mut s: Self = unsafe { std::mem::zeroed() };
        s.struct_size = size_of::<Self>() as u32;
        s
    }
}

// Compile-time ABI checks against `runtime/include/dlss5nr.h` (v1.4.1, x86_64 MSVC).
const _: () = assert!(size_of::<Dlss5NrCreateInfo>() == 56);
const _: () = assert!(size_of::<Dlss5NrSettings>() == 92);
const _: () = assert!(size_of::<Dlss5NrFrame>() == 136);
const _: () = assert!(offset_of!(Dlss5NrFrame, exposure) == 112);
const _: () = assert!(size_of::<Dlss5NrStatus>() == 296);

type CreateFn =
    unsafe extern "C" fn(*const Dlss5NrCreateInfo, *mut *mut Dlss5NrContext) -> c_int;
type DestroyFn = unsafe extern "C" fn(*mut Dlss5NrContext);
type DefaultSettingsFn = unsafe extern "C" fn(*mut Dlss5NrSettings);
type SetSettingsFn = unsafe extern "C" fn(*mut Dlss5NrContext, *const Dlss5NrSettings);
type ProcessFn = unsafe extern "C" fn(*mut Dlss5NrContext, *const Dlss5NrFrame) -> c_int;
type ProcessQueueFn =
    unsafe extern "C" fn(*mut Dlss5NrContext, *mut c_void, *const Dlss5NrFrame) -> c_int;
type PresentFn = unsafe extern "C" fn(*mut Dlss5NrContext, *mut c_void);
type GetStatusFn = unsafe extern "C" fn(*mut Dlss5NrContext, *mut Dlss5NrStatus);
type LoaderThreadFn = unsafe extern "C" fn(*mut Dlss5NrContext) -> u32;

struct Api {
    _module: *mut c_void,
    create: CreateFn,
    destroy: DestroyFn,
    default_settings: DefaultSettingsFn,
    set_settings: SetSettingsFn,
    process: ProcessFn,
    process_queue: ProcessQueueFn,
    present: PresentFn,
    get_status: GetStatusFn,
    _loader_thread: LoaderThreadFn,
}

// SAFETY: loaded DLL function pointers remain valid for the life of the process.
unsafe impl Send for Api {}
unsafe impl Sync for Api {}

static LOADED_API: OnceLock<Result<(&'static Api, PathBuf), String>> = OnceLock::new();
static LIVE_STATE: AtomicI32 = AtomicI32::new(STATE_NONE);
static LIVE_EVALS_X10: AtomicU32 = AtomicU32::new(0);
static LIVE_RESULTS: AtomicU32 = AtomicU32::new(0);
static LIVE_ASYNC: AtomicBool = AtomicBool::new(true);
static LAST_REASON: Mutex<String> = Mutex::new(String::new());

pub(super) fn set_reason(reason: impl Into<String>) {
    if let Ok(mut g) = LAST_REASON.lock() {
        *g = reason.into();
    }
}

pub(super) fn clear_live() {
    LIVE_STATE.store(STATE_NONE, Relaxed);
    LIVE_EVALS_X10.store(0, Relaxed);
    LIVE_RESULTS.store(0, Relaxed);
}

pub(super) fn last_reason() -> String {
    LAST_REASON
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

pub(super) fn live_state() -> i32 {
    LIVE_STATE.load(Relaxed)
}

pub(super) fn live_evals_per_sec() -> f32 {
    LIVE_EVALS_X10.load(Relaxed) as f32 / 10.0
}

pub(super) fn live_results() -> u32 {
    LIVE_RESULTS.load(Relaxed)
}

pub(super) fn live_is_async() -> bool {
    LIVE_ASYNC.load(Relaxed)
}

pub(super) fn has_explicit_override() -> bool {
    std::env::var_os("LARP_DLSS5NR_DLL").is_some_and(|v| !v.is_empty())
}

fn env_bool_default(name: &str, default: bool) -> bool {
    match std::env::var(name) {
        Ok(v) => match v.trim().to_ascii_lowercase().as_str() {
            "0" | "off" | "false" | "no" => false,
            "1" | "on" | "true" | "yes" => true,
            _ => default,
        },
        Err(_) => default,
    }
}

fn env_i32_default(name: &str, default: i32, min: i32, max: i32) -> i32 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.trim().parse::<i32>().ok())
        .map_or(default, |v| v.clamp(min, max))
}

fn wide_null(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

/// Normalizes an existing path to a plain absolute Windows path without `\\?\`
/// prefix so third-party C++ DLL loaders (`LoadLibraryExW`, ZLUDA) handle it cleanly.
fn normalize_win_path(path: &Path) -> PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };
    let s = abs.to_string_lossy().replace('/', "\\");
    let stripped = s.strip_prefix(r"\\?\").unwrap_or(&s);
    PathBuf::from(stripped)
}

/// Result of checking local disk for `dlss5nr_runtime.dll`, its payload, and HIP 7.x.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Availability {
    Ready {
        dll: PathBuf,
        runtime_dir: PathBuf,
        hip_dll: Option<PathBuf>,
    },
    MissingHip {
        dll: PathBuf,
    },
    Incomplete {
        dll: PathBuf,
        missing: String,
    },
    NotInstalled,
}

impl Availability {
    pub(super) fn short_reason(&self) -> String {
        match self {
            Self::Ready { .. } => String::new(),
            Self::MissingHip { .. } => "need AMD HIP SDK 7.x".into(),
            Self::Incomplete { missing, .. } => format!("missing {missing}"),
            Self::NotInstalled => "dlss5nr runtime not installed".into(),
        }
    }
}

fn candidate_dll_paths(explicit: Option<PathBuf>, exe_dir: Option<&Path>, local_app: Option<&Path>) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(p) = explicit {
        if p.is_dir() {
            out.push(p.join("dlss5nr_runtime.dll"));
            out.push(p.join("OptiScaler").join("dlss5nr").join("dlss5nr_runtime.dll"));
            out.push(p.join("dlss5nr").join("dlss5nr_runtime.dll"));
        } else {
            out.push(p);
        }
    }
    if let Some(bin) = exe_dir {
        out.push(bin.join("dlss5nr").join("dlss5nr_runtime.dll"));
        out.push(bin.join("dlss5nr_runtime.dll"));
        if let Some(root) = bin.parent() {
            out.push(root.join("mods").join("tools").join("dlss5nr").join("dlss5nr_runtime.dll"));
            out.push(
                root.join("mods")
                    .join("tools")
                    .join("dlss5-nr-amd-custom")
                    .join("OptiScaler")
                    .join("dlss5nr")
                    .join("dlss5nr_runtime.dll"),
            );
            out.push(
                root.join("mods")
                    .join("tools")
                    .join("dlss5-nr-amd-custom")
                    .join("dlss5nr")
                    .join("dlss5nr_runtime.dll"),
            );
            out.push(
                root.join("mods")
                    .join("tools")
                    .join("optiscaler")
                    .join("OptiScaler")
                    .join("dlss5nr")
                    .join("dlss5nr_runtime.dll"),
            );
            out.push(root.join("dlss5nr").join("dlss5nr_runtime.dll"));
            out.push(root.join("OptiScaler").join("dlss5nr").join("dlss5nr_runtime.dll"));
        }
    }
    if let Some(local) = local_app {
        out.push(local.join("larp").join("dlss5nr").join("dlss5nr_runtime.dll"));
    }
    out
}

fn check_layout(runtime_dir: &Path, allow_translation: bool) -> Result<(), String> {
    const REQUIRED: &[&str] = &[
        "nvngx_dlssnr.dll",
        r"zluda\zluda_real.dll",
        r"zluda\nvcuda.dll",
        r"zluda\nvapi64.dll",
        r"zluda\nvngx.dll",
    ];
    for rel in REQUIRED {
        if !runtime_dir.join(rel).is_file() {
            return Err((*rel).to_owned());
        }
    }
    if !allow_translation {
        if !runtime_dir.join(r"kernels\kernels.txt").is_file() {
            return Err(r"kernels\kernels.txt".to_owned());
        }
        if !runtime_dir.join(r"cache\ComputeCache\zluda2.db").is_file() {
            return Err(r"cache\ComputeCache".to_owned());
        }
    }
    Ok(())
}

fn parse_ver_tuple(name: &str) -> Option<(u32, u32, u32)> {
    let mut parts = name.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next().and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
    let patch = parts.next().and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
    Some((major, minor, patch))
}

/// Looks for `amdhip64_7.dll` in already-loaded modules, beside `runtime_dir`,
/// on the Win32 search path, in `HIP_PATH`, and in `Program Files\AMD\ROCm\7.*\bin`.
fn find_hip7_dll(runtime_dir: &Path) -> Option<Option<PathBuf>> {
    let wname = wide_null(OsStr::new("amdhip64_7.dll"));
    // SAFETY: NUL-terminated UTF-16 module name.
    if !unsafe { GetModuleHandleW(wname.as_ptr()) }.is_null() {
        return Some(None);
    }
    let mut probe_files = vec![
        runtime_dir.join("amdhip64_7.dll"),
        runtime_dir.join("zluda").join("amdhip64_7.dll"),
    ];
    if let Some(hp) = std::env::var_os("HIP_PATH").filter(|v| !v.is_empty()) {
        probe_files.push(PathBuf::from(hp).join("bin").join("amdhip64_7.dll"));
    }
    if let Some(found) = probe_files.into_iter().find(|p| p.is_file()) {
        return Some(Some(normalize_win_path(&found)));
    }
    let mut buf = [0u16; 1024];
    // SAFETY: NUL-terminated UTF-16 filename and valid writable buffer.
    let n = unsafe {
        SearchPathW(
            ptr::null(),
            wname.as_ptr(),
            ptr::null(),
            buf.len() as u32,
            buf.as_mut_ptr(),
            ptr::null_mut(),
        )
    };
    if n > 0 && (n as usize) < buf.len() {
        let p = PathBuf::from(String::from_utf16_lossy(&buf[..n as usize]));
        if p.is_file() {
            return Some(Some(normalize_win_path(&p)));
        }
    }
    let pf = std::env::var_os("ProgramFiles")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
    let mut versions: Vec<((u32, u32, u32), PathBuf)> = Vec::new();
    for base in [pf.join("AMD").join("ROCm"), pf.join("AMD").join("HIP")] {
        let Ok(entries) = std::fs::read_dir(&base) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name_s) = name.to_str() else { continue };
            let Some(ver) = parse_ver_tuple(name_s) else {
                continue;
            };
            if ver.0 < 7 {
                continue;
            }
            let cand = entry.path().join("bin").join("amdhip64_7.dll");
            if cand.is_file() {
                versions.push((ver, normalize_win_path(&cand)));
            }
        }
    }
    versions.sort_by(|a, b| b.0.cmp(&a.0));
    versions.into_iter().next().map(|(_, p)| Some(p))
}

pub(super) fn probe_with(
    explicit: Option<PathBuf>,
    exe_dir: Option<&Path>,
    local_app: Option<&Path>,
    allow_translation: bool,
    hip_lookup: impl FnOnce(&Path) -> Option<Option<PathBuf>>,
) -> Availability {
    let Some(dll) = candidate_dll_paths(explicit, exe_dir, local_app)
        .into_iter()
        .find(|p| p.is_file())
    else {
        return Availability::NotInstalled;
    };
    let dll = normalize_win_path(&dll);
    let Some(runtime_dir) = dll.parent().map(Path::to_path_buf) else {
        return Availability::NotInstalled;
    };
    if let Err(missing) = check_layout(&runtime_dir, allow_translation) {
        return Availability::Incomplete { dll, missing };
    }
    match hip_lookup(&runtime_dir) {
        Some(hip_dll) => Availability::Ready {
            dll,
            runtime_dir,
            hip_dll,
        },
        None => Availability::MissingHip { dll },
    }
}

pub(super) fn probe() -> Availability {
    let explicit = std::env::var_os("LARP_DLSS5NR_DLL")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));
    let local_app = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let allow_translation = env_bool_default("DLSS5NR_ALLOW_TRANSLATION", false);
    probe_with(
        explicit,
        exe_dir.as_deref(),
        local_app.as_deref(),
        allow_translation,
        find_hip7_dll,
    )
}

fn module_path_if_loaded(base_name: &str) -> Option<PathBuf> {
    let w = wide_null(OsStr::new(base_name));
    // SAFETY: NUL-terminated UTF-16 name.
    let h = unsafe { GetModuleHandleW(w.as_ptr()) };
    if h.is_null() {
        return None;
    }
    let mut buf = [0u16; 1024];
    // SAFETY: valid handle returned by GetModuleHandleW and writable buffer.
    let n = unsafe { GetModuleFileNameW(h, buf.as_mut_ptr(), buf.len() as u32) };
    if n == 0 || (n as usize) >= buf.len() {
        return Some(PathBuf::from(base_name));
    }
    Some(PathBuf::from(String::from_utf16_lossy(&buf[..n as usize])))
}

unsafe fn load_sym<T: Copy>(module: *mut c_void, name: &CStr) -> Result<T, String> {
    // SAFETY: caller passes a valid loaded HMODULE and NUL-terminated ASCII symbol name.
    let ptr = unsafe { GetProcAddress(module, name.as_ptr()) };
    if ptr.is_null() {
        return Err(format!("missing export {}", name.to_string_lossy()));
    }
    // SAFETY: `T` is a C function pointer matching `dlss5nr.h`.
    Ok(unsafe { std::mem::transmute_copy(&ptr) })
}

fn load_api(dll: &Path) -> Result<&'static Api, String> {
    let res = LOADED_API.get_or_init(|| {
        let w = wide_null(dll.as_os_str());
        // SAFETY: absolute normalized UTF-16 path; DLL remains resident for process lifetime.
        let module = unsafe { LoadLibraryExW(w.as_ptr(), ptr::null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH) };
        if module.is_null() {
            let err = unsafe { GetLastError() };
            return Err(format!("LoadLibraryExW failed (win32 {err})"));
        }
        // SAFETY: `module` is valid; signatures match `dlss5nr.h` (v1.4.1).
        let api = unsafe {
            Api {
                _module: module,
                create: load_sym(module, c"dlss5nr_create")?,
                destroy: load_sym(module, c"dlss5nr_destroy")?,
                default_settings: load_sym(module, c"dlss5nr_default_settings")?,
                set_settings: load_sym(module, c"dlss5nr_set_settings")?,
                process: load_sym(module, c"dlss5nr_process")?,
                process_queue: load_sym(module, c"dlss5nr_process_queue")?,
                present: load_sym(module, c"dlss5nr_present")?,
                get_status: load_sym(module, c"dlss5nr_get_status")?,
                _loader_thread: load_sym(module, c"dlss5nr_loader_thread")?,
            }
        };
        let leaked: &'static Api = Box::leak(Box::new(api));
        Ok((leaked, dll.to_path_buf()))
    });
    match res {
        Ok((api, _)) => Ok(*api),
        Err(e) => Err(e.clone()),
    }
}

unsafe extern "C" fn log_callback(_user: *mut c_void, level: c_int, message: *const c_char) {
    if message.is_null() {
        return;
    }
    // SAFETY: runtime guarantees a NUL-terminated UTF-8/ASCII message for the call duration.
    let msg = unsafe { CStr::from_ptr(message) }.to_string_lossy();
    match level {
        0 => tracing::warn!(target: "dlss5nr", "{msg}"),
        1 => tracing::warn!(target: "dlss5nr", "{msg}"),
        2 => tracing::info!(target: "dlss5nr", "{msg}"),
        _ => tracing::debug!(target: "dlss5nr", "{msg}"),
    }
}

/// Applies ViceCore's live `Tuning`, working scale, and guide availability onto a
/// `Dlss5NrSettings` struct initialized by `dlss5nr_default_settings`.
pub(super) fn apply_settings(
    s: &mut Dlss5NrSettings,
    tuning: &Tuning,
    scale: f32,
    skin_protect: f32,
    has_guides: bool,
    preset: i32,
    max_age: i32,
) {
    s.struct_size = size_of::<Dlss5NrSettings>() as u32;
    s.enabled = 1;
    s.resolution_scale = scale.clamp(0.25, 1.0);
    // ViceCore: 0 Natural, 1 Photoreal, 2 Cinematic, 3 Vivid
    // dlss5nr.h: 0 default, 1 natural, 2 cinematic
    let (style, colour) = match tuning.style {
        0 => (1, 1.0),
        1 => (0, 1.0),
        2 => (2, 1.05),
        _ => (0, 1.28),
    };
    s.style = style;
    s.colour_strength = colour;
    s.intensity = tuning.intensity.clamp(0.0, 1.0);
    s.detail_strength = if tuning.intensity > 1.0 {
        tuning.intensity.clamp(0.0, 2.0)
    } else {
        1.0
    };
    s.local_structure = tuning.local_structure.clamp(0.0, 1.0);
    s.local_tone = tuning.local_tone.clamp(0.0, 1.0);
    s.skin_structure = if skin_protect <= 0.01 {
        -1.0
    } else {
        ((1.0 - skin_protect.clamp(0.0, 1.0)) * s.local_structure).clamp(0.0, 1.0)
    };
    // `nr/shader.hlsl` encode_pass already produced display-encoded sRGB [0, 1] RGBA8.
    s.encoding = ENCODING_DISPLAY;
    s.composition = COMPOSITION_RATIO;
    s.follow_motion = i32::from(has_guides);
    s.max_age = max_age.clamp(1, 240);
    s.network_preset = preset.max(0);
}

fn c_buf_to_string(buf: &[u8]) -> String {
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[..end]).trim().to_owned()
}

pub(super) struct Session {
    api: &'static Api,
    ctx: NonNull<Dlss5NrContext>,
    pub async_mode: bool,
    preset: i32,
    max_age: i32,
    last_settings: Option<Dlss5NrSettings>,
    reported_running: bool,
    reported_failed: bool,
}

// SAFETY: `Session` is owned exclusively inside `nr::STATE` and used only on the presenter thread.
unsafe impl Send for Session {}

impl Session {
    pub(super) fn open(device: &ID3D12Device) -> Result<Self, String> {
        let avail = probe();
        let (dll, runtime_dir, hip_dll) = match avail {
            Availability::Ready {
                dll,
                runtime_dir,
                hip_dll,
            } => (dll, runtime_dir, hip_dll),
            other => return Err(other.short_reason()),
        };
        // Guard against another `nvapi64.dll` / `nvngx.dll` already occupying the base name
        // (e.g. if OptiScaler was also loaded), which would prevent ZLUDA's gate from working.
        let zluda_dir = runtime_dir.join("zluda");
        for conflicting in ["nvapi64.dll", "nvngx.dll", "nvcuda.dll"] {
            if let Some(loaded) = module_path_if_loaded(conflicting) {
                let expected = zluda_dir.join(conflicting);
                if !loaded
                    .to_string_lossy()
                    .eq_ignore_ascii_case(&expected.to_string_lossy())
                {
                    tracing::warn!(
                        module = conflicting,
                        loaded = %loaded.display(),
                        expected = %expected.display(),
                        "DLSS 5 AMD runtime: conflicting module already loaded; disable OptiScaler bridge to use native dlss5nr"
                    );
                    return Err(format!("{conflicting} conflict (disable OptiScaler)"));
                }
            }
        }
        // Pre-load `amdhip64_7.dll` (and sibling `rocm_kpack.dll` / `amd_comgr*.dll` for
        // AMD TheRock `gfx103X-dgpu` local drops) so ZLUDA resolves them even when
        // launched directly without the launcher prepending `PATH`.
        if let Some(hip) = hip_dll.as_ref() {
            if let Some(hip_dir) = hip.parent() {
                if let Ok(entries) = std::fs::read_dir(hip_dir) {
                    for entry in entries.flatten() {
                        let p = entry.path();
                        let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
                            continue;
                        };
                        let low = name.to_ascii_lowercase();
                        if low == "rocm_kpack.dll"
                            || (low.starts_with("amd_comgr") && low.ends_with(".dll"))
                        {
                            let wp = wide_null(p.as_os_str());
                            // SAFETY: optional sibling runtime DLL beside `amdhip64_7.dll`.
                            let _ = unsafe {
                                LoadLibraryExW(wp.as_ptr(), ptr::null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH)
                            };
                        }
                    }
                }
            }
            let w_hip = wide_null(hip.as_os_str());
            // SAFETY: normalized absolute path to `amdhip64_7.dll`.
            let h = unsafe {
                LoadLibraryExW(w_hip.as_ptr(), ptr::null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH)
            };
            if h.is_null() {
                let err = unsafe { GetLastError() };
                tracing::warn!(path = %hip.display(), error = err, "DLSS 5 AMD runtime: failed to pre-load amdhip64_7.dll");
                return Err(format!("amdhip64_7.dll failed (win32 {err})"));
            }
            tracing::info!(path = %hip.display(), "DLSS 5 AMD runtime: loaded amdhip64_7.dll");
        }
        // `dlss5nr` v1.4.1 ships `nvapi_fg.cpp` wrapping `zluda_nvapi.dll`. Without
        // `DLSS5NR_ARCH_NEURAL=0x1B0`, `zluda_nvapi.dll` sees the wrapper's return address
        // and reports Ada (`0x190`), causing `nvngx_dlssnr.dll` 310.9.16 to fail with `0xBAD00001`.
        for var in ["DLSS5NR_ARCH_NEURAL", "ZLUDA_NVAPI_GPU_ARCH_NEURAL"] {
            if std::env::var_os(var).is_none_or(|v| v.is_empty()) {
                let wk = wide_null(OsStr::new(var));
                let wv = wide_null(OsStr::new("0x1B0"));
                // SAFETY: called before spawning the `dlss5nr` worker thread; NUL-terminated UTF-16.
                unsafe { SetEnvironmentVariableW(wk.as_ptr(), wv.as_ptr()) };
            }
        }
        let api = load_api(&dll)?;
        let w_runtime = wide_null(runtime_dir.as_os_str());
        let info = Dlss5NrCreateInfo {
            struct_size: size_of::<Dlss5NrCreateInfo>() as u32,
            device: device.as_raw(),
            runtime_dir: w_runtime.as_ptr(),
            snippet_path: ptr::null(),
            data_dir: ptr::null(),
            log: Some(log_callback),
            log_user: ptr::null_mut(),
        };
        let mut raw_ctx: *mut Dlss5NrContext = ptr::null_mut();
        // SAFETY: `info` and `raw_ctx` live for the call; `device` stays alive via AddRef inside runtime.
        let rc = unsafe { (api.create)(&info, &mut raw_ctx) };
        let Some(ctx) = NonNull::new(raw_ctx).filter(|_| rc == 0) else {
            return Err(format!("dlss5nr_create failed ({rc})"));
        };
        let async_mode = env_bool_default("LARP_DLSS5NR_ASYNC", true);
        let preset = env_i32_default("LARP_DLSS5NR_PRESET", 0, 0, 8);
        let max_age = env_i32_default("LARP_DLSS5NR_MAX_AGE", DEFAULT_MAX_AGE, 1, 240);
        LIVE_ASYNC.store(async_mode, Relaxed);
        LIVE_STATE.store(STATE_STARTING, Relaxed);
        LIVE_EVALS_X10.store(0, Relaxed);
        LIVE_RESULTS.store(0, Relaxed);
        set_reason("");
        tracing::info!(
            dll = %dll.display(),
            mode = if async_mode { "async" } else { "linear" },
            preset,
            max_age,
            "DLSS 5 AMD runtime: dlss5nr context created (loading neural network on worker thread)"
        );
        Ok(Self {
            api,
            ctx,
            async_mode,
            preset,
            max_age,
            last_settings: None,
            reported_running: false,
            reported_failed: false,
        })
    }

    pub(super) fn sync_settings(
        &mut self,
        tuning: &Tuning,
        scale: f32,
        skin_protect: f32,
        has_guides: bool,
    ) {
        let mut s = Dlss5NrSettings::default();
        // SAFETY: valid struct pointer.
        unsafe { (self.api.default_settings)(&mut s) };
        apply_settings(
            &mut s,
            tuning,
            scale,
            skin_protect,
            has_guides,
            self.preset,
            self.max_age,
        );
        if self.last_settings.as_ref() != Some(&s) {
            // SAFETY: valid context and initialized settings struct.
            unsafe { (self.api.set_settings)(self.ctx.as_ptr(), &s) };
            self.last_settings = Some(s);
        }
    }

    /// Records capture + motion-reprojected composition (async mode) into `list`.
    /// Returns `true` on success (`0`).
    #[allow(clippy::too_many_arguments)]
    pub(super) unsafe fn process(
        &self,
        list: &ID3D12GraphicsCommandList,
        input: &ID3D12Resource,
        input_state: u32,
        output: &ID3D12Resource,
        output_state: u32,
        size: [u32; 2],
        guides: Option<(&crate::dlssfg::NrInputs, [u32; 2], [u32; 2], f32, f32, u32)>,
        reset: bool,
    ) -> i32 {
        let frame = build_frame(
            list.as_raw(),
            input,
            input_state,
            output,
            output_state,
            size,
            guides,
            reset,
        );
        // SAFETY: caller ensures `list` is open and all resources stay alive in the declared states.
        unsafe { (self.api.process)(self.ctx.as_ptr(), &frame) }
    }

    /// Signals the graphics queue right after the list containing `process` was submitted.
    pub(super) unsafe fn present(&self, queue: &ID3D12CommandQueue) {
        // SAFETY: `queue` is the direct queue the command list was submitted to.
        unsafe { (self.api.present)(self.ctx.as_ptr(), queue.as_raw()) };
    }

    /// Executes one frame synchronously on `queue` (linear mode).
    #[allow(clippy::too_many_arguments)]
    pub(super) unsafe fn process_queue(
        &self,
        queue: &ID3D12CommandQueue,
        input: &ID3D12Resource,
        input_state: u32,
        output: &ID3D12Resource,
        output_state: u32,
        size: [u32; 2],
        guides: Option<(&crate::dlssfg::NrInputs, [u32; 2], [u32; 2], f32, f32, u32)>,
        reset: bool,
    ) -> i32 {
        let frame = build_frame(
            ptr::null_mut(),
            input,
            input_state,
            output,
            output_state,
            size,
            guides,
            reset,
        );
        // SAFETY: caller ensures prior work on `queue` is submitted and resources stay alive.
        unsafe { (self.api.process_queue)(self.ctx.as_ptr(), queue.as_raw(), &frame) }
    }

    /// Refreshes cached atomic status and returns `Some(error_message)` once if the runtime failed.
    pub(super) fn poll_status(&mut self) -> Option<String> {
        let mut st = Dlss5NrStatus::default();
        // SAFETY: valid context and sized status struct.
        unsafe { (self.api.get_status)(self.ctx.as_ptr(), &mut st) };
        LIVE_STATE.store(st.state, Relaxed);
        let eps = if st.evaluations_per_second.is_finite() && st.evaluations_per_second >= 0.0 {
            (st.evaluations_per_second * 10.0).round() as u32
        } else {
            0
        };
        LIVE_EVALS_X10.store(eps, Relaxed);
        LIVE_RESULTS.store(st.results, Relaxed);
        if st.state == STATE_RUNNING && !self.reported_running {
            self.reported_running = true;
            tracing::info!(
                net = format_args!("{}x{}", st.network_width, st.network_height),
                native_kernels = st.native_kernels,
                mode = if self.async_mode { "async" } else { "linear" },
                "DLSS 5 AMD runtime: neural network is RUNNING"
            );
        } else if st.state == STATE_FAILED && !self.reported_failed {
            self.reported_failed = true;
            let msg = c_buf_to_string(&st.message);
            let msg = if msg.is_empty() {
                "runtime failed (see cache\\dlss5nr.log)".to_owned()
            } else {
                msg
            };
            tracing::warn!(reason = %msg, "DLSS 5 AMD runtime: failed on worker thread");
            set_reason(msg.clone());
            return Some(msg);
        }
        None
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        clear_live();
        // SAFETY: caller waits for `nr`'s fence before dropping `Session`.
        unsafe { (self.api.destroy)(self.ctx.as_ptr()) };
        tracing::info!("DLSS 5 AMD runtime: dlss5nr context destroyed");
    }
}

#[allow(clippy::too_many_arguments)]
fn build_frame(
    command_list: *mut c_void,
    input: &ID3D12Resource,
    input_state: u32,
    output: &ID3D12Resource,
    output_state: u32,
    size: [u32; 2],
    guides: Option<(&crate::dlssfg::NrInputs, [u32; 2], [u32; 2], f32, f32, u32)>,
    reset: bool,
) -> Dlss5NrFrame {
    let (depth, motion, d_state, m_state, d_sz, m_sz, msx, msy, d_inv) = match guides {
        Some((inp, d_sz, m_sz, msx, msy, state)) => (
            inp.depth.as_raw(),
            inp.vectors.as_raw(),
            state,
            state,
            d_sz,
            m_sz,
            msx,
            msy,
            i32::from(inp.depth_inverted),
        ),
        None => (ptr::null_mut(), ptr::null_mut(), 0, 0, [0, 0], [0, 0], 1.0, 1.0, 0),
    };
    Dlss5NrFrame {
        struct_size: size_of::<Dlss5NrFrame>() as u32,
        command_list,
        input: input.as_raw(),
        input_state,
        output: output.as_raw(),
        output_state,
        width: size[0],
        height: size[1],
        depth,
        depth_state: d_state,
        motion,
        motion_state: m_state,
        depth_width: d_sz[0],
        depth_height: d_sz[1],
        motion_width: m_sz[0],
        motion_height: m_sz[1],
        motion_scale_x: msx,
        motion_scale_y: msy,
        depth_inverted: d_inv,
        exposure: ptr::null_mut(),
        exposure_state: 0,
        pre_exposure: 1.0,
        hdr: 0, // proxy is already display-encoded SDR/compressed sRGB [0, 1]
        reset: i32::from(reset),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("larp_dlss5nr_{tag}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn ffi_structs_match_dlss5nr_h_v141_layout() {
        assert_eq!(size_of::<Dlss5NrCreateInfo>(), 56);
        assert_eq!(size_of::<Dlss5NrSettings>(), 92);
        assert_eq!(size_of::<Dlss5NrFrame>(), 136);
        assert_eq!(offset_of!(Dlss5NrFrame, exposure), 112);
        assert_eq!(size_of::<Dlss5NrStatus>(), 296);
        assert_eq!(Dlss5NrStatus::default().struct_size, 296);
    }

    #[test]
    fn probe_reports_not_installed_incomplete_missing_hip_and_ready() {
        let root = temp_root("probe");
        let bin = root.join("bin");
        fs::create_dir_all(&bin).unwrap();

        assert_eq!(
            probe_with(None, Some(&bin), None, false, |_| Some(None)),
            Availability::NotInstalled
        );

        let rt = root.join("mods").join("tools").join("dlss5nr");
        fs::create_dir_all(rt.join("zluda")).unwrap();
        fs::create_dir_all(rt.join("kernels")).unwrap();
        fs::create_dir_all(rt.join("cache").join("ComputeCache")).unwrap();
        let dll = rt.join("dlss5nr_runtime.dll");
        fs::write(&dll, b"stub").unwrap();

        match probe_with(None, Some(&bin), None, false, |_| Some(None)) {
            Availability::Incomplete { missing, .. } => assert_eq!(missing, "nvngx_dlssnr.dll"),
            other => panic!("expected Incomplete, got {other:?}"),
        }

        for rel in [
            "nvngx_dlssnr.dll",
            r"zluda\zluda_real.dll",
            r"zluda\nvcuda.dll",
            r"zluda\nvapi64.dll",
            r"zluda\nvngx.dll",
            r"kernels\kernels.txt",
            r"cache\ComputeCache\zluda2.db",
        ] {
            fs::write(rt.join(rel), b"x").unwrap();
        }

        assert!(matches!(
            probe_with(None, Some(&bin), None, false, |_| None),
            Availability::MissingHip { .. }
        ));
        assert!(matches!(
            probe_with(None, Some(&bin), None, false, |_| Some(Some(PathBuf::from("hip.dll")))),
            Availability::Ready { .. }
        ));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn settings_mapping_uses_display_encoding_and_clamps_ranges() {
        let tuning = Tuning {
            preset: 0,
            style: 3,
            intensity: 1.4,
            local_structure: 0.8,
            local_tone: 0.5,
            skin_structure: -0.75,
            auto_mask: true,
        };
        let mut s = Dlss5NrSettings::default();
        apply_settings(&mut s, &tuning, 0.75, 0.75, true, 2, 24);
        assert_eq!(s.struct_size, 92);
        assert_eq!(s.enabled, 1);
        assert!((s.resolution_scale - 0.75).abs() < 1e-6);
        assert_eq!(s.style, 0);
        assert!((s.colour_strength - 1.28).abs() < 1e-6);
        assert!((s.intensity - 1.0).abs() < 1e-6);
        assert!((s.detail_strength - 1.4).abs() < 1e-6);
        assert!((s.skin_structure - 0.2).abs() < 1e-6);
        assert_eq!(s.encoding, ENCODING_DISPLAY);
        assert_eq!(s.composition, COMPOSITION_RATIO);
        assert_eq!(s.follow_motion, 1);
        assert_eq!(s.network_preset, 2);
        assert_eq!(s.max_age, 24);
    }

    #[test]
    fn version_tuple_orders_rocm_seven_series_correctly() {
        assert_eq!(parse_ver_tuple("7.2"), Some((7, 2, 0)));
        assert_eq!(parse_ver_tuple("7.1.1"), Some((7, 1, 1)));
        assert_eq!(parse_ver_tuple("6.2"), Some((6, 2, 0)));
        assert!(parse_ver_tuple("7.2") > parse_ver_tuple("7.1.1"));
        assert_eq!(parse_ver_tuple("latest"), None);
    }
}
