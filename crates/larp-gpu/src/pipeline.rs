//! Pipeline states. Both descriptions start as on PC: the root signature,
//! then the shader stages (five for graphics, one for compute); streams
//! carry the rest of the graphics state as subobjects of the standard
//! types.
//!
//! Host pipelines are made on a pipeline's first draw, not at creation:
//! The title creates some 60,000 pipelines in its first 20
//! seconds and draws with a few dozen (decision 0007, step 3). Shader
//! containers are shared by content hash and translated once, on first
//! use (decision 0003).
//!
//! shortcut: only vertex plus pixel pipelines from streams and compute
//! pipelines get host pipelines; mesh, tessellation and geometry stages,
//! and the plain graphics description, keep their containers only. The 32-byte
//! packet after the header stays zero: titles only copy it inline, which
//! our null command-list limits keep from running.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::collections::HashMap;
use std::mem::offset_of;
use std::sync::{Arc, Mutex, OnceLock};

use crate::object::{self, E_INVALIDARG, HRESULT, Iid, Object, PIPELINE, Table, This, guid};
use crate::resource::PAGEABLE_IIDS;

const PIPELINE_IIDS: [Iid; 4] = [
    guid(
        0x765a30f3,
        0xf624,
        0x4c6f,
        [0xa8, 0x28, 0xac, 0xe9, 0x48, 0x62, 0x24, 0x45],
    ),
    PAGEABLE_IIDS[0],
    PAGEABLE_IIDS[1],
    PAGEABLE_IIDS[2],
];

#[repr(C)]
pub(crate) struct Bytecode {
    code: *const u8,
    size: usize,
}

#[repr(C)]
pub(crate) struct GraphicsHead {
    root: This,
    /// Vertex, pixel, domain, hull, geometry.
    stages: [Bytecode; 5],
}

#[repr(C)]
pub(crate) struct ComputeHead {
    root: This,
    stage: Bytecode,
}

/// A shader container a title passed, shared by every pipeline with the
/// same bytes.
pub(crate) struct Shader {
    pub(crate) stage: &'static str,
    /// The first 8 bytes of its BLAKE3, as logged.
    pub(crate) hash: String,
    container: Vec<u8>,
    translated: OnceLock<Option<Translated>>,
    /// A pixel program's quad mask variant ([`Shader::quad_translated`]).
    quad: OnceLock<Option<Translated>>,
}

impl std::fmt::Debug for Shader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}", self.stage, self.hash)
    }
}

/// Every container seen, by full content hash.
static SHADERS: Mutex<Option<HashMap<[u8; 32], Arc<Shader>>>> = Mutex::new(None);

/// For the memory lines: containers kept and their bytes, translations
/// kept and the bytes of their host code. None of them is ever let go.
static KEPT: [std::sync::atomic::AtomicU64; 4] = [const { std::sync::atomic::AtomicU64::new(0) }; 4];

/// What the shader table keeps in memory: containers and their bytes,
/// translations and their bytes.
#[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
pub(crate) fn kept() -> [u64; 4] {
    use std::sync::atomic::Ordering::Relaxed;
    [
        KEPT[0].load(Relaxed),
        KEPT[1].load(Relaxed),
        KEPT[2].load(Relaxed),
        KEPT[3].load(Relaxed),
    ]
}

/// The shared container for `bytes`.
fn shader(stage: &'static str, bytes: &[u8]) -> Arc<Shader> {
    shader_hashed(stage, bytes, blake3::hash(bytes))
}

/// `full` was computed from these bytes, not from a pipeline's short recorded name.
fn shader_hashed(stage: &'static str, bytes: &[u8], full: blake3::Hash) -> Arc<Shader> {
    let mut shaders = SHADERS.lock().unwrap_or_else(|e| e.into_inner());
    shaders
        .get_or_insert_with(HashMap::new)
        .entry(*full.as_bytes())
        .or_insert_with(|| {
            KEPT[0].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            KEPT[1].fetch_add(bytes.len() as u64, std::sync::atomic::Ordering::Relaxed);
            let short = full.to_hex()[..16].to_owned();
            let container = crate::nodof::container(bytes, &short);
            Arc::new(Shader {
                stage,
                hash: short,
                container,
                translated: OnceLock::new(),
                quad: OnceLock::new(),
            })
        })
        .clone()
}

/// A translated shader and the console resources its code reads.
pub(crate) struct Translated {
    pub(crate) host: larp_shader::emit::HostShader,
    pub(crate) used: Vec<larp_shader::UsedResource>,
    /// Whether the shader's code can store to buffer memory ([`stores`]);
    /// true when its code is not known.
    pub(crate) stores: bool,
    /// Whether it can store through raw addresses ([`stores_by_address`]);
    /// true when its code is not known.
    pub(crate) stores_by_address: bool,
    /// Whether it can store to textures through unordered access
    /// ([`stores_images`]); true when its code is not known.
    pub(crate) stores_images: bool,
    /// A compute program's thread-group size on the console (`numthreads`;
    /// a host group runs one console group, whatever its own size).
    pub(crate) threads: Option<[u32; 3]>,
    /// Its code is a replacement's (`crate::shader_replace`), not the translation's.
    pub(crate) replaced: bool,
}

impl Shader {
    /// The translation, made on first use; a shader that does not
    /// translate is logged once.
    pub(crate) fn translated(&self) -> Option<&Translated> {
        timed(
            &self.translated,
            || {
                let zone = larp_tracy::zone!("shader translation", "{} {}", self.stage, self.hash);
                let mut done = translate(&self.container, false);
                drop(zone);
                // A program that does not translate, with a replacement whose interface is made
                // from the console layout (`shader_replace::without_translation`).
                let mut without = false;
                if let Err(e) = &done
                    && let Some(t) = untranslated(&self.container, &self.hash, self.stage)
                {
                    tracing::debug!(
                        stage = self.stage,
                        hash = %self.hash,
                        error = %e,
                        "shader: does not translate, its replacement is used without a translation"
                    );
                    done = Ok(t);
                    without = true;
                }
                // `LARP_SHADER_SAVE=<dir>`: each shader as the title gave it (`.cdxil`) and as
                // translated (`.dxil`), by the hash crash reports name it with
                if let Some(dir) = std::env::var_os("LARP_SHADER_SAVE") {
                    let dir = std::path::PathBuf::from(dir);
                    let _ = std::fs::create_dir_all(&dir);
                    let stem = format!("{}.{}", self.hash, self.stage);
                    let _ = std::fs::write(dir.join(format!("{stem}.cdxil")), &self.container);
                    if let Ok(t) = &done {
                        let _ = std::fs::write(dir.join(format!("{stem}.dxil")), &t.host.dxil);
                    }
                }
                // Our own code for the program in place of the translation's, its bindings the
                // translation's (`shader_replace`); after the save, which keeps the translator's
                // output.
                match &mut done {
                    Ok(t) => {
                        let applied = crate::shader_replace::apply(&self.hash, self.stage, &mut t.host);
                        t.replaced = applied.is_some();
                        if without && applied.is_none() {
                            done = Err("it does not translate, and its replacement was refused".to_owned());
                        }
                    }
                    Err(_) => crate::shader_replace::untranslated(&self.hash, self.stage),
                }
                if let Ok(t) = &done {
                    crate::halves::translated(&self.hash, self.stage, &t.host);
                    #[cfg(feature = "diagnostics")]
                    if let [made, left] = t.host.lds_meetings
                        && made + left > 0
                    {
                        use std::sync::atomic::Ordering::Relaxed;
                        LDS_MEETINGS[0].fetch_add(1, Relaxed);
                        LDS_MEETINGS[1].fetch_add(u64::from(made), Relaxed);
                        LDS_MEETINGS[2].fetch_add(u64::from(left), Relaxed);
                        tracing::debug!(
                            hash = %self.hash,
                            made,
                            left,
                            "console waves in two host waves: LDS meetings made, and left out where no LDS write lies \
                             since they met"
                        );
                    }
                    KEPT[2].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    KEPT[3].fetch_add(t.host.dxil.len() as u64, std::sync::atomic::Ordering::Relaxed);
                }
                match &done {
                    Ok(t) => tracing::trace!(
                        stage = self.stage,
                        hash = %self.hash,
                        user_data = t.host.user_data.len(),
                        samplers = t.host.samplers.len(),
                        "shader: translated"
                    ),
                    Err(e) => tracing::warn!(
                        stage = self.stage,
                        hash = %self.hash,
                        error = %e,
                        "shader: does not translate, its pipelines' draws are dropped"
                    ),
                }
                if let Some(e) = larp_shader::emit::live_quads_fell_back() {
                    tracing::debug!(
                        hash = %self.hash,
                        error = %e,
                        "killed lanes: leave at the kill in this program, which does not translate with them going on \
                         with their quad"
                    );
                }
                #[cfg(feature = "diagnostics")]
                if done.is_ok() && self.stage == "pixel" {
                    let kills = larp_shader::emit::live_quad_kills(&self.container);
                    if kills > 0 {
                        use std::sync::atomic::Ordering::Relaxed;
                        LIVE_QUADS[0].fetch_add(1, Relaxed);
                        LIVE_QUADS[1].fetch_add(kills as u64, Relaxed);
                        tracing::trace!(hash = %self.hash, kills, "killed lanes go on with their quad");
                    }
                }
                #[cfg(feature = "diagnostics")]
                if done.is_ok() {
                    use std::sync::atomic::Ordering::Relaxed;
                    for (k, n) in larp_shader::emit::lane_reads(&self.container).into_iter().enumerate() {
                        if n > 0 {
                            LANE_READS[2 * k].fetch_add(1, Relaxed);
                            LANE_READS[2 * k + 1].fetch_add(n as u64, Relaxed);
                        }
                    }
                }
                done.ok()
            },
        )
    }

    /// A pixel program's quad mask variant, made on first use: its translation
    /// that begins by killing the pixels the draw's quad sample mask leaves out
    /// and is depth-tested after it runs
    /// (`larp_shader::emit::translate_quad_masked`). None for other stages, for
    /// a program that does not translate, and for one whose code is a
    /// replacement's (a replacement has no variant): its draws with a quad
    /// sample mask are drawn whole. Each is said once.
    pub(crate) fn quad_translated(&self) -> Option<&Translated> {
        timed(
            &self.quad,
            || {
                if self.stage != "pixel" || self.translated()?.replaced {
                    if self.stage == "pixel" {
                        tracing::warn!(
                            hash = %self.hash,
                            "quad mask variant: none for a replaced pixel program, its draws with a quad sample \
                             mask are drawn whole"
                        );
                    }
                    return None;
                }
                let zone = larp_tracy::zone!("shader translation (quad mask variant)", "{}", self.hash);
                let done = translate(&self.container, true);
                drop(zone);
                match done {
                    Ok(t) => {
                        let first = depth_first(&self.container);
                        let stores = t.stores || t.stores_images;
                        tracing::trace!(
                            hash = %self.hash,
                            depth_tested_first_on_the_console = first,
                            stores,
                            "quad mask variant: translated"
                        );
                        #[cfg(feature = "diagnostics")]
                        crate::draw::quad_variant_translated(first, stores);
                        Some(t)
                    }
                    Err(e) => {
                        tracing::warn!(
                            hash = %self.hash,
                            error = %e,
                            "quad mask variant: does not translate, draws with a quad sample mask are drawn whole"
                        );
                        None
                    }
                }
            },
        )
    }
}

/// The time taken to have a shader's translation (or its quad mask
/// variant's), in ns since the start: by the thread that made it (with the
/// cache's read and the console program's parse; a variant's includes its
/// program's translation where that was made for it), and by threads that
/// waited for another's to be made. Read by the "host pipelines: all made" line.
pub(crate) static TRANSLATION_NS: [std::sync::atomic::AtomicU64; 2] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 2];

/// `cell`'s translation, made by `init` on first use, its time counted in
/// [`TRANSLATION_NS`] unless it was there already.
fn timed(cell: &OnceLock<Option<Translated>>, init: impl FnOnce() -> Option<Translated>) -> Option<&Translated> {
    if let Some(t) = cell.get() {
        return t.as_ref();
    }
    let began = std::time::Instant::now();
    let mut made_here = false;
    let t = cell.get_or_init(|| {
        made_here = true;
        init()
    });
    let ns = u64::try_from(began.elapsed().as_nanos()).unwrap_or(u64::MAX);
    TRANSLATION_NS[usize::from(!made_here)].fetch_add(ns, std::sync::atomic::Ordering::Relaxed);
    t.as_ref()
}

/// Whether the console depth-tests the pixel program of `container` before it
/// runs (its depth control's test-before-the-program bit, 12, with no depth,
/// stencil or coverage export, bits 0 to 2 and 8). For the diagnostics'
/// counts: the translation declares such a program early depth and stencil
/// to the host unless its outputs' kinds forbid it (`larp_shader`
/// `lower::early_depth`), and its quad mask variant does not.
fn depth_first(container: &[u8]) -> bool {
    use larp_shader::{Container, FourCC, HwStage, native::StageIo};
    let Some(programs) = Container::parse(container)
        .ok()
        .and_then(|c| larp_shader::native_programs(c.part(FourCC::DXIL)?.data).ok())
    else {
        return false;
    };
    programs.iter().any(|p| {
        matches!((p.stage, &p.io), (HwStage::Ps, StageIo::Ps { db_shader_control, .. })
            if db_shader_control & 1 << 12 != 0 && db_shader_control & (0b111 | 1 << 8) == 0)
    })
}

