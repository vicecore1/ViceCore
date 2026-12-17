//! Native mod DLL/ASI loader and optional pre-D3D12 add-on loaders (`MFG Unlocker`,
//! `dlssg_for_sm86`, `OptiScaler`) for `larp`.
//!
//! - `LARP_MFG_UNLOCKER=1` / `LARP_MFG_UNLOCKER_DLL=<path>`: loads MFG Unlocker (`winmm.dll`)
//!   before D3D12 / Streamline initializes.
//! - `LARP_DLSSG_SM86=1` / `LARP_DLSSG_SM86_DLL=<path>`: loads `sdli1995/dlssg_for_sm86`
//!   (`version.dll` / `dlssg_for_sm86.asi`) before D3D12 initializes, unlocking 2x-6x DLSS-G
//!   and CUDA XeSS-FG on NVIDIA RTX 20 (SM75) & RTX 30 (SM86) GPUs.
//! - `LARP_OPTISCALER=1` / `LARP_OPTISCALER_DLL=<path>`: loads `optiscaler/OptiScaler`
//!   (`OptiScaler.dll` / `dxgi.dll` / `nvngx.dll`) before D3D12 initializes when explicitly
//!   requested by the user.
//! - Built-in `mods\` loader: loads every `.dll` / `.asi` in `LARP_MODS_DIR`, `<root>\mods`,
//!   `<exe-dir>\mods`, and `%LOCALAPPDATA%\larp\mods` (deduplicated by filename), registering
//!   every loaded module with `larp_hle::mods_runtime` so the `F12` In-Game Mods Manager sees
//!   live status and can load newly enabled mods at runtime.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

static MFG_LOADED: AtomicBool = AtomicBool::new(false);

pub fn mfg_loaded() -> bool {
    MFG_LOADED.load(Ordering::Relaxed)
}

fn env_enabled(name: &str) -> bool {
    std::env::var(name).is_ok_and(|v| {
        matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes")
    })
}

