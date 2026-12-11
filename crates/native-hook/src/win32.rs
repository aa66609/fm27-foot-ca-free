//! Zero-dependency Windows memory safety guards (`VirtualQuery`), PE validation,
//! thread-quiesced code patching, and module lookup.

#[cfg(windows)]
mod ffi {
    use std::ffi::c_void;

    pub const MEM_COMMIT: u32 = 0x1000;
    pub const MEM_RESERVE: u32 = 0x2000;
    pub const MEM_RELEASE: u32 = 0x8000;

    pub const PAGE_NOACCESS: u32 = 0x01;
    pub const PAGE_READONLY: u32 = 0x02;
    pub const PAGE_READWRITE: u32 = 0x04;
    pub const PAGE_WRITECOPY: u32 = 0x08;
    pub const PAGE_EXECUTE: u32 = 0x10;
    pub const PAGE_EXECUTE_READ: u32 = 0x20;
    pub const PAGE_EXECUTE_READWRITE: u32 = 0x40;
    pub const PAGE_EXECUTE_WRITECOPY: u32 = 0x80;
    pub const PAGE_GUARD: u32 = 0x100;

    pub const TH32CS_SNAPTHREAD: u32 = 0x0000_0004;
    pub const INVALID_HANDLE_VALUE: *mut c_void = (-1isize) as *mut c_void;
    pub const THREAD_SUSPEND_RESUME: u32 = 0x0002;
    pub const THREAD_GET_CONTEXT: u32 = 0x0008;
    pub const THREAD_QUERY_INFORMATION: u32 = 0x0400;
    pub const CONTEXT_CONTROL: u32 = 0x0010_0001;

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct MemoryBasicInformation {
        pub base_address: *mut c_void,
        pub allocation_base: *mut c_void,
        pub allocation_protect: u32,
        pub partition_id: u16,
        pub _pad: u16,
        pub region_size: usize,
        pub state: u32,
        pub protect: u32,
        pub r#type: u32,
        pub _pad2: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct ThreadEntry32 {
        pub dw_size: u32,
        pub cnt_usage: u32,
        pub th32_thread_id: u32,
        pub th32_owner_process_id: u32,
        pub tp_base_pri: i32,
        pub tp_delta_pri: i32,
        pub dw_flags: u32,
    }

    /// Win64 `CONTEXT` (`0x4D0` bytes, 16-byte aligned; `ContextFlags @ 0x30`, `Rip @ 0xF8`).
    #[repr(C, align(16))]
    #[derive(Clone, Copy)]
    pub struct ContextAmd64 {
        pub _pad0: [u8; 0x30],
        pub context_flags: u32,
        pub _pad1: [u8; 0xC4],
        pub rip: u64,
        pub _pad2: [u8; 0x3D0],
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        pub fn GetLastError() -> u32;
        pub fn VirtualQuery(
            lp_address: *const c_void,
            lp_buffer: *mut MemoryBasicInformation,
            dw_length: usize,
        ) -> usize;
        pub fn VirtualAlloc(
            lp_address: *const c_void,
            dw_size: usize,
            fl_allocation_type: u32,
            fl_protect: u32,
        ) -> *mut c_void;
        pub fn VirtualFree(
            lp_address: *mut c_void,
            dw_size: usize,
            dw_free_type: u32,
        ) -> i32;
        pub fn VirtualProtect(
            lp_address: *const c_void,
            dw_size: usize,
            fl_new_protect: u32,
            lpfl_old_protect: *mut u32,
        ) -> i32;
        pub fn FlushInstructionCache(
            h_process: *mut c_void,
            lp_base_address: *const c_void,
            dw_size: usize,
        ) -> i32;
        pub fn GetCurrentProcess() -> *mut c_void;
        pub fn GetCurrentProcessId() -> u32;
        pub fn GetCurrentThreadId() -> u32;
        pub fn GetModuleHandleW(lp_module_name: *const u16) -> *mut c_void;
        pub fn CreateToolhelp32Snapshot(dw_flags: u32, th32_process_id: u32) -> *mut c_void;
        pub fn Thread32First(h_snapshot: *mut c_void, lpte: *mut ThreadEntry32) -> i32;
        pub fn Thread32Next(h_snapshot: *mut c_void, lpte: *mut ThreadEntry32) -> i32;
        pub fn OpenThread(
            dw_desired_access: u32,
            b_inherit_handle: i32,
            dw_thread_id: u32,
        ) -> *mut c_void;
        pub fn SuspendThread(h_thread: *mut c_void) -> u32;
        pub fn ResumeThread(h_thread: *mut c_void) -> u32;
        pub fn GetThreadContext(h_thread: *mut c_void, lp_context: *mut ContextAmd64) -> i32;
        pub fn CloseHandle(h_object: *mut c_void) -> i32;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeIdentity {
    pub base: usize,
    pub time_date_stamp: u32,
    pub size_of_image: u32,
}

#[inline]
pub fn is_readable_protect(protect: u32) -> bool {
    #[cfg(windows)]
    {
        if (protect & (ffi::PAGE_GUARD | ffi::PAGE_NOACCESS)) != 0 {
            return false;
        }
        let base = protect & 0xFF;
        matches!(
            base,
            ffi::PAGE_READONLY
                | ffi::PAGE_READWRITE
                | ffi::PAGE_WRITECOPY
                | ffi::PAGE_EXECUTE_READ
                | ffi::PAGE_EXECUTE_READWRITE
                | ffi::PAGE_EXECUTE_WRITECOPY
        )
    }
    #[cfg(not(windows))]
    {
        protect != 0
    }
}

#[inline]
pub fn is_writable_protect(protect: u32) -> bool {
    #[cfg(windows)]
    {
        if (protect & (ffi::PAGE_GUARD | ffi::PAGE_NOACCESS)) != 0 {
            return false;
        }
        let base = protect & 0xFF;
        matches!(
            base,
            ffi::PAGE_READWRITE
                | ffi::PAGE_WRITECOPY
                | ffi::PAGE_EXECUTE_READWRITE
                | ffi::PAGE_EXECUTE_WRITECOPY
        )
    }
    #[cfg(not(windows))]
    {
        protect != 0
    }
}

#[inline]
pub fn is_executable_protect(protect: u32) -> bool {
    #[cfg(windows)]
    {
        if (protect & (ffi::PAGE_GUARD | ffi::PAGE_NOACCESS)) != 0 {
            return false;
        }
        let base = protect & 0xFF;
        matches!(
            base,
            ffi::PAGE_EXECUTE
                | ffi::PAGE_EXECUTE_READ
                | ffi::PAGE_EXECUTE_READWRITE
                | ffi::PAGE_EXECUTE_WRITECOPY
        )
    }
    #[cfg(not(windows))]
    {
        protect != 0
    }
}

/// Checks via `VirtualQuery` that `[addr, addr + len)` is committed & readable (permits stack/heap).
pub fn is_range_readable(addr: usize, len: usize) -> bool {
    if addr < 0x10000 || len == 0 {
        return false;
    }
    let Some(end) = addr.checked_add(len) else {
        return false;
    };
    #[cfg(windows)]
    {
        let mut cur = addr;
        while cur < end {
            let mut mbi: ffi::MemoryBasicInformation = unsafe { std::mem::zeroed() };
            let ret = unsafe {
                ffi::VirtualQuery(
                    cur as *const _,
                    &mut mbi,
                    std::mem::size_of::<ffi::MemoryBasicInformation>(),
                )
            };
            if ret == 0 || mbi.state != ffi::MEM_COMMIT || !is_readable_protect(mbi.protect) {
                return false;
            }
            let region_end = (mbi.base_address as usize).saturating_add(mbi.region_size);
            if region_end <= cur {
                return false;
            }
            cur = region_end;
        }
        true
    }
    #[cfg(not(windows))]
    {
        let _ = end;
        true
    }
}

/// Checks via `VirtualQuery` that `[addr, addr + len)` is committed & writable.
pub fn is_range_writable(addr: usize, len: usize) -> bool {
    if addr < 0x10000 || len == 0 {
        return false;
    }
    let Some(end) = addr.checked_add(len) else {
        return false;
    };
    #[cfg(windows)]
    {
        let mut cur = addr;
        while cur < end {
            let mut mbi: ffi::MemoryBasicInformation = unsafe { std::mem::zeroed() };
            let ret = unsafe {
                ffi::VirtualQuery(
                    cur as *const _,
                    &mut mbi,
                    std::mem::size_of::<ffi::MemoryBasicInformation>(),
                )
            };
            if ret == 0 || mbi.state != ffi::MEM_COMMIT || !is_writable_protect(mbi.protect) {
                return false;
            }
            let region_end = (mbi.base_address as usize).saturating_add(mbi.region_size);
            if region_end <= cur {
                return false;
            }
            cur = region_end;
        }
        true
    }
    #[cfg(not(windows))]
    {
        let _ = end;
        true
    }
}

/// Checks across all covered regions that `[addr, addr + len)` is committed executable memory
/// (`PAGE_EXECUTE*`) and not guarded (`PAGE_GUARD`) or inaccessible (`PAGE_NOACCESS`).
pub fn is_range_executable(addr: usize, len: usize) -> bool {
    if addr < 0x10000 || len == 0 {
        return false;
    }
    let Some(end) = addr.checked_add(len) else {
        return false;
    };
    #[cfg(windows)]
    {
        let mut cur = addr;
        while cur < end {
            let mut mbi: ffi::MemoryBasicInformation = unsafe { std::mem::zeroed() };
            let ret = unsafe {
                ffi::VirtualQuery(
                    cur as *const _,
                    &mut mbi,
                    std::mem::size_of::<ffi::MemoryBasicInformation>(),
                )
            };
            if ret == 0 || mbi.state != ffi::MEM_COMMIT || !is_executable_protect(mbi.protect) {
                return false;
            }
            let region_end = (mbi.base_address as usize).saturating_add(mbi.region_size);
            if region_end <= cur {
                return false;
            }
            cur = region_end;
        }
        true
    }
    #[cfg(not(windows))]
    {
        let _ = end;
        true
    }
}

#[cfg(windows)]
pub fn find_module_base(name: &str) -> Option<usize> {
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    let h = unsafe { ffi::GetModuleHandleW(wide.as_ptr()) };
    if h.is_null() {
        None
    } else {
        Some(h as usize)
    }
}

#[cfg(not(windows))]
pub fn find_module_base(_name: &str) -> Option<usize> {
    None
}

/// Reads PE32+ `TimeDateStamp` and `SizeOfImage` from a loaded module base.
pub fn read_pe_identity(base: usize) -> Option<PeIdentity> {
    if !is_range_readable(base, 0x1000) {
        return None;
    }
    let magic = unsafe { std::ptr::read_unaligned(base as *const u16) };
    if magic != 0x5A4D {
        return None;
    }
    let pe_off = unsafe { std::ptr::read_unaligned((base + 0x3C) as *const u32) } as usize;
    if pe_off > 0x4000 || !is_range_readable(base + pe_off, 0x80) {
        return None;
    }
    let sig = unsafe { std::ptr::read_unaligned((base + pe_off) as *const u32) };
    if sig != 0x0000_4550 {
        return None;
    }
    let opt_magic = unsafe { std::ptr::read_unaligned((base + pe_off + 24) as *const u16) };
    if opt_magic != 0x020B {
        return None;
    }
    let time_date_stamp = unsafe { std::ptr::read_unaligned((base + pe_off + 8) as *const u32) };
    let size_of_image = unsafe { std::ptr::read_unaligned((base + pe_off + 24 + 56) as *const u32) };
    Some(PeIdentity {
        base,
        time_date_stamp,
        size_of_image,
    })
}

/// Allocates a private committed page (`PAGE_READWRITE`) for building an executable trampoline.
#[cfg(windows)]
pub fn alloc_rw_page(size: usize) -> Option<*mut u8> {
    let ptr = unsafe {
        ffi::VirtualAlloc(
            std::ptr::null(),
            size,
            ffi::MEM_COMMIT | ffi::MEM_RESERVE,
            ffi::PAGE_READWRITE,
        )
    };
    if ptr.is_null() {
        None
    } else {
        Some(ptr as *mut u8)
    }
}

#[cfg(windows)]
pub unsafe fn make_page_rx(ptr: *mut u8, size: usize) -> bool {
    let mut old = 0u32;
    let ok =
        unsafe { ffi::VirtualProtect(ptr as *const _, size, ffi::PAGE_EXECUTE_READ, &mut old) }
            != 0;
    if ok {
        unsafe {
            let _ = ffi::FlushInstructionCache(ffi::GetCurrentProcess(), ptr as *const _, size);
        }
    }
    ok
}

#[cfg(windows)]
pub unsafe fn free_page(ptr: *mut u8) {
    if !ptr.is_null() {
        unsafe {
            let _ = ffi::VirtualFree(ptr as *mut _, 0, ffi::MEM_RELEASE);
        }
    }
}

/// No-allocation code patch helper safe to execute while sibling threads are suspended.
///
/// Writes tail bytes `[2..len]` FIRST, issues a full memory fence, then publishes the leading
/// 2 bytes `[0..2]` as a single aligned `u16` store (`FF 25` or prologue opcode) before restoring
/// original protection and flushing the instruction cache.
#[cfg(windows)]
pub unsafe fn patch_code_bytes_no_alloc(addr: usize, bytes: &[u8]) -> Result<(), u32> {
    use std::sync::atomic::{Ordering, fence};

    let mut old_protect = 0u32;
    let ok = unsafe {
        ffi::VirtualProtect(
            addr as *const _,
            bytes.len(),
            ffi::PAGE_EXECUTE_READWRITE,
            &mut old_protect,
        )
    };
    if ok == 0 {
        return Err(unsafe { ffi::GetLastError() });
    }

    let dst = addr as *mut u8;
    if bytes.len() >= 2 {
        // Publish operand / tail bytes BEFORE opcode bytes `[0..2]`.
        for (i, &b) in bytes.iter().enumerate().skip(2) {
            unsafe { std::ptr::write_volatile(dst.add(i), b) };
        }
        fence(Ordering::SeqCst);
        if (addr & 1) == 0 {
            let head = u16::from_le_bytes([bytes[0], bytes[1]]);
            unsafe { std::ptr::write_volatile(addr as *mut u16, head) };
        } else {
            unsafe {
                std::ptr::write_volatile(dst.add(1), bytes[1]);
                std::ptr::write_volatile(dst, bytes[0]);
            }
        }
    } else if bytes.len() == 1 {
        unsafe { std::ptr::write_volatile(dst, bytes[0]) };
    }
    fence(Ordering::SeqCst);

    let mut dummy = 0u32;
    let _ = unsafe { ffi::VirtualProtect(addr as *const _, bytes.len(), old_protect, &mut dummy) };
    unsafe {
        let _ = ffi::FlushInstructionCache(ffi::GetCurrentProcess(), addr as *const _, bytes.len());
    }
    Ok(())
}

#[cfg(windows)]
struct SuspendedThreadsGuard {
    handles: Vec<*mut std::ffi::c_void>,
    suspended: Vec<*mut std::ffi::c_void>,
}

#[cfg(windows)]
impl Drop for SuspendedThreadsGuard {
    fn drop(&mut self) {
        // Resume all suspended sibling threads in reverse order BEFORE closing handles.
        for &h in self.suspended.iter().rev() {
            unsafe {
                let _ = ffi::ResumeThread(h);
            }
        }
        for &h in &self.handles {
            unsafe {
                let _ = ffi::CloseHandle(h);
            }
        }
    }
}

/// Suspends all sibling threads of the current process, verifies via `GetThreadContext` that no
/// suspended thread has `Rip` inside any `(start, len)` patch range, runs `f` with ZERO heap
/// allocations while threads are suspended, and resumes all sibling threads on exit.
#[cfg(windows)]
pub fn with_quiesced_threads<T, F>(ranges: &[(usize, usize)], mut f: F) -> Result<T, String>
where
    F: FnMut() -> T,
{
    const MAX_ATTEMPTS: usize = 50;
    let pid = unsafe { ffi::GetCurrentProcessId() };
    let cur_tid = unsafe { ffi::GetCurrentThreadId() };

    for _attempt in 0..MAX_ATTEMPTS {
        // Step 1 (all threads running): snapshot & open sibling thread handles with pre-allocated capacity.
        let snap = unsafe { ffi::CreateToolhelp32Snapshot(ffi::TH32CS_SNAPTHREAD, 0) };
        if snap == ffi::INVALID_HANDLE_VALUE || snap.is_null() {
            return Err(format!(
                "CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD) failed (err={})",
                unsafe { ffi::GetLastError() }
            ));
        }

        let mut tids = Vec::with_capacity(64);
        let mut te: ffi::ThreadEntry32 = unsafe { std::mem::zeroed() };
        te.dw_size = std::mem::size_of::<ffi::ThreadEntry32>() as u32;
        if unsafe { ffi::Thread32First(snap, &mut te) } != 0 {
            loop {
                if te.th32_owner_process_id == pid && te.th32_thread_id != cur_tid {
                    tids.push(te.th32_thread_id);
                }
                te.dw_size = std::mem::size_of::<ffi::ThreadEntry32>() as u32;
                if unsafe { ffi::Thread32Next(snap, &mut te) } == 0 {
                    break;
                }
            }
        }
        unsafe {
            let _ = ffi::CloseHandle(snap);
        }

        let access =
            ffi::THREAD_SUSPEND_RESUME | ffi::THREAD_GET_CONTEXT | ffi::THREAD_QUERY_INFORMATION;
        let mut handles = Vec::with_capacity(tids.len());
        for tid in tids {
            let h = unsafe { ffi::OpenThread(access, 0, tid) };
            if !h.is_null() {
                handles.push(h);
            }
        }

        // Pre-allocate suspended vector to exact upper bound so ZERO heap allocations occur while suspended.
        let suspended = Vec::with_capacity(handles.len());
        let mut guard = SuspendedThreadsGuard { handles, suspended };

        // Step 2 (tight no-alloc quiesced window): suspend siblings and inspect Rip.
        for i in 0..guard.handles.len() {
            let h = guard.handles[i];
            if unsafe { ffi::SuspendThread(h) } != u32::MAX {
                debug_assert!(guard.suspended.len() < guard.suspended.capacity());
                guard.suspended.push(h);
            }
        }

        let mut conflict = false;
        for &h in &guard.suspended {
            let mut ctx: ffi::ContextAmd64 = unsafe { std::mem::zeroed() };
            ctx.context_flags = ffi::CONTEXT_CONTROL;
            if unsafe { ffi::GetThreadContext(h, &mut ctx) } == 0 {
                conflict = true;
                break;
            }
            let rip = ctx.rip as usize;
            if ranges
                .iter()
                .any(|&(start, len)| (start..start.saturating_add(len)).contains(&rip))
            {
                conflict = true;
                break;
            }
        }

        if !conflict {
            let out = f();
            drop(guard);
            return Ok(out);
        }

        // A sibling thread had Rip inside a target prologue (or failed context query); resume and retry.
        drop(guard);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }

    Err(format!(
        "failed to quiesce sibling threads outside patch ranges after {MAX_ATTEMPTS} attempts"
    ))
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

    #[test]
    fn win64_structs_match_abi_and_validate_heap() {
        assert_eq!(std::mem::size_of::<ffi::MemoryBasicInformation>(), 48);
        assert_eq!(std::mem::size_of::<ffi::ThreadEntry32>(), 28);
        assert_eq!(std::mem::size_of::<ffi::ContextAmd64>(), 0x4D0);
        assert_eq!(std::mem::align_of::<ffi::ContextAmd64>(), 16);
        assert_eq!(std::mem::offset_of!(ffi::ContextAmd64, context_flags), 0x30);
        assert_eq!(std::mem::offset_of!(ffi::ContextAmd64, rip), 0xF8);

        let buf = vec![42u8; 64];
        assert!(is_range_readable(buf.as_ptr() as usize, 64));
        assert!(is_range_writable(buf.as_ptr() as usize, 64));
        assert!(!is_range_executable(buf.as_ptr() as usize, 64));
        assert!(!is_range_readable(0, 8));
        assert!(!is_range_writable(0x100, 8));
        assert!(!is_executable_protect(
            ffi::PAGE_EXECUTE_READ | ffi::PAGE_GUARD
        ));
    }

    #[test]
    fn quiesced_threads_suspends_sibling_reads_rip_and_resumes_cleanly() {
        let stop = Arc::new(AtomicBool::new(false));
        let ticks = Arc::new(AtomicU64::new(0));
        let stop_bg = Arc::clone(&stop);
        let ticks_bg = Arc::clone(&ticks);

        let bg = std::thread::spawn(move || {
            while !stop_bg.load(Ordering::Relaxed) {
                ticks_bg.fetch_add(1, Ordering::Relaxed);
                std::hint::spin_loop();
            }
        });

        // Wait until sibling thread is actively spinning.
        while ticks.load(Ordering::Relaxed) == 0 {
            std::thread::yield_now();
        }

        // Quiesce sibling threads around a dummy unrelated range and assert closure runs cleanly.
        let dummy_page = alloc_rw_page(4096).expect("alloc dummy page");
        let res = with_quiesced_threads(&[(dummy_page as usize, 19)], || 0x1337u32)
            .expect("quiesce should succeed cleanly");
        assert_eq!(res, 0x1337u32);

        // Verify sibling thread resumed and continues making progress.
        let before = ticks.load(Ordering::Relaxed);
        while ticks.load(Ordering::Relaxed) == before {
            std::thread::yield_now();
        }
        stop.store(true, Ordering::Relaxed);
        bg.join().expect("sibling thread must join cleanly");
        unsafe { free_page(dummy_page) };
    }
}