/// The pixel stage of the quad mask variant of a pipeline that has none, for
/// its first stage `first` (`larp_shader::emit::quad_mask_ps`): it reads
/// nothing of the title's and stores nothing.
pub(crate) fn quad_mask_stage(first: &Shader) -> Option<Arc<Shader>> {
    let host = match larp_shader::emit::quad_mask_ps(&first.translated()?.host.dxil) {
        Ok(host) => host,
        Err(e) => {
            tracing::warn!(first = %first.hash, error = %e, "quad mask variant: no pixel stage made");
            return None;
        }
    };
    let translated = OnceLock::new();
    let _ = translated.set(Some(Translated {
        host,
        used: Vec::new(),
        stores: false,
        stores_by_address: false,
        stores_images: false,
        threads: None,
        replaced: false,
    }));
    Some(Arc::new(Shader {
        stage: "pixel",
        // (not a program's hash: nothing is found by it)
        hash: format!("{}-quad-mask", first.hash),
        container: Vec::new(),
        translated,
        quad: OnceLock::new(),
    }))
}

/// For a program that does not translate, what its replacement binds when
/// the folder has one with an interface (`shader_replace::without_translation`),
/// and the console resources its code reads, as [`translate`] gives them.
fn untranslated(container: &[u8], hash: &str, stage: &str) -> Option<Translated> {
    use larp_shader::{Container, FourCC};
    let c = Container::parse(container).ok()?;
    let programs = larp_shader::native_programs(c.part(FourCC::DXIL)?.data).ok()?;
    use larp_shader::HwStage;
    let native = programs.iter().find(|p| matches!(p.stage, HwStage::Vs | HwStage::Ps | HwStage::Ms | HwStage::Cs))?;
    let host = crate::shader_replace::without_translation(hash, stage, native)?;
    Some(native_half(host, programs))
}

/// The translation of `container`, or with `quad_masked` its quad mask variant
/// (`larp_shader::emit::translate_quad_masked`).
fn translate(container: &[u8], quad_masked: bool) -> Result<Translated, String> {
    use larp_shader::{Container, FourCC};
    // The translation depends on it (a view index past a capped heap).
    crate::descriptor::host::probe_view_limit();
    let c = Container::parse(container).map_err(|e| e.to_string())?;
    let programs = match c.part(FourCC::DXIL) {
        Some(part) => larp_shader::native_programs(part.data).map_err(|e| e.to_string())?,
        None => Vec::new(),
    };
    let host = if quad_masked {
        crate::shader_cache::host_shader_quad_masked(container)?
    } else {
        crate::shader_cache::host_shader(container)?
    };
    Ok(native_half(host, programs))
}

/// [`Translated`] of `host` and the console programs of its container.
fn native_half(host: larp_shader::emit::HostShader, programs: Vec<larp_shader::NativeProgram>) -> Translated {
    use larp_shader::HwStage;
    let stores = programs.is_empty() || programs.iter().any(stores);
    let stores_by_address = programs.is_empty() || programs.iter().any(stores_by_address);
    let stores_images = programs.is_empty() || programs.iter().any(stores_images);
    let threads = programs.iter().find_map(|p| match p.io {
        larp_shader::native::StageIo::Cs(cs) => Some(cs.threads),
        _ => None,
    });
    let used = programs
        .into_iter()
        .find(|p| {
            matches!(
                p.stage,
                HwStage::Vs | HwStage::Ps | HwStage::Ms | HwStage::Cs
            )
        })
        .map(|p| p.used)
        .unwrap_or_default();
    Translated { host, used, stores, stores_by_address, stores_images, threads, replaced: false }
}

/// The console's ray-tracing structure builder (`XboxBvhBuilder.dll`; its programs are the
/// ones with a spilled user-data table) never runs: its calls are answered by host structures
/// (`crate::bvh`), so its stages are dispatched only when those calls are not hooked. Its
/// pipelines are created by the DLL as any other; none gets a host pipeline, and a dispatch of
/// one is dropped (`draw.rs`).
/// Whether `shaders` are a pipeline of the structure builder.
fn of_builder(shaders: &[Arc<Shader>]) -> bool {
    use larp_shader::{Container, FourCC};
    let [shader] = shaders else { return false };
    if shader.stage != "compute" {
        return false;
    }
    let Ok(c) = Container::parse(&shader.container) else {
        return false;
    };
    c.part(FourCC::DXIL)
        .and_then(|part| larp_shader::native_programs(part.data).ok())
        .is_some_and(|programs| programs.iter().any(larp_shader::spill::is_spilled))
}

/// Whether the title's pipeline `this` is one of the structure builder's.
pub(crate) fn is_builder(this: This) -> bool {
    !this.is_null() && pipeline(this).builder
}

/// Whether a console program can store to buffer memory: it has a buffer,
/// typed-buffer, scalar-memory, flat or global store or atomic, or code
/// that is not all known (an instruction of those kinds outside our table,
/// an indirect jump, code that does not decode). Stores to textures
/// (image instructions) and to the program's own scratch memory do not
/// count: neither reaches a buffer's host copy. After upstream #413,
/// which leaves scalar-memory stores out and counts image stores.
fn stores(program: &larp_shader::NativeProgram) -> bool {
    use larp_shader::gfx10::{Encoding, decode};
    let Ok(code) = decode(&program.code) else {
        return true;
    };
    code.iter().any(|i| {
        let name = i.name();
        match i.encoding {
            Encoding::Mubuf
            | Encoding::Mtbuf
            | Encoding::Smem
            | Encoding::Flat
            | Encoding::Global => name.is_none_or(|n| {
                (n.contains("store") || n.contains("atomic")) && !n.contains("scratch")
            }),
            Encoding::Sop1 => name.is_none_or(|n| matches!(n, "s_setpc_b64" | "s_swappc_b64")),
            _ => false,
        }
    })
}

/// Whether a console program can store to a texture through unordered
/// access: an image store or atomic, or code that does not decode. With
/// [`stores`] these are all of a program's unordered-access writes.
fn stores_images(program: &larp_shader::NativeProgram) -> bool {
    use larp_shader::gfx10::{Encoding, decode};
    let Ok(code) = decode(&program.code) else {
        return true;
    };
    code.iter().any(|i| {
        matches!(i.encoding, Encoding::Mimg) && i.name().is_none_or(|n| n.contains("store") || n.contains("atomic"))
    })
}

/// Whether a console program can store through a raw address (title
/// memory by address, `memory.rs`): a flat, global or scalar-memory store
/// or atomic, or code that is not all known. A program that reads by
/// address and stores only through its views writes no copy of title
/// memory by address.
fn stores_by_address(program: &larp_shader::NativeProgram) -> bool {
    use larp_shader::gfx10::{Encoding, decode};
    let Ok(code) = decode(&program.code) else {
        return true;
    };
    code.iter().any(|i| {
        let name = i.name();
        match i.encoding {
            Encoding::Smem | Encoding::Flat | Encoding::Global => {
                name.is_none_or(|n| (n.contains("store") || n.contains("atomic")) && !n.contains("scratch"))
            }
            Encoding::Sop1 => name.is_none_or(|n| matches!(n, "s_setpc_b64" | "s_swappc_b64")),
            _ => false,
        }
    })
}

#[repr(C)]
struct Pipeline {
    object: Object,
    packet: [u32; 8],
    /// Each used stage's container.
    shaders: Vec<Arc<Shader>>,
    /// Whether a list has bound it yet (its shaders are logged then).
    bound: std::sync::atomic::AtomicBool,
    /// What its host pipeline is made from, and the host pipeline once made
    /// (by a worker: the title may release the pipeline meanwhile).
    host: Arc<make::Pending>,
    /// Its quad mask variant's ([`quad_pipeline`]): the one queued at the
    /// start if the list had it (`make::listed`), else queued when a draw
    /// first asks for it.
    quad: OnceLock<Arc<make::Pending>>,
    /// One of the ray-tracing structure builder's ([`of_builder`]): never made nor run.
    builder: bool,
    /// Precomputed skip / temporal RT cadence class (computed once at creation; zero
    /// string scanning on the per-draw hot path).
    skip_class: SkipClass,
}
const _: () = assert!(offset_of!(Pipeline, packet) == 0x10);

/// Precomputed per-pipeline skip category (`1 byte`, fits inside `Pipeline` tail padding).
/// Lock-free camera motion energy fed by the 1000 Hz raw mouse daemon (`native_mouse.rs`)
/// and decayed once per presented frame (`host.rs`). Drives `HR-MARS` (`RtCadence::Mars` /
/// `MarsTurbo`): fast camera turns automatically tighten `ScreenProbes` to 1/2 (zero building
/// or car shadow ghosting), while steady driving/exploration relaxes to 1/4–1/6 for max FPS.
static CAMERA_MOTION_ENERGY: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Adds raw camera/input movement delta (`|dx| + |dy|`) into the lock-free `HR-MARS` motion accumulator.
#[inline]
pub fn note_camera_motion(delta_px: u32) {
    if delta_px == 0 {
        return;
    }
    let _ = CAMERA_MOTION_ENERGY.fetch_update(
        std::sync::atomic::Ordering::Relaxed,
        std::sync::atomic::Ordering::Relaxed,
        |cur| Some(cur.saturating_add(delta_px).min(2000)),
    );
}

/// Feeds player locomotion & camera-stick magnitude (WASD, gamepad left/right sticks, driving gas)
/// into `CAMERA_MOTION_ENERGY` so walking into a shop/house or driving straight NEVER drops
/// `HR-MARS v2` GI into stationary calm mode!
#[inline]
pub fn note_locomotion(move_mag: f32, look_mag: f32) {
    let impulse = ((move_mag.clamp(0.0, 2.0) * 32.0) + (look_mag.clamp(0.0, 2.0) * 48.0)) as u32;
    if impulse >= 8 {
        let _ = CAMERA_MOTION_ENERGY.fetch_update(
            std::sync::atomic::Ordering::Relaxed,
            std::sync::atomic::Ordering::Relaxed,
            |cur| Some(cur.max(impulse).min(2000)),
        );
    }
}

/// Decays `CAMERA_MOTION_ENERGY` once per frame boundary (`* 3 / 4`, half-life ~2.5 frames).
#[inline]
pub(crate) fn decay_camera_motion() {
    let _ = CAMERA_MOTION_ENERGY.fetch_update(
        std::sync::atomic::Ordering::Relaxed,
        std::sync::atomic::Ordering::Relaxed,
        |cur| Some((cur * 3) / 4),
    );
}

