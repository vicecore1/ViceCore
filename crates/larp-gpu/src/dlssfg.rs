//! Frame generation between the title's presented frames, by one of two
//! generators: NVIDIA's DLSS frame generation, or AMD's FSR frame
//! generation ([`crate::fsrfg`]). How many frames are generated to each of
//! the title's (none, or one, two or three: 2x to 4x) and by which
//! generator are asked for at any time ([`ask`], [`ask_generator`], from the
//! layer's settings: at the start and from its menu), within what the
//! generator offers ([`offered`]: DLSS up to three, FSR one); off until
//! asked. Unless one is named, DLSS generates where NGX offers frame
//! generation, else FSR where AMD's runtime does. Either generator works
//! with either of the layer's upscalers: both answer the title's upscaler
//! dispatch, which gives frame generation its inputs.
//!
//! DLSS's feature is NGX's frame generation, made and evaluated through the
//! same core the upscaler uses ([`crate::dlss`]); nothing of NVIDIA's is
//! linked. FSR's context is made and driven through AMD's runtime
//! ([`crate::ffx`]). Both write into the same pictures of ours, and need
//! the same three things of each of the title's frames:
//!
//! - its depth and motion vectors, which the title names in its upscaler
//!   dispatch and may write again before its present: [`dispatched`] copies
//!   them, in the title's list where the dispatch stands, into textures of
//!   ours;
//! - its camera, read from the title's viewport record at the same point
//!   (through what `apps/larp` set with [`set_camera_source`]);
//! - its final picture, which is what the title presents: [`present`].
//!
//! The title records a frame's dispatch, submits its lists and presents on
//! different threads, and it records the next frame while this one is still
//! to be presented; so what [`dispatched`] gathers waits by title list until
//! that list is submitted ([`submitted`], on the thread that also presents).
//!
//! At a present the frames between the last picture and this one are
//! generated on a list of ours and the first is shown at once; the others
//! and the title's own picture, kept in a texture of ours, are shown at
//! even steps of the title's frame time by a thread of ours ([`pacer`]).
//! The title's present call never waits for any of it.
//!
//! Where the title presents more planes than its picture (`crate::planes`:
//! its interface, of another size), frames are generated from the picture
//! alone, at its own size. The other planes are copied into textures of
//! ours at the present, since the title draws into its own again before
//! the last of the frame's pictures is shown, and every picture shown is
//! drawn over the window with those copies blended over it: the generated
//! ones carry the interface of the frame they lead up to, and no interface
//! goes through the generation.
//!
//! A count asked for is taken at the title's next present ([`switch`]),
//! the one point where nothing of ours is between two of its frames but
//! what still waits to be shown of the last, which every present catches
//! up with:
//!
//! - on: the presenting side ([`Presenting`]) is made there and the pacer
//!   started; inputs gathered before are let go, so the first frame
//!   generated to is one whose dispatch was copied after; the feature is
//!   made at the first frame with inputs;
//! - off: what waits of the last frame is caught up with, our lists are
//!   waited for, and the presenting side, the feature, our pictures and
//!   input copies are released; the title's presents go the plain way, as
//!   in a run that never had frame generation;
//! - from one count to another: the feature stays, since the count is
//!   given to it with each evaluation (`DLSSG.MultiFrameCount`), not at its
//!   making; our pictures are made again for the new count and its next
//!   evaluation starts anew;
//! - from one generator to the other: the other's feature is made at the
//!   next frame with inputs, and the one before goes once the lists that
//!   named it have run; the generation starts anew.
//!
//! A generator given up after failures ([`give_up`]) goes off at the next
//! present and stays off: a count asked of it later is not taken, and
//! [`offered`] says why; unless one is named, the other generates if it
//! can. A feature a generator refuses to make is not asked of it again
//! for the same picture, render size and flags; it steps aside meanwhile,
//! and the other does not take over.

use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::{AcqRel, Relaxed, Release}};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Once, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_COMMAND_LIST_TYPE_COMPUTE, D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_FENCE_FLAG_NONE, D3D12_HEAP_FLAG_NONE,
    D3D12_HEAP_PROPERTIES, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_TEXTURE2D,
    D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, D3D12_RESOURCE_FLAG_NONE,
    D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE,
    D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
    D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_PRESENT, D3D12_RESOURCE_STATE_RENDER_TARGET,
    D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATES, ID3D12CommandAllocator, ID3D12CommandList,
    ID3D12Fence, ID3D12GraphicsCommandList, ID3D12Resource,
};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::IDXGISwapChain3;
use windows::Win32::System::Threading::{CreateEventW, ResetEvent, SetEvent, WaitForMultipleObjects, WaitForSingleObject};
use windows::core::Interface;

use crate::dlss::{Map, Params, succeeded};
use crate::host::{Host, HostList, transition};
use crate::object::This;

/// `NVSDK_NGX_Feature_FrameGeneration`.
const NGX_FEATURE_FRAME_GENERATION: i32 = 11;

/// The most frames generated to one of the title's (a 4x rate).
const MOST_GENERATED: u32 = 3;

/// The state our input copies are in between the lists that use them.
const INPUT_REST: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;

/// The state our pictures (the kept frame and the generated ones) are in
/// between the lists that use them: the two they are shown from, a copy
/// where a picture has the window's size and nothing lies over it, a draw
/// where not.
const PICTURE_REST: D3D12_RESOURCE_STATES =
    D3D12_RESOURCE_STATES(D3D12_RESOURCE_STATE_COPY_SOURCE.0 | D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE.0);

/// The state our copies of the planes over the picture are in between the
/// lists that use them: the one they are drawn from.
const OVER_REST: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE;

/// Evaluations that fail in a row before a generator is given up for the
/// run.
const FAILURES_TO_GIVE_UP: u32 = 8;

/// The frames FSR generates to one of the title's: the one between two of
/// them (`frame-interpolation.md`).
const FSR_MOST: u32 = 1;

/// What generates the frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Generator {
    /// NVIDIA's, through NGX.
    Dlss,
    /// AMD's, through its FidelityFX runtime ([`crate::fsrfg`]).
    Fsr,
}

impl Generator {
    const BOTH: [Generator; 2] = [Generator::Dlss, Generator::Fsr];

    fn index(self) -> usize {
        self as usize
    }

    pub fn name(self) -> &'static str {
        match self {
            Generator::Dlss => "DLSS",
            Generator::Fsr => "FSR",
        }
    }
}

/// The count last given to [`ask`].
static ASKED: AtomicU32 = AtomicU32::new(0);

/// The generator last given to [`ask_generator`]: 1 DLSS, 2 FSR, 3 XeSS,
/// 0 the default.
static ASKED_GENERATOR: AtomicU32 = AtomicU32::new(0);

/// [`prepare`]'s findings by generator: the most frames it generates to one
/// of the title's, or why it is not there.
static OFFERED: [OnceLock<Result<u32, String>>; 2] = [OnceLock::new(), OnceLock::new()];

/// The versions of FSR frame generation AMD's runtime offers on the card,
/// newest first; and the one it runs for the last context made.
static FSR_VERSIONS: OnceLock<Vec<String>> = OnceLock::new();
static FSR_RUNS: Mutex<Option<String>> = Mutex::new(None);

/// Why a generator was given up for the run, once it was.
static GAVE_UP: [OnceLock<String>; 2] = [OnceLock::new(), OnceLock::new()];

/// Frame generation does without [`prepare`] only where the layer does not
/// answer the title's upscaler.
const NO_UPSCALER: &str =
    "the layer does not answer the title's upscaler, and the frame's depth and motion vectors come from its dispatch";

const NO_CAMERA_HOOK: &str = "no hook for this build (the title's viewport records): no camera";

/// `generator` can generate in this run.
fn can(generator: Generator) -> bool {
    GAVE_UP[generator.index()].get().is_none() && matches!(OFFERED[generator.index()].get(), Some(Ok(_)))
}

/// The most frames `generator` can generate to one of the title's, or why
/// it cannot in this run.
fn offered_by(generator: Generator) -> Result<u32, String> {
    if let Some(why) = GAVE_UP[generator.index()].get() {
        return Err(format!("given up for the rest of the run: {why}"));
    }
    OFFERED[generator.index()].get().cloned().unwrap_or_else(|| Err(NO_UPSCALER.to_owned()))
}

/// The generator [`ask_generator`] named; unless it named one, DLSS where it
/// can generate, else FSR where it can.
fn chosen() -> Generator {
    match ASKED_GENERATOR.load(Relaxed) {
        1 => Generator::Dlss,
        2 => Generator::Fsr,
        _ if !can(Generator::Dlss) && can(Generator::Fsr) => Generator::Fsr,
        _ => Generator::Dlss,
    }
}

/// The generator that generates when frames are asked for, and the most
/// frames it can generate to one of the title's (DLSS 1 to 3, FSR 1); or
/// why there is no frame generation in this run (no upscaler of the
/// layer's, no camera hook, an old driver, no AMD runtime, given up after
/// failures, ...).
pub fn offered() -> Result<(Generator, u32), String> {
    let generator = chosen();
    offered_by(generator).map(|most| (generator, most)).map_err(|why| {
        if ASKED_GENERATOR.load(Relaxed) == 0 {
            let fsr = offered_by(Generator::Fsr).err().unwrap_or_default();
            format!("DLSS: {why}; FSR: {fsr}")
        } else {
            format!("{}: {why}", generator.name())
        }
    })
}

/// Asks for `count` frames generated to each of the title's (0: off), from
/// any thread at any time; taken at the title's next present. What will be
/// generated: `count` within what [`offered`] says, 0 where it offers none.
pub fn ask(count: u32) -> u32 {
    ASKED.store(count.min(MOST_GENERATED), Relaxed);
    wanted().1
}

/// Asks for a generator (1 DLSS, 2 FSR, 3 XeSS; `None`: the default, DLSS
/// where it can generate, else FSR), from any thread at any time; taken at the
/// title's next present (XeSS is picked up at startup by [`crate::xefg`]).
pub fn ask_generator(which: Option<u32>) {
    ASKED_GENERATOR.store(
        match which {
            Some(n @ (1..=3)) => n,
            _ => 0,
        },
        Relaxed,
    );
}

/// Multiplier (`2..=4`) requested via `settings.ini` when `frame_generator = xess`
/// (`3`) and `frame_generation` is non-zero (`1..=3` generated frames), else `0`.
pub(crate) fn asked_xess_multiplier() -> u32 {
    if ASKED_GENERATOR.load(Relaxed) != 3 {
        return 0;
    }
    let generated = ASKED.load(Relaxed);
    if (1..=3).contains(&generated) { generated + 1 } else { 0 }
}

/// For the settings menu: how frame generation stands against what was
/// asked for, and which generator generates; empty while none is asked for.
pub fn status() -> String {
    // Intel's swap chain generates in this run (`crate::xefg`, chosen in the launcher at the start): the F10 entries
    // for frame generation wait until a run without it.
    if crate::xefg::presents() {
        return match crate::xefg::status() {
            Some((version, shown)) => {
                format!("Intel XeSS {version} {shown}x generates (chosen in the launcher); these entries count in a run without it.")
            }
            None => "Intel XeSS frame generation is on (chosen in the launcher), waiting for the upscaler's frames; these entries count in a run without it.".to_owned(),
        };
    }
    let asked = asked();
    if asked == 0 {
        return String::new();
    }
    let (generator, most) = match offered() {
        Ok(found) => found,
        Err(why) => return larp_core::i18n::format("status.not_there", &[&why]),
    };
    // The layer's upscaler, whose dispatch gives the inputs: as the title
    // was last told, without fixing what it is told first.
    if !crate::dlss::on() {
        return larp_core::i18n::text("status.fg_needs_upscaler").to_owned();
    }
    let count = asked.min(most);
    let mut said = if (running(), generated_each()) != (Some(generator), count) {
        larp_core::i18n::format("status.fg_next_present", &[&generator.name()])
    } else {
        match generator {
            Generator::Dlss => larp_core::i18n::format("status.fg_dlss_active", &[&count, &(count + 1)]),
            Generator::Fsr => larp_core::i18n::format("status.fg_fsr_active", &[&count, &(count + 1), &fsr_version()]),
        }
    };
    if asked > most {
        said.push(' ');
        said.push_str(&larp_core::i18n::format("status.fg_most", &[&(most + 1)]));
    }
    said
}

/// The version of FSR frame generation that runs: the one AMD's runtime
/// named for the last context made, else the newest it offers, which it
/// makes unless told otherwise.
fn fsr_version() -> String {
    held(&FSR_RUNS).clone().unwrap_or_else(|| {
        FSR_VERSIONS.get().and_then(|v| v.first()).map_or_else(|| "?".to_owned(), |v| format!("{v} (offered)"))
    })
}

/// For the performance panel: the version AMD's runtime named for the last
/// FSR frame generation context made, if one was.
pub(crate) fn fsr_version_made() -> Option<String> {
    held(&FSR_RUNS).clone()
}

/// What was asked for.
fn asked() -> u32 {
    ASKED.load(Relaxed)
}

/// The generator asked for, and the count asked for within what it offers.
fn wanted() -> (Generator, u32) {
    let generator = chosen();
    match OFFERED[generator.index()].get() {
        Some(Ok(most)) if can(generator) => (generator, asked().min(*most)),
        _ => (generator, 0),
    }
}

/// The frames generated to each of the title's as of its last present (0:
/// off), and the generator (its index and one; 0: off); changed only by
/// [`switch`], under the lock of [`PRESENTING`], which holds a presenting
/// side exactly while they are not 0.
static GENERATED_EACH: AtomicU32 = AtomicU32::new(0);
static RUNNING: AtomicU32 = AtomicU32::new(0);

/// The frames generated to each of the title's now (0: off).
pub fn generated_each() -> u32 {
    GENERATED_EACH.load(Relaxed)
}

