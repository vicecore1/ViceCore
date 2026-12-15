//! Fences: a 64-bit value and the events waiting for it. Nothing runs on a
//! GPU yet, so only signals (the title's, later our queues') move one.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::object::{self, FENCE, HRESULT, Iid, Object, S_OK, Table, This, guid};
use crate::resource::PAGEABLE_IIDS;

const REWIND_DRAIN_TIMEOUT: Duration = Duration::from_millis(250);
static REWIND_COUNT: AtomicU64 = AtomicU64::new(0);

pub(crate) const FENCE_IIDS: [Iid; 4] = [
    guid(
        0x0a753dcf,
        0xc4d8,
        0x4b91,
        [0xad, 0xf6, 0xbe, 0x5a, 0x60, 0xd9, 0x5a, 0x76],
    ),
    PAGEABLE_IIDS[0],
    PAGEABLE_IIDS[1],
    PAGEABLE_IIDS[2],
];

/// Per-thread 64-byte-aligned slot recording the `Fence` address currently in
/// an unlocked Win32 `SetEvent` section (`0` when idle, `larpcity/larp#1969`).
#[repr(align(64))]
struct ThreadSlot {
    active_fence: AtomicUsize,
    thread_handle: usize,
}

impl Drop for ThreadSlot {
    fn drop(&mut self) {
        if self.thread_handle != 0 {
            // SAFETY: owned handle opened with `OpenThread`.
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(self.thread_handle as *mut c_void);
            }
        }
    }
}

fn open_current_thread_sync_handle() -> usize {
    // SAFETY: queries calling thread ID and opens `THREAD_SYNCHRONIZE` handle.
    let handle = unsafe {
        let tid = windows_sys::Win32::System::Threading::GetCurrentThreadId();
        windows_sys::Win32::System::Threading::OpenThread(
            windows_sys::Win32::System::Threading::THREAD_SYNCHRONIZE,
            0,
            tid,
        )
    };
    if handle.is_null() { 0 } else { handle as usize }
}

fn slot_thread_exited(slot: &ThreadSlot) -> bool {
    if slot.thread_handle == 0 {
        return false;
    }
    // SAFETY: `slot.thread_handle` stays open for the lifetime of `Arc<ThreadSlot>`.
    let rc = unsafe {
        windows_sys::Win32::System::Threading::WaitForSingleObject(
            slot.thread_handle as *mut c_void,
            0,
        )
    };
    rc == windows_sys::Win32::Foundation::WAIT_OBJECT_0
}

static SIGNAL_SLOTS: Mutex<Vec<Arc<ThreadSlot>>> = Mutex::new(Vec::new());

struct ThreadSlotHandle(Arc<ThreadSlot>);

impl ThreadSlotHandle {
    fn new() -> Self {
        let slot = Arc::new(ThreadSlot {
            active_fence: AtomicUsize::new(0),
            thread_handle: open_current_thread_sync_handle(),
        });
        SIGNAL_SLOTS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(Arc::clone(&slot));
        Self(slot)
    }
}

impl Drop for ThreadSlotHandle {
    fn drop(&mut self) {
        self.0.active_fence.store(0, Ordering::Release);
        let mut slots = SIGNAL_SLOTS.lock().unwrap_or_else(|e| e.into_inner());
        slots.retain(|s| !Arc::ptr_eq(s, &self.0));
    }
}

thread_local! {
    static SIGNAL_SLOT: ThreadSlotHandle = ThreadSlotHandle::new();
}

#[inline]
fn with_signal_guard<R>(fence: &Fence, f: impl FnOnce() -> R) -> Option<R> {
    struct Reset<'a> {
        slot: &'a ThreadSlot,
        prev: usize,
    }
    impl Drop for Reset<'_> {
        #[inline]
        fn drop(&mut self) {
            self.slot.active_fence.store(self.prev, Ordering::Release);
        }
    }
    let fence_addr = std::ptr::from_ref(fence) as usize;
    SIGNAL_SLOT
        .try_with(|handle| {
            let slot: &ThreadSlot = &handle.0;
            let prev = slot.active_fence.swap(fence_addr, Ordering::SeqCst);
            let _reset = Reset { slot, prev };
            f()
        })
        .ok()
}

