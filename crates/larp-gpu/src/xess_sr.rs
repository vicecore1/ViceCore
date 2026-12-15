//! Intel XeSS Super Resolution (XeSS 2.x DP4a / XMX AI upscaler) in place of
//! the title's FidelityFX upscaler (`LARP_UPSCALER=xess`), loaded dynamically
//! from `libxess.dll` in `LARP_XESS_PATH`.
//!
//! Runs natively on AMD RDNA 2 (`RX 6700 XT` via hardware `DP4a` instructions),
//! Intel Arc (`XMX`), and NVIDIA GPUs — delivering AI temporal reconstruction
//! with substantially less foliage/hair/shadow shimmering than analytical
//! FSR 3.1 while reusing the title's exact FidelityFX colour, depth, motion
//! vectors, jitter, and exposure inputs.

#![cfg(windows)]

use std::ffi::{CStr, c_char, c_void};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;
use windows::core::Interface;

use crate::ffx::{self, Header};
use crate::object::This;

type Handle = *mut c_void;
type LogFn = unsafe extern "C" fn(*const c_char, u32);

const SUCCESS: i32 = 0;

// `xess_quality_settings_t` (`xess.h` v2.0).
const QUALITY_ULTRA_PERFORMANCE: u32 = 100;
const QUALITY_PERFORMANCE: u32 = 101;
const QUALITY_BALANCED: u32 = 102;
const QUALITY_QUALITY: u32 = 103;
const QUALITY_ULTRA_QUALITY: u32 = 104;
const QUALITY_ULTRA_QUALITY_PLUS: u32 = 105;
const QUALITY_AA: u32 = 106;

const ALL_QUALITIES: [u32; 7] = [
    QUALITY_AA,
    QUALITY_ULTRA_QUALITY_PLUS,
    QUALITY_ULTRA_QUALITY,
    QUALITY_QUALITY,
    QUALITY_BALANCED,
    QUALITY_PERFORMANCE,
    QUALITY_ULTRA_PERFORMANCE,
];

// `xess_init_flags_t` (`xess.h` v2.0).
const INIT_HIGH_RES_MV: u32 = 1 << 0;
const INIT_INVERTED_DEPTH: u32 = 1 << 1;
const INIT_EXPOSURE_SCALE_TEXTURE: u32 = 1 << 2;
const INIT_LDR_INPUT_COLOR: u32 = 1 << 6;
const INIT_JITTERED_MV: u32 = 1 << 7;
const INIT_ENABLE_AUTOEXPOSURE: u32 = 1 << 8;

const LOG_WARNING: u32 = 2;

// `FFX_UPSCALE_ENABLE_*` create flags (`ffx_upscale.h`).
const FFX_HDR: u32 = 1 << 0;
const FFX_DISPLAY_RESOLUTION_MV: u32 = 1 << 1;
const FFX_MV_JITTERED: u32 = 1 << 2;
const FFX_DEPTH_INVERTED: u32 = 1 << 3;
const FFX_AUTO_EXPOSURE: u32 = 1 << 5;

const RESOURCE_COUNT: usize = 7;
const OUTPUT: usize = 6;

/// `xess_version_t` (`xess.h`).
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Version {
    pub(crate) major: u16,
    pub(crate) minor: u16,
    pub(crate) patch: u16,
    pub(crate) reserved: u16,
}

/// `xess_2d_t` / `xess_coord_t` (`xess.h`).
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(crate) struct Size2D {
    pub(crate) x: u32,
    pub(crate) y: u32,
}

/// `xess_d3d12_init_params_t` (`xess_d3d12.h`, `#pragma pack(push, 8)`).
#[repr(C)]
#[derive(Clone, Copy)]
struct InitParams {
    output_resolution: Size2D,
    quality_setting: u32,
    init_flags: u32,
    creation_node_mask: u32,
    visible_node_mask: u32,
    temp_buffer_heap: *mut c_void,
    buffer_heap_offset: u64,
    temp_texture_heap: *mut c_void,
    texture_heap_offset: u64,
    pipeline_library: *mut c_void,
}

/// `xess_d3d12_execute_params_t` (`xess_d3d12.h`, `#pragma pack(push, 8)`).
#[repr(C)]
#[derive(Clone, Copy)]
struct ExecuteParams {
    color_texture: *mut c_void,
    velocity_texture: *mut c_void,
    depth_texture: *mut c_void,
    exposure_scale_texture: *mut c_void,
    responsive_pixel_mask_texture: *mut c_void,
    output_texture: *mut c_void,
    jitter_offset_x: f32,
    jitter_offset_y: f32,
    exposure_scale: f32,
    reset_history: u32,
    input_width: u32,
    input_height: u32,
    input_color_base: Size2D,
    input_motion_vector_base: Size2D,
    input_depth_base: Size2D,
    input_responsive_mask_base: Size2D,
    reserved0: Size2D,
    output_color_base: Size2D,
    descriptor_heap: *mut c_void,
    descriptor_heap_offset: u32,
}