fn find_addon_dll(flag_env: &str, path_env: &str, rel_candidates: &[(&str, &str)]) -> Option<PathBuf> {
    if let Some(explicit) = std::env::var_os(path_env)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
    {
        return Some(explicit);
    }
    if !env_enabled(flag_env) {
        return None;
    }
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(bin_dir) = exe.parent()
    {
        for &(sub, file) in rel_candidates {
            candidates.push(bin_dir.join(sub).join(file));
        }
        if let Some(root) = bin_dir.parent() {
            for &(sub, file) in rel_candidates {
                candidates.push(root.join(sub).join(file));
                candidates.push(root.join("mods").join("tools").join(sub).join(file));
            }
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        for &(sub, file) in rel_candidates {
            candidates.push(local.join("larp").join(sub).join(file));
        }
    }
    candidates.into_iter().find(|p| p.is_file())
}

/// Loads MFG Unlocker before D3D12 / Streamline initialization when requested.
pub fn load_mfg() {
    if !larp_core::coordinator::mfg_allowed() {
        tracing::info!("MFG Unlocker skipped by Tech Coordinator");
        return;
    }
    let Some(dll) = find_addon_dll("LARP_MFG_UNLOCKER", "LARP_MFG_UNLOCKER_DLL", &[("mfg", "winmm.dll")]) else {
        if env_enabled("LARP_MFG_UNLOCKER") {
            tracing::warn!(
                "LARP_MFG_UNLOCKER=1 set, but winmm.dll was not found in bin\\mfg\\, mfg\\, or %LOCALAPPDATA%\\larp\\mfg\\"
            );
        }
        return;
    };
    match larp_hle::mods_runtime::load_library_path(&dll) {
        Ok(()) => {
            MFG_LOADED.store(true, Ordering::Relaxed);
            larp_hle::mods_runtime::set_addon_state("mfg", true);
            tracing::info!(path = %dll.display(), "MFG Unlocker loaded (Backspace opens its menu)");
            eprintln!("MFG Unlocker loaded ({}). Backspace opens its menu.", dll.display());
        }
        Err(code) => {
            tracing::warn!(path = %dll.display(), error = code, "MFG Unlocker failed to load");
            eprintln!("MFG Unlocker did not load (Windows error {code}): running without it.");
        }
    }
}

/// Loads `sdli1995/dlssg_for_sm86` (`version.dll` / `.asi`) before D3D12 / Streamline init
/// when opted in (`LARP_DLSSG_SM86=1` or `LARP_DLSSG_SM86_DLL=<path>`).
pub fn load_dlssg_sm86() {
    if !larp_core::coordinator::sm86_allowed() {
        tracing::info!("dlssg_for_sm86 skipped by Tech Coordinator");
        return;
    }
    const FILES: &[(&str, &str)] = &[
        ("dlssg_sm86", "version.dll"),
        ("dlssg_sm86", "dlssg_for_sm86.asi"),
        ("dlssg_sm86", "dlssg_sm86.dll"),
        ("dlssg-for-sm86", "version.dll"),
    ];
    let Some(dll) = find_addon_dll("LARP_DLSSG_SM86", "LARP_DLSSG_SM86_DLL", FILES) else {
        if env_enabled("LARP_DLSSG_SM86") {
            tracing::warn!(
                "LARP_DLSSG_SM86=1 set, but version.dll was not found in bin\\dlssg_sm86\\ or mods\\tools\\dlssg-for-sm86\\"
            );
        }
        return;
    };
    match larp_hle::mods_runtime::load_library_path(&dll) {
        Ok(()) => {
            larp_hle::mods_runtime::set_addon_state("dlssg_sm86", true);
            tracing::info!(path = %dll.display(), "dlssg_for_sm86 loaded pre-D3D12");
            eprintln!("dlssg_for_sm86 loaded ({}).", dll.display());
        }
        Err(code) => {
            tracing::warn!(path = %dll.display(), error = code, "dlssg_for_sm86 failed to load");
            eprintln!("dlssg_for_sm86 did not load (Windows error {code}): running without it.");
        }
    }
}

/// Loads `optiscaler/OptiScaler` before D3D12 initialization when explicitly opted in
/// (`LARP_OPTISCALER=1` or `LARP_OPTISCALER_DLL=<path>`).
pub fn load_optiscaler() {
    if !larp_core::coordinator::optiscaler_allowed() {
        tracing::info!("OptiScaler skipped by Tech Coordinator");
        return;
    }
    const FILES: &[(&str, &str)] = &[
        ("optiscaler", "OptiScaler.dll"),
        ("optiscaler", "dxgi.dll"),
        ("optiscaler", "nvngx.dll"),
        ("optiscaler", "winmm.dll"),
        ("optiscaler", "version.dll"),
    ];
    let Some(dll) = find_addon_dll("LARP_OPTISCALER", "LARP_OPTISCALER_DLL", FILES) else {
        if env_enabled("LARP_OPTISCALER") {
            tracing::warn!(
                "LARP_OPTISCALER=1 set, but OptiScaler.dll/dxgi.dll was not found in bin\\optiscaler\\ or mods\\tools\\optiscaler\\"
            );
        }
        return;
    };
    match larp_hle::mods_runtime::load_library_path(&dll) {
        Ok(()) => {
            larp_hle::mods_runtime::set_addon_state("optiscaler", true);
            tracing::info!(path = %dll.display(), "OptiScaler loaded pre-D3D12 (Insert opens OptiScaler overlay)");
            eprintln!("OptiScaler loaded ({}). Insert opens OptiScaler overlay.", dll.display());
        }
        Err(code) => {
            tracing::warn!(path = %dll.display(), error = code, "OptiScaler failed to load");
            eprintln!("OptiScaler did not load (Windows error {code}): running without it.");
        }
    }
}

/// Discovers `.dll` and `.asi` mods across candidate directories (deduplicated by lowercase filename).
/// Subdirectories (such as `mods\disabled\`) are intentionally skipped so disabled mods never load.
pub(crate) fn discover_mod_files(dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut seen_names: HashSet<String> = HashSet::new();
    let mut dlls: Vec<PathBuf> = Vec::new();

    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        let mut found: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && p.extension().is_some_and(|ext| {
                        ext.eq_ignore_ascii_case("dll") || ext.eq_ignore_ascii_case("asi")
                    })
            })
            .collect();
        found.sort();
        for path in found {
            if let Some(file_name) = path.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()) {
                if seen_names.insert(file_name) {
                    dlls.push(path);
                }
            }
        }
    }
    dlls
}

pub(crate) fn has_vicehook_in_dir(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|entries| {
        entries.flatten().any(|e| {
            e.path().is_file()
                && e.file_name()
                    .to_string_lossy()
                    .eq_ignore_ascii_case("vicehook.dll")
        })
    })
}

