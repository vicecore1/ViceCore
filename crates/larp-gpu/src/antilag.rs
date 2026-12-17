//! AMD Radeon Anti-Lag 2 (the F10 menu's option, or `LARP_ANTILAG2=1`; off
//! by default): asks the AMD driver (`amdxc64.dll`,
//! `AmdExtD3DCreateInterface`) to pace each frame's game tick right before
//! the title reads input.
//!
//! Ported from `eikkapine/jaxe` snapshot `amd` `09023980`, via RedHex
//! `9ef8e0d3`.
//!
//! The SDK asks for its `Update` immediately before the application reads
//! the frame's input, which for this title is the start of a game tick on
//! its update thread (`apps/larp` `hooks::ingame_ticking`, before
//! `reflex::tick_begin`). The submit thread runs the frame a tick or two
//! after the update that read the input, so a call there would pace the
//! wrong frame; the update thread is where Reflex sleeps for the same
//! reason ([`crate::reflex`]). Outside the game (menus, the loading screen)
//! no tick runs and the driver is not called: the last state it was given
//! stands until the next tick.
//!
//! The SDK's state (mode and optional `maxFPS`) is given only when either
//! changes; a null update on every tick inserts the latency-reducing delay
//! (`larpcity/larp#5248`). `maxFPS` follows larp's frame-rate cap
//! (`LARP_FRAME_RATE`, else the settings' `frame_rate`), not the display
//! refresh: 0 (uncapped) gives 0, which disables the frame-rate limiter.
//!
//! - Off by default: nothing is looked for, loaded or called until the
//!   option is asked for ([`set`], from the settings at start or from the
//!   menu while the title runs). The ask reaches the driver at the next
//!   game tick; turning it off gives the driver `MODE_OFF` at that tick,
//!   once, and then nothing more (the interface stays, unused).
//! - Automatically off while frame generation runs (Anti-Lag 2 and
//!   generated frames both pace the queue): the driver is told off once as
//!   soon as [`crate::dlssfg`] or Streamline's DLSS-G generates, and on
//!   again once it stops.
//! - A silent no-op, logged once, when the AMD driver extension is
//!   unavailable: a card of another make (`amdxc64.dll` not loaded) or a
//!   driver that does not export `AmdExtD3DCreateInterface`/refuses the
//!   interface. The tick path then costs one atomically-loaded flag.
//!
//! Windows only; on other targets the module is empty (the caller is the
//! Windows-only title hook in `apps/larp`).

#![cfg(windows)]

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};

use windows::core::{GUID, HRESULT, Interface};

/// `IAmdExtAntiLagApi` (`44085fbe-e839-40c5-bf38-0ebc5ab4d0a6`).
const IID_ANTI_LAG: GUID = GUID::from_u128(0x44085fbe_e839_40c5_bf38_0ebc5ab4d0a6);

/// SDK `APIData_v1`: 32 bytes. `max_fps` is the SDK's optional frame-rate
/// limiter; 0 disables it. It is the application's maximum target rate, not
/// the rate a frame happened to take.
#[repr(C)]
struct ApiDataV1 {
    size: u32,
    version: u32,
    /// [`MODE_ON`] or [`MODE_OFF`].
    mode: u32,
    control: *const u8,
    control_len: u32,
    max_fps: u32,
}
const _: () = assert!(std::mem::size_of::<ApiDataV1>() == 32);

/// The SDK's modes (`ffx_antilag2_dx12.h`: 0 quiet, 1 on, 2 off).
const MODE_ON: u32 = 1;
const MODE_OFF: u32 = 2;

impl ApiDataV1 {
    fn mode(mode: u32, max_fps: u32) -> ApiDataV1 {
        ApiDataV1 {
            size: 32,
            version: 1,
            mode,
            control: std::ptr::null(),
            control_len: 0,
            max_fps,
        }
    }
}

/// `IUnknown` + `Update`.
#[repr(C)]
struct Vtbl {
    _query: usize,
    _add_ref: usize,
    release: unsafe extern "system" fn(this: *mut c_void) -> u32,
    update: unsafe extern "system" fn(this: *mut c_void, data: *mut c_void) -> HRESULT,
}

struct Api(*mut c_void);
// SAFETY: driver interface is invoked serially at tick_start(), matching SDK rules.
unsafe impl Send for Api {}
// SAFETY: shared through the OnceLock; every call on it (`update`) is made
// with GIVING held, so no two overlap.
unsafe impl Sync for Api {}