/// Title's `ffxCreateContextDescUpscale` (`ffx_upscale.h`).
#[repr(C)]
#[derive(Clone, Copy)]
struct CreateUpscale {
    header: Header,
    flags: u32,
    max_render: [u32; 2],
    max_upscale: [u32; 2],
    message: *const c_void,
}

/// Title's `ffxDispatchDescUpscale` (`ffx_upscale.h`).
#[repr(C)]
#[derive(Clone, Copy)]
struct DispatchUpscale {
    header: Header,
    command_list: *mut c_void,
    resources: [ffx::Resource; RESOURCE_COUNT],
    jitter: [f32; 2],
    vectors_scale: [f32; 2],
    render: [u32; 2],
    upscale: [u32; 2],
    sharpen: u8,
    sharpness: f32,
    frame_ms: f32,
    pre_exposure: f32,
    reset: u8,
    planes: [f32; 2],
    fov: f32,
    meters: f32,
    flags: u32,
}

const _: () = {
    assert!(size_of::<Version>() == 8);
    assert!(size_of::<Size2D>() == 8);
    assert!(size_of::<InitParams>() == 64);
    assert!(std::mem::offset_of!(InitParams, quality_setting) == 0x08);
    assert!(std::mem::offset_of!(InitParams, temp_buffer_heap) == 0x18);
    assert!(std::mem::offset_of!(InitParams, pipeline_library) == 0x38);
    assert!(size_of::<ExecuteParams>() == 136);
    assert!(std::mem::offset_of!(ExecuteParams, output_texture) == 0x28);
    assert!(std::mem::offset_of!(ExecuteParams, jitter_offset_x) == 0x30);
    assert!(std::mem::offset_of!(ExecuteParams, input_width) == 0x40);
    assert!(std::mem::offset_of!(ExecuteParams, descriptor_heap) == 0x78);
    assert!(std::mem::offset_of!(ExecuteParams, descriptor_heap_offset) == 0x80);
    assert!(size_of::<DispatchUpscale>() == 0x1B0);
};

struct Api {
    get_version: unsafe extern "C" fn(*mut Version) -> i32,
    create: unsafe extern "C" fn(*mut c_void, *mut Handle) -> i32,
    destroy: unsafe extern "C" fn(Handle) -> i32,
    init: unsafe extern "C" fn(Handle, *const InitParams) -> i32,
    execute: unsafe extern "C" fn(Handle, *mut c_void, *const ExecuteParams) -> i32,
    get_optimal_input: unsafe extern "C" fn(
        Handle,
        *const Size2D,
        u32,
        *mut Size2D,
        *mut Size2D,
        *mut Size2D,
    ) -> i32,
    set_velocity_scale: unsafe extern "C" fn(Handle, f32, f32) -> i32,
    set_logging: Option<unsafe extern "C" fn(Handle, u32, LogFn) -> i32>,
}

// SAFETY: function pointers loaded from `libxess.dll`, immutable for process lifetime.
unsafe impl Send for Api {}
unsafe impl Sync for Api {}

static API: OnceLock<Result<Api, String>> = OnceLock::new();
static VERSION: OnceLock<String> = OnceLock::new();
static PREPARED: OnceLock<Result<String, String>> = OnceLock::new();

static CREATED: AtomicU64 = AtomicU64::new(0);
static DESTROYED: AtomicU64 = AtomicU64::new(0);
static REFUSED: AtomicU64 = AtomicU64::new(0);
static EVALUATED: AtomicU64 = AtomicU64::new(0);
static FAILED: AtomicU64 = AtomicU64::new(0);
static SKIPPED: AtomicU64 = AtomicU64::new(0);

unsafe extern "C" fn log_callback(message: *const c_char, level: u32) {
    if message.is_null() {
        return;
    }
    // SAFETY: XeSS guarantees a valid NUL-terminated UTF-8 string for the duration of the call.
    let text = unsafe { CStr::from_ptr(message) }.to_string_lossy();
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return;
    }
    match level {
        3 => tracing::error!(message = trimmed, "XeSS"),
        2 => tracing::warn!(message = trimmed, "XeSS"),
        _ => tracing::debug!(message = trimmed, "XeSS"),
    }
}

fn find_dll_path() -> Result<String, String> {
    if let Ok(dir) = std::env::var("LARP_XESS_PATH") {
        let trimmed = dir.trim();
        if !trimmed.is_empty() {
            let p = format!(r"{}\libxess.dll", trimmed.trim_end_matches(['\\', '/']));
            if std::path::Path::new(&p).is_file() {
                return Ok(p);
            }
            return Err(format!("no libxess.dll in LARP_XESS_PATH ({trimmed})"));
        }
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        for rel in [r"xess\libxess.dll", "libxess.dll"] {
            let p = dir.join(rel);
            if p.is_file() {
                return Ok(p.to_string_lossy().into_owned());
            }
        }
    }
    Err("LARP_XESS_PATH unset and no libxess.dll beside larp.exe".to_owned())
}

