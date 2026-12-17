//! Pre-boot Tech Coordinator wiring and `larp doctor [--json]` CLI command.

use std::path::PathBuf;

use anyhow::Result;
use larp_core::coordinator::{
    self, ConsoleModel, FrameGenerator, FsrTier, GuardMode, HostCaps, Requested, Severity, Upscaler,
};

fn env_str(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

fn env_on(name: &str) -> bool {
    env_str(name).is_some_and(|v| {
        matches!(
            v.to_ascii_lowercase().as_str(),
            "1" | "on" | "true" | "yes"
        )
    })
}

fn env_on_default_true(name: &str) -> bool {
    match env_str(name).map(|s| s.to_ascii_lowercase()).as_deref() {
        Some("0" | "off" | "false" | "no") => false,
        _ => true,
    }
}

fn env_opt_bool(name: &str) -> Option<bool> {
    match env_str(name).map(|s| s.to_ascii_lowercase()).as_deref() {
        Some("1" | "on" | "true" | "yes") => Some(true),
        Some("0" | "off" | "false" | "no") => Some(false),
        _ => None,
    }
}

fn env_u32(name: &str) -> u32 {
    env_str(name).and_then(|s| s.parse().ok()).unwrap_or(0)
}

fn sdk_dirs(env_var: &str, subdir: &str, include_system32: bool) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(custom) = env_str(env_var) {
        dirs.push(PathBuf::from(custom));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(bin_dir) = exe.parent()
    {
        dirs.push(bin_dir.join(subdir));
        if let Some(root) = bin_dir.parent() {
            dirs.push(root.join("bin").join(subdir));
            dirs.push(root.join(subdir));
        }
        dirs.push(bin_dir.to_path_buf());
    }
    if include_system32
        && let Some(sys) = std::env::var_os("SystemRoot").map(PathBuf::from)
    {
        dirs.push(sys.join("System32"));
    }
    dirs
}

fn has_file_in(dirs: &[PathBuf], file: &str) -> bool {
    dirs.iter().any(|d| d.join(file).is_file())
}

fn detect_arabic_pack() -> bool {
    if let Some(explicit) = env_str("LARP_ARABIC_PACK") {
        let p = PathBuf::from(explicit);
        if p.is_file() {
            return true;
        }
    }
    let dirs = sdk_dirs("LARP_ARABIC_DIR", "arabic", false);
    for dir in dirs {
        if dir.join("ar_strings_packed.bin").is_file() {
            return true;
        }
        if let Ok(entries) = std::fs::read_dir(dir) {
            for e in entries.flatten() {
                let p = e.path();
                if p.is_file()
                    && p.extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("lar1"))
                {
                    return true;
                }
            }
        }
    }
    false
}