/// The generator that generates now.
pub fn running() -> Option<Generator> {
    Generator::BOTH.into_iter().find(|g| g.index() as u32 + 1 == RUNNING.load(Relaxed))
}

fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// The title's camera for the frame it is drawing: its camera matrix (rows
/// right, up, back and position in the world; a point of the camera's
/// space times the matrix is the point in the world) and its projection's
/// near and far distance, vertical field of view in degrees and aspect.
#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub matrix: [[f32; 4]; 4],
    pub near: f32,
    pub far: f32,
    pub fov_degrees: f32,
    pub aspect: f32,
}

static CAMERA_SOURCE: OnceLock<fn() -> Option<Camera>> = OnceLock::new();

/// Sets what reads the title's camera on the thread that records its
/// upscaler dispatch. Without one no frame is generated.
pub fn set_camera_source(source: fn() -> Option<Camera>) {
    let _ = CAMERA_SOURCE.set(source);
}

/// Asks each generator whether it is there, and keeps the answers for
/// [`offered`]: NGX, once [`crate::dlss::prepare`] made it ready, and AMD's
/// runtime, once [`crate::ffx::prepare`] loaded it. The lines to print:
/// each generator's answer, and what frame generation starts with.
pub fn prepare() -> Vec<String> {
    let mut lines = Vec::new();
    for generator in Generator::BOTH {
        let found = OFFERED[generator.index()]
            .get_or_init(|| match generator {
                Generator::Dlss => available_dlss(),
                Generator::Fsr => available_fsr(),
            })
            .clone();
        let name = generator.name();
        lines.push(match found {
            Ok(most) => format!(
                "frame generation by {name} available: at most {most} generated to each frame of the title ({}x){}",
                most + 1,
                match generator {
                    Generator::Dlss => String::new(),
                    Generator::Fsr => format!("; versions {}", FSR_VERSIONS.get().map_or(String::new(), |v| v.join(", "))),
                }
            ),
            Err(why) => format!("frame generation by {name} not there: {why}"),
        });
    }
    let ((generator, start), asked) = (wanted(), asked());
    let name = generator.name();
    lines.push(format!(
        "frame generation {}; changed in the layer's menu, made at the first present it is on for",
        match start {
            0 => "off at the start".to_owned(),
            n if n < asked => format!("by {name} at the start, {n} generated to each frame ({}x; asked {}x)", n + 1, asked + 1),
            n => format!("by {name} at the start, {n} generated to each frame ({}x)", n + 1),
        },
    ));
    lines
}

/// The most frames NGX's feature generates to one of the title's, or why
/// it is not there.
fn available_dlss() -> Result<u32, String> {
    let ngx = crate::dlss::ngx().ok_or("NGX is not ready (DLSS's line says why)")?;
    if CAMERA_SOURCE.get().is_none() {
        return Err(NO_CAMERA_HOOK.to_owned());
    }
    let _held = crate::dlss::lock();
    let mut caps = std::ptr::null_mut();
    // SAFETY: the core's export; it writes the map's pointer.
    let result = unsafe { (ngx.capability)(&mut caps) };
    if !succeeded(result) || caps.is_null() {
        return Err(format!("NGX gave no capability parameters ({result:#x})"));
    }
    let map = Map { params: caps, layout: ngx.layout };
    let available = map.get_i32(c"FrameGeneration.Available");
    let old_driver = map.get_i32(c"FrameGeneration.NeedsUpdatedDriver");
    let init_result = map.get_i32(c"FrameGeneration.FeatureInitResult");
    let driver = (map.get_u32(c"FrameGeneration.MinDriverVersionMajor"), map.get_u32(c"FrameGeneration.MinDriverVersionMinor"));
    let most = map.get_u32(c"DLSSG.MultiFrameCountMax");
    // SAFETY: a map from the capability call, which the caller destroys.
    unsafe { (ngx.destroy)(caps) };
    if old_driver.is_some_and(|v| v != 0) {
        return Err(format!("frame generation needs a newer driver (at least {:?}.{:?})", driver.0, driver.1));
    }
    if available != Some(1) {
        return Err(format!(
            "frame generation is not available (FrameGeneration.Available {available:?}, FeatureInitResult \
             {init_result:?}; the model nvngx_dlssg.dll is looked for in the model folder LARP_DLSS_PATH)"
        ));
    }
    Ok(most.unwrap_or(1).clamp(1, MOST_GENERATED))
}

/// The most frames FSR generates to one of the title's, or why it is not
/// there: AMD's runtime, and a version of its frame generation for the card.
fn available_fsr() -> Result<u32, String> {
    crate::ffx::prepare().map_err(|why| format!("AMD's FidelityFX runtime is not there: {why}"))?;
    if CAMERA_SOURCE.get().is_none() {
        return Err(NO_CAMERA_HOOK.to_owned());
    }
    let versions: Vec<String> = crate::ffx::versions(crate::ffx::CREATE_FRAMEGENERATION).into_iter().map(|(_, name)| name).collect();
    if versions.is_empty() {
        return Err("AMD's FidelityFX runtime offers no frame generation on this card".to_owned());
    }
    let _ = FSR_VERSIONS.set(versions);
    Ok(FSR_MOST)
}

/// What the layer's answer to the title's upscaler dispatch (DLSS's or
/// FSR's) knows of the frame.
pub(crate) struct Dispatched {
    /// The title's depth and motion vector textures.
    pub depth: This,
    pub vectors: This,
    pub render: [u32; 2],
    pub upscale: [u32; 2],
    pub vectors_scale: [f32; 2],
    /// As passed to the upscaler, in render pixels.
    pub jitter: [f32; 2],
    pub reset: bool,
    /// The two plane distances of the description (the title swaps them
    /// when its depth is inverted) and its vertical field of view, radians.
    pub planes: [f32; 2],
    pub fov: f32,
    pub depth_inverted: bool,
    pub vectors_jittered: bool,
    pub vectors_at_output: bool,
}

/// Our copies of a frame's depth and motion vectors. Whoever names them in
/// a list holds a share until the list has run.
struct InputCopies {
    depth: ID3D12Resource,
    vectors: ID3D12Resource,
    /// Width, height and format of the title's two textures.
    made_for: [(u64, u32, i32); 2],
}

/// A frame's inputs, from its dispatch to its present.
struct Inputs {
    copies: Arc<InputCopies>,
    render: [u32; 2],
    /// The part of the motion vector texture the frame uses.
    vectors_size: [u32; 2],
    vectors_scale: [f32; 2],
    jitter: [f32; 2],
    reset: bool,
    planes: [f32; 2],
    fov: f32,
    depth_inverted: bool,
    vectors_jittered: bool,
    vectors_at_output: bool,
    camera: Option<Camera>,
    serial: u64,
    nr_epoch: u64,
}

static COPIES: Mutex<Option<Arc<InputCopies>>> = Mutex::new(None);

/// Inputs by the title list their dispatch was recorded into, until that
/// list is submitted; and whether there are any.
static PENDING: Mutex<Vec<(usize, Inputs)>> = Mutex::new(Vec::new());
static PENDING_ANY: AtomicBool = AtomicBool::new(false);

/// The inputs of the dispatch last submitted, until a present takes them.
static SUBMITTED: Mutex<Option<Inputs>> = Mutex::new(None);

// Since the last report.
/// By generator ([`Generator::index`]).
static GENERATED: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];
static PRESENTED: AtomicU64 = AtomicU64::new(0);
static TITLE_FRAMES: AtomicU64 = AtomicU64::new(0);
/// By generator.
static FAILED: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];
static NO_INPUTS: AtomicU64 = AtomicU64::new(0);
static NO_CAMERA: AtomicU64 = AtomicU64::new(0);
static STEPPED_ASIDE: AtomicU64 = AtomicU64::new(0);
static RESETS: AtomicU64 = AtomicU64::new(0);
static LATE: AtomicU64 = AtomicU64::new(0);
static DROPPED: AtomicU64 = AtomicU64::new(0);
static COPIED: AtomicU64 = AtomicU64::new(0);
static UNSUBMITTED: AtomicU64 = AtomicU64::new(0);
/// Since the start; by generator.
static FEATURES: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];
static COPIES_MADE: AtomicU64 = AtomicU64::new(0);

fn describe(texture: &ID3D12Resource) -> (D3D12_RESOURCE_DESC, (u64, u32, i32)) {
    // SAFETY: a live resource.
    let desc = unsafe { texture.GetDesc() };
    (desc, (desc.Width, desc.Height, desc.Format.0))
}

/// A texture of ours like `desc`, in `state`.
pub(crate) fn texture(desc: &D3D12_RESOURCE_DESC, state: D3D12_RESOURCE_STATES) -> Option<ID3D12Resource> {
    let host = crate::host::host()?;
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: plain creation of a texture.
    match unsafe { host.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, desc, state, None, &mut made) } {
        Ok(()) => made.inspect(|t| {
            crate::hostmem::committed(crate::hostmem::Pool::FrameGen, &heap, t);
            crate::residency::set_resource(&host.device, t, crate::residency::Priority::Critical);
        }),
        Err(e) => {
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Relaxed) {
                tracing::warn!(
                    error = %e,
                    width = desc.Width,
                    height = desc.Height,
                    format = desc.Format.0,
                    "frame generation: a texture of ours could not be made (said once)"
                );
            }
            None
        }
    }
}

/// Our copies for a depth and a motion vector texture of the title: the
/// ones there are if they fit, else new ones.
fn input_copies(depth: &ID3D12Resource, vectors: &ID3D12Resource) -> Option<Arc<InputCopies>> {
    let (depth_desc, depth_key) = describe(depth);
    let (vectors_desc, vectors_key) = describe(vectors);
    let mut slot = held(&COPIES);
    if let Some(copies) = slot.as_ref().filter(|c| c.made_for == [depth_key, vectors_key]) {
        return Some(copies.clone());
    }
    // As the title's, less what only its own use needs: a copy is written
    // by copies and read by the feature.
    let like = |mut desc: D3D12_RESOURCE_DESC| {
        desc.Alignment = 0;
        desc.Flags &= D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL;
        desc
    };
    let made = Arc::new(InputCopies {
        depth: texture(&like(depth_desc), INPUT_REST)?,
        vectors: texture(&like(vectors_desc), INPUT_REST)?,
        made_for: [depth_key, vectors_key],
    });
    COPIES_MADE.fetch_add(1, Relaxed);
    tracing::debug!(
        depth = format_args!("{}x{} format {}", depth_key.0, depth_key.1, depth_key.2),
        motion_vectors = format_args!("{}x{} format {}", vectors_key.0, vectors_key.1, vectors_key.2),
        "frame generation: copies of the frame's depth and motion vectors made"
    );
    *slot = Some(made.clone());
    Some(made)
}

/// The title's upscaler dispatch was answered on `list`, the host side of
/// `title_list`: the frame's depth and motion vectors are copied where the
/// dispatch stands, and its camera is read.
fn wants_inputs() -> bool {
    generated_each() != 0 || crate::xefg::on() || crate::dlss::nr::epoch() != 0
}

pub(crate) fn dispatched(list: &HostList, title_list: This, d: &Dispatched) {
    if !wants_inputs() {
        return;
    }
    let _zone = larp_tracy::zone!("frame generation: copy the frame's inputs");
    let (Some((depth_copy, _)), Some((vectors_copy, _))) =
        (crate::resource::host_side(d.depth), crate::resource::host_side(d.vectors))
    else {
        return;
    };
    let (depth, vectors) = (&depth_copy.texture, &vectors_copy.texture);
    let Some(copies) = input_copies(depth, vectors) else { return };
    const COPY_SOURCE: u32 = 0x800;
    const DEPTH_READ: u32 = 0x20;
    const NON_PIXEL_SHADER_RESOURCE: u32 = 0x40;
    let keep_srv = crate::barriers::keep_srv_layout();
    let (Some((mut to_copy, mut back_from_copy, depth_is_dsr)), Some((v_to, v_back, vectors_is_dsr))) = (
        crate::barriers::bracket_in_list(list, &depth_copy, crate::barriers::ACCESS_COPY_SOURCE),
        crate::barriers::bracket_in_list(list, &vectors_copy, crate::barriers::ACCESS_COPY_SOURCE),
    ) else {
        // Under `LARP_KEEP_SRV_LAYOUT=1`, skip the input copy when this list
        // did not establish the layout of depth/vectors rather than guessing.
        return;
    };
    to_copy.extend(v_to);
    back_from_copy.extend(v_back);
    list.uses(
        d.depth,
        &depth_copy,
        if keep_srv && depth_copy.rest().is_none() {
            if depth_is_dsr { DEPTH_READ } else { NON_PIXEL_SHADER_RESOURCE }
        } else {
            COPY_SOURCE
        },
    );
    list.uses(
        d.vectors,
        &vectors_copy,
        if keep_srv && vectors_copy.rest().is_none() {
            if vectors_is_dsr { DEPTH_READ } else { NON_PIXEL_SHADER_RESOURCE }
        } else {
            COPY_SOURCE
        },
    );
    // SAFETY: an open host list; title textures are bracketed into a copy-source
    // layout when needed; our two copies rest in `INPUT_REST`.
    unsafe {
        crate::barriers::record_textures(&list.list, &to_copy);
        list.list.ResourceBarrier(&[
            transition(&copies.depth, INPUT_REST, D3D12_RESOURCE_STATE_COPY_DEST),
            transition(&copies.vectors, INPUT_REST, D3D12_RESOURCE_STATE_COPY_DEST),
        ]);
        list.list.CopyResource(&copies.depth, depth);
        list.list.CopyResource(&copies.vectors, vectors);
        list.list.ResourceBarrier(&[
            transition(&copies.depth, D3D12_RESOURCE_STATE_COPY_DEST, INPUT_REST),
            transition(&copies.vectors, D3D12_RESOURCE_STATE_COPY_DEST, INPUT_REST),
        ]);
        crate::barriers::record_textures(&list.list, &back_from_copy);
    }
    list.hold(Box::new(copies.clone()));
    COPIED.fetch_add(1, Relaxed);
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    let nr_epoch = crate::dlss::nr::epoch();
    let serial = if nr_epoch == 0 { 0 } else { SERIAL.fetch_add(1, Relaxed) + 1 };
    let inputs = Inputs {
        copies,
        render: d.render,
        vectors_size: if d.vectors_at_output { d.upscale } else { d.render },
        vectors_scale: d.vectors_scale,
        jitter: d.jitter,
        reset: d.reset,
        planes: d.planes,
        fov: d.fov,
        depth_inverted: d.depth_inverted,
        vectors_jittered: d.vectors_jittered,
        vectors_at_output: d.vectors_at_output,
        camera: CAMERA_SOURCE.get().and_then(|read| read()),
        serial,
        nr_epoch,
    };
    // (The list the submission will name: with calls written down, not the
    // title's, `crate::list::thin`.)
    let key = crate::list::submitted_as(title_list) as usize;
    let mut pending = held(&PENDING);
    // A list recorded again without having been submitted, and lists the
    // title threw away.
    pending.retain(|(k, _)| *k != key);
    if pending.len() >= 8 {
        pending.remove(0);
        UNSUBMITTED.fetch_add(1, Relaxed);
    }
    pending.push((key, inputs));
    PENDING_ANY.store(true, Relaxed);
}