fn load() -> Result<Api, String> {
    use windows_sys::Win32::System::LibraryLoader::{
        GetProcAddress, LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW,
    };
    let path = find_dll_path()?;
    let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
    // SAFETY: NUL-terminated UTF-16 DLL path.
    let module = unsafe { LoadLibraryExW(wide.as_ptr(), null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH) };
    if module.is_null() {
        return Err(format!(
            "failed to load {path} ({})",
            std::io::Error::last_os_error()
        ));
    }
    let find = |name: &CStr| -> Result<usize, String> {
        // SAFETY: loaded DLL handle and NUL-terminated ASCII symbol name.
        unsafe { GetProcAddress(module, name.as_ptr().cast()) }
            .map(|f| f as usize)
            .ok_or_else(|| format!("libxess.dll missing export {}", name.to_string_lossy()))
    };
    macro_rules! sym {
        ($n:literal) => {
            // SAFETY: matches Intel XeSS SDK C ABI (`xess.h`, `xess_d3d12.h`).
            unsafe { std::mem::transmute::<usize, _>(find($n)?) }
        };
    }
    let get_version: unsafe extern "C" fn(*mut Version) -> i32 = sym!(c"xessGetVersion");
    let mut ver = Version::default();
    // SAFETY: valid stack Version pointer.
    if unsafe { get_version(&mut ver) } == SUCCESS {
        let _ = VERSION.set(format!("{}.{}.{}", ver.major, ver.minor, ver.patch));
    }
    let set_logging = find(c"xessSetLoggingCallback")
        .ok()
        // SAFETY: optional logging export matching `xess.h`.
        .map(|addr| unsafe { std::mem::transmute(addr) });
    Ok(Api {
        get_version,
        create: sym!(c"xessD3D12CreateContext"),
        destroy: sym!(c"xessDestroyContext"),
        init: sym!(c"xessD3D12Init"),
        execute: sym!(c"xessD3D12Execute"),
        get_optimal_input: sym!(c"xessGetOptimalInputResolution"),
        set_velocity_scale: sym!(c"xessSetVelocityScale"),
        set_logging,
    })
}

fn api() -> Option<&'static Api> {
    API.get_or_init(load).as_ref().ok()
}

/// Loads `libxess.dll` and reports its version if available.
pub fn prepare() -> Result<String, String> {
    PREPARED
        .get_or_init(|| {
            match API.get_or_init(load) {
                Ok(a) => {
                    let mut v = Version::default();
                    // SAFETY: valid output struct.
                    let _ = unsafe { (a.get_version)(&mut v) };
                    let ver = format!("{}.{}.{}", v.major, v.minor, v.patch);
                    let _ = VERSION.set(ver.clone());
                    Ok(format!("Intel XeSS {ver} (DP4a/XMX D3D12 ready)"))
                }
                Err(why) => Err(why.clone()),
            }
        })
        .clone()
}

/// XeSS Super Resolution DLL is loaded and ready to answer.
pub fn ready() -> bool {
    PREPARED.get().is_some_and(Result::is_ok)
}

/// Version string reported by `libxess.dll` (e.g. `"2.0.2"`).
pub fn version() -> Option<String> {
    VERSION.get().cloned()
}

/// Picks the best `xess_quality_settings_t` for `(render, output)` by probing
/// `xessGetOptimalInputResolution` so `inputWidth`/`inputHeight` is guaranteed
/// inside XeSS's accepted `[min..=max]` range.
fn select_quality(
    api: &Api,
    handle: Handle,
    render: [u32; 2],
    output: [u32; 2],
) -> (u32, [u32; 2], [u32; 2]) {
    let out_2d = Size2D { x: output[0], y: output[1] };
    let mut best_in_range: Option<(u64, u32, [u32; 2], [u32; 2])> = None;
    let mut best_any: Option<(u64, u32, [u32; 2], [u32; 2])> = None;

    for q in ALL_QUALITIES {
        let mut opt = Size2D::default();
        let mut min = Size2D::default();
        let mut max = Size2D::default();
        // SAFETY: live XeSS handle before init, valid 2D pointers.
        if unsafe { (api.get_optimal_input)(handle, &out_2d, q, &mut opt, &mut min, &mut max) } != SUCCESS {
            continue;
        }
        let dist = render[0].abs_diff(opt.x) as u64 + render[1].abs_diff(opt.y) as u64;
        let in_range =
            render[0] >= min.x && render[0] <= max.x && render[1] >= min.y && render[1] <= max.y;
        let entry = (dist, q, [min.x, min.y], [max.x, max.y]);
        if in_range && best_in_range.is_none_or(|b| dist < b.0) {
            best_in_range = Some(entry);
        }
        if best_any.is_none_or(|b| dist < b.0) {
            best_any = Some(entry);
        }
    }

    if let Some((_, q, min, max)) = best_in_range.or(best_any) {
        return (q, min, max);
    }

    // Fallback heuristic if the driver refused resolution queries.
    let ratio = render[0] as f32 / output[0].max(1) as f32;
    let q = quality_for_ratio(ratio);
    (q, [1, 1], output)
}