fn gather(console: ConsoleModel) -> (HostCaps, Requested) {
    let mut caps = HostCaps {
        console,
        ..HostCaps::default()
    };
    let probe = larp_hle::probe_primary_adapter();
    caps.apply_probe(&probe);
    caps.detect_host_memory_and_cpu();

    let fsr_dirs = sdk_dirs("LARP_FSR_PATH", "fsr", false);
    caps.fsr_ready = has_file_in(&fsr_dirs, "amd_fidelityfx_loader_dx12.dll");

    let dlss_dirs = sdk_dirs("LARP_DLSS_PATH", "dlss", true);
    caps.dlss_sr_ready =
        has_file_in(&dlss_dirs, "nvngx_dlss.dll") || has_file_in(&dlss_dirs, "_nvngx.dll");
    caps.dlss_fg_ready = has_file_in(&dlss_dirs, "nvngx_dlssg.dll");

    let xess_dirs = sdk_dirs("LARP_XESS_PATH", "xess", false);
    caps.xess_sr_ready = has_file_in(&xess_dirs, "libxess.dll");
    caps.xess_fg_ready =
        has_file_in(&xess_dirs, "libxess_fg.dll") && has_file_in(&xess_dirs, "libxell.dll");

    caps.arabic_pack_ready = detect_arabic_pack();

    let no_mods = env_on("LARP_NO_MODS");
    let optiscaler = env_on("LARP_OPTISCALER") || env_str("LARP_OPTISCALER_DLL").is_some();
    let dlssg_sm86 = env_on("LARP_DLSSG_SM86") || env_str("LARP_DLSSG_SM86_DLL").is_some();
    let mfg = env_on("LARP_MFG_UNLOCKER") || env_str("LARP_MFG_UNLOCKER_DLL").is_some();

    let mod_dirs = crate::mods::candidate_mod_dirs();
    let mut blocked_mods = Vec::new();
    for dir in &mod_dirs {
        if crate::mods::has_vicehook_in_dir(dir) {
            caps.mod_dir_has_vicehook = true;
            caps.vicehook_present = true;
        }
        if let Ok(entries) = std::fs::read_dir(dir) {
            for e in entries.flatten() {
                let p = e.path();
                if !p.is_file() {
                    continue;
                }
                let name = p
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if let Some(reason) =
                    coordinator::is_blocked_mod_dll(&name, optiscaler && !no_mods)
                {
                    blocked_mods.push((name, reason.to_owned()));
                }
            }
        }
    }
    blocked_mods.sort();
    blocked_mods.dedup();

    let xess_fg_env = env_str("LARP_XESS_FG")
        .and_then(|v| v.trim_end_matches(['x', 'X']).parse::<u32>().ok())
        .filter(|n| (2..=4).contains(n))
        .unwrap_or(0);

    let (fg_generator, fg_multiplier) = if xess_fg_env >= 2 {
        (FrameGenerator::Xess, xess_fg_env)
    } else {
        let fg_gen = FrameGenerator::parse(env_str("LARP_FRAME_GENERATOR").as_deref());
        let mult = match env_str("LARP_FRAME_GENERATION")
            .map(|s| s.to_ascii_lowercase())
            .as_deref()
        {
            Some("4" | "4x") => 4,
            Some("3" | "3x") => 3,
            Some("2" | "2x") => 2,
            Some("1") => 2,
            _ => 1,
        };
        (fg_gen, mult)
    };

    let reflex = match env_str("LARP_REFLEX")
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("0" | "off" | "false") => 0,
        Some("2" | "boost") => 2,
        Some("1" | "on" | "true") => 1,
        _ => 1,
    };

    let present_queue = match env_str("LARP_PRESENT_QUEUE")
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("1" | "fallback" | "on" | "true") => true,
        Some("0" | "off" | "false") => false,
        _ => caps.vendor == coordinator::GpuVendor::Nvidia,
    };

    let arabic_active = env_str("LARP_ARABIC_PACK").is_some()
        && !matches!(
            env_str("LARP_ARABIC_MODE")
                .map(|s| s.to_ascii_lowercase())
                .as_deref(),
            Some("0" | "off" | "false")
        );

    let heap_first_lane_explicit_off = matches!(
        env_str("LARP_HEAP_FIRST_LANE")
            .map(|s| s.to_ascii_lowercase())
            .as_deref(),
        Some("0" | "off" | "false")
    );
    let mesh_counts_explicit_not_exact = env_str("LARP_MESH_COUNTS")
        .is_some_and(|v| !v.eq_ignore_ascii_case("exact"));
    let geometry_whole_force = env_str("LARP_GEOMETRY_WHOLE")
        .is_some_and(|v| v.eq_ignore_ascii_case("force"));

    let deprecated_env = coordinator::scan_deprecated_env(std::env::vars());

    let req = Requested {
        no_mods,
        optiscaler,
        dlssg_sm86,
        mfg,
        arabic_active,
        game_locale: env_str("LARP_GAME_LOCALE").unwrap_or_else(|| "en-US".to_owned()),
        controls: env_str("LARP_CONTROLS").unwrap_or_default(),
        mnk: env_on("LARP_MNK"),
        prompts: env_str("LARP_PROMPTS").unwrap_or_default(),
        upscaler: Upscaler::parse(env_str("LARP_UPSCALER").as_deref()),
        fsr_tier: FsrTier::parse(env_str("LARP_FSR_VERSION").as_deref()),
        keep_game_taa: env_on("LARP_KEEP_GAME_TAA"),
        fg_generator,
        fg_multiplier,
        fsr_fg_proxy: env_on("LARP_FSR_FG_PROXY"),
        present_queue,
        fsr_fg_async: env_on_default_true("LARP_FSR_FG_ASYNC"),
        one_queue: env_on("LARP_ONE_QUEUE"),
        reflex,
        antilag2: env_on("LARP_ANTILAG2"),
        allow_al2_with_fg: env_str("LARP_AL2_FG")
            .is_some_and(|v| v.eq_ignore_ascii_case("force")),
        allow_reflex_with_xefg: env_on("LARP_REFLEX_WITH_XEFG"),
        no_tearing: env_on("LARP_NO_TEARING"),
        borderless_exact: env_on("LARP_BORDERLESS_EXACT"),
        keep_srv_layout: env_on("LARP_KEEP_SRV_LAYOUT"),
        guard_mesh_indirect: env_on("LARP_GUARD_MESH_INDIRECT"),
        rebar_lockfree: env_on_default_true("LARP_REBAR_LOCKFREE"),
        fed_gpu_upload: env_on_default_true("LARP_FED_GPU_UPLOAD"),
        geometry_whole_force,
        memory_saver: env_opt_bool("LARP_MEMORY_SAVER"),
        subrender_workers: env_u32("LARP_SUBRENDER_WORKERS"),
        pipeline_bg_threads: env_u32("LARP_PIPELINE_BACKGROUND_THREADS"),
        ecore_offload: env_on_default_true("LARP_ECORE_OFFLOAD"),
        heap_first_lane_explicit_off,
        mesh_counts_explicit_not_exact,
        deprecated_env,
        blocked_mods,
    };

    (caps, req)
}