/// The title submits `lists`, in this order, on the thread that presents:
/// on the card's queue now, or held by their queue and run by the next
/// present at the latest (`crate::queue::release_held`).
pub(crate) fn submitted(lists: &[This]) {
    if !PENDING_ANY.load(Relaxed) {
        return;
    }
    let mut pending = held(&PENDING);
    for &list in lists {
        if let Some(i) = pending.iter().position(|(k, _)| *k == list as usize) {
            let (_, mut inputs) = pending.remove(i);
            let mut submitted = held(&SUBMITTED);
            // A dispatch no present took: its reset still counts.
            inputs.reset |= submitted.as_ref().is_some_and(|earlier| earlier.reset);
            *submitted = Some(inputs);
        }
    }
    PENDING_ANY.store(!pending.is_empty(), Relaxed);
}

/// What XeSS frame generation ([`crate::xefg`]) takes of the frame the title presents next: our copies of its depth
/// and motion vectors (kept by the layer until the next dispatch), the part of the motion vectors used, their scale, the
/// jitter, a reset, the flags, and the camera as world-to-view and view-to-clip matrices (row vectors, row-major), if
/// the title's record is its camera. From MrEikka/jaxe.
pub(crate) struct XefgInputs {
    pub(crate) depth: ID3D12Resource,
    pub(crate) vectors: ID3D12Resource,
    pub(crate) vectors_size: [u32; 2],
    pub(crate) vectors_scale: [f32; 2],
    pub(crate) jitter: [f32; 2],
    pub(crate) reset: bool,
    pub(crate) depth_inverted: bool,
    pub(crate) vectors_jittered: bool,
    pub(crate) vectors_at_output: bool,
    pub(crate) camera: Option<([[f32; 4]; 4], [[f32; 4]; 4])>,
}

/// What neural rendering ([`crate::dlss::nr`]) reads of the frame the title presents next.
pub(crate) struct NrInputs {
    pub(crate) depth: ID3D12Resource,
    pub(crate) vectors: ID3D12Resource,
    pub(crate) render: [u32; 2],
    pub(crate) vectors_size: [u32; 2],
    pub(crate) vectors_scale: [f32; 2],
    pub(crate) reset: bool,
    pub(crate) depth_inverted: bool,
    pub(crate) serial: u64,
    pub(crate) hold: Box<dyn std::any::Any + Send>,
}

/// Peeks the last submitted frame's guides for DLSS 5 Neural Rendering without
/// consuming them when frame generation will also read them on the same present.
pub(crate) fn peek_for_nr(epoch: u64) -> Option<NrInputs> {
    let shared = crate::xefg::presents() || wanted().1 != 0 || generated_each() != 0;
    let mut slot = held(&SUBMITTED);
    let result = slot.as_ref().and_then(|i| {
        if i.nr_epoch != epoch {
            return None;
        }
        Some(NrInputs {
            depth: i.copies.depth.clone(),
            vectors: i.copies.vectors.clone(),
            render: i.render,
            vectors_size: i.vectors_size,
            vectors_scale: i.vectors_scale,
            reset: i.reset,
            depth_inverted: i.depth_inverted,
            serial: i.serial,
            hold: Box::new(i.copies.clone()),
        })
    });
    if !shared {
        *slot = None;
    }
    result
}

/// Releases cached depth/motion copies once neither frame generation nor NR needs them.
pub(crate) fn release_nr_inputs() {
    if !wants_inputs() && wanted().1 == 0 {
        forget_inputs();
        *held(&COPIES) = None;
    }
}

/// The inputs of the last frame submitted, taken. Our copies rest in [`INPUT_REST`] between lists.
pub(crate) fn take_for_xefg() -> Option<XefgInputs> {
    let i = held(&SUBMITTED).take()?;
    let camera = i.camera.as_ref().and_then(|c| View::of(c, &i)).map(|v| (single(&v.from_world), single(&v.to_clip)));
    Some(XefgInputs {
        depth: i.copies.depth.clone(),
        vectors: i.copies.vectors.clone(),
        vectors_size: i.vectors_size,
        vectors_scale: i.vectors_scale,
        jitter: i.jitter,
        reset: i.reset,
        depth_inverted: i.depth_inverted,
        vectors_jittered: i.vectors_jittered,
        vectors_at_output: i.vectors_at_output,
        camera,
    })
}

/// The state our input copies rest in between lists.
pub(crate) const XEFG_INPUT_STATE: D3D12_RESOURCE_STATES = INPUT_REST;

type M4 = [[f64; 4]; 4];

fn mul(a: &M4, b: &M4) -> M4 {
    let mut out = [[0.0; 4]; 4];
    for (i, row) in out.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            *v = (0..4).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    out
}

fn single(m: &M4) -> [[f32; 4]; 4] {
    m.map(|row| row.map(|v| v as f32))
}

/// A camera as the feature wants it. Vectors are rows and a matrix stands
/// to their right, as in the title: translation in the fourth row.
#[derive(Clone, Copy)]
struct View {
    /// Camera space to the world, and back.
    to_world: M4,
    from_world: M4,
    /// Camera space to clip space without jitter, and back.
    to_clip: M4,
    from_clip: M4,
    near: f32,
    far: f32,
    /// Radians.
    fov: f32,
    aspect: f32,
}

impl View {
    /// From the title's camera, if it is one: finite, its axes of length
    /// one and at right angles, and its projection the one the dispatch
    /// names.
    fn of(camera: &Camera, inputs: &Inputs) -> Option<View> {
        let m = camera.matrix;
        let axis = |i: usize| [f64::from(m[i][0]), f64::from(m[i][1]), f64::from(m[i][2])];
        let (right, up, back, at) = (axis(0), axis(1), axis(2), axis(3));
        let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let all = [right, up, back, at];
        if !all.iter().flatten().all(|v| v.is_finite()) {
            return None;
        }
        let unit = |a: [f64; 3]| (dot(a, a) - 1.0).abs() < 0.02;
        let square = |a: [f64; 3], b: [f64; 3]| dot(a, b).abs() < 0.02;
        if !(unit(right) && unit(up) && unit(back) && square(right, up) && square(up, back) && square(back, right)) {
            return None;
        }
        // Whichever way round the record has them (the title swaps the
        // dispatch's two when its depth is inverted).
        let (near, far) = (f64::from(camera.near.min(camera.far)), f64::from(camera.near.max(camera.far)));
        let fov = f64::from(camera.fov_degrees).to_radians();
        let aspect = f64::from(camera.aspect);
        if !(near > 0.0 && far > near && far.is_finite() && fov > 0.01 && fov < 3.1 && aspect > 0.1 && aspect < 10.0) {
            return None;
        }
        // The dispatch's planes and field of view come from this record.
        let (least, most) = (f64::from(inputs.planes[0].min(inputs.planes[1])), f64::from(inputs.planes[0].max(inputs.planes[1])));
        let close = |a: f64, b: f64| (a - b).abs() <= 1e-3 * a.abs().max(b.abs());
        if !(close(near, least) && close(far, most) && close(fov, f64::from(inputs.fov))) {
            return None;
        }
        let to_world = [
            [right[0], right[1], right[2], 0.0],
            [up[0], up[1], up[2], 0.0],
            [back[0], back[1], back[2], 0.0],
            [at[0], at[1], at[2], 1.0],
        ];
        // The inverse of a rotation and a translation.
        let from_world = [
            [right[0], up[0], back[0], 0.0],
            [right[1], up[1], back[1], 0.0],
            [right[2], up[2], back[2], 0.0],
            [-dot(at, right), -dot(at, up), -dot(at, back), 1.0],
        ];
        // The camera looks down its negative third axis; depth runs from 0
        // at the near plane to 1 at the far one, or the other way round.
        let (sx, sy) = (1.0 / ((fov / 2.0).tan() * aspect), 1.0 / (fov / 2.0).tan());
        let (a, b) = if inputs.depth_inverted {
            (near / (far - near), near * far / (far - near))
        } else {
            (far / (near - far), near * far / (near - far))
        };
        let to_clip = [[sx, 0.0, 0.0, 0.0], [0.0, sy, 0.0, 0.0], [0.0, 0.0, a, -1.0], [0.0, 0.0, b, 0.0]];
        let from_clip = [[1.0 / sx, 0.0, 0.0, 0.0], [0.0, 1.0 / sy, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0 / b], [0.0, 0.0, -1.0, a / b]];
        Some(View { to_world, from_world, to_clip, from_clip, near: near as f32, far: far as f32, fov: fov as f32, aspect: aspect as f32 })
    }

    /// This camera's clip space to `other`'s.
    fn clip_to_clip_of(&self, other: &View) -> M4 {
        mul(&mul(&mul(&self.from_clip, &self.to_world), &other.from_world), &other.to_clip)
    }

    /// The camera in the world: its right, up and forward axes and its
    /// position.
    fn axes(&self) -> [[f32; 3]; 4] {
        let row = |i: usize, sign: f64| [0, 1, 2].map(|j| (self.to_world[i][j] * sign) as f32);
        [row(0, 1.0), row(1, 1.0), row(2, -1.0), row(3, 1.0)]
    }
}

/// A list of ours and its allocator, and our fence's value behind its
/// last run.
struct OwnList {
    allocator: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
    sent: u64,
}

/// The pictures of ours a frame goes through: the title's own, kept until
/// it is shown, and the generated ones; and our copies of the planes the
/// title lays over its picture, each with the format it is read in.
struct Pictures {
    kept: ID3D12Resource,
    generated: Vec<ID3D12Resource>,
    over: Vec<(ID3D12Resource, DXGI_FORMAT)>,
    made_for: (u32, u32, i32),
    /// Width, height and format of each of the title's planes over it.
    over_for: Vec<(u64, u32, i32)>,
    /// True when `kept` / `generated[0]` were left in `COMMON` by async compute FG on AMD ACEs.
    kept_common: AtomicBool,
    gen_common: AtomicBool,
}

/// Whether async compute queue (AMD ACEs) FSR FG is allowed (`LARP_FSR_FG_ASYNC=0` turns it off).
fn async_fsr_enabled() -> bool {
    if !larp_core::coordinator::fsr_fg_async_allowed() {
        return false;
    }
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = !matches!(
            std::env::var("LARP_FSR_FG_ASYNC").as_deref().map(str::trim),
            Ok("0" | "off" | "false")
        );
        if on {
            tracing::info!("FSR frame generation: async compute queue (AMD ACEs) enabled when present_queue is active");
        }
        on
    })
}

/// What a generator's feature is made for: one is made again when any of
/// it changes.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Made {
    generator: Generator,
    /// The pictures' width, height and format.
    picture: (u32, u32, i32),
    render: [u32; 2],
    /// FSR's creation flags ([`crate::fsrfg::flags`]); 0 for DLSS.
    flags: u32,
}

/// A generator's feature: NGX's, or AMD's context.
struct Feature {
    of: Of,
    made_for: Made,
}

enum Of {
    Ngx(NgxFeature),
    Fsr(crate::fsrfg::Context),
}

/// NGX's feature and the map it is evaluated with.
struct NgxFeature {
    handle: usize,
    params: usize,
}

impl Drop for NgxFeature {
    fn drop(&mut self) {
        let Some(ngx) = crate::dlss::ngx() else { return };
        let _held = crate::dlss::lock();
        // SAFETY: a handle and a map from the core; every list of ours that
        // evaluated the feature has run ([`Presenting::retire`], or waited
        // for when frame generation goes off: [`switch`]).
        unsafe {
            let result = (ngx.release)(self.handle as *mut c_void);
            if !succeeded(result) {
                tracing::warn!(result = format_args!("{result:#x}"), "DLSS frame generation: the feature could not be released");
            }
            (ngx.destroy)(self.params as *mut Params);
        }
    }
}

/// One of our pictures to show.
#[derive(Clone, Copy, PartialEq)]
enum Shown {
    Generated(usize),
    Kept,
}

