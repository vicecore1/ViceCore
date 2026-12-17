//! Live in-game mods registry and manager (`F12` overlay & startup loader).
//!
//! Tracks loaded `.dll`/`.asi` plugins and pre-D3D12 add-ons (`MFG Unlocker`,
//! `dlssg_for_sm86`, `OptiScaler`), scans `mods\` and `mods\disabled\` for
//! `.dll`, `.asi`, and `.luau` files, and lets the player enable, disable,
//! or load & run plugins live inside the running game without restarting.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

/// One discovered mod file on disk (`mods\` or `mods\disabled\`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModEntry {
    /// Filename without extension (display name).
    pub name: String,
    /// Full filename including extension (e.g. `Kerosene.dll`, `open_access.luau`).
    pub file_name: String,
    /// Lowercase extension (`dll`, `asi`, or `luau`).
    pub ext: String,
    /// True when the file currently resides in `mods\` (false in `mods\disabled\`).
    pub enabled_on_disk: bool,
    /// True when this `.dll`/`.asi` has been loaded into the live game process.
    pub loaded_in_mem: bool,
    /// Current path on disk.
    pub path: PathBuf,
}

impl ModEntry {
    pub fn is_native_plugin(&self) -> bool {
        self.ext == "dll" || self.ext == "asi"
    }
}

/// Result of toggling or running a mod from the `F12` in-game mods menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToggleOutcome {
    /// Disabled plugin was moved into `mods\` and loaded live into the game process.
    LoadedLive,
    /// Already-enabled plugin was not yet loaded (e.g. dropped mid-game) and is now running live.
    StartedLive,
    /// Plugin was already loaded earlier this session and has been moved back to `mods\`.
    ReEnabledLive,
    /// Script (`.luau`) was moved into `mods\` and is now active for script hooks.
    EnabledScript,
    /// Mod was moved to `mods\disabled\` (not loaded in memory; completely off now).
    DisabledNow,
    /// Native DLL/ASI was moved to `mods\disabled\`, but stays resident until restart.
    DisabledPendingRestart,
}

static LOADED_DLLS: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(|| Mutex::new(HashSet::new()));
static ADDONS: LazyLock<Mutex<HashMap<&'static str, bool>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// Records a native `.dll` / `.asi` filename as loaded in the current process.
pub fn mark_loaded(file_name: &str) {
    let key = file_name.trim().to_ascii_lowercase();
    if !key.is_empty() {
        LOADED_DLLS.lock().unwrap_or_else(|e| e.into_inner()).insert(key);
    }
}

/// Returns whether a native `.dll` / `.asi` filename is already loaded in memory.
pub fn is_loaded(file_name: &str) -> bool {
    let key = file_name.trim().to_ascii_lowercase();
    LOADED_DLLS.lock().unwrap_or_else(|e| e.into_inner()).contains(&key)
}

/// Records the runtime status of a pre-D3D12 add-on (`mfg`, `dlssg_sm86`, `optiscaler`).
pub fn set_addon_state(addon: &'static str, loaded: bool) {
    ADDONS.lock().unwrap_or_else(|e| e.into_inner()).insert(addon, loaded);
}

/// Returns whether a pre-D3D12 add-on (`mfg`, `dlssg_sm86`, `optiscaler`) is loaded.
pub fn is_addon_loaded(addon: &str) -> bool {
    ADDONS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(addon)
        .copied()
        .unwrap_or(false)
}

/// Compact one-line summary of active add-ons (`dlssg_sm86`, `OptiScaler`, `MFG`).
pub fn active_addons_summary(arabic: bool) -> String {
    let addons = ADDONS.lock().unwrap_or_else(|e| e.into_inner());
    let mut parts: Vec<&str> = Vec::new();
    if addons.get("dlssg_sm86").copied().unwrap_or(false) {
        parts.push("dlssg_sm86");
    }
    if addons.get("optiscaler").copied().unwrap_or(false) {
        parts.push("OptiScaler");
    }
    if addons.get("mfg").copied().unwrap_or(false) {
        parts.push("MFG");
    }
    if parts.is_empty() {
        if arabic {
            "الإضافات المتقدمة: لا توجد إضافات نشطة".to_owned()
        } else {
            "Add-ons: none active (configure OptiScaler / dlssg_sm86 in Launcher)".to_owned()
        }
    } else if arabic {
        format!("الإضافات النشطة: {}", parts.join(" · "))
    } else {
        format!("Active add-ons: {}", parts.join(" · "))
    }
}