pub(crate) fn candidate_mod_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(custom) = std::env::var_os("LARP_MODS_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
    {
        dirs.push(custom);
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(bin_dir) = exe.parent()
    {
        if let Some(root) = bin_dir.parent() {
            dirs.push(root.join("mods"));
        }
        dirs.push(bin_dir.join("mods"));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        dirs.push(local.join("larp").join("mods"));
    }
    dirs
}

/// Loads `.dll` and `.asi` mods from `LARP_MODS_DIR` (if set), `<larp-root>\mods`, `<exe-dir>\mods`,
/// and `%LOCALAPPDATA%\larp\mods`. Subfolders like `mods\disabled\` are skipped.
pub fn load_mods() {
    if env_enabled("LARP_NO_MODS") {
        tracing::info!("mods disabled via LARP_NO_MODS=1");
        return;
    }
    let dirs = candidate_mod_dirs();

    let dlls = discover_mod_files(&dirs);
    if dlls.is_empty() {
        return;
    }

    let optiscaler_loaded = larp_hle::mods_runtime::is_addon_loaded("optiscaler");
    let mut loaded = 0usize;
    for dll in dlls {
        let file_name = dll
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if let Some(reason) =
            larp_core::coordinator::is_blocked_mod_dll(&file_name, optiscaler_loaded)
        {
            tracing::warn!(file = %file_name, reason, "mod blocked by Tech Coordinator [VC-005]");
            eprintln!("Mod {file_name} skipped [VC-005]: {reason}.");
            continue;
        }
        let dir_has_vicehook = dll.parent().is_some_and(|p| has_vicehook_in_dir(p));
        if larp_core::coordinator::should_skip_asi_beside_vicehook(&file_name, dir_has_vicehook) {
            tracing::info!(
                file = %file_name,
                "skipping .asi beside vicehook.dll (delegated to ViceHook [VC-006])"
            );
            continue;
        }
        let name = dll
            .file_stem()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        match larp_hle::mods_runtime::load_library_path(&dll) {
            Ok(()) => {
                loaded += 1;
                larp_hle::mods_runtime::mark_loaded(&file_name);
                tracing::info!(mod_name = %name, file = %file_name, "mod loaded");
                eprintln!("Mod {name} loaded ({file_name}).");
            }
            Err(code) => {
                tracing::warn!(mod_name = %name, file = %file_name, error = code, "mod failed to load");
                eprintln!("Mod {name} did not load (Windows error {code}): running without it.");
            }
        }
    }
    tracing::info!(loaded, "mod loader finished");
}

#[cfg(test)]
mod tests {
    use super::discover_mod_files;
    use std::fs;

    #[test]
    fn discover_mod_files_loads_dll_asi_skips_disabled_and_deduplicates() {
        let base = std::env::temp_dir().join(format!("larp_mod_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let dir1 = base.join("mods1");
        let dir2 = base.join("mods2");
        let disabled = dir1.join("disabled");
        fs::create_dir_all(&disabled).unwrap();
        fs::create_dir_all(&dir2).unwrap();

        fs::write(dir1.join("alpha.asi"), b"a").unwrap();
        fs::write(dir1.join("beta.DLL"), b"b").unwrap();
        fs::write(dir1.join("readme.txt"), b"txt").unwrap();
        fs::write(disabled.join("off.asi"), b"off").unwrap();
        fs::write(dir2.join("ALPHA.asi"), b"dup").unwrap();
        fs::write(dir2.join("gamma.dll"), b"g").unwrap();

        let found = discover_mod_files(&[dir1.clone(), dir2.clone()]);
        let names: Vec<String> = found
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().to_ascii_lowercase())
            .collect();
        assert_eq!(names, vec!["alpha.asi", "beta.dll", "gamma.dll"]);
        assert_eq!(found[0], dir1.join("alpha.asi"));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn vicehook_detection_and_asi_skip_rules() {
        let base = std::env::temp_dir().join(format!("larp_vh_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        assert!(!super::has_vicehook_in_dir(&base));
        fs::write(base.join("ViceHook.dll"), b"vh").unwrap();
        assert!(super::has_vicehook_in_dir(&base));
        assert!(larp_core::coordinator::should_skip_asi_beside_vicehook(
            "trainer.asi",
            super::has_vicehook_in_dir(&base)
        ));
        assert!(!larp_core::coordinator::should_skip_asi_beside_vicehook(
            "Kerosene.dll",
            super::has_vicehook_in_dir(&base)
        ));
        let _ = fs::remove_dir_all(&base);
    }
}