/// Frame generation's side of the present queue (`crate::present_queue`):
/// pictures are copied into the swap chain's buffer and presented on the
/// dedicated present queue, each behind our graphics fence's value for the
/// list that made it, alternating across two picture sets so real frames and
/// generated frames never stall behind the next frame's GPU work (PR #1232).
struct OnPresentQueue {
    fence: ID3D12Fence,
    sent: u64,
    lists: Vec<OwnList>,
    retiring: Vec<(u64, Box<dyn std::any::Any + Send>)>,
    sets: [Option<Arc<Pictures>>; 2],
    read: [u64; 2],
    frame: u64,
    waiting: VecDeque<Waiting>,
    first_sent: Option<(u64, Instant)>,
    last_sent: Option<Instant>,
    made: Option<(u64, Instant)>,
}

struct Waiting {
    at: Option<Instant>,
    shown: Shown,
    pictures: Arc<Pictures>,
    set: usize,
    made_by: u64,
    compute_by: u64,
    frame: u64,
    place: u32,
    of: u32,
}

impl OnPresentQueue {
    fn new(host: &Host) -> Option<OnPresentQueue> {
        if crate::present_queue::fallback_forced() {
            return None;
        }
        // SAFETY: plain object creation.
        let fence = unsafe { host.device.CreateFence::<ID3D12Fence>(0, D3D12_FENCE_FLAG_NONE) }.ok()?;
        Some(OnPresentQueue {
            fence,
            sent: 0,
            lists: Vec::new(),
            retiring: Vec::new(),
            sets: [None, None],
            read: [0, 0],
            frame: 0,
            waiting: VecDeque::new(),
            first_sent: None,
            last_sent: None,
            made: None,
        })
    }

    fn set(&self) -> usize {
        (self.frame % 2) as usize
    }
}

enum Next {
    Idle,
    Again,
    At(Instant),
    Made(u64, u64, bool),
}

fn pacer_wake_event() -> Option<HANDLE> {
    static EV: OnceLock<usize> = OnceLock::new();
    let raw = *EV.get_or_init(|| {
        // SAFETY: plain auto-reset event kept for process lifetime.
        unsafe { CreateEventW(None, false, false, None) }.map_or(0, |h| h.0 as usize)
    });
    (raw != 0).then_some(HANDLE(raw as *mut c_void))
}

fn wake_pacer() {
    WAITING.notify_one();
    if let Some(ev) = pacer_wake_event() {
        // SAFETY: live process-lifetime event handle.
        let _ = unsafe { SetEvent(ev) };
    }
}

/// Everything the presenting side has, under one lock: the thread that
/// presents the title's frames and [`pacer`] take turns.
struct Presenting {
    on_queue: Option<OnPresentQueue>,
    event: HANDLE,
    swap_chain: IDXGISwapChain3,
    /// The size and format of the swap chain's buffers.
    window: ([u32; 2], DXGI_FORMAT),
    fence: ID3D12Fence,
    /// The value last signalled behind a list of ours.
    sent: u64,
    lists: Vec<OwnList>,
    /// Fence & compute lists for async AMD FSR FG on `Host::fg_compute_queue` (AMD ACEs).
    compute_fence: ID3D12Fence,
    compute_sent: u64,
    compute_lists: Vec<OwnList>,
    pictures: Option<Arc<Pictures>>,
    feature: Option<Arc<Feature>>,
    /// What a feature that could not be made was asked for: not asked again.
    refused: Option<Made>,
    /// Things lists of ours name, each until graphics & compute fences pass their values.
    retiring: Vec<(u64, u64, Box<dyn std::any::Any + Send>)>,
    /// The pictures still to show of the title's last frame, with their times.
    waiting: VecDeque<(Instant, Shown)>,
    /// The title's last present, and the time between its presents.
    last: Option<Instant>,
    interval: Duration,
    /// The last frame's camera, if the frame before this one was generated to.
    earlier: Option<View>,
    /// The next evaluation starts anew: the frame before it was not given
    /// to the feature.
    anew: bool,
    /// The time between the title's last two presents.
    step: Duration,
    failures: u32,
}

// SAFETY: host objects that are free-threaded (a swap chain, a fence, lists
// used by whoever holds the lock) and plain values.
unsafe impl Send for Presenting {}
// SAFETY: two integers that name NGX objects, used under `crate::dlss::lock`.
unsafe impl Send for NgxFeature {}
// SAFETY: as above.
unsafe impl Sync for NgxFeature {}

static PRESENTING: Mutex<Option<Presenting>> = Mutex::new(None);

/// Told when [`Presenting::waiting`] gains a picture.
static WAITING: Condvar = Condvar::new();

impl Drop for Presenting {
    fn drop(&mut self) {
        if !self.event.is_invalid() {
            // SAFETY: owned event handle created in `Presenting::new`.
            let _ = unsafe { CloseHandle(self.event) };
            self.event = HANDLE::default();
        }
    }
}

impl Presenting {
    fn new(host: &Host, swap_chain: &IDXGISwapChain3, window: ([u32; 2], DXGI_FORMAT)) -> Option<Presenting> {
        // SAFETY: plain object creation.
        let fence = unsafe { host.device.CreateFence::<ID3D12Fence>(0, D3D12_FENCE_FLAG_NONE) }.ok()?;
        let compute_fence = unsafe { host.device.CreateFence::<ID3D12Fence>(0, D3D12_FENCE_FLAG_NONE) }.ok()?;
        // SAFETY: plain auto-reset event creation.
        let event = unsafe { CreateEventW(None, false, false, None) }.ok()?;
        let on_queue = crate::present_queue::get().and_then(|_| {
            let side = OnPresentQueue::new(host);
            if side.is_none() {
                tracing::warn!(
                    "frame generation: its pictures are put into the swap chain on the graphics queue, not on the present queue (no fence for it)"
                );
            }
            side
        });
        if on_queue.is_some() {
            tracing::info!("frame generation: presenting on dedicated present queue (PR #1232, GPU-fence paced)");
        }
        Some(Presenting {
            on_queue,
            event,
            swap_chain: swap_chain.clone(),
            window,
            fence,
            sent: 0,
            lists: Vec::new(),
            compute_fence,
            compute_sent: 0,
            compute_lists: Vec::new(),
            pictures: None,
            feature: None,
            refused: None,
            retiring: Vec::new(),
            waiting: VecDeque::new(),
            last: None,
            interval: Duration::from_micros(33_333),
            earlier: None,
            anew: true,
            step: Duration::from_micros(33_333),
            failures: 0,
        })
    }

    /// Records with `record` into a list of ours whose last run has
    /// finished (a new one if none has), runs it on the graphics queue and
    /// signals our fence behind it. False if there was no list or it did
    /// not run.
    fn run(&mut self, host: &Host, record: impl FnOnce(&ID3D12GraphicsCommandList)) -> bool {
        // SAFETY: our fence.
        let finished = unsafe { self.fence.GetCompletedValue() };
        let compute_finished = unsafe { self.compute_fence.GetCompletedValue() };
        self.retiring.retain(|(g, c, _)| *g > finished || *c > compute_finished);
        let Some(index) = free_list(host, &mut self.lists, finished) else { return false };
        let own = &mut self.lists[index];
        // SAFETY: the list's last run has finished; `record` records into
        // an open list; the list is closed before it runs.
        let recorded = unsafe {
            (|| -> windows::core::Result<()> {
                own.allocator.Reset()?;
                own.list.Reset(&own.allocator, None)?;
                record(&own.list);
                own.list.Close()
            })()
        };
        let tried = match recorded.map(|()| host.run_own(&own.list, &self.fence, self.sent + 1)) {
            Ok(Ok(())) => {
                self.sent += 1;
                Tried::Sent(self.sent)
            }
            Err(e) => {
                tracing::warn!(error = %e, "frame generation: a list of ours was not recorded; it is dropped");
                Tried::Unsent
            }
            Ok(Err(e)) => {
                tracing::warn!(error = %e, "frame generation: a list of ours did not run");
                Tried::Unsignalled
            }
        };
        settle(&mut self.lists, index, tried, |l| &mut l.sent);
        matches!(tried, Tried::Sent(_))
    }

