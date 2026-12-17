//! Hybrid CPU topology helpers (e.g., Intel Alder Lake / Raptor Lake P-core + E-core).
//!
//! Off-critical-path background workers (`apu`, `dsp`, `dstorage`, texture detile)
//! can pin themselves strictly to Efficiency cores (`EfficiencyClass < max`) so they
//! never steal P-core execution slots or L1/L2 cache lines from the title's render and
//! recording threads. On uniform CPUs (single efficiency class, e.g. Ryzen), `e_core_mask()`
//! returns `0` and pinning is a no-op.

use std::sync::OnceLock;

/// Pure-logic helper: given `(efficiency_class, logical_cpu_mask)` per physical core
/// and the current process affinity mask, returns the bitmask of all logical CPUs
/// belonging to lower-efficiency cores (`class < max_class`) within `process_mask`.
/// Returns `0` on uniform CPUs or if no lower-efficiency logical CPUs are allowed.
pub fn classify_ecore_mask(cores: &[(u8, u64)], process_mask: u64) -> u64 {
    if process_mask == 0 || cores.is_empty() {
        return 0;
    }
    let mut min_class = u8::MAX;
    let mut max_class = 0u8;
    let mut any = false;
    for &(class, mask) in cores {
        if (mask & process_mask) != 0 {
            min_class = min_class.min(class);
            max_class = max_class.max(class);
            any = true;
        }
    }
    if !any || max_class <= min_class {
        return 0;
    }
    let mut ecores = 0u64;
    for &(class, mask) in cores {
        if class < max_class {
            ecores |= mask & process_mask;
        }
    }
    ecores
}

/// Returns the Windows affinity bitmask of all Efficiency-core (E-core) logical
/// processors available to this process (group 0), or `0` on uniform CPUs or
/// non-Windows hosts. Cached after the first query.
pub fn e_core_mask() -> u64 {
    static MASK: OnceLock<u64> = OnceLock::new();
    *MASK.get_or_init(detect_ecore_mask)
}

/// Whether E-core offloading of background workers is enabled (`LARP_ECORE_OFFLOAD`,
/// default ON; `"0"` or `"off"` disables).
pub fn ecore_offload_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = !matches!(
            std::env::var("LARP_ECORE_OFFLOAD").as_deref().map(str::trim),
            Ok("0" | "off" | "OFF" | "false" | "FALSE")
        );
        let mask = e_core_mask();
        if mask != 0 {
            tracing::info!(
                on,
                ecore_mask = format_args!("{mask:#x}"),
                ecore_threads = mask.count_ones(),
                "hybrid CPU: background worker E-core offload (LARP_ECORE_OFFLOAD)"
            );
        }
        on
    })
}

/// Pins the calling thread to the detected E-core logical processors when
/// `LARP_ECORE_OFFLOAD` is enabled and the host has hybrid P+E cores.
/// Returns `true` if the affinity mask was applied.
pub fn pin_current_to_ecores(role: &str) -> bool {
    if !ecore_offload_enabled() {
        return false;
    }
    let mask = e_core_mask();
    if mask == 0 {
        return false;
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadAffinityMask};
        // SAFETY: `GetCurrentThread` returns a valid pseudo-handle and `mask` is
        // intersected with the process affinity mask.
        let prev = unsafe { SetThreadAffinityMask(GetCurrentThread(), mask as usize) };
        if prev != 0 {
            tracing::debug!(role, ecore_mask = format_args!("{mask:#x}"), "pinned background worker to E-cores");
            return true;
        }
        tracing::warn!(role, ecore_mask = format_args!("{mask:#x}"), "failed to pin background worker to E-cores");
    }
    #[cfg(not(windows))]
    let _ = (role, mask);
    false
}

/// Raises the calling thread's priority to `THREAD_PRIORITY_ABOVE_NORMAL` (+1):
/// above background tasks, below `THREAD_PRIORITY_HIGHEST` (+2) recording/frame threads.
pub fn set_current_priority_above_normal() {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
        };
        // SAFETY: pseudo-handle for the calling thread.
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL) };
    }
}