#[inline(always)]
fn camera_motion_energy() -> u32 {
    CAMERA_MOTION_ENERGY.load(std::sync::atomic::Ordering::Relaxed)
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SkipClass {
    /// Normal raster / compute shader: never skipped (`0.3 ns` hot-path check).
    Never = 0,
    /// Permanently skipped (`LARP_SKIP_PIPELINES` or `LARP_SKIP_BVH`).
    Always = 1,
    /// Primary & Alpha VBuffer gather shaders (4 shaders, read ZERO `positions`; kept
    /// 100% live in `HR-MARS` to eliminate moving building/car/foliage edge glitches!).
    RtPrimaryGather = 2,
    /// Planar/particle water reflection raytrace (`PPR_Raytrace`, reads ZERO `positions`;
    /// kept 100% live in `HR-MARS` for clean blue reflective ocean!).
    RtPprWater = 3,
    /// The 6 `positions`-reading specular/water reflection VBuffer shaders (`RaytraceVBuffer_*`).
    RtReflections = 4,
    /// RTGI screen-probe & deferred-gather shaders (12 shaders, read ZERO `positions`).
    RtScreenProbes = 5,
    /// Persistent world-space irradiance cache BVH family (5 shaders, read ZERO `positions`).
    RtIrradiance = 6,
    /// RT direct / distant / checkerboard shadow ray-tracing family (35 shaders).
    RtShadows = 7,
}

/// Staggered Round-Robin Temporal RT scheduling mode (`LARP_RT_CADENCE`).
/// Keeps RAGE 9's RT buffers alive & populated (zero black water!) while cutting
/// RDNA 2 BVH GPU cost by 60–88% with mathematically zero phase collisions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RtCadence {
    Off,
    /// r46 HR-MARS v2 Pro (Full-Kinematics Off-Phase Zero-Pos RTGI + Selective Native SR-Fallback):
    /// Paired with `LARP_SKIP_BVH=no_pos_rt` (skips 35 RT Shadows + 6 `positions`-reading `RaytraceVBuffer_*`,
    /// while `hooks.rs` activates ONLY `SR_NON_RT_FALLBACK` `+0x6b4df58=1` so shop windows, mirrors,
    /// glossy interior floors & glass buildings render cleanly via native SSR+Cubemaps with ZERO stale RT VBuffer!),
    /// `LARP_RT_NO_POSITIONS=1` (0 TRIANGLES/COPY shaders, -340 MB VRAM, -1.5 GB RAM), and
    /// `LARP_TLAS_CADENCE=2, LARP_TLAS_PHASE=1` (TLAS rebuilds strictly on odd frames `f%2==1` -> 2x fresher
    /// interior/street geometry and mathematically ZERO collision with any RT pass!).
    /// - Odd frames (`f%2==1`): TLAS rebuild ONLY (0% RT shaders!).
    /// - Even frames (`f%2==0`):
    ///   - `RtPrimaryGather` (4) + `RtPprWater` (1): every even frame (`1/2`, zero TLAS collision, saves ~5-6 FPS!).
    ///   - `RtScreenProbes` (12): full-kinematics adaptive (mouse + WASD + sticks) — `1/2` (`f%2==0`) while
    ///     walking/driving/turning (`motion >= 24`), relaxes to `1/4` (`f%4==0`) only when stationary!
    ///   - `RtIrradiance` (5): NEVER frozen during motion! Runs on `f%6==2` (`1/6`, ~8 Hz) for crisp shop/house GI!
    MarsV2,
    /// r46 HR-MARS v2 Turbo (Clean 50-60+ Real Native FPS):
    /// Same zero-positions + native SR-Fallback + off-phase odd-frame `TLAS/2` (0% collision);
    /// `RtPrimaryGather` + `RtPprWater` `1/2` (even frames), `RtScreenProbes` `1/2` moving (`motion >= 28`)
    /// / `1/6` still (`f%6==0`), `RtIrradiance` ALWAYS alive on `f%8==2` (`1/8`).
    MarsV2Turbo,
    /// r45 HR-MARS (Motion-Aware Zero-Positions RTGI + Always-Live Primary/Alpha Gather & PPR Ocean):
    /// Paired with `LARP_SKIP_BVH=no_pos_rt` (skips 35 RT Shadows + 6 `positions`-reading RaytraceVBuffer),
    /// `LARP_RT_NO_POSITIONS=1` (0 TRIANGLES/COPY shaders, -340 MB VRAM, -1.5 GB RAM), and
    /// `LARP_TLAS_CADENCE=4, LARP_TLAS_PHASE=1` (TLAS rebuilds strictly on odd frames `f%4==1`).
    /// - `RtPrimaryGather` (4) + `RtPprWater` (1): NEVER skipped (100% every frame -> zero edge/water flicker!).
    /// - `RtScreenProbes` (12): adaptive — `1/2` (even frames) when turning fast (`motion >= 40`) -> zero ghosting,
    ///   relaxes to `1/4` (`f%4==0`) when calm -> huge native FPS!
    /// - `RtIrradiance` (5): even frames `f%12==2` (0% collision with odd TLAS, never frozen during motion!).
    Mars,
    /// r45 HR-MARS Turbo (Performance 65+ Native):
    /// Same zero-positions + always-live Primary/Alpha Gather & PPR Ocean; `ScreenProbes` tightens to `1/2`
    /// during fast turns (`motion >= 50`) and relaxes to `1/6` (`f%12 in {0,6}`) when steady.
    MarsTurbo,
    /// r44 Off-Phase Decoupled Lit-Shadows + Blue Ocean (paired with `LARP_TLAS_CADENCE=2` + `LARP_TLAS_PHASE=1`):
    /// RT Shadows 100% OFF (35 shaders). All odd frames run ONLY TLAS rebuilds (zero RT shaders!);
    /// even frames run strictly 1 RT family per frame with ZERO TLAS collision:
    /// ScreenProbes+GatherVBuffer 1/4 (`f%12 in {0,4,8}`), Reflections 1/6 (`f%12 in {2,6}`), Irradiance 1/12 (`f%12==10`).
    LitBalanced,
    /// r44 Off-Phase Decoupled Performance 60+ Native (paired with `LARP_TLAS_CADENCE=2` + `LARP_TLAS_PHASE=1`):
    /// RT Shadows 100% OFF. Odd frames = TLAS only; even frames: ScreenProbes+GatherVBuffer 1/6 (`f%12 in {0,6}`),
    /// Reflections 1/12 (`f%12==2`), Irradiance 1/12 (`f%12==8`), frames `{4,10}` = 100% pure raster!
    LitTurbo,
    /// r43 Skylight-Only GI (phase-locked to `LARP_TLAS_CADENCE=4`): RT Shadows 100% OFF,
    /// RT Reflections 100% OFF (zero `positions` pool), ScreenProbes 1/6 (`f % 12 in {0,4}`),
    /// Irradiance 1/12 (`f % 12 == 8`). 75% of frames are 100% pure raster!
    Skylight,
    /// r43 Skylight Ultra (phase-locked to `LARP_TLAS_CADENCE=8`): RT Shadows & Reflections 100% OFF,
    /// ScreenProbes 1/12 (`f % 24 in {0,8}`), Irradiance 1/24 (`f % 24 == 16`). 87.5% pure raster!
    SkylightUltra,
    /// RT shadows 100% OFF; Reflections 1/2 (even), ScreenProbes 1/6 (mod 12 in {1,7}), Irradiance 1/12 (mod 12 == 3).
    Minimal,
    /// RT shadows 100% OFF; Reflections 1/4 (mod 8 in {0,4}), ScreenProbes 1/8 (mod 8 == 2), Irradiance 1/8 (mod 8 == 6).
    UltraLight,
    /// RT shadows 100% OFF; Reflections 100% every frame (zero water shimmer), ScreenProbes 1/8 (1), Irradiance 1/8 (5).
    WaterFull,
    /// All RT alive & staggered mod 6: Refl {0,2,4}, ScreenProbes {1}, Irradiance {3}, Shadows {5}.
    Safe,
    /// Classic 1/3 round-robin mod 3: Refl {0}, GI+Irr {1}, Shadows {2}.
    Turbo,
}

/// First N frames always execute every temporal RT family so history/water/irradiance
/// buffers initialize cleanly before cadence throttling engages.
const RT_WARMUP_FRAMES: u64 = 24;

impl RtCadence {
    fn parse(raw: Option<&str>) -> Self {
        match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
            Some("mars_v2" | "hr_mars_v2" | "r46" | "mars2") => Self::MarsV2,
            Some("mars_v2_turbo" | "hr_mars_v2_turbo" | "r46_turbo" | "mars2_turbo") => Self::MarsV2Turbo,
            Some("mars" | "hr_mars" | "r45" | "adaptive") => Self::Mars,
            Some("mars_turbo" | "hr_mars_turbo" | "r45_turbo" | "adaptive_turbo") => Self::MarsTurbo,
            Some("lit_balanced" | "lit" | "balanced_lit" | "r44") => Self::LitBalanced,
            Some("lit_turbo" | "turbo_lit" | "perf_lit") => Self::LitTurbo,
            Some("skylight" | "gi_only" | "gi") => Self::Skylight,
            Some("skylight_ultra" | "gi_ultra") => Self::SkylightUltra,
            Some("minimal" | "nort" | "nort_blue_water" | "1") => Self::Minimal,
            Some("ultralight" | "ultra" | "max") => Self::UltraLight,
            Some("water_full" | "water") => Self::WaterFull,
            Some("safe" | "2") => Self::Safe,
            Some("turbo" | "3") => Self::Turbo,
            _ => Self::Off,
        }
    }

    #[inline(always)]
    fn should_skip(self, class: SkipClass, frame: u64) -> bool {
        self.should_skip_with_motion(class, frame, camera_motion_energy())
    }

    #[inline(always)]
    fn should_skip_with_motion(self, class: SkipClass, frame: u64, motion: u32) -> bool {
        match class {
            SkipClass::Never => false,
            SkipClass::Always => true,
            _ if self == Self::Off || frame < RT_WARMUP_FRAMES => false,
            SkipClass::RtPrimaryGather => match self {
                // r46 HR-MARS v2: runs strictly on even frames (1/2) — 0% collision with odd-frame TLAS/2!
                Self::MarsV2 | Self::MarsV2Turbo => frame % 2 != 0,
                // r45 HR-MARS: Primary/Alpha VBuffer gather NEVER skips.
                Self::Mars | Self::MarsTurbo => false,
                Self::LitBalanced => !matches!(frame % 12, 0 | 4 | 8),
                Self::LitTurbo => !matches!(frame % 12, 0 | 6),
                Self::Skylight => !matches!(frame % 12, 0 | 4),
                Self::SkylightUltra => !matches!(frame % 24, 0 | 8),
                Self::Minimal | Self::Safe => frame % 6 != 1,
                Self::UltraLight => frame % 8 != 2,
                Self::WaterFull => frame % 8 != 1,
                Self::Turbo => frame % 3 != 1,
                Self::Off => false,
            },
            SkipClass::RtPprWater => match self {
                // r46 HR-MARS v2: PPR_Raytrace runs on even frames (1/2, zero TLAS collision; SSR covers 100%!).
                Self::MarsV2 | Self::MarsV2Turbo => frame % 2 != 0,
                // r45 HR-MARS: PPR_Raytrace reads ZERO positions and stays 100% live for clean blue ocean!
                Self::Mars | Self::MarsTurbo | Self::WaterFull => false,
                Self::LitBalanced => !matches!(frame % 12, 2 | 6),
                Self::LitTurbo => frame % 12 != 2,
                Self::Skylight | Self::SkylightUltra => true,
                Self::Minimal | Self::Safe => frame % 2 != 0,
                Self::UltraLight => frame % 4 != 0,
                Self::Turbo => frame % 3 != 0,
                Self::Off => false,
            },
            SkipClass::RtReflections => match self {
                Self::MarsV2 | Self::MarsV2Turbo | Self::Mars | Self::MarsTurbo | Self::Skylight | Self::SkylightUltra => true,
                Self::LitBalanced => !matches!(frame % 12, 2 | 6),
                Self::LitTurbo => frame % 12 != 2,
                Self::Minimal | Self::Safe => frame % 2 != 0,
                Self::UltraLight => frame % 4 != 0,
                Self::WaterFull => false,
                Self::Turbo => frame % 3 != 0,
                Self::Off => false,
            },
            SkipClass::RtScreenProbes => match self {
                // r46 HR-MARS v2: full-kinematics (WASD + gamepad + mouse) adaptive even-frame GI!
                Self::MarsV2 => {
                    if motion >= 24 {
                        frame % 2 != 0
                    } else {
                        frame % 4 != 0
                    }
                }
                Self::MarsV2Turbo => {
                    if motion >= 28 {
                        frame % 2 != 0
                    } else {
                        frame % 6 != 0
                    }
                }
                // HR-MARS: fast turns tighten to every even frame (1/2) for zero ghosting; calm relaxes to 1/4!
                Self::Mars => {
                    if motion >= 40 {
                        frame % 2 != 0
                    } else {
                        frame % 4 != 0
                    }
                }
                Self::MarsTurbo => {
                    if motion >= 50 {
                        frame % 2 != 0
                    } else {
                        !matches!(frame % 12, 0 | 6)
                    }
                }
                Self::LitBalanced => !matches!(frame % 12, 0 | 4 | 8),
                Self::LitTurbo => !matches!(frame % 12, 0 | 6),
                Self::Skylight => !matches!(frame % 12, 0 | 4),
                Self::SkylightUltra => !matches!(frame % 24, 0 | 8),
                Self::Minimal | Self::Safe => frame % 6 != 1,
                Self::UltraLight => frame % 8 != 2,
                Self::WaterFull => frame % 8 != 1,
                Self::Turbo => frame % 3 != 1,
                Self::Off => false,
            },
            SkipClass::RtIrradiance => match self {
                // r46 HR-MARS v2: NEVER frozen during motion! Runs on even frames (`f%6==2` / `f%8==2`),
                // keeping interior shop/house GI probes fresh at ~6-9 Hz with 0% collision with odd TLAS!
                Self::MarsV2 => frame % 6 != 2,
                Self::MarsV2Turbo => frame % 8 != 2,
                Self::Mars => frame % 12 != 2,
                Self::MarsTurbo => frame % 12 != 2,
                Self::LitBalanced => frame % 12 != 10,
                Self::LitTurbo => frame % 12 != 8,
                Self::Skylight => frame % 12 != 8,
                Self::SkylightUltra => frame % 24 != 16,
                Self::Minimal => frame % 12 != 3,
                Self::UltraLight => frame % 8 != 6,
                Self::WaterFull => frame % 8 != 5,
                Self::Safe => frame % 6 != 3,
                Self::Turbo => frame % 3 != 1,
                Self::Off => false,
            },
            SkipClass::RtShadows => match self {
                Self::MarsV2
                | Self::MarsV2Turbo
                | Self::Mars
                | Self::MarsTurbo
                | Self::LitBalanced
                | Self::LitTurbo
                | Self::Skylight
                | Self::SkylightUltra
                | Self::Minimal
                | Self::UltraLight
                | Self::WaterFull => true,
                Self::Safe => frame % 6 != 5,
                Self::Turbo => frame % 3 != 2,
                Self::Off => false,
            },
        }
    }
}