impl Api {
    /// The SDK's state update: the mode and the application's maximum
    /// frame rate. Called only when either changes, as the SDK asks.
    fn update_state(&self, mode: u32, max_fps: u32) -> HRESULT {
        let mut data = ApiDataV1::mode(mode, max_fps);
        self.update_raw((&raw mut data).cast())
    }

    /// The SDK's per-frame marker: a null state inserts the latency-reducing
    /// delay at this point in the game tick (`larpcity/larp#5248`).
    fn insert_delay(&self) -> HRESULT {
        self.update_raw(std::ptr::null_mut())
    }

    /// Raw SDK `Update` pointer (`APIData_v1`, `APIData_v2`, or null for per-frame delay).
    fn update_raw(&self, data: *mut c_void) -> HRESULT {
        // SAFETY: live interface returned by AmdExtD3DCreateInterface; first word is its vtable;
        // `data` lives through the call (or is null for per-frame delay insertion).
        unsafe {
            let vtbl = *(self.0 as *const *const Vtbl);
            ((*vtbl).update)(self.0, data)
        }
    }
}

impl Drop for Api {
    fn drop(&mut self) {
        // SAFETY: `Api` owns the one reference AmdExtD3DCreateInterface handed
        // out; releasing it once here frees an interface `create()` refused.
        unsafe {
            let vtbl = *(self.0 as *const *const Vtbl);
            ((*vtbl).release)(self.0);
        }
    }
}

/// What the layer's settings ask for: off until they give a value (the
/// file, `LARP_ANTILAG2`, or the F10 menu, through `larp_hle::settings`).
static WANTED: AtomicBool = AtomicBool::new(false);
/// The mode last given to the driver ([`MODE_ON`] or [`MODE_OFF`]),
/// [`NONE`] before the first tick that gave one.
static GIVEN: AtomicU32 = AtomicU32::new(NONE);
/// The maximum frame rate last given with [`GIVEN`], [`NONE`] before the
/// first state update.
static GIVEN_FPS: AtomicU32 = AtomicU32::new(NONE);
/// The ask the driver was last given [`GIVEN`] for: whether the layer was
/// asked for Anti-Lag 2 at that call, which tells a change of the option
/// from one of frame generation in the log.
static ASKED: AtomicBool = AtomicBool::new(false);
/// Frames the driver paced with Anti-Lag 2 on (ticks given [`MODE_ON`]), for the F9 panel.
static PACED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// How Anti-Lag 2 stands, for the F9 panel: `None` while it is not asked for; else whether
/// the driver runs it now (off while frame generation paces the queue) and the frames it paced.
pub fn status() -> Option<(bool, u64)> {
    WANTED.load(Relaxed).then(|| (GIVEN.load(Relaxed) == MODE_ON, PACED.load(Relaxed)))
}
const NONE: u32 = u32::MAX;
/// Serializes the driver's calls (the SDK's are not to overlap).
static GIVING: Mutex<()> = Mutex::new(());

/// Asks for Anti-Lag 2 (`on`) or for it off, from any thread at any time:
/// the settings do this at start and the menu while the title runs. The
/// driver hears it at the next game tick; while off, nothing is loaded.
pub fn set(on: bool) {
    WANTED.store(on, Relaxed);
}

pub(crate) fn should_run(wanted: bool, fg_enabled: bool) -> bool {
    wanted && !fg_enabled
}

fn wanted() -> bool {
    WANTED.load(Relaxed)
}

/// Whether frame generation is active right now:
/// - Intel XeSS FG (`xefg`): its swap chain paces independently with no Anti-Lag 2 signals;
/// - Any `dlssfg` / FSR 3.1.6 / FSR 4 frame-generation mode (`generated_each() != 0`):
///   Anti-Lag 2's per-tick `Update(nullptr)` delay conflicts with active frame generation
///   pacing on AMD Adrenalin 26.x drivers (causing `DXGI_ERROR_DEVICE_HUNG 0x887A0006`
///   when Frame Generation is toggled ON live via F10 while Anti-Lag 2 is active).
///   Yielding Anti-Lag 2 whenever any frame generator is active keeps both paths crash-free.
pub(crate) fn fg_enabled_with(xefg_presents: bool, dlssfg_generated_each: u32) -> bool {
    xefg_presents || dlssfg_generated_each != 0
}