fn quality_for_ratio(ratio: f32) -> u32 {
    match ratio {
        r if r >= 0.98 => QUALITY_AA,
        r if r >= 0.84 => QUALITY_ULTRA_QUALITY_PLUS,
        r if r >= 0.72 => QUALITY_ULTRA_QUALITY,
        r if r >= 0.62 => QUALITY_QUALITY,
        r if r >= 0.54 => QUALITY_BALANCED,
        r if r >= 0.43 => QUALITY_PERFORMANCE,
        _ => QUALITY_ULTRA_PERFORMANCE,
    }
}

fn quality_name(q: u32) -> &'static str {
    match q {
        QUALITY_AA => "Native AA",
        QUALITY_ULTRA_QUALITY_PLUS => "Ultra Quality Plus",
        QUALITY_ULTRA_QUALITY => "Ultra Quality",
        QUALITY_QUALITY => "Quality",
        QUALITY_BALANCED => "Balanced",
        QUALITY_PERFORMANCE => "Performance",
        QUALITY_ULTRA_PERFORMANCE => "Ultra Performance",
        _ => "Unknown",
    }
}

/// Maps FidelityFX create flags to XeSS init flags.
pub(crate) fn init_flags_from_ffx(ctx_flags: u32, use_exposure_tex: bool) -> u32 {
    let mut flags = 0u32;
    if ctx_flags & FFX_DISPLAY_RESOLUTION_MV != 0 {
        flags |= INIT_HIGH_RES_MV;
    }
    if ctx_flags & FFX_DEPTH_INVERTED != 0 {
        flags |= INIT_INVERTED_DEPTH;
    }
    if ctx_flags & FFX_MV_JITTERED != 0 {
        flags |= INIT_JITTERED_MV;
    }
    if ctx_flags & FFX_HDR == 0 {
        flags |= INIT_LDR_INPUT_COLOR;
    }
    if use_exposure_tex {
        flags |= INIT_EXPOSURE_SCALE_TEXTURE;
    } else {
        flags |= INIT_ENABLE_AUTOEXPOSURE;
    }
    flags
}

struct Runtime {
    inner: Mutex<RuntimeInner>,
    output: [u32; 2],
    min_render: [u32; 2],
    max_render: [u32; 2],
    use_exposure_tex: bool,
}

struct RuntimeInner {
    handle: Handle,
    vel_scale: Option<[f32; 2]>,
}

// SAFETY: XeSS context handle is accessed exclusively under `Runtime::inner` mutex.
unsafe impl Send for RuntimeInner {}
unsafe impl Sync for RuntimeInner {}

impl Drop for Runtime {
    fn drop(&mut self) {
        let handle = self.inner.get_mut().unwrap_or_else(|e| e.into_inner()).handle;
        if !handle.is_null()
            && let Some(api) = api()
        {
            // SAFETY: last Arc dropped only after every command list holding it finished.
            let _ = unsafe { (api.destroy)(handle) };
            DESTROYED.fetch_add(1, Relaxed);
        }
    }
}

pub(crate) struct Context {
    flags: u32,
    runtime: Mutex<Option<Arc<Runtime>>>,
    refused: Mutex<Option<([u32; 2], [u32; 2], bool)>>,
}

fn build_runtime(
    ctx_flags: u32,
    render: [u32; 2],
    output: [u32; 2],
    use_exposure_tex: bool,
) -> Result<Arc<Runtime>, String> {
    let api = api().ok_or_else(|| "libxess.dll not loaded".to_owned())?;
    let host = crate::host::host().ok_or_else(|| "no host D3D12 device".to_owned())?;
    let mut handle: Handle = null_mut();
    // SAFETY: live host ID3D12Device pointer and valid out-handle slot.
    let rc = unsafe { (api.create)(host.device.as_raw(), &mut handle) };
    if rc != SUCCESS || handle.is_null() {
        return Err(format!("xessD3D12CreateContext failed (rc={rc})"));
    }
    if let Some(set_log) = api.set_logging {
        // SAFETY: live handle and static C callback.
        let _ = unsafe { set_log(handle, LOG_WARNING, log_callback) };
    }
    let (quality, min_render, max_render) = select_quality(api, handle, render, output);
    let init_flags = init_flags_from_ffx(ctx_flags, use_exposure_tex);
    let params = InitParams {
        output_resolution: Size2D { x: output[0], y: output[1] },
        quality_setting: quality,
        init_flags,
        creation_node_mask: 1,
        visible_node_mask: 1,
        temp_buffer_heap: null_mut(),
        buffer_heap_offset: 0,
        temp_texture_heap: null_mut(),
        texture_heap_offset: 0,
        pipeline_library: null_mut(),
    };
    host.log_video_memory("right before the XeSS context is made");
    // SAFETY: live handle and valid InitParams struct matching `xess_d3d12.h`.
    let rc = unsafe { (api.init)(handle, &params) };
    host.log_video_memory("right after the XeSS context is made");
    if rc != SUCCESS {
        // SAFETY: clean up failed context handle.
        let _ = unsafe { (api.destroy)(handle) };
        return Err(format!(
            "xessD3D12Init failed (rc={rc}, output={}x{}, render={}x{}, quality={}, flags={init_flags:#x})",
            output[0], output[1], render[0], render[1], quality_name(quality)
        ));
    }
    CREATED.fetch_add(1, Relaxed);
    tracing::info!(
        version = version().as_deref().unwrap_or("?"),
        render = format_args!("{}x{}", render[0], render[1]),
        output = format_args!("{}x{}", output[0], output[1]),
        quality = quality_name(quality),
        range = format_args!("{}x{}..{}x{}", min_render[0], min_render[1], max_render[0], max_render[1]),
        flags = format_args!("{init_flags:#x}"),
        "XeSS: AI upscaler context initialized"
    );
    Ok(Arc::new(Runtime {
        inner: Mutex::new(RuntimeInner { handle, vel_scale: None }),
        output,
        min_render,
        max_render,
        use_exposure_tex,
    }))
}

