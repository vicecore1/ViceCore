//! Moves the title's mapped PE image onto 2 MiB large pages (`LARP_IMAGE_LARGE_PAGES`).
//!
//! Adapted from Nolar-Hack/Nolar-7900xtx (GPL-3.0-or-later): the Xbox Series
//! console executes the title's code from large pages, whereas Windows maps it
//! in 4 KiB pages (~1,245 hot code pages exceeding the CPU's L1 iTLB).
//!
//! Once all hooks are installed and before any title thread runs, the image is
//! copied out, its view unmapped, and the same address range reallocated with
//! `MEM_LARGE_PAGES` across the 2 MiB-aligned interior and 4 KiB pages on the
//! ends. Requires `SeLockMemoryPrivilege`; without it (or if no large pages are
//! available), leaves the image untouched. `LARP_IMAGE_LARGE_PAGES=0` disables.

use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HANDLE, LUID};
use windows_sys::Win32::Security::{
    AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED,
    TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
use windows_sys::Win32::System::Memory::{
    GetLargePageMinimum, MEM_COMMIT, MEM_LARGE_PAGES, MEM_RESERVE, MEMORY_BASIC_INFORMATION,
    MEMORY_MAPPED_VIEW_ADDRESS, PAGE_EXECUTE_READWRITE, PAGE_GUARD, PAGE_NOACCESS, PAGE_READONLY,
    UnmapViewOfFile, VirtualAlloc, VirtualProtect, VirtualQuery,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

/// The image range moved to private memory, `[START, END)`; 0 if none.
static START: AtomicUsize = AtomicUsize::new(0);
static END: AtomicUsize = AtomicUsize::new(0);

/// Whether `at` lies inside a title image moved to private large-page memory.
pub fn holds(at: u64) -> bool {
    let at = at as usize;
    at >= START.load(Ordering::Acquire) && at < END.load(Ordering::Acquire)
}

/// Protection to request when making `[at, ..)` writable: `asked`, or
/// `PAGE_EXECUTE_READWRITE` inside a large-page moved image (whose 2 MiB pages
/// cannot be split to a different protection).
pub fn writable(at: usize, asked: u32) -> u32 {
    if holds(at as u64) { PAGE_EXECUTE_READWRITE } else { asked }
}

fn enable_privilege() -> bool {
    const ERROR_NOT_ALL_ASSIGNED: u32 = 1300;
    // SAFETY: plain token calls on our own process; every out value is local.
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let name: Vec<u16> = "SeLockMemoryPrivilege\0".encode_utf16().collect();
        let mut luid = LUID { LowPart: 0, HighPart: 0 };
        if LookupPrivilegeValueW(std::ptr::null(), name.as_ptr(), &mut luid) == 0 {
            CloseHandle(token);
            return false;
        }
        let wanted = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES { Luid: luid, Attributes: SE_PRIVILEGE_ENABLED }],
        };
        let ok = AdjustTokenPrivileges(token, 0, &wanted, 0, std::ptr::null_mut(), std::ptr::null_mut());
        let error = GetLastError();
        CloseHandle(token);
        ok != 0 && error != ERROR_NOT_ALL_ASSIGNED
    }
}