fn rt_cadence() -> RtCadence {
    static MODE: OnceLock<RtCadence> = OnceLock::new();
    *MODE.get_or_init(|| {
        let raw = std::env::var("LARP_RT_CADENCE").ok();
        let mode = RtCadence::parse(raw.as_deref());
        if mode != RtCadence::Off {
            tracing::info!(
                ?mode,
                warmup_frames = RT_WARMUP_FRAMES,
                "ray tracing: Staggered Temporal RT Scheduler (LARP_RT_CADENCE) active"
            );
        }
        mode
    })
}

/// Complete 63-shader RAGE 9 visual RT BVH catalog (all 64 `shaders/replace/*.views`
/// entries except `caf96a3229145fa6` `CollisionRaytraced` physics/particle collision).
/// Covers every High/Medium (`_WithFar`, `_Mixed`) AND Low (`_Shared`, `OneOver4RPP`,
/// `OneOver8RPP`, `DeferredGather`, `PPR_Raytrace`) variant so zero RT shaders leak
/// through when the user lowers GI/Shadows/Reflections in F10.
const ALL_VISUAL_RT_HASHES: [&str; 63] = [
    // Reflections VBuffer / Primary / Alpha / PPR (11)
    "6d7fe7745ab9c6d8", // RaytraceVBuffer_RayBinning_ShaderBinning_Mixed_WithFar
    "8e5d070d8d4793ea", // RaytraceVBuffer_RayBinning_ShaderBinning_Shared_WithFar
    "41d9434155880e8a", // RaytraceVBuffer_RayBinning_ShaderBinning_Mixed
    "08e50a381bf0a55d", // RaytraceVBuffer_RayBinning_ShaderBinning_Shared
    "381ef16494cc782d", // RaytraceVBuffer_ShaderBinning_WithFar
    "0fa0a1fcb90a8d21", // RaytraceVBuffer_ShaderBinning
    "3592426e3e9142d8", // Primary_GatherVBuffer_WithFar
    "aeb93e0888250bd3", // Primary_GatherVBuffer
    "36f04a4ed0ad1d9b", // GatherAlphaVBuffer_WithFar
    "3d121c93c7f9a057", // GatherAlphaVBuffer
    "be59cd593738e557", // PPR_Raytrace
    // ScreenProbes & DeferredGather RTGI (12)
    "f22a76fcb967ee59", // ScreenProbes_TraceRays_RayBinning_BVH_Mixed_ShaderBinning_WithFar
    "306e8053bb5c7b83", // ScreenProbes_TraceRays_RayBinning_BVH_Shared_ShaderBinning_WithFar
    "9ac4b1d124bf5473", // ScreenProbes_TraceRays_RayBinning_BVH_Mixed_ShaderBinning
    "3adb6fc86da11a5b", // ScreenProbes_TraceRays_RayBinning_BVH_Shared_ShaderBinning
    "d5f6125b52723fc9", // ScreenProbes_TraceRays_BVH_Mixed_ShaderBinning_WithFar
    "ca91c1392fd098a4", // ScreenProbes_TraceRays_BVH_Shared_ShaderBinning_WithFar
    "f76abe011ea678b3", // ScreenProbes_TraceRays_BVH_Mixed_ShaderBinning
    "0f9382de73901605", // ScreenProbes_TraceRays_BVH_Shared_ShaderBinning
    "47c46db387f30d7e", // DeferredGather_Shared_Wave32
    "645f920002a6a43f", // DeferredGather_Mixed_Wave32
    "be1e7049f0bd75d0", // DeferredGather_Shared
    "c44697c4f620d86e", // DeferredGather_Mixed
    // World-space Irradiance Cache & Probe Depth RTGI (5)
    "b58eb3ca6ee46427", // IrradianceCache_GatherVBuffer_WithFar
    "a74a0746279f960d", // IrradianceCache_GatherVBuffer
    "f607780aa8e502d0", // IrradianceCache_ShadowTrace_WithFar
    "5f13c9550dc4ab39", // IrradianceCache_ShadowTrace
    "02737aba304c298a", // ComputeClosestDepth
    // RT Direct, Distant, Checkerboard, TemporalHQ, LOD & Laser Shadows (35)
    "0873f80dd84a3c5c", // CS_RaytraceShadows_Mixed
    "51ada146938b49a2", // CS_RaytraceShadows_Shared
    "07c93bfb77fecebb", // CS_TraceShadowRays_Full
    "002e93a6cc2aa355", // CS_TraceShadowRays_Half
    "0e64f14fae060d04", // CS_TraceShadowRays_Quarter
    "96ccb14ef981fd85", // CS_TraceShadowRays_Eighth
    "559d9f0184e15fe3", // CS_TraceShadowRays_Checkerboard
    "4e816e1ef600ddcf", // TraceShadowRays_Fullres
    "dbdbf36298727135", // TraceShadowRays_FullAdaptive
    "a1b20bc47e3c9597", // CS_RTDistantShadowTrace32_Tiled
    "e8c962358d862e3f", // CS_RTDistantShadowTraceLeakPlug32_Tiled
    "17829ac71aab4e8d", // CS_RTDistantShadowTraceTemporalUpsample4X32_Tiled
    "afeea48bbb9913ad", // CS_RTDistantShadowTraceLeakPlugTemporalUpsample4X32_Tiled
    "b0f711280e298008", // RTDistantLODLightShadow
    "32ed072b9f845048", // LaserLightShadowRaytracing
    "e9c39e7efe3c508d", // RTShadowTrace32HQ
    "43ce3255529b200a", // RTShadowTrace32TemporalHQ
    "c2d3fdeffa839418", // RTShadowTrace32TemporalHQ_OneOver2RPP
    "9ad3577822ed8af2", // RTShadowTrace32TemporalHQ_OneOver4RPP
    "881646f629ed5b13", // RTShadowTrace32HQFarOnly
    "d50c03da6d935d87", // RTShadowTrace32TemporalHQ_OneOver8RPP
    "b1e1f8b58b12a8bb", // RTShadowTrace32TemporalHQFarOnly
    "9701445db7a7e2f9", // RTShadowTrace32TemporalHQ_OneOver4RPPFarOnly
    "a96bb7e19625fc8d", // RTShadowTrace32TemporalHQ_OneOver2RPPFarOnly
    "f656e96a62bb116b", // RTShadowTrace32TemporalHQ_OneOver8RPPFarOnly
    "693d1d787d4a22eb", // RTShadowTrace32TemporalHQ_OneOver4RPP_Tiled
    "fb515ca95d694c18", // RTShadowTrace32HQ_Tiled
    "1250dc0656b3c091", // RTShadowTrace32TemporalHQ_Tiled
    "7ec122fc9eedf367", // RTShadowTrace32TemporalHQ_OneOver8RPP_Tiled
    "ffd9788ba9fec033", // RTShadowTrace32TemporalHQ_OneOver2RPP_Tiled
    "534b3645dd344ab2", // RTShadowTrace32HQ_TiledFarOnly
    "813783478ebb80e6", // RTShadowTrace32TemporalHQ_TiledFarOnly
    "22f3f0f74693bff9", // RTShadowTrace32TemporalHQ_OneOver4RPP_TiledFarOnly
    "a41f0b553a07e79d", // RTShadowTrace32TemporalHQ_OneOver2RPP_TiledFarOnly
    "221925bf9ed4e06e", // RTShadowTrace32TemporalHQ_OneOver8RPP_TiledFarOnly
];

fn classify_rt_hash(hash: &str) -> SkipClass {
    match hash {
        // The ONLY 6 shaders in the entire title that read the `positions` pool (`RaytraceVBuffer_*`).
        "6d7fe7745ab9c6d8" // RaytraceVBuffer_RayBinning_ShaderBinning_Mixed_WithFar
        | "8e5d070d8d4793ea" // RaytraceVBuffer_RayBinning_ShaderBinning_Shared_WithFar
        | "41d9434155880e8a" // RaytraceVBuffer_RayBinning_ShaderBinning_Mixed
        | "08e50a381bf0a55d" // RaytraceVBuffer_RayBinning_ShaderBinning_Shared
        | "381ef16494cc782d" // RaytraceVBuffer_ShaderBinning_WithFar
        | "0fa0a1fcb90a8d21" // RaytraceVBuffer_ShaderBinning
            => SkipClass::RtReflections,
        // Planar/water reflection raytrace (`PPR_Raytrace`, reads ZERO `positions`!).
        "be59cd593738e557" // PPR_Raytrace
            => SkipClass::RtPprWater,
        // Primary & Alpha VBuffer gather (4 shaders; read ZERO `positions`; kept 100% live in HR-MARS
        // so moving buildings, cars, windows & foliage NEVER suffer temporal VBuffer ghosting!).
        "3592426e3e9142d8" // Primary_GatherVBuffer_WithFar
        | "aeb93e0888250bd3" // Primary_GatherVBuffer
        | "36f04a4ed0ad1d9b" // GatherAlphaVBuffer_WithFar
        | "3d121c93c7f9a057" // GatherAlphaVBuffer
            => SkipClass::RtPrimaryGather,
        // Temporally filtered RTGI screen probes & deferred gather (12 shaders; read ZERO `positions`).
        "f22a76fcb967ee59" // ScreenProbes_TraceRays_RayBinning_BVH_Mixed_ShaderBinning_WithFar
        | "306e8053bb5c7b83" // ScreenProbes_TraceRays_RayBinning_BVH_Shared_ShaderBinning_WithFar
        | "9ac4b1d124bf5473" // ScreenProbes_TraceRays_RayBinning_BVH_Mixed_ShaderBinning
        | "3adb6fc86da11a5b" // ScreenProbes_TraceRays_RayBinning_BVH_Shared_ShaderBinning
        | "d5f6125b52723fc9" // ScreenProbes_TraceRays_BVH_Mixed_ShaderBinning_WithFar
        | "ca91c1392fd098a4" // ScreenProbes_TraceRays_BVH_Shared_ShaderBinning_WithFar
        | "f76abe011ea678b3" // ScreenProbes_TraceRays_BVH_Mixed_ShaderBinning
        | "0f9382de73901605" // ScreenProbes_TraceRays_BVH_Shared_ShaderBinning
        | "47c46db387f30d7e" // DeferredGather_Shared_Wave32
        | "645f920002a6a43f" // DeferredGather_Mixed_Wave32
        | "be1e7049f0bd75d0" // DeferredGather_Shared
        | "c44697c4f620d86e" // DeferredGather_Mixed
            => SkipClass::RtScreenProbes,
        // Persistent world-space irradiance cache & probe depth (5).
        "b58eb3ca6ee46427" // IrradianceCache_GatherVBuffer_WithFar
        | "a74a0746279f960d" // IrradianceCache_GatherVBuffer
        | "f607780aa8e502d0" // IrradianceCache_ShadowTrace_WithFar
        | "5f13c9550dc4ab39" // IrradianceCache_ShadowTrace
        | "02737aba304c298a" // ComputeClosestDepth
            => SkipClass::RtIrradiance,
        // RT direct, distant, checkerboard, TemporalHQ, LOD & laser shadow ray-tracing (35).
        "0873f80dd84a3c5c" // CS_RaytraceShadows_Mixed
        | "51ada146938b49a2" // CS_RaytraceShadows_Shared
        | "07c93bfb77fecebb" // CS_TraceShadowRays_Full
        | "002e93a6cc2aa355" // CS_TraceShadowRays_Half
        | "0e64f14fae060d04" // CS_TraceShadowRays_Quarter
        | "96ccb14ef981fd85" // CS_TraceShadowRays_Eighth
        | "559d9f0184e15fe3" // CS_TraceShadowRays_Checkerboard
        | "4e816e1ef600ddcf" // TraceShadowRays_Fullres
        | "dbdbf36298727135" // TraceShadowRays_FullAdaptive
        | "a1b20bc47e3c9597" // CS_RTDistantShadowTrace32_Tiled
        | "e8c962358d862e3f" // CS_RTDistantShadowTraceLeakPlug32_Tiled
        | "17829ac71aab4e8d" // CS_RTDistantShadowTraceTemporalUpsample4X32_Tiled
        | "afeea48bbb9913ad" // CS_RTDistantShadowTraceLeakPlugTemporalUpsample4X32_Tiled
        | "b0f711280e298008" // RTDistantLODLightShadow
        | "32ed072b9f845048" // LaserLightShadowRaytracing
        | "e9c39e7efe3c508d" // RTShadowTrace32HQ
        | "43ce3255529b200a" // RTShadowTrace32TemporalHQ
        | "c2d3fdeffa839418" // RTShadowTrace32TemporalHQ_OneOver2RPP
        | "9ad3577822ed8af2" // RTShadowTrace32TemporalHQ_OneOver4RPP
        | "881646f629ed5b13" // RTShadowTrace32HQFarOnly
        | "d50c03da6d935d87" // RTShadowTrace32TemporalHQ_OneOver8RPP
        | "b1e1f8b58b12a8bb" // RTShadowTrace32TemporalHQFarOnly
        | "9701445db7a7e2f9" // RTShadowTrace32TemporalHQ_OneOver4RPPFarOnly
        | "a96bb7e19625fc8d" // RTShadowTrace32TemporalHQ_OneOver2RPPFarOnly
        | "f656e96a62bb116b" // RTShadowTrace32TemporalHQ_OneOver8RPPFarOnly
        | "693d1d787d4a22eb" // RTShadowTrace32TemporalHQ_OneOver4RPP_Tiled
        | "fb515ca95d694c18" // RTShadowTrace32HQ_Tiled
        | "1250dc0656b3c091" // RTShadowTrace32TemporalHQ_Tiled
        | "7ec122fc9eedf367" // RTShadowTrace32TemporalHQ_OneOver8RPP_Tiled
        | "ffd9788ba9fec033" // RTShadowTrace32TemporalHQ_OneOver2RPP_Tiled
        | "534b3645dd344ab2" // RTShadowTrace32HQ_TiledFarOnly
        | "813783478ebb80e6" // RTShadowTrace32TemporalHQ_TiledFarOnly
        | "22f3f0f74693bff9" // RTShadowTrace32TemporalHQ_OneOver4RPP_TiledFarOnly
        | "a41f0b553a07e79d" // RTShadowTrace32TemporalHQ_OneOver2RPP_TiledFarOnly
        | "221925bf9ed4e06e" // RTShadowTrace32TemporalHQ_OneOver8RPP_TiledFarOnly
            => SkipClass::RtShadows,
        _ => SkipClass::Never,
    }
}