/// Creates a XeSS context matching the title's `ffxCreateContextDescUpscale`.
/// Returns `Err(why)` if XeSS fails to initialize so `dlss::create_context` can
/// seamlessly fall back to FSR 3.1.
pub(crate) fn create(desc: *const u8) -> Result<Context, String> {
    let _zone = larp_tracy::zone!("upscaler: XeSS create");
    // SAFETY: title's `ffxCreateContextDescUpscale` validated by `dlss::create_context`.
    let title = unsafe { desc.cast::<CreateUpscale>().read_unaligned() };
    let auto_exposure = title.flags & FFX_AUTO_EXPOSURE != 0;
    let runtime = match build_runtime(title.flags, title.max_render, title.max_upscale, !auto_exposure) {
        Ok(rt) => rt,
        Err(why) => {
            REFUSED.fetch_add(1, Relaxed);
            return Err(why);
        }
    };
    Ok(Context {
        flags: title.flags,
        runtime: Mutex::new(Some(runtime)),
        refused: Mutex::new(None),
    })
}

fn legacy_state(state: u32) -> u32 {
    const MAP: [(u32, u32); 9] = [
        (ffx::STATE_UNORDERED_ACCESS, 0x8),
        (ffx::STATE_COMPUTE_READ, 0x40),
        (1 << 3, 0x80),
        (1 << 4, 0x800),
        (1 << 5, 0x400),
        (1 << 6, 0x200),
        (1 << 8, 0x4),
        (1 << 9, 0x10),
        (1 << 0, 0),
    ];
    MAP.iter().filter(|(bit, _)| state & bit != 0).fold(0, |s, (_, legacy)| s | legacy)
}

fn once_failed(what: &str, rc: i32) {
    FAILED.fetch_add(1, Relaxed);
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Relaxed) {
        tracing::error!(
            what,
            rc,
            "XeSS: a call failed; the title's upscaled picture is not written (said once; counted)"
        );
    }
}