struct RewindClearGuard<'a>(&'a AtomicU64);

impl Drop for RewindClearGuard<'_> {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::Release);
    }
}

#[cold]
#[inline(never)]
fn drain_active_signals_with_timeout(fence: &Fence, timeout: Duration) -> bool {
    let fence_addr = std::ptr::from_ref(fence) as usize;
    let slots: Vec<Arc<ThreadSlot>> = SIGNAL_SLOTS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let mut dead_slots: Vec<Arc<ThreadSlot>> = Vec::new();
    let mut drained = true;
    for slot in &slots {
        let mut spins = 0u32;
        let mut wait_started: Option<Instant> = None;
        while slot.active_fence.load(Ordering::SeqCst) == fence_addr {
            if spins < 64 {
                std::hint::spin_loop();
                spins += 1;
                continue;
            }
            if slot_thread_exited(slot) {
                let _ = slot.active_fence.compare_exchange(
                    fence_addr,
                    0,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                );
                dead_slots.push(Arc::clone(slot));
                break;
            }
            let started = *wait_started.get_or_insert_with(Instant::now);
            if started.elapsed() >= timeout {
                drained = false;
                break;
            }
            std::thread::yield_now();
        }
        if !drained {
            break;
        }
    }
    if !dead_slots.is_empty() {
        let mut guard = SIGNAL_SLOTS.lock().unwrap_or_else(|e| e.into_inner());
        guard.retain(|s| !dead_slots.iter().any(|d| Arc::ptr_eq(s, d)));
    }
    drained
}

fn scrub_released_fence_pins(
    fence_addr: usize,
) -> std::sync::MutexGuard<'static, Vec<Arc<ThreadSlot>>> {
    let mut slots = SIGNAL_SLOTS.lock().unwrap_or_else(|e| e.into_inner());
    slots.retain(|slot| {
        let _ = slot.active_fence.compare_exchange(
            fence_addr,
            0,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
        !slot_thread_exited(slot)
    });
    slots
}

#[repr(C)]
struct Fence {
    object: Object,
    /// Titles also read it straight from memory, at the fence's GPU
    /// address.
    value: AtomicU64,
    flags: u32,
    /// Even during normal monotonic operation; odd while a rare fence rewind drains.
    rewind_seq: AtomicU64,
    /// Events to set once the value reaches theirs (handles as integers).
    waiters: Mutex<Vec<(u64, usize)>>,
    /// Signalled whenever [`set`] publishes a new fence value so null-event
    /// blocking callers of `SetEventOnCompletion` wake without lost signals.
    changed: Condvar,
}

fn fence<'a>(this: This) -> &'a Fence {
    // SAFETY: called from fence methods only.
    unsafe { &*this.cast::<Fence>() }
}

pub(crate) extern "system" fn create(
    _: This,
    initial: u64,
    flags: u32,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    tracing::debug!(initial, flags, "fence: made");
    let fence = Box::new(Fence {
        object: Object::new(&FUNCTIONS),
        value: AtomicU64::new(initial),
        flags,
        rewind_seq: AtomicU64::new(0),
        waiters: Mutex::new(Vec::new()),
        changed: Condvar::new(),
    });
    object::hand_out(FENCE, fence, iid, &FENCE_IIDS, out)
}

fn set_event(event: usize) {
    // SAFETY: the title passed an event handle.
    unsafe { windows_sys::Win32::System::Threading::SetEvent(event as *mut c_void) };
}

type WakeAddress = unsafe extern "system" fn(*const c_void);
type WaitAddress = unsafe extern "system" fn(*const c_void, *const c_void, usize, u32) -> i32;