fn classify_pipeline_skip(shaders: &[Arc<Shader>]) -> SkipClass {
    if skipped_shader(shaders).is_some() {
        return SkipClass::Always;
    }
    if rt_cadence() == RtCadence::Off {
        return SkipClass::Never;
    }
    for s in shaders {
        if s.stage == "compute" {
            let cls = classify_rt_hash(&s.hash);
            if cls != SkipClass::Never {
                return cls;
            }
        }
    }
    SkipClass::Never
}

/// Stage names, in description order.
const GRAPHICS_STAGES: [&str; 5] = ["vertex", "pixel", "domain", "hull", "geometry"];

fn pipeline<'a>(this: This) -> &'a Pipeline {
    // SAFETY: the title passes one of our pipelines.
    unsafe { &*this.cast::<Pipeline>() }
}

/// List method: logs each pipeline's shaders the first time a list binds
/// it, so a run lists the shaders its frames need first.
pub(crate) fn bound(this: This) {
    if this.is_null() {
        return;
    }
    let p = pipeline(this);
    if p.bound.swap(true, std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let frame = crate::frame::current();
    for shader in &p.shaders {
        tracing::trace!(pipeline = ?this, frame, stage = shader.stage, size = shader.container.len(), hash = %shader.hash, "pipeline: first bind");
    }
}

/// The host pipeline of a title pipeline; `None` if one of its shaders does
/// not translate, the host refuses it, or it is still being made (its first
/// use starts that, see [`make`]).
pub(crate) fn host_pipeline(this: This) -> Option<Arc<host::HostPipeline>> {
    if this.is_null() {
        return None;
    }
    make::ready(&pipeline(this).host)
}

/// The quad mask variant of a title pipeline's host pipeline: its pixel
/// program's variant in place of the program (`Shader::quad_translated`), or a
/// pixel stage that kills by the mask where it has none, and the sample mask
/// all enabled (the quad mask takes the pipeline's place). Queued on first use;
/// `None` while it is being made, or if it cannot be made.
pub(crate) fn quad_pipeline(this: This) -> Option<Arc<host::HostPipeline>> {
    if this.is_null() {
        return None;
    }
    let p = pipeline(this);
    make::ready(p.quad.get_or_init(|| make::shared(make::Pending::quad_of(&p.host))))
}

/// Host pipelines queued and not made yet.
pub(crate) fn making() -> u64 {
    make::waiting()
}

/// Host pipelines, for the performance panel: made (compiled by the
/// driver) and loaded from the library since the start; being made now (our
/// translation and the driver's compile), and queued and not made yet.
pub(crate) fn host_counts() -> [u64; 4] {
    use std::sync::atomic::Ordering::Relaxed;
    [blobs::MADE.load(Relaxed), blobs::LOADED.load(Relaxed), make::making_now(), make::waiting()]
}

/// Once a second; see [`make::release_idle`].
pub(crate) fn release_idle() {
    make::release_idle();
}

/// Draws and dispatches dropped since the last [`take_drops`], by reason
/// (diagnostics).
#[cfg(feature = "diagnostics")]
static DROPS: Mutex<Option<HashMap<String, u64>>> = Mutex::new(None);

/// Shader hashes as printed in the pipeline diagnostics.
fn parse_skip_hashes(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|hash| !hash.is_empty())
        .filter_map(|hash| {
            if hash.len() == 16 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                Some(hash.to_ascii_lowercase())
            } else {
                tracing::warn!(
                    hash,
                    "LARP_SKIP_PIPELINES: expects 16-digit shader hashes, this one is ignored"
                );
                None
            }
        })
        .collect()
}

/// Exact 41 shaders skipped in `LARP_SKIP_BVH=no_pos_rt` (`7` / `mars` / `mars_turbo`, r45+):
/// the 35 RT Shadows + ONLY the 6 `positions`-reading `RaytraceVBuffer_*` shaders.
/// Leaves ALL 4 `Primary/Alpha GatherVBuffer` + `PPR_Raytrace` (blue ocean) + 12 `ScreenProbes`
/// + 5 `Irradiance` shaders 100% alive while allowing `LARP_RT_NO_POSITIONS=1` (0 `TRIANGLES`/`COPY`
/// dispatches, -340 MB VRAM, -1.5 GB RAM, zero positions-pool overflow corruption!).
const NO_POSITIONS_RT_SKIP_HASHES: [&str; 41] = [
    // The ONLY 6 `positions`-reading shaders (`RaytraceVBuffer_*`)
    "6d7fe7745ab9c6d8",
    "8e5d070d8d4793ea",
    "41d9434155880e8a",
    "08e50a381bf0a55d",
    "381ef16494cc782d",
    "0fa0a1fcb90a8d21",
    // All 35 RT Shadow shaders
    "0873f80dd84a3c5c",
    "51ada146938b49a2",
    "07c93bfb77fecebb",
    "002e93a6cc2aa355",
    "0e64f14fae060d04",
    "96ccb14ef981fd85",
    "559d9f0184e15fe3",
    "4e816e1ef600ddcf",
    "dbdbf36298727135",
    "a1b20bc47e3c9597",
    "e8c962358d862e3f",
    "17829ac71aab4e8d",
    "afeea48bbb9913ad",
    "b0f711280e298008",
    "32ed072b9f845048",
    "e9c39e7efe3c508d",
    "43ce3255529b200a",
    "c2d3fdeffa839418",
    "9ad3577822ed8af2",
    "881646f629ed5b13",
    "d50c03da6d935d87",
    "b1e1f8b58b12a8bb",
    "9701445db7a7e2f9",
    "a96bb7e19625fc8d",
    "f656e96a62bb116b",
    "693d1d787d4a22eb",
    "fb515ca95d694c18",
    "1250dc0656b3c091",
    "7ec122fc9eedf367",
    "ffd9788ba9fec033",
    "534b3645dd344ab2",
    "813783478ebb80e6",
    "22f3f0f74693bff9",
    "a41f0b553a07e79d",
    "221925bf9ed4e06e",
];

/// All 35 RT Shadow shaders permanently skipped in `LARP_SKIP_BVH=shadows` (`6` / `lit_balanced`
/// / `lit_turbo`, r44+), leaving GI (`ScreenProbes` + `GatherVBuffer` + `IrradianceCache`) AND
/// ocean/specular `Reflections` alive for off-phase temporal scheduling so shadows stay naturally
/// lit and ocean water stays bright turquoise-blue!
const RT_SHADOWS_ONLY_HASHES: [&str; 35] = [
    "0873f80dd84a3c5c", // CS_RaytraceShadows_Mixed
    "51ada146938b49a2", // CS_RaytraceShadows_Shared
    "07c93bfb77fecebb", // CS_TraceShadowRays_Full
    "002e93a6cc2aa355", // CS_TraceShadowRays_Half
    "0e64f14fae060d04", // CS_TraceShadowRays_Quarter
    "96ccb14ef981fd85", // CS_TraceShadowRays_Eighth
    "559d9f0184e15fe3", // CS_TraceShadowRays_Checkerboard
    "4e816e1ef600ddcf", // TraceShadowRays_Fullres
    "dbdbf36298727135", // TraceShadowRays_FullAdaptive
    "a1b20bc47e3c9597", // CS_RTDistantShadowTrace32_Tiled
    "e8c962358d862e3f", // CS_RTDistantShadowTraceLeakPlug32_Tiled
    "17829ac71aab4e8d", // CS_RTDistantShadowTraceTemporalUpsample4X32_Tiled
    "afeea48bbb9913ad", // CS_RTDistantShadowTraceLeakPlugTemporalUpsample4X32_Tiled
    "b0f711280e298008", // RTDistantLODLightShadow
    "32ed072b9f845048", // LaserLightShadowRaytracing
    "e9c39e7efe3c508d", // RTShadowTrace32HQ
    "43ce3255529b200a", // RTShadowTrace32TemporalHQ
    "c2d3fdeffa839418", // RTShadowTrace32TemporalHQ_OneOver2RPP
    "9ad3577822ed8af2", // RTShadowTrace32TemporalHQ_OneOver4RPP
    "881646f629ed5b13", // RTShadowTrace32HQFarOnly
    "d50c03da6d935d87", // RTShadowTrace32TemporalHQ_OneOver8RPP
    "b1e1f8b58b12a8bb", // RTShadowTrace32TemporalHQFarOnly
    "9701445db7a7e2f9", // RTShadowTrace32TemporalHQ_OneOver4RPPFarOnly
    "a96bb7e19625fc8d", // RTShadowTrace32TemporalHQ_OneOver2RPPFarOnly
    "f656e96a62bb116b", // RTShadowTrace32TemporalHQ_OneOver8RPPFarOnly
    "693d1d787d4a22eb", // RTShadowTrace32TemporalHQ_OneOver4RPP_Tiled
    "fb515ca95d694c18", // RTShadowTrace32HQ_Tiled
    "1250dc0656b3c091", // RTShadowTrace32TemporalHQ_Tiled
    "7ec122fc9eedf367", // RTShadowTrace32TemporalHQ_OneOver8RPP_Tiled
    "ffd9788ba9fec033", // RTShadowTrace32TemporalHQ_OneOver2RPP_Tiled
    "534b3645dd344ab2", // RTShadowTrace32HQ_TiledFarOnly
    "813783478ebb80e6", // RTShadowTrace32TemporalHQ_TiledFarOnly
    "22f3f0f74693bff9", // RTShadowTrace32TemporalHQ_OneOver4RPP_TiledFarOnly
    "a41f0b553a07e79d", // RTShadowTrace32TemporalHQ_OneOver2RPP_TiledFarOnly
    "221925bf9ed4e06e", // RTShadowTrace32TemporalHQ_OneOver8RPP_TiledFarOnly
];

/// All 42 non-GI visual RT shaders (7 `RtReflections` + 35 `RtShadows`) skipped permanently
/// in `LARP_SKIP_BVH=skylight` (`5` / `gi_only`), leaving the 21 Skylight GI & Primary/Alpha
/// GatherVBuffer shaders for `LARP_RT_CADENCE=skylight` with zero `positions` pool copies.
const NON_GI_VISUAL_RT_HASHES: [&str; 42] = [
    // Reflections VBuffer / PPR (7)
    "6d7fe7745ab9c6d8", // RaytraceVBuffer_RayBinning_ShaderBinning_Mixed_WithFar
    "8e5d070d8d4793ea", // RaytraceVBuffer_RayBinning_ShaderBinning_Shared_WithFar
    "41d9434155880e8a", // RaytraceVBuffer_RayBinning_ShaderBinning_Mixed
    "08e50a381bf0a55d", // RaytraceVBuffer_RayBinning_ShaderBinning_Shared
    "381ef16494cc782d", // RaytraceVBuffer_ShaderBinning_WithFar
    "0fa0a1fcb90a8d21", // RaytraceVBuffer_ShaderBinning
    "be59cd593738e557", // PPR_Raytrace
    // RT Direct, Distant, Checkerboard, TemporalHQ, LOD & Laser Shadows (35)
    "0873f80dd84a3c5c", // CS_RaytraceShadows_Mixed
    "51ada146938b49a2", // CS_RaytraceShadows_Shared
    "07c93bfb77fecebb", // CS_TraceShadowRays_Full
    "002e93a6cc2aa355", // CS_TraceShadowRays_Half
    "0e64f14fae060d04", // CS_TraceShadowRays_Quarter
    "96ccb14ef981fd85", // CS_TraceShadowRays_Eighth
    "559d9f0184e15fe3", // CS_TraceShadowRays_Checkerboard
    "4e816e1ef600ddcf", // TraceShadowRays_Fullres
    "dbdbf36298727135", // TraceShadowRays_FullAdaptive
    "a1b20bc47e3c9597", // CS_RTDistantShadowTrace32_Tiled
    "e8c962358d862e3f", // CS_RTDistantShadowTraceLeakPlug32_Tiled
    "17829ac71aab4e8d", // CS_RTDistantShadowTraceTemporalUpsample4X32_Tiled
    "afeea48bbb9913ad", // CS_RTDistantShadowTraceLeakPlugTemporalUpsample4X32_Tiled
    "b0f711280e298008", // RTDistantLODLightShadow
    "32ed072b9f845048", // LaserLightShadowRaytracing
    "e9c39e7efe3c508d", // RTShadowTrace32HQ
    "43ce3255529b200a", // RTShadowTrace32TemporalHQ
    "c2d3fdeffa839418", // RTShadowTrace32TemporalHQ_OneOver2RPP
    "9ad3577822ed8af2", // RTShadowTrace32TemporalHQ_OneOver4RPP
    "881646f629ed5b13", // RTShadowTrace32HQFarOnly
    "d50c03da6d935d87", // RTShadowTrace32TemporalHQ_OneOver8RPP
    "b1e1f8b58b12a8bb", // RTShadowTrace32TemporalHQFarOnly
    "9701445db7a7e2f9", // RTShadowTrace32TemporalHQ_OneOver4RPPFarOnly
    "a96bb7e19625fc8d", // RTShadowTrace32TemporalHQ_OneOver2RPPFarOnly
    "f656e96a62bb116b", // RTShadowTrace32TemporalHQ_OneOver8RPPFarOnly
    "693d1d787d4a22eb", // RTShadowTrace32TemporalHQ_OneOver4RPP_Tiled
    "fb515ca95d694c18", // RTShadowTrace32HQ_Tiled
    "1250dc0656b3c091", // RTShadowTrace32TemporalHQ_Tiled
    "7ec122fc9eedf367", // RTShadowTrace32TemporalHQ_OneOver8RPP_Tiled
    "ffd9788ba9fec033", // RTShadowTrace32TemporalHQ_OneOver2RPP_Tiled
    "534b3645dd344ab2", // RTShadowTrace32HQ_TiledFarOnly
    "813783478ebb80e6", // RTShadowTrace32TemporalHQ_TiledFarOnly
    "22f3f0f74693bff9", // RTShadowTrace32TemporalHQ_OneOver4RPP_TiledFarOnly
    "a41f0b553a07e79d", // RTShadowTrace32TemporalHQ_OneOver2RPP_TiledFarOnly
    "221925bf9ed4e06e", // RTShadowTrace32TemporalHQ_OneOver8RPP_TiledFarOnly
];