    /// Runs `record` on `Host::fg_compute_queue` (AMD ACEs) behind graphics fence `self.sent`,
    /// signalling `self.compute_fence`.
    fn run_fg_compute(&mut self, host: &Host, record: impl FnOnce(&ID3D12GraphicsCommandList)) -> bool {
        // SAFETY: our fences.
        let finished = unsafe { self.fence.GetCompletedValue() };
        let compute_finished = unsafe { self.compute_fence.GetCompletedValue() };
        self.retiring.retain(|(g, c, _)| *g > finished || *c > compute_finished);
        let index = match self.compute_lists.iter().position(|l| l.sent <= compute_finished) {
            Some(i) => i,
            None => {
                // SAFETY: plain object creation.
                let made = unsafe {
                    (|| -> windows::core::Result<OwnList> {
                        let allocator: ID3D12CommandAllocator =
                            host.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_COMPUTE)?;
                        let list: ID3D12GraphicsCommandList =
                            host.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_COMPUTE, &allocator, None)?;
                        list.Close()?;
                        Ok(OwnList { allocator, list, sent: 0 })
                    })()
                };
                match made {
                    Ok(list) => {
                        self.compute_lists.push(list);
                        self.compute_lists.len() - 1
                    }
                    Err(e) => {
                        tracing::warn!(error = %e, "frame generation: no host async compute list");
                        return false;
                    }
                }
            }
        };
        let own = &mut self.compute_lists[index];
        // SAFETY: finished compute allocator/list; graphics fence `self.sent` already signalled.
        let ran = unsafe {
            (|| -> windows::core::Result<()> {
                own.allocator.Reset()?;
                own.list.Reset(&own.allocator, None)?;
                record(&own.list);
                own.list.Close()?;
                host.run_fg_compute(
                    &own.list,
                    Some((&self.fence, self.sent)),
                    &self.compute_fence,
                    self.compute_sent + 1,
                )
            })()
        };
        match ran {
            Ok(()) => {
                self.compute_sent += 1;
                own.sent = self.compute_sent;
                true
            }
            Err(e) => {
                tracing::warn!(error = %e, "frame generation: async compute list did not run");
                false
            }
        }
    }

    /// Runs `record` on the dedicated present queue behind graphics fence `made_by`
    /// and (when non-zero) async compute fence `compute_by`.
    fn run_on_present_queue(
        &mut self,
        host: &Host,
        made_by: u64,
        compute_by: u64,
        record: impl FnOnce(&ID3D12GraphicsCommandList),
    ) -> bool {
        let Some(present) = crate::present_queue::get() else { return false };
        let made_on = self.fence.clone();
        let compute_on = self.compute_fence.clone();
        let Some(side) = self.on_queue.as_mut() else { return false };
        // SAFETY: our fence.
        let finished = unsafe { side.fence.GetCompletedValue() };
        side.retiring.retain(|(value, _)| *value > finished);
        let Some(index) = free_list(host, &mut side.lists, finished) else { return false };
        let own = &mut side.lists[index];
        let queue = present.queue();
        // SAFETY: finished allocator/list; fences were already signalled.
        let recorded = unsafe {
            (|| -> windows::core::Result<ID3D12CommandList> {
                own.allocator.Reset()?;
                own.list.Reset(&own.allocator, None)?;
                record(&own.list);
                own.list.Close()?;
                queue.Wait(&made_on, made_by)?;
                if compute_by > 0 {
                    queue.Wait(&compute_on, compute_by)?;
                }
                own.list.cast()
            })()
        };
        let tried = match recorded {
            Ok(closed) => {
                // SAFETY: closed list on our present queue with fence signal behind it.
                let signalled = unsafe {
                    queue.ExecuteCommandLists(&[Some(closed)]);
                    queue.Signal(&side.fence, side.sent + 1)
                };
                match signalled {
                    Ok(()) => {
                        side.sent += 1;
                        Tried::Sent(side.sent)
                    }
                    Err(e) => {
                        tracing::warn!(error = %e, "frame generation: no signal behind a list of ours on the present queue");
                        Tried::Unsignalled
                    }
                }
            }
            Err(e) => {
                tracing::warn!(error = %e, "frame generation: a list of ours did not run on the present queue; it is dropped");
                Tried::Unsent
            }
        };
        settle(&mut side.lists, index, tried, |l| &mut l.sent);
        matches!(tried, Tried::Sent(_))
    }

    /// Keeps `thing` until every graphics & compute list of ours submitted so far has finished.
    fn retire(&mut self, thing: Box<dyn std::any::Any + Send>) {
        self.retiring.push((self.sent, self.compute_sent, thing));
    }

    /// Shows one of our pictures: put into the swap chain's buffer on a
    /// list of ours, with the planes over it, then presented.
    fn show(&mut self, host: &Host, shown: Shown) {
        let Some(pictures) = self.pictures.clone() else { return };
        self.show_from(host, &pictures, shown, None);
    }

    fn show_from(&mut self, host: &Host, pictures: &Arc<Pictures>, shown: Shown, on_queue: Option<(u64, u64, usize)>) {
        // Tell Anti-Lag 2 whether this frame is interpolated or real (jaxe v2026.12.08.3).
        crate::antilag::frame_type(matches!(shown, Shown::Generated(_)));
        let source = match shown {
            Shown::Kept => &pictures.kept,
            Shown::Generated(i) => &pictures.generated[i],
        };
        // SAFETY: our swap chain.
        let buffer = unsafe {
            let index = self.swap_chain.GetCurrentBackBufferIndex();
            self.swap_chain.GetBuffer::<ID3D12Resource>(index)
        };
        let Ok(buffer) = buffer else { return };
        let staged = match on_queue {
            None if self.on_queue.is_none() => {
                crate::present_queue::get().and_then(|own| own.staging(&host.device, &buffer))
            }
            _ => None,
        };
        let back = staged.clone().unwrap_or_else(|| buffer.clone());
        let (size, format) = self.window;
        // Copied where it has the window's size, drawn stretched where not.
        let whole = [pictures.made_for.0, pictures.made_for.1] == size
            && !crate::planes::exposure_active()
            && crate::planes::aspect_viewport(size).is_none();
        // The layer's panel over the picture, if one shows: its buffer.
        let mut panel = None;
        let from_common = match shown {
            Shown::Kept => pictures.kept_common.swap(false, AcqRel),
            Shown::Generated(0) => pictures.gen_common.swap(false, AcqRel),
            Shown::Generated(_) => false,
        };
        let record = |list: &ID3D12GraphicsCommandList| {
            if from_common {
                // SAFETY: `source` was left in `COMMON` by async compute FG; promote to `PICTURE_REST`.
                unsafe {
                    list.ResourceBarrier(&[transition(source, D3D12_RESOURCE_STATE_COMMON, PICTURE_REST)]);
                }
            }
            let mut state = D3D12_RESOURCE_STATE_PRESENT;
            let to = |state: &mut D3D12_RESOURCE_STATES, next: D3D12_RESOURCE_STATES| {
                if *state != next {
                    // SAFETY: an open list of ours and the swap chain's
                    // current buffer, in the state the list left it in.
                    unsafe { list.ResourceBarrier(&[transition(&back, *state, next)]) };
                    *state = next;
                }
            };
            // SAFETY: an open list of ours, the swap chain's current buffer
            // and textures of ours in their states of rest.
            unsafe {
                if whole {
                    to(&mut state, D3D12_RESOURCE_STATE_COPY_DEST);
                    list.CopyResource(&back, source);
                }
                // Under AMD's swap chain the planes over the picture (the
                // interface) are drawn by its present callback over every
                // picture it shows (`crate::fsrfg::set_interface`), so they
                // go through no generation: here only the picture.
                let amd_ui = crate::fsrfg::proxy() && running() == Some(Generator::Fsr);
                if amd_ui {
                    crate::fsrfg::set_interface(Some(crate::fsrfg::UiPlanes {
                        planes: pictures.over.clone(),
                        size,
                        format,
                    }));
                }
                if !whole || (!amd_ui && !pictures.over.is_empty()) {
                    to(&mut state, D3D12_RESOURCE_STATE_RENDER_TARGET);
                    if !whole {
                        crate::planes::record(host, list, &back, size, format, source, DXGI_FORMAT(pictures.made_for.2), false);
                    }
                    if !amd_ui {
                        for (plane, viewed) in &pictures.over {
                            crate::planes::record(host, list, &back, size, format, plane, *viewed, true);
                        }
                    }
                }
                // Under AMD's proxy swap chain, `fsrfg::present_callback` stamps
                // the overlay after frame interpolation and above UI planes so
                // FSR FG never warps or smears the F3 benchmark / F10 menu panel.
                if crate::overlay::shown() && !crate::fsrfg::overlay_in_callback() {
                    to(&mut state, D3D12_RESOURCE_STATE_COPY_DEST);
                    panel = crate::overlay::record(host, list, &back, format, size[0], size[1]);
                }
                to(&mut state, D3D12_RESOURCE_STATE_PRESENT);
            }
        };
        let ran = match on_queue {
            None => {
                if self.on_queue.is_none()
                    && let Some(own) = crate::present_queue::get()
                {
                    own.before_copy(host.graphics_queue());
                }
                self.run(host, record)
            }
            Some((made_by, compute_by, _)) => self.run_on_present_queue(host, made_by, compute_by, record),
        };
        match (on_queue, self.on_queue.as_mut()) {
            (Some((_, _, set)), Some(side)) => {
                if let Some(panel) = panel {
                    side.retiring.push((side.sent, Box::new(panel)));
                }
                side.retiring.push((side.sent, Box::new(pictures.clone())));
                if ran {
                    side.read[set] = side.sent;
                    side.last_sent = Some(Instant::now());
                }
            }
            _ => {
                if let Some(panel) = panel {
                    self.retire(Box::new(panel));
                }
            }
        }
        if ran {
            self.present(host, staged.as_ref().map(|staging| (&buffer, staging)));
        }
    }

    fn let_go(&mut self, host: &Host, before: u64) {
        while let Some(side) = self.on_queue.as_mut()
            && side.waiting.front().is_some_and(|w| w.frame < before)
            && let Some(w) = side.waiting.pop_front()
        {
            match w.shown {
                Shown::Generated(_) => {
                    DROPPED.fetch_add(1, Relaxed);
                }
                Shown::Kept => {
                    LATE.fetch_add(1, Relaxed);
                    self.show_from(host, &w.pictures, Shown::Kept, Some((w.made_by, w.compute_by, w.set)));
                }
            }
        }
    }

    fn next_on_queue(&mut self, host: &Host, now: Instant) -> Next {
        let interval = self.interval;
        // SAFETY: our fences.
        let made_to = unsafe { self.fence.GetCompletedValue() };
        let compute_to = unsafe { self.compute_fence.GetCompletedValue() };
        let Some(side) = self.on_queue.as_mut() else { return Next::Idle };
        let Some(front) = side.waiting.front() else { return Next::Idle };
        let half_step = interval / (2 * (front.of.max(1) + 1));
        let at = front.at.map(|at| side.last_sent.map_or(at, |last| at.max(last + half_step)));
        match at {
            Some(at) if at <= now => {
                let Some(w) = side.waiting.pop_front() else { return Next::Again };
                if w.place == 0 {
                    side.first_sent = Some((w.frame, Instant::now()));
                }
                let _zone = larp_tracy::zone!("frame generation: show a waiting picture");
                self.show_from(host, &w.pictures, w.shown, Some((w.made_by, w.compute_by, w.set)));
                Next::Again
            }
            Some(at) => Next::At(at),
            None if front.compute_by > 0 && compute_to < front.compute_by => {
                Next::Made(front.compute_by, front.frame, true)
            }
            None if made_to < front.made_by => Next::Made(front.made_by, front.frame, false),
            None => {
                let frame = front.frame;
                let made = side.made.filter(|(f, _)| *f == frame).map_or(now, |(_, t)| t);
                let from = side.first_sent.filter(|(f, _)| *f == frame).map_or(made, |(_, t)| t.max(made));
                for w in side.waiting.iter_mut().filter(|w| w.frame == frame && w.at.is_none()) {
                    w.at = Some(from + interval.mul_f64(f64::from(w.place) / f64::from(w.of + 1)));
                }
                Next::Again
            }
        }
    }

    fn present(&self, host: &Host, staged: Option<(&ID3D12Resource, &ID3D12Resource)>) {
        let _zone = larp_tracy::zone!("frame generation: swap chain Present");
        let turn = crate::present_queue::get().map(|own| own.present());
        if self.on_queue.is_none()
            && let Some(turn) = &turn
        {
            match staged {
                Some((buffer, staging)) => {
                    turn.copy_to_back(&host.device, host.graphics_queue(), buffer, staging);
                }
                None => {
                    turn.behind(host.graphics_queue());
                }
            }
        }
        // SAFETY: our swap chain, whose current buffer a list on the queue writes.
        crate::host::presented(unsafe { self.swap_chain.Present(0, crate::host::present_flags()) });
        if let Some(turn) = turn {
            turn.presented();
        }
        PRESENTED.fetch_add(1, Relaxed);
        shown_pacing();
    }

    /// The title's next frame is here: of what still waits, the generated
    /// pictures are let go and the title's own picture is shown now.
    fn catch_up(&mut self, host: &Host) {
        if self.on_queue.is_some() {
            self.let_go(host, u64::MAX);
            return;
        }
        let waiting = std::mem::take(&mut self.waiting);
        for (_, shown) in waiting {
            match shown {
                Shown::Generated(_) => {
                    DROPPED.fetch_add(1, Relaxed);
                }
                Shown::Kept => {
                    LATE.fetch_add(1, Relaxed);
                    self.show(host, Shown::Kept);
                }
            }
        }
    }

    /// Waits until every list of ours has run (bounded: a removed device
    /// never signals).
    fn wait(&self) {
        if let Some(side) = &self.on_queue {
            // SAFETY: our fence and event; wait at most 2 seconds.
            unsafe {
                if side.fence.GetCompletedValue() < side.sent
                    && !self.event.is_invalid()
                    && side.fence.SetEventOnCompletion(side.sent, self.event).is_ok()
                {
                    WaitForSingleObject(self.event, 2000);
                }
            }
        }
        // SAFETY: our compute fence.
        unsafe {
            if self.compute_fence.GetCompletedValue() < self.compute_sent
                && !self.event.is_invalid()
                && self.compute_fence.SetEventOnCompletion(self.compute_sent, self.event).is_ok()
            {
                let _ = ResetEvent(self.event);
                if self.compute_fence.GetCompletedValue() < self.compute_sent
                    && self.compute_fence.SetEventOnCompletion(self.compute_sent, self.event).is_ok()
                {
                    WaitForSingleObject(self.event, 2000);
                }
            }
        }
        // SAFETY: our fence.
        if unsafe { self.fence.GetCompletedValue() } >= self.sent {
            return;
        }
        if self.on_queue.is_some() && !self.event.is_invalid() {
            // SAFETY: our event.
            let _ = unsafe { ResetEvent(self.event) };
        }
        if !self.event.is_invalid() && unsafe { self.fence.SetEventOnCompletion(self.sent, self.event) }.is_ok() {
            // SAFETY: live event handle with finite timeout.
            unsafe { WaitForSingleObject(self.event, 2000) };
        } else {
            let until = Instant::now() + Duration::from_secs(2);
            while unsafe { self.fence.GetCompletedValue() } < self.sent && Instant::now() < until {
                std::thread::sleep(Duration::from_micros(200));
            }
        }
    }

    /// Our pictures for a frame of this size and format, with `count`
    /// generated ones, and our copies for the planes `over` it.
    fn pictures_for(&mut self, size: [u32; 2], format: DXGI_FORMAT, count: usize, over: &[Over]) -> Option<Arc<Pictures>> {
        let key = (size[0], size[1], format.0);
        let (over_descs, over_for): (Vec<_>, Vec<_>) = over.iter().map(|plane| describe(&plane.0.texture)).unzip();
        let set = self.on_queue.as_ref().map(OnPresentQueue::set);
        let current = match (set, &self.on_queue) {
            (Some(set), Some(side)) => side.sets[set].as_ref(),
            _ => self.pictures.as_ref(),
        };
        if let Some(p) = current.filter(|p| p.made_for == key && p.generated.len() == count && p.over_for == over_for) {
            return Some(p.clone());
        }
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: u64::from(size[0]),
            Height: size[1],
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            ..Default::default()
        };
        let kept = texture(&desc, PICTURE_REST)?;
        let generated = (0..count).map(|_| texture(&desc, PICTURE_REST)).collect::<Option<Vec<_>>>()?;
        // As the title's, less what only its own use needs: a copy is
        // written by copies and read by the draw.
        let over = over_descs
            .into_iter()
            .zip(over)
            .map(|(mut desc, plane)| {
                desc.Alignment = 0;
                desc.Flags = D3D12_RESOURCE_FLAG_NONE;
                Some((texture(&desc, OVER_REST)?, plane.1))
            })
            .collect::<Option<Vec<_>>>()?;
        let made = Arc::new(Pictures {
            kept,
            generated,
            over,
            made_for: key,
            over_for,
            kept_common: AtomicBool::new(false),
            gen_common: AtomicBool::new(false),
        });
        match (set, self.on_queue.as_mut()) {
            (Some(set), Some(side)) => {
                if let Some(old) = side.sets[set].replace(made.clone()) {
                    side.retiring.push((side.sent, Box::new(old)));
                }
            }
            _ => {
                if let Some(old) = self.pictures.replace(made.clone()) {
                    self.retire(Box::new(old));
                }
            }
        }
        Some(made)
    }
}

fn free_list(host: &Host, lists: &mut Vec<OwnList>, finished: u64) -> Option<usize> {
    free_or_new(lists, finished, |l| &mut l.sent, || {
        // SAFETY: plain object creation.
        let made = unsafe {
            (|| -> windows::core::Result<OwnList> {
                let allocator: ID3D12CommandAllocator = host.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)?;
                let list: ID3D12GraphicsCommandList =
                    host.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None)?;
                list.Close()?;
                Ok(OwnList { allocator, list, sent: 0 })
            })()
        };
        made.inspect_err(|e| tracing::warn!(error = %e, "frame generation: no host list")).ok()
    })
}