/// Resolves the primary `mods\` directory (`LARP_MODS_DIR`, else `<root>\mods`, else `<bin>\mods`).
pub fn primary_mods_dir() -> PathBuf {
    if let Some(custom) = std::env::var_os("LARP_MODS_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
    {
        return custom;
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(bin_dir) = exe.parent()
    {
        if let Some(root) = bin_dir.parent() {
            let candidate = root.join("mods");
            if candidate.is_dir() {
                return candidate;
            }
            return candidate;
        }
        return bin_dir.join("mods");
    }
    PathBuf::from("mods")
}

/// Loads a native `.dll` or `.asi` using `LOAD_WITH_ALTERED_SEARCH_PATH` so companion
/// DLLs beside the mod resolve cleanly.
#[cfg(windows)]
pub fn load_library_path(path: &Path) -> Result<(), u32> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::System::LibraryLoader::{LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW};

    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    // SAFETY: NUL-terminated UTF-16 path; `hFile` must be null.
    let handle = unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH) };
    if handle.is_null() {
        Err(unsafe { GetLastError() })
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
pub fn load_library_path(_path: &Path) -> Result<(), u32> {
    Err(0)
}

fn is_supported_mod_ext(ext: &str) -> bool {
    matches!(ext, "dll" | "asi" | "luau")
}

/// Scans `mods_dir` and `mods_dir\disabled` for `.dll`, `.asi`, and `.luau` mods.
pub fn scan_mods_in(mods_dir: &Path) -> Vec<ModEntry> {
    let disabled_dir = mods_dir.join("disabled");
    let loaded = LOADED_DLLS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let mut seen: HashSet<String> = HashSet::new();
    let mut out: Vec<ModEntry> = Vec::new();

    for (dir, enabled) in [(mods_dir, true), (disabled_dir.as_path(), false)] {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
        paths.sort();
        for path in paths {
            let Some(ext_os) = path.extension().and_then(|e| e.to_str()) else {
                continue;
            };
            let ext = ext_os.to_ascii_lowercase();
            if !is_supported_mod_ext(&ext) {
                continue;
            }
            let Some(file_name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
                continue;
            };
            let key = file_name.to_ascii_lowercase();
            if !seen.insert(key.clone()) {
                continue;
            }
            let name = path
                .file_stem()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| file_name.clone());
            let loaded_in_mem = (ext == "dll" || ext == "asi") && loaded.contains(&key);
            out.push(ModEntry {
                name,
                file_name,
                ext,
                enabled_on_disk: enabled,
                loaded_in_mem,
                path,
            });
        }
    }
    out.sort_by(|a, b| a.file_name.to_ascii_lowercase().cmp(&b.file_name.to_ascii_lowercase()));
    out
}

/// Scans the active runtime `mods\` and `mods\disabled\` folders.
pub fn scan_mods() -> Vec<ModEntry> {
    scan_mods_in(&primary_mods_dir())
}

fn move_file(from: &Path, to: &Path) -> Result<(), String> {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
    }
    match std::fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(_) => {
            std::fs::copy(from, to).map_err(|e| format!("copy failed: {e}"))?;
            let _ = std::fs::remove_file(from);
            Ok(())
        }
    }
}

/// Toggles `entry` between `mods\` and `mods\disabled\` inside `mods_dir`.
/// When enabling (or activating an unloaded enabled `.dll`/`.asi`) and `load_native` is true,
/// loads and executes the plugin immediately in the live process.
pub fn toggle_and_run_in(
    mods_dir: &Path,
    entry: &ModEntry,
    load_native: bool,
) -> Result<ToggleOutcome, String> {
    let enabled_path = mods_dir.join(&entry.file_name);
    let disabled_path = mods_dir.join("disabled").join(&entry.file_name);

    // Block legacy or conflicting native DLLs when activating a plugin.
    if entry.is_native_plugin()
        && (!entry.enabled_on_disk || !entry.loaded_in_mem)
        && let Some(reason) =
            larp_core::coordinator::is_blocked_mod_dll(&entry.file_name, is_addon_loaded("optiscaler"))
    {
        return Err(format!("Blocked [VC-005]: {} ({reason})", entry.file_name));
    }

    // Case 1: currently enabled on disk, native plugin not yet loaded -> run it live now!
    if entry.enabled_on_disk && entry.is_native_plugin() && !entry.loaded_in_mem {
        if load_native {
            load_library_path(&enabled_path)
                .map_err(|code| format!("LoadLibraryExW failed (error {code})"))?;
        }
        mark_loaded(&entry.file_name);
        tracing::info!(mod_file = %entry.file_name, "F12 mods manager: started native mod live");
        return Ok(ToggleOutcome::StartedLive);
    }

    // Case 2: currently disabled -> move to mods\ and load live if native!
    if !entry.enabled_on_disk {
        move_file(&disabled_path, &enabled_path)?;
        if entry.is_native_plugin() {
            if entry.loaded_in_mem {
                tracing::info!(mod_file = %entry.file_name, "F12 mods manager: re-enabled already-loaded mod");
                return Ok(ToggleOutcome::ReEnabledLive);
            }
            if load_native {
                load_library_path(&enabled_path)
                    .map_err(|code| format!("Enabled on disk, but LoadLibraryExW failed (error {code})"))?;
            }
            mark_loaded(&entry.file_name);
            tracing::info!(mod_file = %entry.file_name, "F12 mods manager: enabled and loaded native mod live");
            return Ok(ToggleOutcome::LoadedLive);
        }
        tracing::info!(mod_file = %entry.file_name, "F12 mods manager: enabled Luau script");
        return Ok(ToggleOutcome::EnabledScript);
    }

    // Case 3: currently enabled -> move to mods\disabled\
    move_file(&enabled_path, &disabled_path)?;
    if entry.is_native_plugin() && entry.loaded_in_mem {
        tracing::info!(
            mod_file = %entry.file_name,
            "F12 mods manager: disabled native mod on disk (will not load next launch)"
        );
        Ok(ToggleOutcome::DisabledPendingRestart)
    } else {
        tracing::info!(mod_file = %entry.file_name, "F12 mods manager: disabled mod");
        Ok(ToggleOutcome::DisabledNow)
    }
}