/// Moves the image mapped at `base`, `size` bytes, onto 2 MiB large pages.
///
/// # Safety
/// `base` is the title image's view mapped by `LoadLibraryExW`; no title thread
/// runs yet and no other thread accesses the image concurrently.
pub unsafe fn move_image(base: usize, size: usize) {
    if std::env::var("LARP_IMAGE_LARGE_PAGES").is_ok_and(|v| v.trim() == "0") {
        tracing::info!("title image on large pages: off (LARP_IMAGE_LARGE_PAGES=0)");
        return;
    }
    if !enable_privilege() {
        tracing::info!("title image on large pages: off (no SeLockMemoryPrivilege)");
        return;
    }
    // SAFETY: plain query.
    let page = unsafe { GetLargePageMinimum() };
    let end = base + size.next_multiple_of(0x1000);
    let (a, b) = (base.next_multiple_of(page.max(1)), end / page.max(1) * page.max(1));
    if page == 0 || a >= b {
        tracing::info!(page, "title image on large pages: off (no large pages, or image too small)");
        return;
    }
    let started = std::time::Instant::now();
    let mut readable: Vec<(usize, usize)> = Vec::new();
    let mut skipped = Vec::new();
    let mut at = base;
    while at < end {
        // SAFETY: MEMORY_BASIC_INFORMATION is plain data filled by VirtualQuery.
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: querying our own process address space.
        if unsafe { VirtualQuery(at as *const c_void, &mut info, size_of::<MEMORY_BASIC_INFORMATION>()) } == 0 {
            tracing::warn!(at = format_args!("{at:#x}"), "title image on large pages: off (query failed)");
            return;
        }
        let next = (info.BaseAddress as usize + info.RegionSize).min(end);
        let p = info.Protect & 0xFF;
        let mut was = 0;
        let opened = info.State == MEM_COMMIT
            && info.Protect & PAGE_GUARD == 0
            && p == PAGE_NOACCESS
            // SAFETY: committed pages of the view being copied and unmapped below.
            && unsafe { VirtualProtect(at as *const c_void, next - at, PAGE_READONLY, &mut was) } != 0;
        let ok = info.State == MEM_COMMIT && info.Protect & PAGE_GUARD == 0 && (opened || (p != PAGE_NOACCESS && p != 0));
        if ok {
            readable.push((at, next));
        } else {
            skipped.push(format!("{:#x}+{:#x} state {:#x} protect {:#x}", at - base, next - at, info.State, info.Protect));
        }
        at = next.max(at + 0x1000);
    }
    if !skipped.is_empty() {
        tracing::warn!(skipped = ?skipped, "title image on large pages: off (parts of view unreadable)");
        return;
    }
    let mut copy: Vec<u8> = Vec::new();
    if copy.try_reserve_exact(end - base).is_err() {
        tracing::warn!("title image on large pages: off (insufficient RAM for staging copy)");
        return;
    }
    // SAFETY: every region in [base, end) was verified committed & readable above.
    unsafe {
        std::ptr::copy_nonoverlapping(base as *const u8, copy.as_mut_ptr(), end - base);
        copy.set_len(end - base);
    }
    // SAFETY: `base` is the view's base, per caller contract.
    if unsafe { UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: base as *mut c_void }) } == 0 {
        tracing::warn!(error = %std::io::Error::last_os_error(), "title image on large pages: off (view kept)");
        return;
    }
    let alloc = |at: usize, len: usize, large: bool| -> bool {
        if len == 0 {
            return true;
        }
        let kind = MEM_RESERVE | MEM_COMMIT | if large { MEM_LARGE_PAGES } else { 0 };
        // SAFETY: unmapped range previously owned by the title view.
        let got = unsafe { VirtualAlloc(at as *const c_void, len, kind, PAGE_EXECUTE_READWRITE) } as usize;
        got == at
    };
    let large = alloc(a, b - a, true);
    let whole = if large {
        alloc(base, a - base, false) && alloc(b, end - b, false)
    } else {
        alloc(base, end - base, false)
    };
    if !whole {
        let error = std::io::Error::last_os_error();
        eprintln!("title image on large pages: address range claimed concurrently ({error}); set LARP_IMAGE_LARGE_PAGES=0");
        tracing::error!(%error, "title image on large pages: address range claimed concurrently; set LARP_IMAGE_LARGE_PAGES=0");
        std::process::exit(3);
    }
    // SAFETY: `[base, end)` is reallocated RWX and owned exclusively here.
    unsafe {
        std::ptr::copy_nonoverlapping(copy.as_ptr(), base as *mut u8, end - base);
        FlushInstructionCache(GetCurrentProcess(), base as *const c_void, end - base);
    }
    START.store(base, Ordering::Release);
    END.store(end, Ordering::Release);
    tracing::info!(
        base = format_args!("{base:#x}"),
        mb = (end - base) >> 20,
        large_mb = if large { (b - a) >> 20 } else { 0 },
        ms = started.elapsed().as_millis() as u64,
        "title image on large pages: {}",
        if large { "on" } else { "off (no contiguous large pages free; image moved to private 4 KiB pages)" }
    );
}