struct AddressWait {
    wake: Option<WakeAddress>,
    wait: Option<WaitAddress>,
}

fn address_wait() -> &'static AddressWait {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};

    static API: OnceLock<AddressWait> = OnceLock::new();
    API.get_or_init(|| {
        let name = windows::core::w!("api-ms-win-core-synch-l1-2-0.dll");
        // SAFETY: NUL-terminated library and procedure names. A loaded
        // API set remains available for the life of the process.
        unsafe {
            let mut module = GetModuleHandleW(name.as_ptr());
            if module.is_null() {
                module = LoadLibraryW(name.as_ptr());
            }
            if module.is_null() {
                return AddressWait { wake: None, wait: None };
            }
            type Procedure = unsafe extern "system" fn() -> isize;
            AddressWait {
                wake: GetProcAddress(module, c"WakeByAddressAll".as_ptr().cast())
                    .map(|proc| std::mem::transmute::<Procedure, WakeAddress>(proc)),
                wait: GetProcAddress(module, c"WaitOnAddress".as_ptr().cast())
                    .map(|proc| std::mem::transmute::<Procedure, WaitAddress>(proc)),
            }
        }
    })
}

pub(crate) fn wake_address(addr: *const c_void) {
    if let Some(wake) = address_wait().wake {
        // SAFETY: the live address is a key for waking blocked threads.
        unsafe { wake(addr) };
    }
}

/// Wait for a value change, or the timeout if address waits are unavailable (larpcity/larp#4477).
///
/// # Safety
/// `addr` and `cmp` must be valid, readable, and properly aligned for `size`
/// bytes for the full duration of the call, and `size` must be 1, 2, 4, or 8 bytes.
pub unsafe fn wait_on_address(addr: *const c_void, cmp: *const c_void, size: usize, timeout_ms: u32) -> bool {
    if let Some(wait) = address_wait().wait {
        // SAFETY: the caller passes live equally sized values.
        unsafe { wait(addr, cmp, size, timeout_ms) != 0 }
    } else {
        std::thread::sleep(std::time::Duration::from_millis(u64::from(timeout_ms)));
        false
    }
}

extern "system" fn query(this: This, iid: *const Iid, out: *mut This) -> HRESULT {
    object::answer(
        FENCE,
        iid,
        object::is(iid, &FENCE_IIDS).then_some(this),
        out,
    )
}
extern "system" fn release(this: This) -> u32 {
    object::release_boxed_held::<Fence, _>(this, || scrub_released_fence_pins(this as usize))
}
/// The title's call: the value.
extern "system" fn completed(this: This) -> u64 {
    let _zone = larp_tracy::zone_fine!("fence: completed value");
    fence(this).value.load(Ordering::Acquire)
}
/// The value, for the layer's own looks.
pub(crate) fn value(this: This) -> u64 {
    fence(this).value.load(Ordering::Acquire)
}
impl Fence {
    /// Blocks until `self.value` reaches at least `value` (`SetEventOnCompletion`
    /// with a null event handle). Invokes `settle` once without holding
    /// `self.waiters` when `value` has not been reached yet, then waits on
    /// `self.changed` under `self.waiters` so signals from [`set`] cannot be lost.
    fn wait_null_event_with(&self, value: u64, settle: impl FnOnce()) -> HRESULT {
        let seq0 = self.rewind_seq.load(Ordering::Acquire);
        if (seq0 & 1) == 0 && self.value.load(Ordering::Acquire) >= value
            && self.rewind_seq.load(Ordering::Acquire) == seq0
            && self.value.load(Ordering::Acquire) >= value
        {
            return S_OK;
        }
        if (seq0 & 1) != 0 || self.rewind_seq.load(Ordering::Acquire) != seq0 {
            let waiters = self.waiters.lock().unwrap_or_else(|e| e.into_inner());
            if self.value.load(Ordering::Acquire) >= value {
                return S_OK;
            }
            drop(waiters);
        }
        settle();
        let waiters = self.waiters.lock().unwrap_or_else(|e| e.into_inner());
        let _waiters = self
            .changed
            .wait_while(waiters, |_| self.value.load(Ordering::Acquire) < value)
            .unwrap_or_else(|e| e.into_inner());
        S_OK
    }
}