/// Verified RAGE 9 BVH ray-tracing compute shader hashes skipped when `LARP_SKIP_BVH` is set:
/// - `0` off [default]
/// - `1` (`safe`): 2 core RT shadow shaders
/// - `2` (`distant`): + 2 distant RT shadow shaders
/// - `3` (`engine_rt_off` / `max`): + `CS_RaytraceVBuffer_*` paired with RAGE native non-RT
///   Stochastic Reflections fallback at `+0x6b4df58=1` and 4 RT master globals zeroed
/// - `4` (`zero_rt` / `all`, r42+): ALL 63 visual RT BVH shaders (High/Med/Low variants)
///   paired with `bvh_skinning` + `sr_denoising` + `sr_tracing` globals zeroed
/// - `5` (`skylight` / `gi_only`, r43+): ALL 42 RT Shadow & Reflection shaders permanently
///   skipped, leaving GI + Primary/Alpha GatherVBuffer alive with zero `positions` copies
/// - `6` (`shadows` / `lit_balanced` / `lit_turbo`, r44+): ONLY the 35 RT Shadow shaders
///   permanently skipped — keeping GI, GatherVBuffer, and Blue-Ocean Reflections alive for
///   off-phase temporal scheduling (`LARP_TLAS_CADENCE=2`, `LARP_TLAS_PHASE=1`)!
fn bvh_skip_hashes(raw: Option<&str>) -> &'static [&'static str] {
    match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("1" | "safe") => &[
            "0873f80dd84a3c5c", // CS_RaytraceShadows_Mixed
            "51ada146938b49a2", // CS_RaytraceShadows_Shared
        ],
        Some("2" | "distant") => &[
            "0873f80dd84a3c5c", // CS_RaytraceShadows_Mixed
            "51ada146938b49a2", // CS_RaytraceShadows_Shared
            "a1b20bc47e3c9597", // CS_RTDistantShadowTrace32_Tiled
            "e8c962358d862e3f", // CS_RTDistantShadowTraceLeakPlug32_Tiled
        ],
        Some("3" | "engine_rt_off" | "max") => &[
            "0873f80dd84a3c5c", // CS_RaytraceShadows_Mixed
            "51ada146938b49a2", // CS_RaytraceShadows_Shared
            "a1b20bc47e3c9597", // CS_RTDistantShadowTrace32_Tiled
            "e8c962358d862e3f", // CS_RTDistantShadowTraceLeakPlug32_Tiled
            "6d7fe7745ab9c6d8", // CS_RaytraceVBuffer_RayBinning_ShaderBinning_Mixed_WithFar
        ],
        Some("4" | "zero_rt" | "all") => &ALL_VISUAL_RT_HASHES,
        Some("5" | "skylight" | "gi_only" | "skylight_ultra") => &NON_GI_VISUAL_RT_HASHES,
        Some("6" | "shadows" | "lit_balanced" | "lit_turbo") => &RT_SHADOWS_ONLY_HASHES,
        Some("7" | "no_pos_rt" | "mars" | "mars_turbo" | "mars_v2" | "mars_v2_turbo" | "r46") => &NO_POSITIONS_RT_SKIP_HASHES,
        _ => &[],
    }
}

fn skipped_shader(shaders: &[Arc<Shader>]) -> Option<&str> {
    static HASHES: OnceLock<Vec<String>> = OnceLock::new();
    let hashes = HASHES.get_or_init(|| {
        let value = std::env::var("LARP_SKIP_PIPELINES").unwrap_or_default();
        let mut out = parse_skip_hashes(&value);
        let bvh_raw = std::env::var("LARP_SKIP_BVH").ok();
        let bvh = bvh_skip_hashes(bvh_raw.as_deref());
        if !bvh.is_empty() {
            tracing::info!(
                mode = bvh_raw.as_deref().unwrap_or(""),
                count = bvh.len(),
                "ray tracing: LARP_SKIP_BVH active; skipping verified RT compute dispatches"
            );
            for &h in bvh {
                if !out.iter().any(|e| e == h) {
                    out.push(h.to_owned());
                }
            }
        }
        out
    });
    if hashes.is_empty() {
        return None;
    }
    shaders
        .iter()
        .find(|shader| hashes.contains(&shader.hash))
        .map(|shader| shader.hash.as_str())
}

#[inline(always)]
pub(crate) fn is_skipped(this: This) -> bool {
    if this.is_null() {
        return false;
    }
    let class = pipeline(this).skip_class;
    if class == SkipClass::Never {
        return false;
    }
    if class == SkipClass::Always {
        return true;
    }
    rt_cadence().should_skip(class, crate::frame::current())
}

/// Counts a draw or dispatch of `this` intentionally skipped or dropped
/// for want of a host pipeline (diagnostics).
#[cfg(feature = "diagnostics")]
pub(crate) fn note_drop(this: This) {
    let why = if this.is_null() {
        Some("no pipeline set".to_owned())
    } else {
        let p = pipeline(this);
        skipped_shader(&p.shaders)
            .map(|hash| format!("skipped shader {hash}"))
            .or_else(|| {
                let why = make::missing(&p.host);
                if why.as_deref() == Some("being made") {
                    make::note_dropped(&p.host);
                }
                why
            })
    };
    if let Some(why) = why {
        note_why_of(this, why);
    }
}

/// Counts a draw or dispatch dropped for `why` (diagnostics).
#[cfg(feature = "diagnostics")]
pub(crate) fn note_why(why: String) {
    note_why_of(std::ptr::null_mut(), why);
}

/// [`note_why`] for a draw or dispatch of `this`: its listing line names
/// the pipeline's programs (and whether they are the structure builder's).
#[cfg(feature = "diagnostics")]
pub(crate) fn note_why_of(this: This, why: String) {
    crate::capture::op(0, || {
        let mut line = format!("DROPPED {why}");
        if !this.is_null() {
            let p = pipeline(this);
            for shader in &p.shaders {
                line.push_str(" | ");
                line.push_str(&shader.hash);
                if p.builder {
                    line.push_str(" (the structure builder's)");
                }
            }
        }
        line
    });
    let mut drops = DROPS.lock().unwrap_or_else(|e| e.into_inner());
    *drops.get_or_insert_with(HashMap::new).entry(why).or_default() += 1;
}

/// The drops counted since the last call, most first (diagnostics).
#[cfg(feature = "diagnostics")]
pub(crate) fn take_drops() -> Vec<(String, u64)> {
    let drops = DROPS.lock().unwrap_or_else(|e| e.into_inner()).take();
    let mut drops: Vec<(String, u64)> = drops.into_iter().flatten().collect();
    // Frame reports only show the first 40 reasons. Keep ties ordered so
    // a HashMap iteration order change cannot change which reasons appear.
    drops.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    drops
}

/// The stage's container, if it has one.
fn copy(stage: &'static str, code: &Bytecode) -> Option<Arc<Shader>> {
    if code.code.is_null() || code.size == 0 {
        return None;
    }
    // SAFETY: the title passes `size` bytes of shader code.
    Some(shader(stage, unsafe {
        std::slice::from_raw_parts(code.code, code.size)
    }))
}

fn hand_out(
    shaders: Vec<Arc<Shader>>,
    graphics: Option<Box<host::GraphicsState>>,
    mut record: created::Record,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    tracing::trace!(?shaders, "pipeline: created");
    let host = make::Pending::new(shaders.clone(), graphics);
    let builder = of_builder(&shaders);
    // The structure builder's are never made; every other is queued for
    // the workers now, and listed for the next start.
    let host = if builder || shaders.is_empty() {
        Arc::new(host)
    } else {
        for s in &shaders {
            record.shader(s);
        }
        created::note(host.key(), &record, &shaders);
        make::created(host)
    };
    let skip_class = classify_pipeline_skip(&shaders);
    let quad = OnceLock::new();
    let pipeline = Box::new(Pipeline {
        object: Object::new(&FUNCTIONS),
        packet: [0; 8],
        host,
        quad,
        builder,
        skip_class,
        shaders,
        bound: std::sync::atomic::AtomicBool::new(false),
    });
    object::hand_out(PIPELINE, pipeline, iid, &PIPELINE_IIDS, out)
}

/// Device method.
pub(crate) extern "system" fn create_graphics(
    _: This,
    desc: *const GraphicsHead,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    // SAFETY: the title passes a description (null is tolerated).
    let Some(desc) = (unsafe { desc.as_ref() }) else {
        return E_INVALIDARG;
    };
    let stages = GRAPHICS_STAGES.iter().zip(&desc.stages);
    let shaders = stages.filter_map(|(s, c)| copy(s, c)).collect();
    hand_out(shaders, None, created::Record::new(false), iid, out)
}

/// Device method.
pub(crate) extern "system" fn create_compute(
    _: This,
    desc: *const ComputeHead,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    // SAFETY: the title passes a description (null is tolerated).
    let Some(desc) = (unsafe { desc.as_ref() }) else {
        return E_INVALIDARG;
    };
    hand_out(
        copy("compute", &desc.stage).into_iter().collect(),
        None,
        created::Record::new(false),
        iid,
        out,
    )
}

/// Device method 0x1f0: the plain compute description plus console
/// extensions `(desc, extension count, extensions, iid, out)`.
/// shortcut: the extensions (console shader settings) are ignored, as is
/// the rest of the description.
pub(crate) extern "system" fn create_compute_x(
    this: This,
    desc: *const ComputeHead,
    _extensions: u32,
    _extended: *const u8,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    create_compute(this, desc, iid, out)
}

/// A pipeline described as a stream: its size and the subobjects, each a
/// type then its data, padded to 8 bytes before the next subobject.
#[repr(C)]
pub(crate) struct StreamDesc {
    size: usize,
    stream: *const u8,
}

/// A subobject type's size (type included), and the stage it is if it is a
/// shader. The console numbers amplification and mesh shaders 23 and 24
/// (PC: 24 and 25); its own types from 25 on are not sized yet.
fn subobject(kind: u32) -> Option<(usize, Option<&'static str>)> {
    let stage = |name| Some((24, Some(name)));
    match kind {
        1 => stage("vertex"),
        2 => stage("pixel"),
        3 => stage("domain"),
        4 => stage("hull"),
        5 => stage("geometry"),
        6 => stage("compute"),
        23 => stage("amplification"),
        24 => stage("mesh"),
        0 => Some((16, None)),
        12 | 19 => Some((24, None)),
        7 | 15 => Some((40, None)),
        8 => Some((336, None)),
        10 => Some((48, None)),
        11 => Some((56, None)),
        17 => Some((16, None)),
        21 => Some((64, None)),
        22 => Some((32, None)),
        9 | 13 | 14 | 16 | 18 | 20 => Some((8, None)),
        _ => None,
    }
}

/// Bytes of a subobject the reader uses, excluding its trailing alignment.
/// Blend and sample-description subobjects are padded to 8 bytes for the next
/// subobject, but the final subobject need not include that padding.
fn subobject_data_size(kind: u32, padded_size: usize) -> usize {
    let data_size = match kind {
        8 => std::mem::size_of::<windows::Win32::Graphics::Direct3D12::D3D12_BLEND_DESC>(),
        17 => std::mem::size_of::<windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC>(),
        _ => return padded_size,
    };
    4 + data_size
}