pub(crate) fn free_or_new<T>(
    lists: &mut Vec<T>,
    finished: u64,
    sent: impl Fn(&mut T) -> &mut u64,
    new: impl FnOnce() -> Option<T>,
) -> Option<usize> {
    if let Some(i) = lists.iter_mut().position(|l| *sent(l) <= finished) {
        return Some(i);
    }
    lists.push(new()?);
    Some(lists.len() - 1)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tried {
    Sent(u64),
    Unsent,
    Unsignalled,
}

pub(crate) fn settle<T>(lists: &mut Vec<T>, index: usize, tried: Tried, sent: impl Fn(&mut T) -> &mut u64) {
    match tried {
        Tried::Sent(value) => *sent(&mut lists[index]) = value,
        Tried::Unsent => {
            lists.swap_remove(index);
        }
        Tried::Unsignalled => *sent(&mut lists[index]) = u64::MAX,
    }
}

/// Makes the feature `made` names (NGX's on `list`).
fn make_feature(list: &ID3D12GraphicsCommandList, made: Made) -> Option<Feature> {
    let _zone = larp_tracy::zone!("frame generation: make the feature");
    let (picture, render) = (made.picture, made.render);
    // (What the feature takes of the card is in no pool of the account:
    // the system's figures around its making say it.)
    let memory = |when| {
        if let Some(host) = crate::host::host() {
            host.log_video_memory(when);
        }
    };
    memory("right before the frame generation feature is made");
    let of = match made.generator {
        Generator::Dlss => make_ngx(list, picture, render).map(Of::Ngx),
        Generator::Fsr => match crate::fsrfg::Context::make([picture.0, picture.1], DXGI_FORMAT(picture.2), render, made.flags) {
            Ok(context) => Some(Of::Fsr(context)),
            Err(why) => {
                tracing::error!(
                    picture = format_args!("{}x{} format {}", picture.0, picture.1, picture.2),
                    render = format_args!("{}x{}", render[0], render[1]),
                    flags = format_args!("{:#x}", made.flags),
                    "FSR frame generation: {why}; the title's frames are presented as they are"
                );
                None
            }
        },
    };
    memory("right after the frame generation feature is made");
    let of = of?;
    FEATURES[made.generator.index()].fetch_add(1, Relaxed);
    match &of {
        Of::Ngx(_) => tracing::info!(
            picture = format_args!("{}x{} format {}", picture.0, picture.1, picture.2),
            render = format_args!("{}x{}", render[0], render[1]),
            generated_each = generated_each(),
            "DLSS frame generation: feature made"
        ),
        Of::Fsr(context) => {
            *held(&FSR_RUNS) = Some(context.provider.clone());
            tracing::info!(
                picture = format_args!("{}x{} format {}", picture.0, picture.1, picture.2),
                render = format_args!("{}x{}", render[0], render[1]),
                flags = format_args!("{:#x}", made.flags),
                version = %context.provider,
                card_memory_mb = context.memory / (1 << 20),
                "FSR frame generation: context made"
            );
        }
    }
    Some(Feature { of, made_for: made })
}

/// Makes NGX's feature on `list` for pictures of `picture` and inputs of
/// `render`.
fn make_ngx(list: &ID3D12GraphicsCommandList, picture: (u32, u32, i32), render: [u32; 2]) -> Option<NgxFeature> {
    let ngx = crate::dlss::ngx()?;
    let _held = crate::dlss::lock();
    let mut params = std::ptr::null_mut();
    // SAFETY: the export; it writes the map's pointer.
    let result = unsafe { (ngx.allocate)(&mut params) };
    if !succeeded(result) || params.is_null() {
        tracing::error!(result = format_args!("{result:#x}"), "DLSS frame generation: no parameter map");
        return None;
    }
    let map = Map { params, layout: ngx.layout };
    map.set_u32(c"CreationNodeMask", 1);
    map.set_u32(c"VisibilityNodeMask", 1);
    map.set_u32(c"Width", picture.0);
    map.set_u32(c"Height", picture.1);
    map.set_u32(c"DLSSG.BackbufferFormat", picture.2 as u32);
    map.set_u32(c"DLSSG.InternalWidth", render[0]);
    map.set_u32(c"DLSSG.InternalHeight", render[1]);
    map.set_u32(c"DLSSG.DynamicResolution", 0);
    let mut handle = std::ptr::null_mut();
    // SAFETY: an open list of ours, a map of the core's and its out pointer.
    let result = unsafe { (ngx.create)(list.as_raw(), NGX_FEATURE_FRAME_GENERATION, params, &mut handle) };
    if !succeeded(result) || handle.is_null() {
        // SAFETY: a map from `allocate`.
        unsafe { (ngx.destroy)(params) };
        tracing::error!(
            result = format_args!("{result:#x}"),
            picture = format_args!("{}x{} format {}", picture.0, picture.1, picture.2),
            render = format_args!("{}x{}", render[0], render[1]),
            "DLSS frame generation: the feature could not be made; the title's frames are presented as they are"
        );
        return None;
    }
    Some(NgxFeature { handle: handle as usize, params: params as usize })
}

/// What one of NGX's evaluations is told, besides its index.
struct Evaluation<'a> {
    feature: &'a NgxFeature,
    pictures: &'a Pictures,
    inputs: &'a Inputs,
    view: &'a View,
    clip_to_earlier: [[f32; 4]; 4],
    earlier_to_clip: [[f32; 4]; 4],
    reset: bool,
    count: u32,
    /// The colour without the interface (`crate::hudless`), read as
    /// `DLSSG.HUDLess`; none: the input stays empty.
    hudless: Option<&'a ID3D12Resource>,
}

/// Evaluates NGX's generated frame `index` (from 1) on `list`; the result
/// code.
fn evaluate(list: &ID3D12GraphicsCommandList, e: &Evaluation, index: u32) -> u32 {
    let Some(ngx) = crate::dlss::ngx() else { return 0xBAD0_0000 };
    let map = Map { params: e.feature.params as *mut Params, layout: ngx.layout };
    let (inputs, view) = (e.inputs, e.view);
    let to_clip = single(&view.to_clip);
    let from_clip = single(&view.from_clip);
    let identity = single(&[[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]]);
    let [right, up, forward, at] = view.axes();
    let (width, height) = (inputs.render[0].max(1) as f32, inputs.render[1].max(1) as f32);
    let scale = |v: f32| if v == 0.0 { 1.0 } else { v };
    let _held = crate::dlss::lock();
    map.set_resource(c"DLSSG.Backbuffer", e.pictures.kept.as_raw());
    map.set_resource(c"DLSSG.MVecs", inputs.copies.vectors.as_raw());
    map.set_resource(c"DLSSG.Depth", inputs.copies.depth.as_raw());
    map.set_resource(
        c"DLSSG.HUDLess",
        e.hudless.map_or(std::ptr::null_mut(), |t| t.as_raw() as *mut c_void),
    );
    map.set_resource(c"DLSSG.UI", std::ptr::null_mut());
    map.set_resource(c"DLSSG.UIAlpha", std::ptr::null_mut());
    map.set_resource(c"DLSSG.BidirectionalDistortionField", std::ptr::null_mut());
    map.set_resource(c"DLSSG.OutputInterpolated", e.pictures.generated[index as usize - 1].as_raw());
    map.set_resource(c"DLSSG.OutputReal", std::ptr::null_mut());
    map.set_resource(c"DLSSG.OutputDisableInterpolation", std::ptr::null_mut());
    map.set_u32(c"DLSSG.MultiFrameCount", e.count);
    map.set_u32(c"DLSSG.MultiFrameIndex", index);
    map.set_pointer(c"DLSSG.CameraViewToClip", to_clip.as_ptr().cast());
    map.set_pointer(c"DLSSG.ClipToCameraView", from_clip.as_ptr().cast());
    map.set_pointer(c"DLSSG.ClipToLensClip", identity.as_ptr().cast());
    map.set_pointer(c"DLSSG.ClipToPrevClip", e.clip_to_earlier.as_ptr().cast());
    map.set_pointer(c"DLSSG.PrevClipToClip", e.earlier_to_clip.as_ptr().cast());
    // The upscaler's jitter is in render pixels; in clip space as the title
    // gives it to its shaders: twice it, with y down, over the size.
    map.set_f32(c"DLSSG.JitterOffsetX", 2.0 * inputs.jitter[0] / width);
    map.set_f32(c"DLSSG.JitterOffsetY", -2.0 * inputs.jitter[1] / height);
    map.set_f32(c"DLSSG.MvecScaleX", scale(inputs.vectors_scale[0]));
    map.set_f32(c"DLSSG.MvecScaleY", scale(inputs.vectors_scale[1]));
    map.set_f32(c"DLSSG.CameraPinholeOffsetX", 0.0);
    map.set_f32(c"DLSSG.CameraPinholeOffsetY", 0.0);
    for (names, v) in [
        ([c"DLSSG.CameraPosX", c"DLSSG.CameraPosY", c"DLSSG.CameraPosZ"], at),
        ([c"DLSSG.CameraUpX", c"DLSSG.CameraUpY", c"DLSSG.CameraUpZ"], up),
        ([c"DLSSG.CameraRightX", c"DLSSG.CameraRightY", c"DLSSG.CameraRightZ"], right),
        ([c"DLSSG.CameraFwdX", c"DLSSG.CameraFwdY", c"DLSSG.CameraFwdZ"], forward),
    ] {
        for (name, value) in names.into_iter().zip(v) {
            map.set_f32(name, value);
        }
    }
    map.set_f32(c"DLSSG.CameraNear", view.near);
    map.set_f32(c"DLSSG.CameraFar", view.far);
    map.set_f32(c"DLSSG.CameraFOV", view.fov);
    map.set_f32(c"DLSSG.CameraAspectRatio", view.aspect);
    map.set_u32(c"DLSSG.ColorBuffersHDR", u32::from(e.pictures.made_for.2 == DXGI_FORMAT_R16G16B16A16_FLOAT.0));
    map.set_u32(c"DLSSG.DepthInverted", u32::from(inputs.depth_inverted));
    map.set_u32(c"DLSSG.CameraMotionIncluded", 1);
    map.set_u32(c"DLSSG.Reset", u32::from(e.reset && index == 1));
    map.set_u32(c"DLSSG.NotRenderingGameFrames", 0);
    map.set_u32(c"DLSSG.OrthoProjection", 0);
    map.set_u32(c"DLSSG.MvecDilated", 0);
    map.set_u32(c"DLSSG.MvecJittered", u32::from(inputs.vectors_jittered));
    map.set_u32(c"DLSSG.MenuDetectionEnabled", 0);
    // The title's textures may be larger than the part a frame uses.
    for (base, size, used) in [
        ([c"DLSSG.MVecsSubrectBaseX", c"DLSSG.MVecsSubrectBaseY"], [c"DLSSG.MVecsSubrectWidth", c"DLSSG.MVecsSubrectHeight"], inputs.vectors_size),
        ([c"DLSSG.DepthSubrectBaseX", c"DLSSG.DepthSubrectBaseY"], [c"DLSSG.DepthSubrectWidth", c"DLSSG.DepthSubrectHeight"], inputs.render),
    ] {
        map.set_u32(base[0], 0);
        map.set_u32(base[1], 0);
        map.set_u32(size[0], used[0]);
        map.set_u32(size[1], used[1]);
    }
    // SAFETY: an open list of ours, a live feature and its map; the
    // matrices the map points to live until the call returns.
    unsafe { (ngx.evaluate)(list.as_raw(), e.feature.handle as *const c_void, map.params, std::ptr::null()) }
}

/// A plane the title lays over its picture (a title texture's host copy)
/// and the format it is read in.
pub(crate) type Over<'a> = (&'a crate::resource::HostTexture, DXGI_FORMAT);

/// `generator` goes off at the title's next present ([`switch`]) and stays
/// off: what failed would fail again.
fn give_up(generator: Generator, why: std::fmt::Arguments) {
    if GAVE_UP[generator.index()].set(why.to_string()).is_ok() {
        let after = if ASKED_GENERATOR.load(Relaxed) == 0 {
            "the other generator takes over where it can"
        } else {
            "the title's frames are presented as they are"
        };
        tracing::error!("{} frame generation is off for the rest of the run: {why}; {after}", generator.name());
        let bit = match generator {
            Generator::Dlss => larp_core::coordinator::FaultFlags::DLSS_FG_FAILED,
            Generator::Fsr => larp_core::coordinator::FaultFlags::FSR_FG_FAILED,
        };
        larp_core::coordinator::record_fault(bit, why.to_string());
    }
}

/// Inputs gathered so far are let go: no present takes them.
fn forget_inputs() {
    if crate::dlss::nr::epoch() != 0 {
        return;
    }
    held(&PENDING).clear();
    PENDING_ANY.store(false, Relaxed);
    *held(&SUBMITTED) = None;
    *held(&COPIES) = None;
}

/// Takes up `wanted`, the generator and count asked for, at this present
/// of the title's where they are not the ones in use (the module's comment
/// says what each change does); the count in use after.
fn switch(
    presenting: &mut Option<Presenting>,
    host: &Host,
    swap_chain: &IDXGISwapChain3,
    window: ([u32; 2], DXGI_FORMAT),
    (generator, wanted): (Generator, u32),
) -> u32 {
    let current = generated_each();
    if wanted == current && (wanted == 0 || running() == Some(generator)) {
        return current;
    }
    if wanted == 0 {
        if let Some(mut p) = presenting.take() {
            // The last frame's own picture before the caller presents this
            // one; then nothing of ours runs when all of it is released.
            p.catch_up(host);
            p.wait();
        }
        forget_inputs();
        GENERATED_EACH.store(0, Relaxed);
        RUNNING.store(0, Relaxed);
        tracing::info!("frame generation: off; the title's frames are presented as they are");
        return 0;
    }
    match presenting {
        Some(p) => {
            p.anew = true;
            p.earlier = None;
            p.failures = 0;
        }
        None => {
            // Of frames before it was on, and maybe of one long before.
            forget_inputs();
            let Some(made) = Presenting::new(host, swap_chain, window) else {
                give_up(generator, format_args!("no fence"));
                return 0;
            };
            *presenting = Some(made);
            static PACER: Once = Once::new();
            PACER.call_once(|| {
                let _ = std::thread::Builder::new().name("larp-frame-pacer".into()).spawn(pacer);
            });
        }
    }
    GENERATED_EACH.store(wanted, Relaxed);
    RUNNING.store(generator.index() as u32 + 1, Relaxed);
    tracing::info!(
        generated_each = wanted,
        "{} frame generation: on, {wanted} generated to each frame of the title ({}x)",
        generator.name(),
        wanted + 1
    );
    wanted
}