extern "system" fn set_event_on_completion(this: This, value: u64, event: *mut c_void) -> HRESULT {
    let _zone = larp_tracy::zone!("fence: SetEventOnCompletion");
    let fence = fence(this);
    if event.is_null() {
        return fence.wait_null_event_with(value, || {
            // With submissions sent to the card and not waited for
            // (`crate::host::late`) the signal may be behind them: settle
            // them without holding `fence.waiters` before blocking.
            if crate::host::late() {
                crate::host::settle_for_fence();
            }
        });
    }
    // Lock-free fast path (`larpcity/larp#1969`): avoids mutex contention on already-reached fences.
    let seq0 = fence.rewind_seq.load(Ordering::Acquire);
    if (seq0 & 1) == 0 && fence.value.load(Ordering::Acquire) >= value {
        let signaled = with_signal_guard(fence, || {
            let seq1 = fence.rewind_seq.load(Ordering::SeqCst);
            if (seq1 & 1) == 0 && fence.value.load(Ordering::Acquire) >= value {
                set_event(event as usize);
                true
            } else {
                false
            }
        });
        if signaled == Some(true) {
            return S_OK;
        }
    }
    let mut waiters = Some(fence.waiters.lock().unwrap_or_else(|e| e.into_inner()));
    if fence.value.load(Ordering::Acquire) >= value {
        let signaled_unlocked = with_signal_guard(fence, || {
            drop(waiters.take());
            set_event(event as usize);
        })
        .is_some();
        if !signaled_unlocked {
            set_event(event as usize);
        }
        return S_OK;
    }
    waiters.as_mut().unwrap().push((value, event as usize));
    #[cfg(feature = "diagnostics")]
    crate::copystat::fence_asked(event as usize);
    S_OK
}
/// Moves the fence to `value` and sets the events that waited for it (unlocked `SetEvent`, `larpcity/larp#1969`).
pub(crate) fn set(this: This, value: u64) {
    let _ = set_with_rewind_timeout(this, value, REWIND_DRAIN_TIMEOUT);
}

fn set_with_rewind_timeout(this: This, value: u64, rewind_timeout: Duration) -> bool {
    let fence = fence(this);
    let mut inline = [0usize; 8];
    let mut inline_len = 0usize;
    let mut overflow: Vec<usize> = Vec::new();
    {
        let mut waiters = Some(fence.waiters.lock().unwrap_or_else(|e| e.into_inner()));
        let prev = fence.value.load(Ordering::Relaxed);
        let clear_rewind = if value < prev {
            let n = REWIND_COUNT.fetch_add(1, Ordering::Relaxed) + 1;
            if n == 1 || n.is_power_of_two() {
                tracing::info!(prev, value, total_rewinds = n, "fence: rewind observed (value < prev)");
            }
            fence.rewind_seq.fetch_add(1, Ordering::SeqCst);
            let guard = RewindClearGuard(&fence.rewind_seq);
            if !drain_active_signals_with_timeout(fence, rewind_timeout) {
                drop(guard);
                drop(waiters);
                return false;
            }
            Some(guard)
        } else {
            None
        };
        fence.value.store(value, Ordering::Release);
        {
            let list = waiters.as_mut().unwrap();
            if !list.is_empty() {
                list.retain(|&(wanted, event)| {
                    let reached = wanted <= value;
                    if reached {
                        if inline_len < inline.len() {
                            inline[inline_len] = event;
                            inline_len += 1;
                        } else {
                            overflow.push(event);
                        }
                    }
                    !reached
                });
            }
        }
        drop(clear_rewind);
        if inline_len > 0 {
            let signaled_unlocked = with_signal_guard(fence, || {
                drop(waiters.take());
                for &event in inline[..inline_len].iter().chain(overflow.iter()) {
                    set_event(event);
                }
            })
            .is_some();
            if !signaled_unlocked {
                for &event in inline[..inline_len].iter().chain(overflow.iter()) {
                    set_event(event);
                }
            }
        }
        drop(waiters);
    }
    #[cfg(feature = "diagnostics")]
    for &event in inline[..inline_len].iter().chain(overflow.iter()) {
        crate::copystat::fence_set(event);
    }
    wake_address((&raw const fence.value).cast());
    crate::framewaits::reached(this as usize, value);
    fence.changed.notify_all();
    true
}
pub(crate) extern "system" fn signal(this: This, value: u64) -> HRESULT {
    set(this, value);
    // A queue may have waited for it: what it held runs now.
    crate::queue::release_held(false, crate::queue::Releaser::Fence);
    S_OK
}