#[cfg(windows)]
fn detect_ecore_mask() -> u64 {
    use windows_sys::Win32::System::SystemInformation::{
        GetLogicalProcessorInformationEx, RelationProcessorCore,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessAffinityMask};

    let (mut allowed, mut _system) = (0usize, 0usize);
    // SAFETY: valid out pointers for current process pseudo-handle.
    if unsafe { GetProcessAffinityMask(GetCurrentProcess(), &mut allowed, &mut _system) } == 0 {
        return 0;
    }
    let process_mask = allowed as u64;
    if process_mask == 0 {
        return 0;
    }

    let mut len = 0u32;
    // SAFETY: size query with null buffer returns required byte count in `len`.
    unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, std::ptr::null_mut(), &mut len) };
    if len == 0 {
        return 0;
    }
    let mut words = vec![0u64; (len as usize).div_ceil(8)];
    // SAFETY: `words` is 8-byte aligned and at least `len` bytes long.
    let ok = unsafe {
        GetLogicalProcessorInformationEx(
            RelationProcessorCore,
            words.as_mut_ptr().cast(),
            &mut len,
        )
    };
    if ok == 0 {
        return 0;
    }
    let bytes: Vec<u8> = words
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .take(len as usize)
        .collect();

    let word = |at: usize, n: usize| -> u64 {
        bytes[at..at + n]
            .iter()
            .rev()
            .fold(0u64, |v, &b| (v << 8) | u64::from(b))
    };

    // SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX (RelationProcessorCore, single group):
    // offset 0..4: Relationship (0 = RelationProcessorCore)
    // offset 4..8: Size
    // offset 9:    Processor.EfficiencyClass
    // offset 30..32: Processor.GroupCount
    // offset 32..40: Processor.GroupMask[0].Mask
    // offset 40..42: Processor.GroupMask[0].Group
    const ENTRY_MIN: usize = 48;
    let mut cores = Vec::new();
    let mut at = 0usize;
    while at + 8 <= bytes.len() {
        let rel = word(at, 4) as i32;
        let size = word(at + 4, 4) as usize;
        if size < 8 || at + size > bytes.len() {
            return 0;
        }
        if rel == RelationProcessorCore {
            if size < ENTRY_MIN {
                return 0;
            }
            if word(at + 30, 2) != 1 || word(at + 40, 2) != 0 {
                // Multi-group topology: skip E-core affinity pinning.
                return 0;
            }
            let class = bytes[at + 9];
            let mask = word(at + 32, 8);
            cores.push((class, mask));
        }
        at += size;
    }

    classify_ecore_mask(&cores, process_mask)
}

#[cfg(not(windows))]
fn detect_ecore_mask() -> u64 {
    0
}

#[cfg(test)]
mod tests {
    use super::classify_ecore_mask;

    #[test]
    fn hybrid_alder_lake_6p_4e_returns_exact_ecore_mask() {
        // Hybrid 6P+4E CPU: 6 P-cores (SMT, CPUs 0..11, class=1) + 4 E-cores (CPUs 12..15, class=0).
        let cores = [
            (1, 0b0000_0000_0000_0011),
            (1, 0b0000_0000_0000_1100),
            (1, 0b0000_0000_0011_0000),
            (1, 0b0000_0000_1100_0000),
            (1, 0b0000_0011_0000_0000),
            (1, 0b0000_1100_0000_0000),
            (0, 0b0001_0000_0000_0000),
            (0, 0b0010_0000_0000_0000),
            (0, 0b0100_0000_0000_0000),
            (0, 0b1000_0000_0000_0000),
        ];
        assert_eq!(classify_ecore_mask(&cores, 0xFFFF), 0xF000);
        // If user restricted process to P-cores only, returns 0 (never invalid affinity).
        assert_eq!(classify_ecore_mask(&cores, 0x0FFF), 0);
        // Partial E-core process restriction intersects cleanly.
        assert_eq!(classify_ecore_mask(&cores, 0x3FFF), 0x3000);
    }

    #[test]
    fn uniform_cpu_returns_zero() {
        let ryzen = [(0, 0x0003), (0, 0x000C), (0, 0x0030), (0, 0x00C0)];
        assert_eq!(classify_ecore_mask(&ryzen, 0x00FF), 0);
    }
}