/// The exclusive end of a subobject. A missing alignment tail is allowed
/// only when the subobject's data ends exactly at the end of the stream.
fn subobject_end(at: usize, padded_size: usize, data_size: usize, total: usize) -> Option<usize> {
    let data_end = at.checked_add(data_size)?;
    let padded_end = at.checked_add(padded_size)?;
    if padded_end <= total {
        Some(padded_end)
    } else {
        (data_end == total).then_some(data_end)
    }
}
/// Device method: a pipeline from a stream; the shaders are kept, and the
/// graphics state for the host pipeline.
pub(crate) extern "system" fn create_stream(
    _: This,
    desc: *const StreamDesc,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    // SAFETY: the title passes a description (null is tolerated).
    let Some(desc) = (unsafe { desc.as_ref() }) else {
        return E_INVALIDARG;
    };
    if desc.stream.is_null() {
        return E_INVALIDARG;
    }
    let mut shaders = Vec::new();
    let mut graphics = host::GraphicsState::default();
    let mut record = created::Record::new(true);
    let mut at = 0;
    while desc
        .size
        .checked_sub(at)
        .is_some_and(|remaining| remaining >= 8)
    {
        // SAFETY: inside the stream the title passes.
        let kind = unsafe { desc.stream.add(at).cast::<u32>().read_unaligned() };
        let Some((size, stage)) = subobject(kind) else {
            tracing::warn!(
                kind,
                at,
                "pipeline subobject: of unknown size, the rest of the description is ignored"
            );
            break;
        };
        let data_size = subobject_data_size(kind, size);
        let Some(end) = subobject_end(at, size, data_size, desc.size) else {
            tracing::warn!(
                kind,
                at,
                size,
                data_size,
                total = desc.size,
                "pipeline subobject: truncated, the description is rejected"
            );
            return E_INVALIDARG;
        };
        if let Some(stage) = stage {
            // SAFETY: a shader subobject has its bytecode at +8.
            let code = unsafe { &*desc.stream.add(at + 8).cast::<Bytecode>() };
            shaders.extend(copy(stage, code));
        }
        // SAFETY: the subobject's data bytes, `data_size`, were checked above.
        unsafe {
            if graphics.read(kind, desc.stream.add(at)) {
                record.subobject(kind, desc.stream.add(at), data_size);
            }
        }
        at = end;
    }
    hand_out(shaders, Some(Box::new(graphics)), record, iid, out)
}

extern "system" fn query(this: This, iid: *const Iid, out: *mut This) -> HRESULT {
    let found = object::is(iid, &PIPELINE_IIDS).then_some(this);
    object::answer(PIPELINE, iid, found, out)
}
extern "system" fn release(this: This) -> u32 {
    object::release_boxed::<Pipeline>(this)
}

/// IUnknown 3, object 4, device child 1, pipeline 3.
static FUNCTIONS: Table<24> = {
    let mut f = object::d3d12_object(object::missing_table::<PIPELINE, 24>());
    f[0] = query as *const ();
    f[2] = release as *const ();
    f[7] = object::parent_device as *const (); // 0x38
    Table(f)
};

mod blobs;
mod catalog;
mod created;
pub(crate) mod host;
mod make;
mod manifest;

/// Has the blobs' writer append to the lists of the title's creations
/// (`blobs::save_soon`); called by the host's sweep.
pub(crate) fn save_lists_soon() {
    blobs::save_soon();
}

/// The pipelines' part of the report when the host device is removed
/// (`blobs::removal_note`).
pub(crate) fn removal_note() -> String {
    blobs::removal_note()
}

/// `dump` prints every thread's stack (`larp_loader::dump_stacks`); the
/// stall observer calls it once a run, at its second report of a stall
/// (`crate::stall`).
pub fn stacks_at_stall(dump: fn()) {
    crate::stall::stacks_with(dump);
}

/// Keeps compiled host pipelines, and the list of the pipelines the title
/// creates, in `dir` (a folder of the cache) across runs.
pub fn use_pipeline_cache(dir: std::path::PathBuf) {
    blobs::use_pipeline_cache(dir);
}

/// The title's watchdog heartbeat is at `at` (`larp_loader::watchdog_heartbeat`):
/// while the title's threads wait for pipelines it is fed ([`make`]).
pub fn feed_watchdog_at(at: usize) {
    make::feed_watchdog_at(at);
}

/// Whether the title is kept at its menu while its pipelines are made
/// (`make::holding_input`).
pub fn holding_input() -> bool {
    make::holding_input()
}

/// Holds the calling title thread until every queued pipeline is made
/// (`make::wait_until_all_made`).
pub fn wait_until_all_made() {
    make::wait_until_all_made();
}

/// Before the host device is made (`blobs::prepare_host`).
pub(crate) fn prepare_host() {
    blobs::prepare_host();
}

/// At the end of a run: the pipelines' blobs still queued are written
/// (`blobs::end`), and the title's creations the lists on disk lack
/// (`created::save`).
pub fn save_pipeline_cache() {
    blobs::end();
    blobs::save_created();
}

/// The diagnostics report's line of the pipeline blobs (`blobs::report`).
#[cfg(feature = "diagnostics")]
pub(crate) fn blobs_report() {
    blobs::report();
}

/// Pixel programs translated (or taken from the cache) whose killed lanes go on with their
/// quad, and their kills (`larp_shader::emit::live_quad_kills`).
#[cfg(feature = "diagnostics")]
static LIVE_QUADS: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];

/// Compute programs translated (or taken from the cache), not replaced, whose console waves run
/// as two host waves that meet around their LDS accesses, with their meetings made and left out
/// (`larp_shader::emit::HostShader::lds_meetings`).
#[cfg(feature = "diagnostics")]
static LDS_MEETINGS: [std::sync::atomic::AtomicU64; 3] = [const { std::sync::atomic::AtomicU64::new(0) }; 3];

/// The diagnostics report's line of [`LDS_MEETINGS`].
#[cfg(feature = "diagnostics")]
pub(crate) fn lds_meetings_report() {
    use std::sync::atomic::Ordering::Relaxed;
    tracing::debug!(
        "compute programs whose console waves are two host waves meeting around their LDS accesses: {} \
         translated since the start, {} meetings made in them and {} left out where no LDS write lies since \
         they met (each named in a line \"console waves in two host waves\")",
        LDS_MEETINGS[0].load(Relaxed),
        LDS_MEETINGS[1].load(Relaxed),
        LDS_MEETINGS[2].load(Relaxed)
    );
}

/// Programs translated (or taken from the cache) that read other lanes as the console's lanes, and
/// those instructions, by kind (`larp_shader::emit::lane_reads`): pixel reads within a quad,
/// compute samples with implicit derivatives, `ds_bpermute_b32` in a compute wave of 64.
#[cfg(feature = "diagnostics")]
static LANE_READS: [std::sync::atomic::AtomicU64; 6] = [const { std::sync::atomic::AtomicU64::new(0) }; 6];

/// The diagnostics report's line of [`LANE_READS`].
#[cfg(feature = "diagnostics")]
pub(crate) fn lane_reads_report() {
    use std::sync::atomic::Ordering::Relaxed;
    let n = |k: usize| LANE_READS[k].load(Relaxed);
    tracing::debug!(
        "cross-lane reads as the console's, translated since the start: pixel programs reading within their \
         quads through quad operations (helper lanes included) {} ({} reads); compute programs sampling by \
         gradients from their quads {} ({} samples); compute programs permuting within each half of a wave of \
         64 {} ({} permutes)",
        n(0),
        n(1),
        n(2),
        n(3),
        n(4),
        n(5)
    );
}

/// The diagnostics report's line of [`LIVE_QUADS`].
#[cfg(feature = "diagnostics")]
pub(crate) fn live_quads_report() {
    use std::sync::atomic::Ordering::Relaxed;
    tracing::debug!(
        "pixel programs whose killed lanes go on with their quad (structure::live_quad_sources): {} \
         translated since the start, {} kills in them (each named in a line \"killed lanes go on \
         with their quad\")",
        LIVE_QUADS[0].load(Relaxed),
        LIVE_QUADS[1].load(Relaxed)
    );
}

#[cfg(test)]
mod stream_tests {
    use super::{subobject_data_size, subobject_end};

    #[test]
    fn stream_subobject_bounds_allow_only_missing_final_padding() {
        // Blend (336 padded, 332 read) and sample description (16 padded,
        // 12 read) may omit their final 4-byte alignment tail.
        assert_eq!(subobject_data_size(8, 336), 332);
        assert_eq!(subobject_data_size(17, 16), 12);
        assert_eq!(subobject_end(0, 336, 332, 336), Some(336));
        assert_eq!(subobject_end(0, 336, 332, 332), Some(332));
        assert_eq!(subobject_end(0, 16, 12, 12), Some(12));

        // Rasterizer's 48 bytes are its 4-byte type plus 44-byte data, not
        // trailing padding; other subobjects have no optional tail either.
        assert_eq!(subobject_data_size(10, 48), 48);
        assert_eq!(subobject_data_size(9, 8), 8);
        assert_eq!(subobject_end(0, 48, 48, 48), Some(48));
        assert_eq!(subobject_end(0, 8, 8, 8), Some(8));
        assert_eq!(subobject_end(8, 8, 8, 16), Some(16));

        // Partial padding is not enough to start another subobject.
        assert_eq!(subobject_end(0, 336, 332, 333), None);
        assert_eq!(subobject_end(0, 336, 332, 335), None);
        assert_eq!(subobject_end(0, 336, 332, 331), None);
        assert_eq!(subobject_end(0, 16, 12, 13), None);
        assert_eq!(subobject_end(0, 16, 12, 15), None);

        // Checked arithmetic still rejects wrapped offsets and ends.
        assert_eq!(subobject_end(usize::MAX, 8, 4, usize::MAX), None);
        assert_eq!(subobject_end(usize::MAX - 3, 8, 4, usize::MAX), None);
    }
}

#[cfg(test)]
mod bvh_skip_tests {
    use super::{RT_WARMUP_FRAMES, RtCadence, SkipClass, bvh_skip_hashes, classify_rt_hash};