/// The title presents `shown` (a title texture's host copy of `size`)
/// with the planes `over` it, in a window of `window`; `format` is the
/// swap chain's, which fits `shown`. True: its picture is shown by us,
/// after the frames generated before it. False: the caller presents it as
/// it always did (`plain`: it has to, the frame is read back at once), and
/// nothing of ours waits to be shown.
pub(crate) fn present(
    host: &Host,
    swap_chain: &IDXGISwapChain3,
    shown: &crate::resource::HostTexture,
    over: &[Over],
    size: [u32; 2],
    window: [u32; 2],
    format: DXGI_FORMAT,
    plain: bool,
) -> bool {
    // The frame's colour without the interface: this present's texture joins the
    // ring of textures the title presents, and the first copy submitted for it
    // since its last present, if any, is it (`crate::hudless`). Consumed
    // here whether or not this frame is generated: a copy of an earlier
    // frame's composite is never taken for a later one's.
    let hudless = crate::hudless::presented(&shown.texture);
    if crate::xefg::presents() {
        // Intel's swap chain generates (`crate::xefg`): one generator at a time.
        return false;
    }
    let target = wanted();
    if target.1 == 0 && generated_each() == 0 {
        // Off, and nothing of ours is left.
        return false;
    }
    // The title's frame is rendered: Anti-Lag 2's end-of-frame mark (jaxe v2026.12.08.3).
    if generated_each() != 0 {
        crate::antilag::end_of_rendering();
    }
    let mut presenting = held(&PRESENTING);
    let _zone = larp_tracy::zone!("frame generation: present");
    let each = switch(&mut presenting, host, swap_chain, (window, format), target);
    if each == 0 {
        return false;
    }
    let generator = target.0;
    let Some(p) = presenting.as_mut() else { return false };
    if p.swap_chain != *swap_chain {
        p.swap_chain = swap_chain.clone();
    }
    // On the present queue the last frame's pictures keep waiting (their
    // set is not the one this frame is generated into); older ones go.
    match p.on_queue.as_ref().map(|side| side.frame) {
        Some(last) => p.let_go(host, last),
        None => p.catch_up(host),
    }
    p.window = (window, format);
    TITLE_FRAMES.fetch_add(1, Relaxed);
    let now = Instant::now();
    if let Some(last) = p.last.replace(now) {
        p.step = now.duration_since(last);
        // Half the last step and half the one before: one long frame does
        // not double the next frame's steps.
        let step = p.step.clamp(Duration::from_millis(4), Duration::from_millis(100));
        p.interval = (p.interval + step) / 2;
    }
    let inputs = held(&SUBMITTED).take();
    // Why this frame is presented as it is, if it is.
    let aside = |p: &mut Presenting, counter: &AtomicU64| {
        p.catch_up(host);
        counter.fetch_add(1, Relaxed);
        p.anew = true;
        p.earlier = None;
        false
    };
    if plain {
        return aside(p, &STEPPED_ASIDE);
    }
    let Some(inputs) = inputs else { return aside(p, &NO_INPUTS) };
    let Some(view) = inputs.camera.as_ref().and_then(|camera| View::of(camera, &inputs)) else {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(
                camera = ?inputs.camera,
                planes = ?inputs.planes,
                fov = inputs.fov,
                "frame generation: the title's viewport record is not the camera of its upscaler dispatch (no \
                 record, axes not of length one and at right angles, or other planes or field of view); such frames \
                 are presented as they are (said once; counted)"
            );
        }
        return aside(p, &NO_CAMERA);
    };
    {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::debug!(
                camera = ?inputs.camera,
                render = format_args!("{}x{}", inputs.render[0], inputs.render[1]),
                motion_vectors = format_args!("{}x{} scale {} {}", inputs.vectors_size[0], inputs.vectors_size[1], inputs.vectors_scale[0], inputs.vectors_scale[1]),
                jitter = format_args!("{} {}", inputs.jitter[0], inputs.jitter[1]),
                depth_inverted = inputs.depth_inverted,
                picture = format_args!("{}x{} format {}", size[0], size[1], format.0),
                window = format_args!("{}x{}", window[0], window[1]),
                planes_over = over.len(),
                "frame generation: the first frame with inputs"
            );
        }
    }
    let failed = &FAILED[generator.index()];
    let picture = (size[0], size[1], format.0);
    let async_fsr = generator == Generator::Fsr
        && !crate::fsrfg::proxy()
        && host.is_amd()
        && p.on_queue.is_some()
        && async_fsr_enabled();
    let wanted = Made {
        generator,
        picture,
        render: inputs.render,
        flags: match generator {
            Generator::Dlss => 0,
            Generator::Fsr => crate::fsrfg::flags(
                inputs.depth_inverted,
                inputs.vectors_jittered,
                inputs.vectors_at_output,
                format,
                async_fsr,
            ),
        },
    };
    if p.refused == Some(wanted) {
        return aside(p, failed);
    }
    let set = p.on_queue.as_mut().map(|side| {
        side.frame += 1;
        let set = side.set();
        if side.read[set] != 0 {
            host.graphics_waits_for(&side.fence, side.read[set]);
        }
        set
    });
    let Some(pictures) = p.pictures_for(size, format, each as usize, over) else {
        give_up(generator, format_args!("no textures for the generated frames"));
        return aside(p, failed);
    };
    let flick_reset = p.earlier.is_some_and(|prev| {
        fg_flick_min_cos().is_some_and(|min_cos| {
            let [_, _, prev_fwd, _] = prev.axes();
            let [_, _, curr_fwd, _] = view.axes();
            exceeds_flick_angle(prev_fwd, curr_fwd, min_cos)
        })
    });
    let reset = p.anew || inputs.reset || p.earlier.is_none() || flick_reset;
    let earlier = p.earlier.unwrap_or(view);
    let mut feature = p.feature.clone().filter(|f| f.made_for == wanted);
    let mut made = None;
    // Why the generation failed, if it did.
    let mut failure: Option<String> = None;
    let swap_chain = p.swap_chain.as_raw();
    let frame_ms = (p.step.as_secs_f32() * 1000.0).clamp(1.0, 200.0);
    // The colour without the interface is only wanted where the interface is no
    // plane of the present ([`crate::hudless`]).
    let hudless = if over.is_empty() { hudless } else { None };
    if async_fsr && p.compute_sent > 0 {
        // Ensure graphics never overwrites `pictures` or `hudless` while prior async compute FG still reads them.
        host.graphics_waits_for(&p.compute_fence, p.compute_sent);
    }
    let kept_was_common = pictures.kept_common.swap(false, AcqRel);
    let gen_was_common = pictures.gen_common.swap(false, AcqRel);
    let mut ran = p.run(host, |list| {
        if feature.is_none() {
            made = Some(make_feature(list, wanted).map(Arc::new));
            feature = made.clone().flatten();
        }
        // SAFETY: an open list of ours; the title's textures, read where
        // the layouts they have hold a copy's read or bracketed to where
        // one does (`crate::barriers::bracket`); our pictures and copies in
        // their states of rest, which they are left in.
        unsafe {
            let kept_before = if kept_was_common { D3D12_RESOURCE_STATE_COMMON } else { PICTURE_REST };
            let gen_before = if gen_was_common { D3D12_RESOURCE_STATE_COMMON } else { PICTURE_REST };
            let (mut read, mut unread) = crate::barriers::bracket(shown, crate::barriers::ACCESS_COPY_SOURCE);
            for plane in over {
                let (there, from) = crate::barriers::bracket(plane.0, crate::barriers::ACCESS_COPY_SOURCE);
                read.extend(there);
                unread.extend(from);
            }
            crate::barriers::record_textures(list, &read);
            list.ResourceBarrier(&[transition(&pictures.kept, kept_before, D3D12_RESOURCE_STATE_COPY_DEST)]);
            list.CopyResource(&pictures.kept, &shown.texture);
            for ((ours, _), plane) in pictures.over.iter().zip(over) {
                list.ResourceBarrier(&[transition(ours, OVER_REST, D3D12_RESOURCE_STATE_COPY_DEST)]);
                list.CopyResource(ours, &plane.0.texture);
                list.ResourceBarrier(&[transition(ours, D3D12_RESOURCE_STATE_COPY_DEST, OVER_REST)]);
            }
            crate::barriers::record_textures(list, &unread);
            list.ResourceBarrier(&[transition(
                &pictures.kept,
                D3D12_RESOURCE_STATE_COPY_DEST,
                D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
            )]);
            if let Some(feature) = &feature {
                let to_write: Vec<_> = pictures
                    .generated
                    .iter()
                    .enumerate()
                    .map(|(i, g)| {
                        let before = if i == 0 { gen_before } else { PICTURE_REST };
                        transition(g, before, D3D12_RESOURCE_STATE_UNORDERED_ACCESS)
                    })
                    .collect();
                list.ResourceBarrier(&to_write);
                // The colour without the interface, read by the evaluation
                // (ours, a copy's destination at rest).
                if let Some(hudless) = &hudless {
                    list.ResourceBarrier(&[transition(
                        hudless,
                        D3D12_RESOURCE_STATE_COPY_DEST,
                        D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
                    )]);
                }
                if async_fsr {
                    // Async AMD FSR FG runs on `Host::fg_compute_queue` (AMD ACEs) below;
                    // leave `kept`, `generated[0]`, and `hudless` in compute states so
                    // graphics can begin frame N+1 immediately.
                    return;
                }
                match &feature.of {
                    Of::Ngx(ngx) => {
                        let evaluation = Evaluation {
                            feature: ngx,
                            pictures: &pictures,
                            inputs: &inputs,
                            view: &view,
                            clip_to_earlier: single(&view.clip_to_clip_of(&earlier)),
                            earlier_to_clip: single(&earlier.clip_to_clip_of(&view)),
                            reset,
                            count: each,
                            hudless: hudless.as_ref(),
                        };
                        for index in 1..=each {
                            let result = evaluate(list, &evaluation, index);
                            if !succeeded(result) {
                                failure = Some(format!("an evaluation returned {result:#x}"));
                                break;
                            }
                        }
                    }
                    Of::Fsr(context) => {
                        let [right, up, forward, position] = view.axes();
                        let frame = crate::fsrfg::Frame {
                            swap_chain,
                            depth: &inputs.copies.depth,
                            vectors: &inputs.copies.vectors,
                            picture: &pictures.kept,
                            output: &pictures.generated[0],
                            size,
                            format,
                            render: inputs.render,
                            jitter: inputs.jitter,
                            vectors_scale: inputs.vectors_scale,
                            planes: inputs.planes,
                            fov: inputs.fov,
                            frame_ms,
                            reset,
                            position,
                            up,
                            right,
                            forward,
                            hudless: hudless.as_ref(),
                            allow_async: false,
                        };
                        failure = context.generate(list, &frame).err();
                    }
                }
                let to_show: Vec<_> = pictures
                    .generated
                    .iter()
                    .map(|g| transition(g, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, PICTURE_REST))
                    .collect();
                list.ResourceBarrier(&to_show);
                if let Some(hudless) = &hudless {
                    list.ResourceBarrier(&[transition(
                        hudless,
                        D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
                        D3D12_RESOURCE_STATE_COPY_DEST,
                    )]);
                }
            } else if gen_was_common {
                list.ResourceBarrier(&[transition(&pictures.generated[0], D3D12_RESOURCE_STATE_COMMON, PICTURE_REST)]);
            }
            list.ResourceBarrier(&[transition(&pictures.kept, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, PICTURE_REST)]);
        }
    });
    let mut compute_by = 0u64;
    if ran && async_fsr
        && let Some(feature_ref) = &feature
        && let Of::Fsr(context) = &feature_ref.of
    {
        let [right, up, forward, position] = view.axes();
        let frame = crate::fsrfg::Frame {
            swap_chain,
            depth: &inputs.copies.depth,
            vectors: &inputs.copies.vectors,
            picture: &pictures.kept,
            output: &pictures.generated[0],
            size,
            format,
            render: inputs.render,
            jitter: inputs.jitter,
            vectors_scale: inputs.vectors_scale,
            planes: inputs.planes,
            fov: inputs.fov,
            frame_ms,
            reset,
            position,
            up,
            right,
            forward,
            hudless: hudless.as_ref(),
            allow_async: true,
        };
        let compute_ran = p.run_fg_compute(host, |list| {
            failure = context.generate(list, &frame).err();
            // SAFETY: open compute list; transition outputs to `COMMON` (valid on COMPUTE & DIRECT)
            // and restore `hudless` to `COPY_DEST`.
            unsafe {
                list.ResourceBarrier(&[
                    transition(&pictures.generated[0], D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COMMON),
                    transition(&pictures.kept, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_COMMON),
                ]);
                if let Some(hudless) = &hudless {
                    list.ResourceBarrier(&[transition(
                        hudless,
                        D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
                        D3D12_RESOURCE_STATE_COPY_DEST,
                    )]);
                }
            }
        });
        if compute_ran {
            pictures.kept_common.store(true, Release);
            pictures.gen_common.store(true, Release);
            compute_by = p.compute_sent;
        } else {
            ran = false;
        }
    }
    // What the list names, until it has run.
    p.retire(Box::new((pictures.clone(), inputs.copies.clone(), feature.clone(), hudless.clone())));
    if shown.rest().is_some() {
        p.retire(Box::new(shown.texture.clone()));
    }
    match made {
        Some(Some(new)) => {
            if let Some(old) = p.feature.replace(new) {
                p.retire(Box::new(old));
            }
        }
        Some(None) => p.refused = Some(wanted),
        None => {}
    }
    if !ran {
        // Nothing of ours ran: the caller's copy shows the frame.
        give_up(generator, format_args!("a list of ours did not run"));
        return aside(p, failed);
    }
    if feature.is_none() || failure.is_some() {
        failed.fetch_add(1, Relaxed);
        if let Some(why) = failure {
            static SAID: [AtomicBool; 2] = [AtomicBool::new(false), AtomicBool::new(false)];
            if !SAID[generator.index()].swap(true, Relaxed) {
                tracing::error!(
                    "{} frame generation: {why}; the frame is presented as it is (said once; counted)",
                    generator.name()
                );
            }
            p.failures += 1;
            if p.failures >= FAILURES_TO_GIVE_UP {
                give_up(generator, format_args!("{FAILURES_TO_GIVE_UP} generations failed in a row, the last: {why}"));
            }
        }
        // The title's picture is in ours: shown from there, once.
        p.anew = true;
        p.earlier = None;
        if let (Some(set), Some(side)) = (set, p.on_queue.as_mut()) {
            let (made_by, frame) = (p.sent, side.frame);
            side.waiting.push_back(Waiting {
                at: Some(now),
                shown: Shown::Kept,
                pictures,
                set,
                made_by,
                compute_by,
                frame,
                place: 0,
                of: 0,
            });
            drop(presenting);
            wake_pacer();
            return true;
        }
        p.show(host, Shown::Kept);
        return true;
    }
    p.failures = 0;
    p.anew = false;
    p.earlier = Some(view);
    RESETS.fetch_add(u64::from(reset), Relaxed);
    GENERATED[generator.index()].fetch_add(u64::from(each), Relaxed);
    // Under AMD's swap chain (`crate::fsrfg::proxy`) FSR's frame is
    // generated and shown by it, paced by its own thread: the title's own
    // picture is presented now and nothing waits for the pacer.
    if generator == Generator::Fsr && crate::fsrfg::proxy() {
        p.show(host, Shown::Kept);
        return true;
    }
    if let (Some(set), Some(side)) = (set, p.on_queue.as_mut()) {
        // Timed by `pacer` on the dedicated present queue once the GPU finishes making them.
        let (made_by, frame) = (p.sent, side.frame);
        for place in 0..=each {
            side.waiting.push_back(Waiting {
                at: (place == 0).then_some(now),
                shown: if place == each { Shown::Kept } else { Shown::Generated(place as usize) },
                pictures: pictures.clone(),
                set,
                made_by,
                compute_by,
                frame,
                place,
                of: each,
            });
        }
        drop(presenting);
        wake_pacer();
        return true;
    }
    // The first generated frame now; the others and the title's own at
    // even steps of its frame time.
    p.show(host, Shown::Generated(0));
    let step = p.interval / (each + 1);
    for k in 1..each {
        p.waiting.push_back((now + step * k, Shown::Generated(k as usize)));
    }
    p.waiting.push_back((now + step * each, Shown::Kept));
    drop(presenting);
    wake_pacer();
    true
}