/// Stage 0 pre-boot hook: must run on the main thread before spawning workers,
/// loading mods/bridges, or creating the D3D12 device.
pub fn init_pre_boot(console: ConsoleModel) {
    let mode = GuardMode::from_env();
    let (caps, req) = gather(console);
    let plan = coordinator::init_pre_boot(mode, caps, req.clone());
    if mode == GuardMode::Enforce {
        // SAFETY: Stage 0 runs strictly single-threaded in `main()` before any
        // mod DLLs, D3D12 host threads, or worker threads are spawned. Every
        // mutated key below is listed in `pipeline::manifest::RUNTIME_ONLY`.
        unsafe {
            if req.arabic_active && plan.effective.game_locale == "en-US" {
                std::env::set_var("LARP_GAME_LOCALE", "en-US");
            }
            if req.mnk && !plan.effective.mnk {
                std::env::set_var("LARP_MNK", "0");
            }
            if plan.effective.upscaler == Upscaler::Fsr
                && req.fsr_tier == FsrTier::Fsr4
                && plan.effective.fsr_tier == FsrTier::Fsr3
            {
                std::env::set_var("LARP_FSR_VERSION", "3");
            }
            if req.geometry_whole_force && !plan.effective.geometry_whole_force {
                std::env::set_var("LARP_GEOMETRY_WHOLE", "auto");
            }
            if req.memory_saver.is_none() && plan.effective.memory_saver {
                std::env::set_var("LARP_MEMORY_SAVER", "1");
            }
            if plan.effective.subrender_workers > 0
                && plan.effective.subrender_workers != req.subrender_workers
            {
                std::env::set_var(
                    "LARP_SUBRENDER_WORKERS",
                    plan.effective.subrender_workers.to_string(),
                );
            }
            if plan.effective.pipeline_bg_threads > 0
                && plan.effective.pipeline_bg_threads != req.pipeline_bg_threads
            {
                std::env::set_var(
                    "LARP_PIPELINE_BACKGROUND_THREADS",
                    plan.effective.pipeline_bg_threads.to_string(),
                );
            }
        }
    }

    for d in &plan.decisions {
        if matches!(d.severity, Severity::Blocked | Severity::Critical) {
            eprintln!("tech-guard [{}] {}: {}", d.code, d.severity.as_str(), d.reason_en);
        }
    }
}

/// Runs the standalone `larp doctor [--json]` diagnostic command (read-only).
pub fn run(json: bool, console_override: Option<ConsoleModel>) -> Result<()> {
    let console = console_override.unwrap_or_else(|| {
        if env_str("LARP_CONSOLE_SHOWN").is_some_and(|s| {
            let low = s.to_ascii_lowercase();
            low == "s" || low == "series-s" || low.contains("series s")
        }) {
            ConsoleModel::SeriesS
        } else {
            ConsoleModel::SeriesX
        }
    });
    let mode = GuardMode::from_env();
    let (caps, req) = gather(console);
    let plan = coordinator::reconcile(&caps, &req, 0);
    if json {
        print!("{}", coordinator::format_plan_json(mode, &caps, &plan, &[]));
    } else {
        let arabic = larp_core::i18n::language() == "ar";
        print!("{}", coordinator::format_plan_text(mode, &caps, &plan, arabic));
    }
    Ok(())
}