fn fg_enabled() -> bool {
    fg_enabled_with(
        crate::xefg::presents() || crate::fsrfg::proxy(),
        crate::dlssfg::generated_each(),
    )
}

/// The SDK's `APIData_v2`: 176 bytes, the frame generation signals.
#[repr(C)]
struct ApiDataV2 {
    size: u32,
    version: u32,
    flags: u32,
    frame_index: u64,
    reserved: [u64; 19],
}
const _: () = assert!(std::mem::size_of::<ApiDataV2>() == 176);

/// `APIData_v2::Flags` bits: signalFgFrameType, isInterpolatedFrame, signalEndOfFrameIdx.
const FG_FRAME_TYPE: u32 = 1 << 2;
const INTERPOLATED: u32 = 1 << 3;
const END_OF_FRAME: u32 = 1 << 5;

/// Which frame generation signals are sent (`LARP_AL2_FG`: `end` [default], `type`, `both`, `none`).
/// Default `end` (`MarkEndOfFrameRendering`) avoids driver stalls seen with `type` on Adrenalin 26.x.
fn fg_signals() -> u32 {
    static WHICH: OnceLock<u32> = OnceLock::new();
    *WHICH.get_or_init(|| match std::env::var("LARP_AL2_FG").unwrap_or_default().trim() {
        "type" => FG_FRAME_TYPE | INTERPOLATED,
        "both" => FG_FRAME_TYPE | INTERPOLATED | END_OF_FRAME,
        "none" => 0,
        _ => END_OF_FRAME,
    })
}

fn signal_fg(flags: u32) {
    if !wanted() || fg_enabled() || !larp_core::coordinator::antilag_allowed() || flags & fg_signals() == 0 {
        return;
    }
    let _one = GIVING.lock().unwrap_or_else(PoisonError::into_inner);
    if GIVEN.load(Relaxed) != MODE_ON {
        return;
    }
    if let Some(api) = api(false) {
        let mut data = ApiDataV2 { size: 176, version: 2, flags, frame_index: 0, reserved: [0; 19] };
        let _ = api.update_raw((&raw mut data).cast());
    }
}

/// Frame generation on our pacer: the title's frame has been rendered (`MarkEndOfFrameRendering`).
pub(crate) fn end_of_rendering() {
    signal_fg(END_OF_FRAME);
}

/// Frame generation on our pacer: the picture presented next is generated or real (`SetFrameGenFrameType`).
pub(crate) fn frame_type(interpolated: bool) {
    signal_fg(FG_FRAME_TYPE | if interpolated { INTERPOLATED } else { 0 });
}

/// The driver's interface, or why there is none; looked for at the first
/// tick that asks for it, and never while the option is off.
static API: OnceLock<Result<Api, String>> = OnceLock::new();

/// The driver's interface: `make` allows the first call to create it.
fn api(make: bool) -> Option<&'static Api> {
    let loaded = if make {
        API.get_or_init(|| {
            let made = crate::host::host()
                .map(|h| h.device.clone())
                .ok_or_else(|| "no host device".to_owned())
                .and_then(|device| create(&device));
            match &made {
                Ok(_) => tracing::info!("Anti-Lag 2 active"),
                Err(why) => {
                    tracing::info!("Anti-Lag 2 requested but unavailable: {why}");
                    larp_core::coordinator::record_fault(
                        larp_core::coordinator::FaultFlags::ANTILAG_REFUSED,
                        why.clone(),
                    );
                }
            }
            made
        })
    } else {
        API.get()?
    };
    loaded.as_ref().ok()
}

fn create(device: &windows::Win32::Graphics::Direct3D12::ID3D12Device) -> Result<Api, String> {
    use windows::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
    use windows::core::s;
    type Create = unsafe extern "system" fn(
        outer: *mut c_void,
        riid: *const GUID,
        out: *mut *mut c_void,
    ) -> HRESULT;
    // SAFETY: queries already-loaded AMD D3D12 user-mode driver DLL.
    let module = unsafe { GetModuleHandleA(s!("amdxc64.dll")) }
        .map_err(|_| "amdxc64.dll not loaded".to_owned())?;
    // SAFETY: resolves documented AMD extension factory export.
    let proc = unsafe { GetProcAddress(module, s!("AmdExtD3DCreateInterface")) }
        .ok_or_else(|| "driver does not export AmdExtD3DCreateInterface".to_owned())?;
    // SAFETY: matches AMD Anti-Lag 2 SDK factory signature.
    let create_fn: Create = unsafe { std::mem::transmute(proc) };
    let mut out = std::ptr::null_mut();
    // SAFETY: host D3D12 device passed as outer IUnknown; out is local stack storage.
    let hr = unsafe { create_fn(device.as_raw(), &IID_ANTI_LAG, &mut out) };
    if hr.is_err() || out.is_null() {
        return Err(format!("driver returned no IAmdExtAntiLagApi ({hr:?})"));
    }
    Ok(Api(out))
}