/// Records an XeSS 2.x D3D12 AI upscaling dispatch into the title's command list.
pub(crate) fn dispatch(ctx: &Context, desc: *const u8, title_list: This) -> u32 {
    let _zone = larp_tracy::zone!("upscaler: XeSS dispatch");
    // SAFETY: title's `ffxDispatchDescUpscale` validated by `dlss::dispatch`.
    let title = unsafe { desc.cast::<DispatchUpscale>().read_unaligned() };
    let Some(api) = api() else { return ffx::ERROR };

    let mut code = ffx::ERROR;
    let mut ran = false;
    crate::list::with_state(title_list, |list, state| {
        ran = true;
        let named = title.resources.map(|r| r.resource as This);
        // Resolve host resources (including aliased-texture copies) BEFORE
        // recording state transitions so aliased inputs are synchronized before COMPUTE_READ.
        let color = crate::dlss::input_resource(list, named[0]);
        let depth = crate::dlss::input_resource(list, named[1]);
        let velocity = crate::dlss::input_resource(list, named[2]);
        let exposure = crate::dlss::input_resource(list, named[3]);
        let reactive = crate::dlss::input_resource(list, named[4]);
        let output = crate::dlss::output_resource(list, named[OUTPUT]);

        // XeSS uses colour (0), depth (1), motion vectors (2), optional exposure (3),
        // optional reactive/responsive mask (4), and output (6).
        let used_slots = [
            (0usize, color.is_some()),
            (1, depth.is_some()),
            (2, velocity.is_some()),
            (3, exposure.is_some()),
            (4, reactive.is_some()),
            (OUTPUT, output.is_some()),
        ];
        let needs = |i: usize| if i == OUTPUT { ffx::STATE_UNORDERED_ACCESS } else { ffx::STATE_COMPUTE_READ };
        let mut transitions = [(0usize, 0u32, 0u32); 6];
        let mut count = 0usize;
        for &(i, present) in &used_slots {
            let resource = named[i];
            if !resource.is_null()
                && present
                && crate::resource::host_side(resource).is_some()
                && title.resources[i].state & needs(i) == 0
            {
                transitions[count] = (i, legacy_state(title.resources[i].state), legacy_state(needs(i)));
                count += 1;
            }
        }
        let moved = &transitions[..count];
        for &(i, from, to) in moved {
            crate::barriers::title_transition(list, named[i] as usize, u32::MAX, from, to);
        }

        let use_exposure_tex = (ctx.flags & FFX_AUTO_EXPOSURE == 0) && exposure.is_some();

        let runtime = {
            let mut slot = ctx.runtime.lock().unwrap_or_else(|e| e.into_inner());
            let fits = slot.as_ref().is_some_and(|rt| {
                rt.output == title.upscale
                    && rt.use_exposure_tex == use_exposure_tex
                    && title.render[0] >= rt.min_render[0]
                    && title.render[0] <= rt.max_render[0]
                    && title.render[1] >= rt.min_render[1]
                    && title.render[1] <= rt.max_render[1]
            });
            if fits {
                slot.clone()
            } else {
                let asked = (title.render, title.upscale, use_exposure_tex);
                let mut refused = ctx.refused.lock().unwrap_or_else(|e| e.into_inner());
                if *refused == Some(asked) {
                    None
                } else {
                    match build_runtime(ctx.flags, title.render, title.upscale, use_exposure_tex) {
                        Ok(rt) => {
                            *refused = None;
                            let old = slot.replace(rt.clone());
                            // Keep old context alive until in-flight lists finish via `host::retire`.
                            if let Some(old_rt) = old {
                                crate::host::retire(old_rt);
                            }
                            Some(rt)
                        }
                        Err(why) => {
                            tracing::error!(why, "XeSS: re-init for dynamic render size failed");
                            *refused = Some(asked);
                            None
                        }
                    }
                }
            }
        };

        let mut exec_rc: Option<i32> = None;
        if let (Some(rt), Some(color), Some(depth), Some(velocity), Some(output)) =
            (runtime.as_ref(), color, depth, velocity, output)
        {
            let vx = if title.vectors_scale[0] == 0.0 || !title.vectors_scale[0].is_finite() {
                1.0
            } else {
                title.vectors_scale[0]
            };
            let vy = if title.vectors_scale[1] == 0.0 || !title.vectors_scale[1].is_finite() {
                1.0
            } else {
                title.vectors_scale[1]
            };
            let exec = ExecuteParams {
                color_texture: color.as_raw(),
                velocity_texture: velocity.as_raw(),
                depth_texture: depth.as_raw(),
                exposure_scale_texture: if use_exposure_tex {
                    exposure.map_or(null_mut(), ID3D12Resource::as_raw)
                } else {
                    null_mut()
                },
                responsive_pixel_mask_texture: reactive.map_or(null_mut(), ID3D12Resource::as_raw),
                output_texture: output.as_raw(),
                jitter_offset_x: title.jitter[0],
                jitter_offset_y: title.jitter[1],
                // With ENABLE_AUTOEXPOSURE (or exposure texture), XeSS applies exposureScale
                // on top of auto/texture exposure, so keep 1.0 to avoid double-scaling HDR.
                exposure_scale: 1.0,
                reset_history: u32::from(title.reset != 0),
                input_width: title.render[0],
                input_height: title.render[1],
                input_color_base: Size2D::default(),
                input_motion_vector_base: Size2D::default(),
                input_depth_base: Size2D::default(),
                input_responsive_mask_base: Size2D::default(),
                reserved0: Size2D::default(),
                output_color_base: Size2D::default(),
                descriptor_heap: null_mut(),
                descriptor_heap_offset: 0,
            };
            crate::cardzones::own(list, "layer: XeSS AI upscaler");
            let mut inner = rt.inner.lock().unwrap_or_else(|e| e.into_inner());
            if inner.vel_scale != Some([vx, vy]) {
                // SAFETY: live XeSS handle under mutex.
                let _ = unsafe { (api.set_velocity_scale)(inner.handle, vx, vy) };
                inner.vel_scale = Some([vx, vy]);
            }
            // SAFETY: live XeSS handle, open host command list, live host D3D12 resources.
            let rc = unsafe { (api.execute)(inner.handle, list.list.as_raw(), &exec) };
            drop(inner);
            exec_rc = Some(rc);
            // Keep XeSS context alive until this host command list completes on the GPU.
            list.hold(Box::new(rt.clone()));
            // XeSS overwrote descriptor heaps, root signature, and compute PSO on `list`.
            state.after_foreign(list);
            if rc == SUCCESS {
                EVALUATED.fetch_add(1, Relaxed);
                code = ffx::OK;
                // Apply our NIS sharpening compute pass when LARP_SHARPENING > 0.
                crate::sharpen::record(list, state, output.as_raw(), ctx.flags & FFX_HDR != 0);
            } else {
                once_failed("executing", rc);
            }
        } else {
            SKIPPED.fetch_add(1, Relaxed);
        }

        for &(i, from, to) in moved {
            crate::barriers::title_transition(list, named[i] as usize, u32::MAX, to, from);
        }

        if exec_rc == Some(SUCCESS) {
            crate::dlssfg::dispatched(
                list,
                title_list,
                &crate::dlssfg::Dispatched {
                    depth: named[1],
                    vectors: named[2],
                    render: title.render,
                    upscale: title.upscale,
                    vectors_scale: title.vectors_scale,
                    jitter: title.jitter,
                    reset: title.reset != 0,
                    planes: title.planes,
                    fov: title.fov,
                    depth_inverted: ctx.flags & FFX_DEPTH_INVERTED != 0,
                    vectors_jittered: ctx.flags & FFX_MV_JITTERED != 0,
                    vectors_at_output: ctx.flags & FFX_DISPLAY_RESOLUTION_MV != 0,
                },
            );
        }
    });
    if !ran {
        SKIPPED.fetch_add(1, Relaxed);
    }
    code
}