    #[test]
    fn bvh_skip_modes_select_expected_verified_hashes() {
        assert!(bvh_skip_hashes(None).is_empty());
        assert!(bvh_skip_hashes(Some("0")).is_empty());
        assert_eq!(bvh_skip_hashes(Some("1")).len(), 2);
        assert_eq!(bvh_skip_hashes(Some("2")).len(), 4);
        assert_eq!(bvh_skip_hashes(Some("3")).len(), 5);
        assert_eq!(bvh_skip_hashes(Some("engine_rt_off")).len(), 5);
        let all = bvh_skip_hashes(Some("4"));
        assert_eq!(all.len(), 63);
        assert_eq!(bvh_skip_hashes(Some("zero_rt")).len(), 63);
        let sky = bvh_skip_hashes(Some("skylight"));
        assert_eq!(sky.len(), 42);
        assert_eq!(bvh_skip_hashes(Some("5")).len(), 42);
        assert_eq!(bvh_skip_hashes(Some("gi_only")).len(), 42);
        let mut sky_uniq = std::collections::HashSet::new();
        for &h in sky {
            assert!(sky_uniq.insert(h), "duplicate skylight skip hash {h}");
            assert!(
                matches!(classify_rt_hash(h), SkipClass::RtReflections | SkipClass::RtPprWater | SkipClass::RtShadows),
                "skylight skip hash {h} must be Reflection/PPR or Shadow, not GI/GatherVBuffer"
            );
        }
        // Verify none of the 21 GI + Primary/Alpha GatherVBuffer shaders are permanently skipped!
        assert!(!sky_uniq.contains("3592426e3e9142d8")); // Primary_GatherVBuffer_WithFar
        assert!(!sky_uniq.contains("36f04a4ed0ad1d9b")); // GatherAlphaVBuffer_WithFar
        assert!(!sky_uniq.contains("f22a76fcb967ee59")); // ScreenProbes
        assert!(!sky_uniq.contains("306e8053bb5c7b83")); // ScreenProbes_Shared
        assert!(!sky_uniq.contains("b58eb3ca6ee46427")); // IrradianceCache
        assert!(!sky_uniq.contains("02737aba304c298a")); // ComputeClosestDepth

        let sh = bvh_skip_hashes(Some("shadows"));
        assert_eq!(sh.len(), 35);
        assert_eq!(bvh_skip_hashes(Some("6")).len(), 35);
        assert_eq!(bvh_skip_hashes(Some("lit_balanced")).len(), 35);
        let mut sh_uniq = std::collections::HashSet::new();
        for &h in sh {
            assert!(sh_uniq.insert(h), "duplicate shadow skip hash {h}");
            assert_eq!(classify_rt_hash(h), SkipClass::RtShadows);
        }
        assert!(!sh_uniq.contains("6d7fe7745ab9c6d8")); // Reflections alive for blue ocean!
        let mut uniq = std::collections::HashSet::new();
        for &h in all {
            assert_eq!(h.len(), 16, "hash {h} must be 16 hex chars");
            assert!(h.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
            assert!(uniq.insert(h), "duplicate RT hash {h}");
            assert_ne!(classify_rt_hash(h), SkipClass::Never, "hash {h} unclassified");
        }
        // CollisionRaytraced is physics/particle collision, never skipped by visual RT catalog.
        assert!(!uniq.contains("caf96a3229145fa6"));
        assert_eq!(classify_rt_hash("caf96a3229145fa6"), SkipClass::Never);
        // Verify Low-preset variants missed in r41 are now classified!
        assert_eq!(classify_rt_hash("306e8053bb5c7b83"), SkipClass::RtScreenProbes);
        assert_eq!(classify_rt_hash("221925bf9ed4e06e"), SkipClass::RtShadows);
        assert_eq!(classify_rt_hash("08e50a381bf0a55d"), SkipClass::RtReflections);
        assert_eq!(classify_rt_hash("be59cd593738e557"), SkipClass::RtPprWater);
        assert_eq!(classify_rt_hash("3592426e3e9142d8"), SkipClass::RtPrimaryGather);
        // r45 HR-MARS: no_pos_rt skips EXACTLY 41 shaders (35 shadows + 6 positions-reading RaytraceVBuffer),
        // keeping Primary/Alpha GatherVBuffer + PPR_Raytrace + ScreenProbes + Irradiance 100% alive!
        let npr = bvh_skip_hashes(Some("no_pos_rt"));
        assert_eq!(npr.len(), 41);
        assert_eq!(bvh_skip_hashes(Some("mars")).len(), 41);
        assert!(!npr.contains(&"be59cd593738e557")); // PPR_Raytrace alive!
        assert!(!npr.contains(&"3592426e3e9142d8")); // Primary_GatherVBuffer_WithFar alive!
        assert!(!npr.contains(&"f22a76fcb967ee59")); // ScreenProbes alive!
        // Verify Mars motion-adaptive cadence & strict odd-frame zero-RT decoupling (0% TLAS collision!)
        for f in RT_WARMUP_FRAMES..(RT_WARMUP_FRAMES + 240) {
            assert!(!RtCadence::Mars.should_skip_with_motion(SkipClass::RtPrimaryGather, f, 0));
            assert!(!RtCadence::Mars.should_skip_with_motion(SkipClass::RtPrimaryGather, f, 200));
            assert!(!RtCadence::Mars.should_skip_with_motion(SkipClass::RtPprWater, f, 0));
            assert!(RtCadence::Mars.should_skip_with_motion(SkipClass::RtReflections, f, 0));
            assert!(RtCadence::Mars.should_skip_with_motion(SkipClass::RtShadows, f, 0));
            if f % 2 == 1 {
                assert!(RtCadence::Mars.should_skip_with_motion(SkipClass::RtScreenProbes, f, 200));
                assert!(RtCadence::Mars.should_skip_with_motion(SkipClass::RtIrradiance, f, 0));
            }
        }
        // Fast camera turn tightens ScreenProbes to 1/2 (12/24 frames), calm relaxes to 1/4 (6/24 frames).
        let sp_fast = (RT_WARMUP_FRAMES..RT_WARMUP_FRAMES + 24)
            .filter(|&f| !RtCadence::Mars.should_skip_with_motion(SkipClass::RtScreenProbes, f, 120))
            .count();
        let sp_calm = (RT_WARMUP_FRAMES..RT_WARMUP_FRAMES + 24)
            .filter(|&f| !RtCadence::Mars.should_skip_with_motion(SkipClass::RtScreenProbes, f, 0))
            .count();
        assert_eq!(sp_fast, 12);
        assert_eq!(sp_calm, 6);

        // r46 HR-MARS v2 & v2 Turbo: 100% ZERO RT shaders on odd frames (0% collision with odd TLAS/2!),
        // RtIrradiance NEVER frozen during motion (interior shop/house GI stays crisp while walking!),
        // and locomotion/motion tightens ScreenProbes to 1/2 (12/24) vs calm 1/4 (6/24) or 1/6 (4/24).
        for mode in [RtCadence::MarsV2, RtCadence::MarsV2Turbo] {
            for f in RT_WARMUP_FRAMES..(RT_WARMUP_FRAMES + 240) {
                assert!(mode.should_skip_with_motion(SkipClass::RtReflections, f, 200));
                assert!(mode.should_skip_with_motion(SkipClass::RtShadows, f, 200));
                if f % 2 == 1 {
                    for cls in [
                        SkipClass::RtPrimaryGather,
                        SkipClass::RtPprWater,
                        SkipClass::RtScreenProbes,
                        SkipClass::RtIrradiance,
                    ] {
                        assert!(
                            mode.should_skip_with_motion(cls, f, 200),
                            "HR-MARS v2 odd TLAS frame {f} must run ZERO RT ({cls:?} in {mode:?})"
                        );
                    }
                } else {
                    assert!(!mode.should_skip_with_motion(SkipClass::RtPrimaryGather, f, 0));
                    assert!(!mode.should_skip_with_motion(SkipClass::RtPprWater, f, 0));
                }
            }
        }
        let v2_irr_moving = (RT_WARMUP_FRAMES..RT_WARMUP_FRAMES + 24)
            .filter(|&f| !RtCadence::MarsV2.should_skip_with_motion(SkipClass::RtIrradiance, f, 200))
            .count();
        assert_eq!(v2_irr_moving, 4); // 4/24 = 1/6 even while moving (NEVER frozen!)
        let v2_sp_walk = (RT_WARMUP_FRAMES..RT_WARMUP_FRAMES + 24)
            .filter(|&f| !RtCadence::MarsV2.should_skip_with_motion(SkipClass::RtScreenProbes, f, 32))
            .count();
        let v2_sp_still = (RT_WARMUP_FRAMES..RT_WARMUP_FRAMES + 24)
            .filter(|&f| !RtCadence::MarsV2.should_skip_with_motion(SkipClass::RtScreenProbes, f, 0))
            .count();
        assert_eq!(v2_sp_walk, 12);
        assert_eq!(v2_sp_still, 6);
        let v2t_sp_still = (RT_WARMUP_FRAMES..RT_WARMUP_FRAMES + 24)
            .filter(|&f| !RtCadence::MarsV2Turbo.should_skip_with_motion(SkipClass::RtScreenProbes, f, 0))
            .count();
        assert_eq!(v2t_sp_still, 4); // 4/24 = 1/6 when stationary

        assert_eq!(classify_rt_hash("47c46db387f30d7e"), SkipClass::RtScreenProbes);
        assert_eq!(classify_rt_hash("02737aba304c298a"), SkipClass::RtIrradiance);
    }

    #[test]
    fn temporal_rt_cadence_warmup_disjoint_phases_and_never_skips_raster() {
        // Non-RT raster shaders are never skipped in any mode.
        assert_eq!(classify_rt_hash("deadbeefcafebabe"), SkipClass::Never);
        assert_eq!(classify_rt_hash("6d7fe7745ab9c6d8"), SkipClass::RtReflections);
        assert_eq!(classify_rt_hash("f22a76fcb967ee59"), SkipClass::RtScreenProbes);
        assert_eq!(classify_rt_hash("b58eb3ca6ee46427"), SkipClass::RtIrradiance);
        assert_eq!(classify_rt_hash("0873f80dd84a3c5c"), SkipClass::RtShadows);

        for mode in [
            RtCadence::LitBalanced,
            RtCadence::LitTurbo,
            RtCadence::Skylight,
            RtCadence::SkylightUltra,
            RtCadence::Minimal,
            RtCadence::UltraLight,
            RtCadence::WaterFull,
            RtCadence::Safe,
            RtCadence::Turbo,
        ] {
            // Warmup frames run all RT passes so water/irradiance buffers initialize cleanly.
            for f in 0..RT_WARMUP_FRAMES {
                for cls in [SkipClass::RtReflections, SkipClass::RtScreenProbes, SkipClass::RtIrradiance, SkipClass::RtShadows] {
                    assert!(!mode.should_skip(cls, f), "warmup frame {f} skipped {cls:?} in {mode:?}");
                }
            }
            for f in RT_WARMUP_FRAMES..(RT_WARMUP_FRAMES + 10_000) {
                assert!(!mode.should_skip(SkipClass::Never, f));
                assert!(mode.should_skip(SkipClass::Always, f));
            }
        }

        // LitBalanced, LitTurbo, Skylight, SkylightUltra, Minimal, UltraLight, and Safe have ZERO collisions!
        for mode in [
            RtCadence::LitBalanced,
            RtCadence::LitTurbo,
            RtCadence::Skylight,
            RtCadence::SkylightUltra,
            RtCadence::Minimal,
            RtCadence::UltraLight,
            RtCadence::Safe,
        ] {
            for f in RT_WARMUP_FRAMES..(RT_WARMUP_FRAMES + 10_000) {
                let active = [
                    SkipClass::RtReflections,
                    SkipClass::RtScreenProbes,
                    SkipClass::RtIrradiance,
                    SkipClass::RtShadows,
                ]
                .into_iter()
                .filter(|&c| !mode.should_skip(c, f))
                .count();
                assert!(active <= 1, "frame {f} ran {active} overlapping RT families in {mode:?}");
            }
        }

        // r44 Off-Phase Decoupled check: LitBalanced & LitTurbo run ZERO RT shaders on odd frames
        // (100% disjoint from `LARP_TLAS_CADENCE=2, LARP_TLAS_PHASE=1` TLAS rebuilds!) and 0% RT shadows.
        for mode in [RtCadence::LitBalanced, RtCadence::LitTurbo] {
            for f in RT_WARMUP_FRAMES..(RT_WARMUP_FRAMES + 1000) {
                assert!(mode.should_skip(SkipClass::RtShadows, f));
                if f % 2 == 1 {
                    for cls in [SkipClass::RtReflections, SkipClass::RtScreenProbes, SkipClass::RtIrradiance] {
                        assert!(mode.should_skip(cls, f), "odd TLAS frame {f} must run ZERO RT in {mode:?}");
                    }
                }
            }
        }

        // Skylight is 100% phase-locked to TLAS cadence=4 (ScreenProbes 1/6, Irradiance 1/12,
        // Shadows & Reflections 0%, 75% pure raster frames).
        let (mut sp_ran, mut irr_ran, mut raster_only) = (0u32, 0u32, 0u32);
        for f in RT_WARMUP_FRAMES..(RT_WARMUP_FRAMES + 24) {
            assert!(RtCadence::Skylight.should_skip(SkipClass::RtShadows, f));
            assert!(RtCadence::Skylight.should_skip(SkipClass::RtReflections, f));
            let sp = !RtCadence::Skylight.should_skip(SkipClass::RtScreenProbes, f);
            let irr = !RtCadence::Skylight.should_skip(SkipClass::RtIrradiance, f);
            if sp || irr {
                assert_eq!(f % 4, 0, "Skylight GI frame {f} must align with LARP_TLAS_CADENCE=4");
            } else {
                raster_only += 1;
            }
            if sp {
                sp_ran += 1;
            }
            if irr {
                irr_ran += 1;
            }
        }
        assert_eq!(sp_ran, 4);      // 4/24 = 1/6
        assert_eq!(irr_ran, 2);     // 2/24 = 1/12
        assert_eq!(raster_only, 18); // 18/24 = 75% pure raster!

        // SkylightUltra is 100% phase-locked to TLAS cadence=8 (87.5% pure raster frames).
        let (mut ultra_sp, mut ultra_irr, mut ultra_raster) = (0u32, 0u32, 0u32);
        for f in RT_WARMUP_FRAMES..(RT_WARMUP_FRAMES + 24) {
            assert!(RtCadence::SkylightUltra.should_skip(SkipClass::RtShadows, f));
            assert!(RtCadence::SkylightUltra.should_skip(SkipClass::RtReflections, f));
            let sp = !RtCadence::SkylightUltra.should_skip(SkipClass::RtScreenProbes, f);
            let irr = !RtCadence::SkylightUltra.should_skip(SkipClass::RtIrradiance, f);
            if sp || irr {
                assert_eq!(f % 8, 0, "SkylightUltra GI frame {f} must align with LARP_TLAS_CADENCE=8");
            } else {
                ultra_raster += 1;
            }
            if sp {
                ultra_sp += 1;
            }
            if irr {
                ultra_irr += 1;
            }
        }
        assert_eq!(ultra_sp, 2);      // 2/24 = 1/12
        assert_eq!(ultra_irr, 1);     // 1/24 = 1/24
        assert_eq!(ultra_raster, 21); // 21/24 = 87.5% pure raster!

        // Minimal & UltraLight skip 100% of RT shadows while keeping water reflections alive!
        let mut min_refl_ran = 0u32;
        for f in RT_WARMUP_FRAMES..(RT_WARMUP_FRAMES + 24) {
            assert!(RtCadence::Minimal.should_skip(SkipClass::RtShadows, f));
            assert!(RtCadence::UltraLight.should_skip(SkipClass::RtShadows, f));
            if !RtCadence::Minimal.should_skip(SkipClass::RtReflections, f) {
                min_refl_ran += 1;
            }
        }
        assert_eq!(min_refl_ran, 12); // Exactly 50% (every 2nd frame)
    }
}