/// One game tick's start, on the title's update thread, before the tick
/// reads the pad: on while no frame is generated, told off once when
/// generation starts.
///
/// The SDK gives the state (mode and maximum frame rate) only when either
/// changes, and then calls `Update` with null data on every frame to insert
/// the latency-reducing delay (`larpcity/larp#5248`).
///
/// Outside the game there is no tick, so the driver is not called there;
/// the last state it was given stands. Turning the option off (the menu) is
/// given at the next tick, once, and then nothing.
pub fn tick_start() {
    let wanted = wanted();
    // Off, and the driver is not on (never told, or already told off):
    // nothing to load or take back. This is all a tick costs without the
    // option, before and after it was ever on.
    if !wanted && GIVEN.load(Relaxed) != MODE_ON {
        return;
    }
    let run = should_run(wanted, fg_enabled()) && larp_core::coordinator::antilag_allowed();
    let mode = if run { MODE_ON } else { MODE_OFF };
    // The SDK's `maxFPS` is an optional limiter, not a refresh multiplier:
    // it is the title's maximum target rate. 0 disables it.
    let max_fps = if run { crate::frame::target_fps() } else { 0 };
    let _one = GIVING.lock().unwrap_or_else(PoisonError::into_inner);
    let given = GIVEN.load(Relaxed);
    // Off, and the driver already knows (or was never told): nothing more
    // to say.
    if !run && given != MODE_ON {
        return;
    }
    let Some(api) = api(run) else {
        return;
    };
    let given_fps = GIVEN_FPS.load(Relaxed);
    let state_changed = given == NONE || given != mode || given_fps != max_fps;
    if state_changed {
        let hr = api.update_state(mode, max_fps);
        if hr.is_err() {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| {
                tracing::warn!(
                    ?hr,
                    run,
                    max_fps,
                    "Anti-Lag 2: the driver refused a state update (said once)"
                )
            });
            return;
        }
        GIVEN.store(mode, Relaxed);
        GIVEN_FPS.store(max_fps, Relaxed);
        if given != NONE && run != (given == MODE_ON) {
            if wanted != ASKED.load(Relaxed) {
                tracing::info!(on = run, "Anti-Lag 2 {}", if run { "on" } else { "off" });
            } else {
                tracing::info!(
                    on = run,
                    "Anti-Lag 2: frame generation {}",
                    if run {
                        "stopped, on again"
                    } else {
                        "started, off"
                    }
                );
            }
        }
        if run && (given == NONE || given_fps != max_fps) {
            tracing::info!(max_fps, "Anti-Lag 2: maximum frame rate");
        }
    }
    if run {
        let hr = api.insert_delay();
        if hr.is_err() {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| {
                tracing::warn!(
                    ?hr,
                    "Anti-Lag 2: the driver refused a tick's delay (said once)"
                )
            });
        } else {
            PACED.fetch_add(1, Relaxed);
        }
    }
    ASKED.store(wanted, Relaxed);
}

#[cfg(test)]
mod tests {
    use super::{fg_enabled_with, set, should_run, wanted};

    #[test]
    fn antilag2_starts_off_is_asked_and_yields_to_framegen() {
        // Off until the settings ask; asking loads nothing.
        assert!(!wanted());
        set(true);
        assert!(wanted());
        set(false);
        assert!(!wanted());

        assert!(!should_run(false, false));
        assert!(!should_run(false, true));
        assert!(should_run(true, false));
        assert!(!should_run(true, true));

        // Any active frame generator (FSR/DLSS/XeSS, proxy or native pacer) must yield Anti-Lag 2.
        assert!(!fg_enabled_with(false, 0));
        assert!(fg_enabled_with(true, 0));
        assert!(fg_enabled_with(false, 1));
        assert!(fg_enabled_with(false, 2));
        assert!(fg_enabled_with(true, 1));
    }
}