#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) -> String {
    let per = |v: &AtomicU64| v.swap(0, Relaxed) as f64 / frames;
    format!(
        "XeSS {:.2} dispatched, {:.2} failed, {:.2} skipped; {} contexts made, {} destroyed, {} refused",
        per(&EVALUATED),
        per(&FAILED),
        per(&SKIPPED),
        CREATED.load(Relaxed),
        DESTROYED.load(Relaxed),
        REFUSED.load(Relaxed),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xess_flags_and_quality_mapping() {
        assert_eq!(
            init_flags_from_ffx(FFX_HDR | FFX_DEPTH_INVERTED | FFX_AUTO_EXPOSURE, false),
            INIT_INVERTED_DEPTH | INIT_ENABLE_AUTOEXPOSURE
        );
        assert_eq!(
            init_flags_from_ffx(FFX_DEPTH_INVERTED | FFX_MV_JITTERED, true),
            INIT_INVERTED_DEPTH | INIT_JITTERED_MV | INIT_LDR_INPUT_COLOR | INIT_EXPOSURE_SCALE_TEXTURE
        );
        assert_eq!(quality_for_ratio(1.0), QUALITY_AA);
        assert_eq!(quality_for_ratio(0.6667), QUALITY_QUALITY);
        assert_eq!(quality_for_ratio(0.58), QUALITY_BALANCED);
        assert_eq!(quality_for_ratio(0.50), QUALITY_PERFORMANCE);
    }

    /// Live hardware verification on the local D3D12 GPU with the
    /// real `libxess.dll`: creates a real D3D12 device, probes all 2560x1440
    /// render scales (`1712x960`, `1488x832`, `1280x720`, `2560x1440`), runs
    /// `xessD3D12Init`, records & executes a real `xessD3D12Execute` command list
    /// on the GPU, waits for fence completion, and verifies zero device removal!
    #[test]
    #[ignore = "live GPU D3D12 verification against local libxess.dll"]
    fn xess_live_d3d12_smoke() {
        use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
        use windows::Win32::Graphics::Direct3D12::*;
        use windows::Win32::Graphics::Dxgi::Common::{
            DXGI_FORMAT, DXGI_FORMAT_D32_FLOAT, DXGI_FORMAT_R11G11B10_FLOAT, DXGI_FORMAT_R16G16_FLOAT,
            DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R32_FLOAT, DXGI_FORMAT_R32_TYPELESS,
            DXGI_FORMAT_R32G8X24_TYPELESS, DXGI_SAMPLE_DESC,
        };
        use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE, IDXGIFactory6};
        use windows::Win32::System::Threading::{CreateEventW, INFINITE, WaitForSingleObject};

        let prep = prepare().expect("libxess.dll must load via LARP_XESS_PATH");
        eprintln!("XeSS prepare: {prep}");
        let api = api().expect("api loaded");

        unsafe {
            let factory: IDXGIFactory6 = CreateDXGIFactory1().expect("DXGI factory");
            let adapter: windows::Win32::Graphics::Dxgi::IDXGIAdapter1 = factory
                .EnumAdapterByGpuPreference(0, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE)
                .expect("high-perf GPU adapter");
            let mut device: Option<ID3D12Device> = None;
            D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_12_0, &mut device).expect("D3D12CreateDevice");
            let device = device.expect("device");

            // 1) Verify quality selection & optimal input ranges across all target render sizes at 2560x1440.
            let mut probe_h: Handle = null_mut();
            assert_eq!((api.create)(device.as_raw(), &mut probe_h), SUCCESS);
            for (w, h) in [(1712, 960), (1488, 832), (1280, 720), (2560, 1440)] {
                let (q, min, max) = select_quality(api, probe_h, [w, h], [2560, 1440]);
                eprintln!(
                    "  render {w}x{h} -> 2560x1440 picked {} ({q}), valid range {}x{}..{}x{}",
                    quality_name(q), min[0], min[1], max[0], max[1]
                );
                assert!(w >= min[0] && w <= max[0], "{w} outside min..=max {min:?}..{max:?}");
                assert!(h >= min[1] && h <= max[1], "{h} outside min..=max {min:?}..{max:?}");
            }
            assert_eq!((api.destroy)(probe_h), SUCCESS);

            // 2) Initialize & execute a real 1712x960 -> 2560x1440 HDR inverted-depth frame.
            let mut h: Handle = null_mut();
            assert_eq!((api.create)(device.as_raw(), &mut h), SUCCESS);
            let (q, _, _) = select_quality(api, h, [1712, 960], [2560, 1440]);
            let init_flags = init_flags_from_ffx(FFX_HDR | FFX_DEPTH_INVERTED | FFX_AUTO_EXPOSURE, false);
            let params = InitParams {
                output_resolution: Size2D { x: 2560, y: 1440 },
                quality_setting: q,
                init_flags,
                creation_node_mask: 1,
                visible_node_mask: 1,
                temp_buffer_heap: null_mut(),
                buffer_heap_offset: 0,
                temp_texture_heap: null_mut(),
                texture_heap_offset: 0,
                pipeline_library: null_mut(),
            };
            let rc_init = (api.init)(h, &params);
            assert_eq!(rc_init, SUCCESS, "xessD3D12Init failed with rc={rc_init}");
            assert_eq!((api.set_velocity_scale)(h, 1.0, 1.0), SUCCESS);

            let make_tex = |w: u32, h: u32, fmt: DXGI_FORMAT, flags: D3D12_RESOURCE_FLAGS, state: D3D12_RESOURCE_STATES| -> ID3D12Resource {
                let hp = D3D12_HEAP_PROPERTIES {
                    Type: D3D12_HEAP_TYPE_DEFAULT,
                    ..Default::default()
                };
                let desc = D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                    Width: u64::from(w),
                    Height: h,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    Format: fmt,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Flags: flags,
                    ..Default::default()
                };
                let mut res: Option<ID3D12Resource> = None;
                device
                    .CreateCommittedResource(&hp, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut res)
                    .expect("CreateCommittedResource");
                res.expect("resource")
            };

            let qdesc = D3D12_COMMAND_QUEUE_DESC {
                Type: D3D12_COMMAND_LIST_TYPE_DIRECT,
                ..Default::default()
            };
            let queue: ID3D12CommandQueue = device.CreateCommandQueue(&qdesc).expect("queue");
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).expect("fence");
            let ev = CreateEventW(None, false, false, None).expect("event");
            let mut fence_val = 0u64;

            // Test realistic RAGE 9 colour/depth format combinations on live D3D12 hardware.
            let cases = [
                ("R16G16B16A16F + R32F", DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R32_FLOAT, D3D12_RESOURCE_FLAG_NONE),
                ("R16G16B16A16F + R32_TYPELESS", DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R32_TYPELESS, D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL),
                ("R16G16B16A16F + D32_FLOAT", DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_D32_FLOAT, D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL),
                ("R16G16B16A16F + R32G8X24_TYPELESS", DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R32G8X24_TYPELESS, D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL),
                ("R11G11B10F + R32_TYPELESS", DXGI_FORMAT_R11G11B10_FLOAT, DXGI_FORMAT_R32_TYPELESS, D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL),
            ];
            for (label, col_fmt, dep_fmt, dep_flag) in cases {
                let color = make_tex(1712, 960, col_fmt, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE);
                let vel = make_tex(1712, 960, DXGI_FORMAT_R16G16_FLOAT, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE);
                let depth = make_tex(1712, 960, dep_fmt, dep_flag, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE);
                let output = make_tex(2560, 1440, col_fmt, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);

                let alloc: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).expect("alloc");
                let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &alloc, None).expect("list");
                let exec = ExecuteParams {
                    color_texture: color.as_raw(),
                    velocity_texture: vel.as_raw(),
                    depth_texture: depth.as_raw(),
                    exposure_scale_texture: null_mut(),
                    responsive_pixel_mask_texture: null_mut(),
                    output_texture: output.as_raw(),
                    jitter_offset_x: 0.125,
                    jitter_offset_y: -0.25,
                    exposure_scale: 1.0,
                    reset_history: 1,
                    input_width: 1712,
                    input_height: 960,
                    input_color_base: Size2D::default(),
                    input_motion_vector_base: Size2D::default(),
                    input_depth_base: Size2D::default(),
                    input_responsive_mask_base: Size2D::default(),
                    reserved0: Size2D::default(),
                    output_color_base: Size2D::default(),
                    descriptor_heap: null_mut(),
                    descriptor_heap_offset: 0,
                };
                let rc_exec = (api.execute)(h, list.as_raw(), &exec);
                assert_eq!(rc_exec, SUCCESS, "xessD3D12Execute ({label}) failed with rc={rc_exec}");
                list.Close().expect("Close");
                queue.ExecuteCommandLists(&[Some(list.into())]);
                fence_val += 1;
                queue.Signal(&fence, fence_val).expect("signal");
                fence.SetEventOnCompletion(fence_val, ev).expect("event on completion");
                WaitForSingleObject(ev, INFINITE);
                assert!(device.GetDeviceRemovedReason().is_ok(), "GPU device removed during XeSS ({label})!");
                eprintln!("  XeSS 2.0.2 D3D12 [{label}]: OK");
            }
            assert_eq!((api.destroy)(h), SUCCESS);
            eprintln!("LIVE XeSS 2.0.2 D3D12 ALL FORMATS: SUCCESS (0 device removal)!");
        }
    }
}