/// The swap chain's buffers are about to be made again: nothing of ours
/// waits to be shown, and no list of ours that names a buffer still runs.
pub(crate) fn before_resize() {
    let mut presenting = held(&PRESENTING);
    let Some(p) = presenting.as_mut() else { return };
    DROPPED.fetch_add(p.waiting.len() as u64, Relaxed);
    p.waiting.clear();
    if let Some(side) = p.on_queue.as_mut() {
        DROPPED.fetch_add(side.waiting.len() as u64, Relaxed);
        side.waiting.clear();
    }
    p.anew = true;
    p.earlier = None;
    p.wait();
}

/// The times between the pictures frame generation puts on the screen
/// (generated and the title's own, each where its Present returned), logged
/// every 5 s while it runs: how evenly they reach the screen, which the
/// title's own present times do not say. With them, of the title's frames
/// its own picture shown late (the next one was there) and the generated
/// pictures let go.
fn shown_pacing() {
    struct Shown {
        last: Option<Instant>,
        logged: Instant,
        intervals: Vec<u32>,
    }
    static SHOWN: Mutex<Option<Shown>> = Mutex::new(None);
    static LATE_LOGGED: AtomicU64 = AtomicU64::new(0);
    static DROPPED_LOGGED: AtomicU64 = AtomicU64::new(0);
    let now = Instant::now();
    let mut held = held(&SHOWN);
    let s = held.get_or_insert_with(|| Shown { last: None, logged: now, intervals: Vec::new() });
    if let Some(last) = s.last.replace(now) {
        let us = now.duration_since(last).as_micros().min(u128::from(u32::MAX)) as u32;
        // A pause (a menu, a loading screen): not a step between pictures.
        if us < 250_000 {
            s.intervals.push(us);
        }
    }
    if now.duration_since(s.logged) < Duration::from_secs(5) {
        return;
    }
    let seconds = now.duration_since(s.logged).as_secs_f64();
    s.logged = now;
    let mut times = std::mem::take(&mut s.intervals);
    drop(held);
    if times.len() < 2 {
        return;
    }
    times.sort_unstable();
    let at = |share: f64| f64::from(times[((times.len() - 1) as f64 * share).round() as usize]) / 1e3;
    let under = |ms: u32| times.iter().filter(|&&t| t < ms * 1000).count();
    let over = |ms: u32| times.iter().filter(|&&t| t > ms * 1000).count();
    let late = LATE.load(Relaxed);
    let dropped = DROPPED.load(Relaxed);
    // The counts since the last line. [`line`] takes the same counters back to 0 every five
    // seconds, so a count below the one logged last was taken in between: all of it is new
    // (before, the difference wrapped to 18446744073709551608 and the like, issue 628).
    let since = |now: u64, logged: &AtomicU64| {
        let before = logged.swap(now, Relaxed);
        if now >= before { now - before } else { now }
    };
    tracing::info!(
        "frame generation: pictures shown {:.1} a second; between them shortest {:.1} ms, median {:.1}, 95th \
         percentile {:.1}, longest {:.1}; {} of {} under 8 ms, {} over 25 ms; {} of the title's own shown late, {} \
         generated let go",
        times.len() as f64 / seconds,
        at(0.0),
        at(0.5),
        at(0.95),
        at(1.0),
        under(8),
        times.len(),
        over(25),
        since(late, &LATE_LOGGED),
        since(dropped, &DROPPED_LOGGED),
    );
}

/// The thread that shows the pictures that wait, each at its time.
/// Wait until `at` without holding `PRESENTING` across the final 1.5 ms spin tail,
/// avoiding Windows coarse condvar overshoots while keeping microsecond-accurate FG spacing.
fn wait_until_due(mut presenting: MutexGuard<'static, Option<Presenting>>, at: Instant) -> MutexGuard<'static, Option<Presenting>> {
    const SPIN_TAIL: Duration = Duration::from_micros(1500);
    let now = Instant::now();
    if at <= now {
        return presenting;
    }
    let rem = at - now;
    if rem > Duration::from_micros(2000) {
        presenting = WAITING.wait_timeout(presenting, rem - SPIN_TAIL).unwrap_or_else(|e| e.into_inner()).0;
        return presenting;
    }
    drop(presenting);
    while Instant::now() < at {
        std::hint::spin_loop();
    }
    held(&PRESENTING)
}

fn pacer() {
    crate::host::frame_thread();
    let Some(host) = crate::host::host() else { return };
    // SAFETY: auto-reset event for GPU fence completion waits on this thread.
    let fence_event = unsafe { CreateEventW(None, false, false, None) }.ok();
    let wake_event = pacer_wake_event();
    let mut presenting = held(&PRESENTING);
    loop {
        if let Some(p) = presenting.as_mut()
            && p.on_queue.is_some()
        {
            match p.next_on_queue(host, Instant::now()) {
                Next::Again => {}
                Next::Idle => {
                    presenting = WAITING.wait(presenting).unwrap_or_else(|e| e.into_inner());
                }
                Next::At(at) => {
                    presenting = wait_until_due(presenting, at);
                }
                Next::Made(value, frame, on_compute) => {
                    let fence = if on_compute { p.compute_fence.clone() } else { p.fence.clone() };
                    drop(presenting);
                    let armed = fence_event.zip(wake_event).filter(|&(fe, _)| {
                        // SAFETY: live fence and event; reset stale signal first.
                        unsafe {
                            let _ = ResetEvent(fe);
                            fence.SetEventOnCompletion(value, fe).is_ok()
                        }
                    });
                    match armed {
                        // SAFETY: live auto-reset events; finite timeout.
                        Some((fe, we)) => unsafe {
                            WaitForMultipleObjects(&[fe, we], false, 100);
                        },
                        None => std::thread::sleep(Duration::from_micros(500)),
                    }
                    // SAFETY: live fence.
                    let made = unsafe { fence.GetCompletedValue() } >= value;
                    let seen = Instant::now();
                    presenting = held(&PRESENTING);
                    if made
                        && let Some(side) = presenting.as_mut().and_then(|p| p.on_queue.as_mut())
                        && side.made.is_none_or(|(f, _)| f != frame)
                    {
                        side.made = Some((frame, seen));
                    }
                }
            }
            continue;
        }
        let due = presenting.as_ref().and_then(|p| p.waiting.front().map(|(at, _)| *at));
        presenting = match due {
            None => WAITING.wait(presenting).unwrap_or_else(|e| e.into_inner()),
            Some(at) => {
                if at > Instant::now() {
                    wait_until_due(presenting, at)
                } else {
                    if let Some(p) = presenting.as_mut()
                        && let Some((_, shown)) = p.waiting.pop_front()
                    {
                        let _zone = larp_tracy::zone!("frame generation: show a waiting picture");
                        p.show(host, shown);
                    }
                    presenting
                }
            }
        };
    }
}

/// The report's line (diagnostics builds): what was counted since the last;
/// none for a stretch it was off all through.
#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let seconds = held(&LAST).replace(Instant::now()).map_or(0.0, |last| last.elapsed().as_secs_f64());
    if generated_each() == 0 && TITLE_FRAMES.load(Relaxed) == 0 {
        return;
    }
    let take = |v: &AtomicU64| v.swap(0, Relaxed) as f64;
    let per_second = |v: f64| if seconds > 0.0 { v / seconds } else { 0.0 };
    let [dlss, fsr] = [Generator::Dlss, Generator::Fsr].map(|g| g.index());
    let (presented, title) = (take(&PRESENTED), take(&TITLE_FRAMES));
    tracing::debug!(
        "  frame generation {}: per second {:.1} frames generated by DLSS and {:.1} by FSR, {:.1} presented by \
         it, {:.1} of the title's frames; per frame of the title {:.2} input copies, {:.2} presented as they are \
         for no submitted dispatch, {:.2} for no camera, {:.2} read back at once, {:.2} failed with DLSS and \
         {:.2} with FSR (generation, feature or list), {:.2} resets, {:.2} of its own pictures shown late (the \
         next frame was there), {:.2} generated pictures let go; {} inputs of lists never submitted; since the \
         start {} DLSS features and {} FSR contexts made, {} input copy pairs",
        match (running(), generated_each()) {
            (Some(generator), n) if n != 0 => format!("{} {}x", generator.name(), n + 1),
            _ => "off".to_owned(),
        },
        per_second(take(&GENERATED[dlss])),
        per_second(take(&GENERATED[fsr])),
        per_second(presented),
        per_second(title),
        take(&COPIED) / frames,
        take(&NO_INPUTS) / frames,
        take(&NO_CAMERA) / frames,
        take(&STEPPED_ASIDE) / frames,
        take(&FAILED[dlss]) / frames,
        take(&FAILED[fsr]) / frames,
        take(&RESETS) / frames,
        take(&LATE) / frames,
        take(&DROPPED) / frames,
        UNSUBMITTED.swap(0, Relaxed),
        FEATURES[dlss].load(Relaxed),
        FEATURES[fsr].load(Relaxed),
        COPIES_MADE.load(Relaxed),
    );
}
/// Minimum cosine of the per-frame camera forward delta before frame generation
/// resets optical-flow history (LARP_FG_FLICK_DEG, default 14.0 degrees;
/// 0 or off disables the guard). Prevents momentary 3rd-person character
/// disocclusion warping on fast mouse flicks.
fn fg_flick_min_cos() -> Option<f32> {
    static MIN_COS: OnceLock<Option<f32>> = OnceLock::new();
    *MIN_COS.get_or_init(|| {
        let deg = match std::env::var("LARP_FG_FLICK_DEG") {
            Ok(raw) => {
                let s = raw.trim();
                if s.is_empty() {
                    14.0_f32
                } else if s.eq_ignore_ascii_case("off") || s.eq_ignore_ascii_case("false") {
                    return None;
                } else {
                    s.parse::<f32>().unwrap_or(14.0_f32)
                }
            }
            Err(_) => 14.0_f32,
        };
        if !deg.is_finite() || deg <= 0.0 || deg >= 180.0 {
            return None;
        }
        Some(deg.to_radians().cos())
    })
}

fn exceeds_flick_angle(prev_fwd: [f32; 3], curr_fwd: [f32; 3], min_cos: f32) -> bool {
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let n0 = dot(prev_fwd, prev_fwd);
    let n1 = dot(curr_fwd, curr_fwd);
    let denom = (n0 * n1).sqrt();
    if !denom.is_finite() || denom <= 1e-6 {
        return false;
    }
    let cos = (dot(prev_fwd, curr_fwd) / denom).clamp(-1.0, 1.0);
    cos < min_cos
}

#[cfg(test)]
mod flick_guard_tests {
    use super::exceeds_flick_angle;

    #[test]
    fn small_turn_does_not_reset() {
        let min_cos = 14.0_f32.to_radians().cos();
        let rad = 5.0_f32.to_radians();
        assert!(!exceeds_flick_angle([0.0, 0.0, 1.0], [rad.sin(), 0.0, rad.cos()], min_cos));
    }

    #[test]
    fn fast_flick_triggers_reset() {
        let min_cos = 14.0_f32.to_radians().cos();
        let rad = 22.0_f32.to_radians();
        assert!(exceeds_flick_angle([0.0, 0.0, 1.0], [rad.sin(), 0.0, rad.cos()], min_cos));
    }

    #[test]
    fn degenerate_vector_never_panics_or_false_triggers() {
        let min_cos = 14.0_f32.to_radians().cos();
        assert!(!exceeds_flick_angle([0.0, 0.0, 0.0], [0.0, 0.0, 1.0], min_cos));
    }
}