extern "system" fn creation_flags(this: This) -> u32 {
    fence(this).flags
}
/// Where the value lives (GPU addresses are CPU addresses).
extern "system" fn gpu_address(this: This) -> u64 {
    (&raw const fence(this).value) as u64
}

/// IUnknown 3, object 4, device child 1, fence 3, fence 1 (2, a console
/// one among them).
static FUNCTIONS: Table<24> = {
    let mut f = object::d3d12_object(object::missing_table::<FENCE, 24>());
    f[0] = query as *const ();
    f[2] = release as *const ();
    f[7] = object::parent_device as *const (); // 0x38
    f[8] = completed as *const (); // 0x40
    f[9] = set_event_on_completion as *const (); // 0x48
    f[10] = signal as *const (); // 0x50
    f[11] = creation_flags as *const (); // 0x58
    f[12] = gpu_address as *const (); // 0x60
    Table(f)
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize};
    use std::time::{Duration, Instant};

    struct TestFence(This);
    // SAFETY: `Fence` synchronizes all mutable fields via atomics, `Mutex`, and `Condvar`.
    unsafe impl Send for TestFence {}
    unsafe impl Sync for TestFence {}

    impl TestFence {
        fn new(initial: u64) -> Self {
            let mut out: This = std::ptr::null();
            let hr = create(std::ptr::null(), initial, 0, &FENCE_IIDS[0], &mut out);
            assert_eq!(hr, S_OK);
            assert!(!out.is_null());
            Self(out)
        }

        fn ptr(&self) -> This {
            self.0
        }
    }

    impl Drop for TestFence {
        fn drop(&mut self) {
            release(self.0);
        }
    }

    fn wait_until_true(flag: &AtomicBool, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        while !flag.load(Ordering::Acquire) {
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        true
    }

    #[test]
    fn null_event_returns_immediately_when_value_already_reached() {
        let f = TestFence::new(5);
        assert_eq!(set_event_on_completion(f.ptr(), 5, std::ptr::null_mut()), S_OK);
        assert_eq!(set_event_on_completion(f.ptr(), 3, std::ptr::null_mut()), S_OK);
    }

    #[test]
    fn null_event_blocks_until_set_reaches_target_value() {
        let f = Arc::new(TestFence::new(0));
        let done = Arc::new(AtomicBool::new(false));
        let f_w = Arc::clone(&f);
        let done_w = Arc::clone(&done);

        let waiter = std::thread::spawn(move || {
            let hr = set_event_on_completion(f_w.ptr(), 5, std::ptr::null_mut());
            done_w.store(true, Ordering::Release);
            hr
        });

        // Intermediate value below target must not unblock the waiter.
        set(f.ptr(), 3);
        std::thread::sleep(Duration::from_millis(20));
        assert!(!done.load(Ordering::Acquire));

        set(f.ptr(), 5);
        assert!(wait_until_true(&done, Duration::from_secs(2)));
        assert_eq!(waiter.join().unwrap(), S_OK);
    }

    #[test]
    fn null_event_wakes_multiple_waiters_at_their_respective_thresholds() {
        let f = Arc::new(TestFence::new(0));
        let done_3 = Arc::new(AtomicBool::new(false));
        let done_5_a = Arc::new(AtomicBool::new(false));
        let done_5_b = Arc::new(AtomicBool::new(false));

        let spawn_waiter = |target: u64, flag: &Arc<AtomicBool>| {
            let f = Arc::clone(&f);
            let flag = Arc::clone(flag);
            std::thread::spawn(move || {
                let hr = set_event_on_completion(f.ptr(), target, std::ptr::null_mut());
                flag.store(true, Ordering::Release);
                hr
            })
        };

        let w3 = spawn_waiter(3, &done_3);
        let w5a = spawn_waiter(5, &done_5_a);
        let w5b = spawn_waiter(5, &done_5_b);

        set(f.ptr(), 3);
        assert!(wait_until_true(&done_3, Duration::from_secs(2)));
        std::thread::sleep(Duration::from_millis(20));
        assert!(!done_5_a.load(Ordering::Acquire));
        assert!(!done_5_b.load(Ordering::Acquire));

        set(f.ptr(), 5);
        assert!(wait_until_true(&done_5_a, Duration::from_secs(2)));
        assert!(wait_until_true(&done_5_b, Duration::from_secs(2)));
        assert_eq!(w3.join().unwrap(), S_OK);
        assert_eq!(w5a.join().unwrap(), S_OK);
        assert_eq!(w5b.join().unwrap(), S_OK);
    }

    #[test]
    fn null_event_does_not_lose_signal_between_initial_check_and_wait() {
        // Exercises the window between the initial unlocked check and entering
        // `Condvar::wait` (including confirming `settle` runs without holding
        // `waiters`, so calling `set` inside or concurrently with `settle`
        // cannot deadlock or lose the wakeup).
        let f = Arc::new(TestFence::new(0));
        let settle_calls = AtomicUsize::new(0);
        let ptr = f.ptr();
        let hr = fence(ptr).wait_null_event_with(7, || {
            settle_calls.fetch_add(1, Ordering::Relaxed);
            set(ptr, 7);
        });
        assert_eq!(hr, S_OK);
        assert_eq!(settle_calls.load(Ordering::Relaxed), 1);

        // Repeated concurrent check-to-wait stress rounds: signaller races
        // directly against the waiter entering `wait_null_event_with`.
        for round in 1..=64u64 {
            let target = 10 + round;
            let f_s = Arc::clone(&f);
            let signaller = std::thread::spawn(move || {
                set(f_s.ptr(), target);
            });
            let hr = fence(f.ptr()).wait_null_event_with(target, || {
                std::thread::yield_now();
            });
            assert_eq!(hr, S_OK);
            signaller.join().unwrap();
        }
    }

    #[test]
    fn non_null_event_registration_and_signal_behavior_unchanged() {
        use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0, WAIT_TIMEOUT};
        use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

        let f = TestFence::new(1);
        // SAFETY: creating an unnamed manual-reset Win32 event.
        let ev_already = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        let ev_later = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        assert!(!ev_already.is_null() && !ev_later.is_null());

        assert_eq!(set_event_on_completion(f.ptr(), 1, ev_already), S_OK);
        assert_eq!(unsafe { WaitForSingleObject(ev_already, 0) }, WAIT_OBJECT_0);

        assert_eq!(set_event_on_completion(f.ptr(), 4, ev_later), S_OK);
        assert_eq!(unsafe { WaitForSingleObject(ev_later, 0) }, WAIT_TIMEOUT);

        set(f.ptr(), 4);
        assert_eq!(unsafe { WaitForSingleObject(ev_later, 1000) }, WAIT_OBJECT_0);

        unsafe {
            CloseHandle(ev_already);
            CloseHandle(ev_later);
        }
    }
}