/// Toggles and (when enabling a native plugin) immediately loads `entry` in the live process.
pub fn toggle_and_run(entry: &ModEntry) -> Result<ToggleOutcome, String> {
    toggle_and_run_in(&primary_mods_dir(), entry, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_and_toggle_mods_round_trips_luau_and_native_entries() {
        let base = std::env::temp_dir().join(format!("larp_mods_rt_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let disabled = base.join("disabled");
        std::fs::create_dir_all(&disabled).unwrap();

        std::fs::write(base.join("open_access.luau"), b"-- lua").unwrap();
        std::fs::write(base.join("readme.txt"), b"ignore").unwrap();
        std::fs::write(disabled.join("trainer.asi"), b"MZ").unwrap();

        let items = scan_mods_in(&base);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].file_name, "open_access.luau");
        assert!(items[0].enabled_on_disk);
        assert_eq!(items[1].file_name, "trainer.asi");
        assert!(!items[1].enabled_on_disk);

        // Disable Luau script -> moves into disabled\
        assert_eq!(
            toggle_and_run_in(&base, &items[0], false).unwrap(),
            ToggleOutcome::DisabledNow
        );
        assert!(disabled.join("open_access.luau").is_file());
        assert!(!base.join("open_access.luau").exists());

        // Re-enable Luau script -> moves back to mods\
        let after = scan_mods_in(&base);
        let lua = after.iter().find(|m| m.file_name == "open_access.luau").unwrap();
        assert!(!lua.enabled_on_disk);
        assert_eq!(
            toggle_and_run_in(&base, lua, false).unwrap(),
            ToggleOutcome::EnabledScript
        );
        assert!(base.join("open_access.luau").is_file());

        // Enable disabled native ASI (with load_native=false in unit test) -> moves & marks loaded
        let asi = after.iter().find(|m| m.file_name == "trainer.asi").unwrap();
        assert_eq!(
            toggle_and_run_in(&base, asi, false).unwrap(),
            ToggleOutcome::LoadedLive
        );
        assert!(base.join("trainer.asi").is_file());
        assert!(is_loaded("trainer.asi"));

        // Disabling an already-loaded native ASI reports DisabledPendingRestart
        let after2 = scan_mods_in(&base);
        let asi_live = after2.iter().find(|m| m.file_name == "trainer.asi").unwrap();
        assert!(asi_live.loaded_in_mem && asi_live.enabled_on_disk);
        assert_eq!(
            toggle_and_run_in(&base, asi_live, false).unwrap(),
            ToggleOutcome::DisabledPendingRestart
        );
        assert!(disabled.join("trainer.asi").is_file());

        // Legacy/conflicting DLL is rejected before loading or moving.
        std::fs::write(disabled.join("dlss5nr_runtime.dll"), b"MZ").unwrap();
        let bad = scan_mods_in(&base)
            .into_iter()
            .find(|m| m.file_name == "dlss5nr_runtime.dll")
            .unwrap();
        assert!(toggle_and_run_in(&base, &bad, false).unwrap_err().contains("VC-005"));
        assert!(disabled.join("dlss5nr_runtime.dll").is_file());

        let _ = std::fs::remove_dir_all(&base);
    }
}
