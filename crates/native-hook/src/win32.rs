//! Zero-dependency Windows memory safety guards (`VirtualQuery`), PE validation,
//! thread-quiesced code patching (`B2`, `CE-2`, `F-03`, `F-12`), and module lookup.

/// Minimum valid Win64 user-mode virtual address (64 KiB null-guard reservation).
pub const MIN_VALID_USER_ADDR: usize = 0x10000;

#[cfg_attr(not(windows), allow(dead_code))]
mod page {
    pub const NOACCESS: u32 = 0x01;
    pub const READONLY: u32 = 0x02;
    pub const READWRITE: u32 = 0x04;
    pub const WRITECOPY: u32 = 0x08;
    pub const EXECUTE: u32 = 0x10;
    pub const EXECUTE_READ: u32 = 0x20;
    pub const EXECUTE_READWRITE: u32 = 0x40;
    pub const EXECUTE_WRITECOPY: u32 = 0x80;
    pub const GUARD: u32 = 0x100;
}

#[cfg(windows)]
mod ffi {
    use std::ffi::c_void;

    pub const MEM_COMMIT: u32 = 0x1000;
    pub const MEM_RESERVE: u32 = 0x2000;
    pub const MEM_RELEASE: u32 = 0x8000;
    pub const TH32CS_SNAPTHREAD: u32 = 0x0000_0004;
    pub const INVALID_HANDLE_VALUE: *mut c_void = (-1isize) as *mut c_void;
    pub const THREAD_SUSPEND_RESUME: u32 = 0x0002;
    pub const THREAD_GET_CONTEXT: u32 = 0x0008;
    pub const THREAD_QUERY_INFORMATION: u32 = 0x0400;
    pub const SYNCHRONIZE: u32 = 0x0010_0000;
    pub const CONTEXT_CONTROL: u32 = 0x0010_0001;
    pub const ERROR_ACCESS_DENIED: u32 = 5;
    pub const ERROR_NO_MORE_FILES: u32 = 18;
    pub const ERROR_INVALID_PARAMETER: u32 = 87;
    pub const WAIT_OBJECT_0: u32 = 0;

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
        pub fn VirtualFree(lp_address: *mut c_void, dw_size: usize, dw_free_type: u32) -> i32;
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
        pub fn WaitForSingleObject(h_handle: *mut c_void, dw_milliseconds: u32) -> u32;
        pub fn CloseHandle(h_object: *mut c_void) -> i32;
    }
}

/// Required page-protection capability for [`is_range_accessible`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemAccess {
    Read,
    Write,
    Exec,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeIdentity {
    pub base: usize,
    pub time_date_stamp: u32,
    pub size_of_image: u32,
}

/// Evaluates Win32 page-protection bits for `access`, rejecting `PAGE_GUARD` and `PAGE_NOACCESS`.
#[inline]
#[cfg_attr(not(windows), allow(dead_code))]
pub const fn is_protect_accessible(protect: u32, access: MemAccess) -> bool {
    if (protect & (page::GUARD | page::NOACCESS)) != 0 {
        return false;
    }
    let base = protect & 0xFF;
    match access {
        MemAccess::Read => matches!(
            base,
            page::READONLY
                | page::READWRITE
                | page::WRITECOPY
                | page::EXECUTE_READ
                | page::EXECUTE_READWRITE
                | page::EXECUTE_WRITECOPY
        ),
        MemAccess::Write => matches!(
            base,
            page::READWRITE | page::WRITECOPY | page::EXECUTE_READWRITE | page::EXECUTE_WRITECOPY
        ),
        MemAccess::Exec => matches!(
            base,
            page::EXECUTE | page::EXECUTE_READ | page::EXECUTE_READWRITE | page::EXECUTE_WRITECOPY
        ),
    }
}

/// Checks across all covered regions via `VirtualQuery` that `[addr, addr + len)` is committed
/// memory with the requested [`MemAccess`] and neither `PAGE_GUARD` nor `PAGE_NOACCESS`.
pub fn is_range_accessible(addr: usize, len: usize, access: MemAccess) -> bool {
    if addr < MIN_VALID_USER_ADDR || len == 0 {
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
                ffi::VirtualQuery(cur as *const _, &mut mbi, std::mem::size_of_val(&mbi))
            };
            if ret == 0
                || mbi.state != ffi::MEM_COMMIT
                || !is_protect_accessible(mbi.protect, access)
            {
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
        let _ = (end, access);
        true
    }
}

#[inline]
pub fn is_range_readable(addr: usize, len: usize) -> bool {
    is_range_accessible(addr, len, MemAccess::Read)
}

#[inline]
pub fn is_range_writable(addr: usize, len: usize) -> bool {
    is_range_accessible(addr, len, MemAccess::Write)
}

#[inline]
#[cfg_attr(not(windows), allow(dead_code))]
pub fn is_range_executable(addr: usize, len: usize) -> bool {
    is_range_accessible(addr, len, MemAccess::Exec)
}

#[cfg(windows)]
pub fn find_module_base(name: &str) -> Option<usize> {
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    let h = unsafe { ffi::GetModuleHandleW(wide.as_ptr()) };
    (!h.is_null()).then_some(h as usize)
}

/// Reads PE32+ `TimeDateStamp` and `SizeOfImage` from a loaded module base (`CE-5` checked math).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn read_pe_identity(base: usize) -> Option<PeIdentity> {
    if !is_range_readable(base, 0x1000) {
        return None;
    }
    if unsafe { std::ptr::read_unaligned(base as *const u16) } != 0x5A4D {
        return None;
    }
    let pe_off =
        unsafe { std::ptr::read_unaligned(base.checked_add(0x3C)? as *const u32) } as usize;
    let pe_hdr = base.checked_add(pe_off)?;
    if pe_off > 0x4000 || !is_range_readable(pe_hdr, 0x80) {
        return None;
    }
    if unsafe { std::ptr::read_unaligned(pe_hdr as *const u32) } != 0x0000_4550
        || unsafe { std::ptr::read_unaligned(pe_hdr.checked_add(24)? as *const u16) } != 0x020B
    {
        return None;
    }
    let time_date_stamp = unsafe { std::ptr::read_unaligned(pe_hdr.checked_add(8)? as *const u32) };
    let size_of_image = unsafe { std::ptr::read_unaligned(pe_hdr.checked_add(80)? as *const u32) };
    Some(PeIdentity {
        base,
        time_date_stamp,
        size_of_image,
    })
}

#[cfg(windows)]
pub fn alloc_rw_page(size: usize) -> Option<*mut u8> {
    let ptr = unsafe {
        ffi::VirtualAlloc(
            std::ptr::null(),
            size,
            ffi::MEM_COMMIT | ffi::MEM_RESERVE,
            page::READWRITE,
        )
    };
    (!ptr.is_null()).then_some(ptr as *mut u8)
}

#[cfg(windows)]
pub unsafe fn make_page_rx(ptr: *mut u8, size: usize) -> bool {
    let mut old = 0u32;
    let ok =
        unsafe { ffi::VirtualProtect(ptr as *const _, size, page::EXECUTE_READ, &mut old) } != 0;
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

/// No-allocation code patch helper.
///
/// # Safety
/// MUST only be invoked inside [`with_quiesced_threads`] while all sibling threads are suspended
/// with `Rip` verified outside `[addr, addr + bytes.len())` (`CE-2`).
#[cfg(windows)]
pub unsafe fn patch_code_bytes_no_alloc(addr: usize, bytes: &[u8]) -> Result<(), u32> {
    use std::sync::atomic::{Ordering, fence};

    let mut old_protect = 0u32;
    if unsafe {
        ffi::VirtualProtect(
            addr as *const _,
            bytes.len(),
            page::EXECUTE_READWRITE,
            &mut old_protect,
        )
    } == 0
    {
        return Err(unsafe { ffi::GetLastError() });
    }
    let dst = addr as *mut u8;
    for (i, &b) in bytes.iter().enumerate() {
        unsafe { std::ptr::write_volatile(dst.add(i), b) };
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
mod quiesce {
    use super::ffi;
    use crate::logger;
    use std::ffi::c_void;
    use std::sync::Mutex;

    const INITIAL_THREAD_CAP: usize = 2_048;
    const MAX_PASSES: usize = 8;
    const MAX_ATTEMPTS: usize = 50;

    static SERIAL_LOCK: Mutex<()> = Mutex::new(());

    #[derive(Clone, Copy)]
    enum QuiesceErr {
        Snapshot(u32),
        Enum(u32),
        Open(u32, u32),
        Suspend(u32, u32),
        Context(u32, u32),
    }

    impl QuiesceErr {
        fn into_string(self) -> String {
            match self {
                Self::Snapshot(e) => format!("CreateToolhelp32Snapshot failed (err={e})"),
                Self::Enum(e) => format!("Thread32First/Next enumeration failed (err={e})"),
                Self::Open(tid, e) => {
                    format!("OpenThread(tid={tid}) failed during quiesce (err={e})")
                }
                Self::Suspend(tid, e) => {
                    format!("SuspendThread(tid={tid}) failed on active thread (err={e})")
                }
                Self::Context(tid, e) => {
                    format!("GetThreadContext(tid={tid}) failed on active thread (err={e})")
                }
            }
        }
    }

    /// Pre-allocated RAII guard tracking suspended & access-denied sibling threads with ZERO
    /// heap allocations while ANY sibling thread is suspended (`B2`, `F-03`, `F-12`).
    struct Guard {
        tids: Vec<u32>,
        handles: Vec<*mut c_void>,
        skipped_tids: Vec<u32>,
    }

    impl Guard {
        fn with_capacity(cap: usize) -> Self {
            Self {
                tids: Vec::with_capacity(cap),
                handles: Vec::with_capacity(cap),
                skipped_tids: Vec::with_capacity(cap.clamp(16, 256)),
            }
        }

        fn is_tracked(&self, tid: u32) -> bool {
            self.tids.contains(&tid) || self.skipped_tids.contains(&tid)
        }

        /// Pushes into pre-allocated capacity ONLY; returns `false` if full (caller resumes all
        /// threads BEFORE growing so zero heap allocations ever run while suspended!).
        fn try_push_suspended(&mut self, tid: u32, handle: *mut c_void) -> bool {
            if self.tids.len() >= self.tids.capacity()
                || self.handles.len() >= self.handles.capacity()
            {
                return false;
            }
            self.tids.push(tid);
            self.handles.push(handle);
            true
        }

        /// Records an `ERROR_ACCESS_DENIED` protected thread without allocating while suspended.
        fn try_push_skipped(&mut self, tid: u32) -> bool {
            if self.skipped_tids.len() >= self.skipped_tids.capacity() {
                return false;
            }
            self.skipped_tids.push(tid);
            true
        }
    }

    impl Drop for Guard {
        fn drop(&mut self) {
            for &h in self.handles.iter().rev() {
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

    enum Step {
        Converged,
        RePass,
        /// Pre-allocated `Guard` capacity reached; resume all threads first, double capacity, retry (`F-03`).
        GrowAndRetry,
        /// Sibling thread is mid-`PspExitThread` (`STATUS_THREAD_IS_TERMINATING` -> `ERROR_ACCESS_DENIED`):
        /// resume all threads to prevent `LdrShutdownThread` loader-lock deadlock, then retry.
        RetryAfterResume,
    }

    fn suspend_tid(tid: u32, access: u32, guard: &mut Guard) -> Result<Step, QuiesceErr> {
        let h = unsafe { ffi::OpenThread(access, 0, tid) };
        if h.is_null() {
            let err = unsafe { ffi::GetLastError() };
            return match err {
                ffi::ERROR_INVALID_PARAMETER => Ok(Step::RePass),
                // F-12: Protected Denuvo/system/overlay thread (ACL denies OpenThread) -> skip cleanly
                // without aborting install_hooks; warn once all sibling threads have been resumed.
                ffi::ERROR_ACCESS_DENIED => {
                    if guard.try_push_skipped(tid) {
                        Ok(Step::Converged)
                    } else {
                        Ok(Step::GrowAndRetry)
                    }
                }
                _ => Err(QuiesceErr::Open(tid, err)),
            };
        }
        if unsafe { ffi::SuspendThread(h) } == u32::MAX {
            let err = unsafe { ffi::GetLastError() };
            let exited = unsafe { ffi::WaitForSingleObject(h, 0) } == ffi::WAIT_OBJECT_0;
            unsafe {
                let _ = ffi::CloseHandle(h);
            }
            return if exited {
                Ok(Step::RePass)
            } else if err == ffi::ERROR_ACCESS_DENIED {
                Ok(Step::RetryAfterResume)
            } else {
                Err(QuiesceErr::Suspend(tid, err))
            };
        }
        if !guard.try_push_suspended(tid, h) {
            unsafe {
                let _ = ffi::ResumeThread(h);
                let _ = ffi::CloseHandle(h);
            }
            return Ok(Step::GrowAndRetry);
        }
        Ok(Step::RePass)
    }

    fn run_pass(pid: u32, cur_tid: u32, guard: &mut Guard) -> Result<Step, QuiesceErr> {
        let snap = unsafe { ffi::CreateToolhelp32Snapshot(ffi::TH32CS_SNAPTHREAD, 0) };
        if snap == ffi::INVALID_HANDLE_VALUE || snap.is_null() {
            return Err(QuiesceErr::Snapshot(unsafe { ffi::GetLastError() }));
        }
        let access = ffi::THREAD_SUSPEND_RESUME
            | ffi::THREAD_GET_CONTEXT
            | ffi::THREAD_QUERY_INFORMATION
            | ffi::SYNCHRONIZE;
        let mut te: ffi::ThreadEntry32 = unsafe { std::mem::zeroed() };
        te.dw_size = std::mem::size_of_val(&te) as u32;
        let mut step = Step::Converged;
        let mut fatal = None;

        if unsafe { ffi::Thread32First(snap, &mut te) } == 0 {
            fatal = Some(QuiesceErr::Enum(unsafe { ffi::GetLastError() }));
        } else {
            loop {
                let tid = te.th32_thread_id;
                if te.th32_owner_process_id == pid && tid != cur_tid && !guard.is_tracked(tid) {
                    match suspend_tid(tid, access, guard) {
                        Ok(Step::RePass) => step = Step::RePass,
                        Ok(Step::GrowAndRetry) => {
                            step = Step::GrowAndRetry;
                            break;
                        }
                        Ok(Step::RetryAfterResume) => {
                            step = Step::RetryAfterResume;
                            break;
                        }
                        Ok(Step::Converged) => {}
                        Err(e) => {
                            fatal = Some(e);
                            break;
                        }
                    }
                }
                te.dw_size = std::mem::size_of_val(&te) as u32;
                if unsafe { ffi::Thread32Next(snap, &mut te) } == 0 {
                    let err = unsafe { ffi::GetLastError() };
                    if err != ffi::ERROR_NO_MORE_FILES {
                        fatal = Some(QuiesceErr::Enum(err));
                    }
                    break;
                }
            }
        }
        unsafe {
            let _ = ffi::CloseHandle(snap);
        }
        match fatal {
            Some(e) => Err(e),
            None => Ok(step),
        }
    }

    fn contexts_clear(guard: &Guard, ranges: &[(usize, usize)]) -> Result<bool, QuiesceErr> {
        for (&tid, &h) in guard.tids.iter().zip(&guard.handles) {
            let mut ctx: ffi::ContextAmd64 = unsafe { std::mem::zeroed() };
            ctx.context_flags = ffi::CONTEXT_CONTROL;
            if unsafe { ffi::GetThreadContext(h, &mut ctx) } == 0 {
                let err = unsafe { ffi::GetLastError() };
                if unsafe { ffi::WaitForSingleObject(h, 0) } == ffi::WAIT_OBJECT_0 {
                    continue;
                }
                return if err == ffi::ERROR_ACCESS_DENIED {
                    Ok(false)
                } else {
                    Err(QuiesceErr::Context(tid, err))
                };
            }
            let rip = ctx.rip as usize;
            if ranges
                .iter()
                .any(|&(s, len)| (s..s.saturating_add(len)).contains(&rip))
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub(super) fn with_quiesced_threads_with_cap<T, F: FnMut() -> T>(
        ranges: &[(usize, usize)],
        initial_cap: usize,
        mut f: F,
    ) -> Result<T, String> {
        let _serial = SERIAL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (pid, cur_tid) = unsafe { (ffi::GetCurrentProcessId(), ffi::GetCurrentThreadId()) };
        let mut cap = initial_cap.max(16);

        for _ in 0..MAX_ATTEMPTS {
            let mut guard = Guard::with_capacity(cap);
            let mut converged = false;
            let mut grow_needed = false;
            for _ in 0..MAX_PASSES {
                match run_pass(pid, cur_tid, &mut guard) {
                    Ok(Step::Converged) => {
                        converged = true;
                        break;
                    }
                    Ok(Step::RePass) => {}
                    Ok(Step::GrowAndRetry) => {
                        grow_needed = true;
                        break;
                    }
                    Ok(Step::RetryAfterResume) => break,
                    Err(e) => {
                        drop(guard);
                        return Err(e.into_string());
                    }
                }
            }
            if converged {
                match contexts_clear(&guard, ranges) {
                    Ok(true) => {
                        let out = f();
                        let skipped = guard.skipped_tids.len();
                        drop(guard);
                        if skipped > 0 {
                            logger::warn(&format!(
                                "Skipped {skipped} protected thread(s) with OpenThread ERROR_ACCESS_DENIED during hook quiesce"
                            ));
                        }
                        return Ok(out);
                    }
                    Ok(false) => {}
                    Err(e) => {
                        drop(guard);
                        return Err(e.into_string());
                    }
                }
            }
            drop(guard);
            if grow_needed {
                cap = cap.saturating_mul(2);
            } else {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
        Err(format!(
            "failed to quiesce sibling threads to fixed point outside patch ranges after {MAX_ATTEMPTS} attempts"
        ))
    }

    pub fn with_quiesced_threads<T, F: FnMut() -> T>(
        ranges: &[(usize, usize)],
        f: F,
    ) -> Result<T, String> {
        with_quiesced_threads_with_cap(ranges, INITIAL_THREAD_CAP, f)
    }
}

#[cfg(windows)]
pub use quiesce::with_quiesced_threads;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protect_flags_and_range_bounds_match_win32_contract() {
        for p in [
            page::READONLY,
            page::READWRITE,
            page::WRITECOPY,
            page::EXECUTE_READ,
            page::EXECUTE_READWRITE,
            page::EXECUTE_WRITECOPY,
        ] {
            assert!(is_protect_accessible(p, MemAccess::Read));
            assert!(!is_protect_accessible(p | page::GUARD, MemAccess::Read));
            assert!(!is_protect_accessible(p | page::NOACCESS, MemAccess::Read));
        }
        assert!(!is_protect_accessible(page::EXECUTE, MemAccess::Read));
        assert!(!is_protect_accessible(page::READONLY, MemAccess::Write));
        assert!(is_protect_accessible(page::WRITECOPY, MemAccess::Write));
        assert!(is_protect_accessible(
            page::EXECUTE_WRITECOPY,
            MemAccess::Write
        ));
        assert!(!is_protect_accessible(page::READWRITE, MemAccess::Exec));
        assert!(is_protect_accessible(page::EXECUTE, MemAccess::Exec));
        assert!(!is_protect_accessible(
            page::EXECUTE_READ | page::GUARD,
            MemAccess::Exec
        ));

        assert!(!is_range_readable(0, 8));
        assert!(!is_range_writable(MIN_VALID_USER_ADDR - 1, 8));
        assert!(!is_range_readable(MIN_VALID_USER_ADDR, 0));
        assert!(!is_range_readable(usize::MAX - 4, 8));
    }

    #[test]
    fn read_pe_identity_parses_synthetic_pe32_plus_and_rejects_overflow_ce5() {
        let mut pe = vec![0u8; 0x1000];
        pe[0..2].copy_from_slice(&0x5A4Du16.to_le_bytes());
        pe[0x3C..0x40].copy_from_slice(&0x100u32.to_le_bytes());
        pe[0x100..0x104].copy_from_slice(&0x0000_4550u32.to_le_bytes());
        pe[0x108..0x10C].copy_from_slice(&0x6B13_2166u32.to_le_bytes());
        pe[0x118..0x11A].copy_from_slice(&0x020Bu16.to_le_bytes());
        pe[0x150..0x154].copy_from_slice(&0x17FC_C000u32.to_le_bytes());

        let id = read_pe_identity(pe.as_ptr() as usize).expect("valid synthetic PE32+");
        assert_eq!(id.time_date_stamp, 0x6B13_2166);
        assert_eq!(id.size_of_image, 0x17FC_C000);

        pe[0x3C..0x40].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(read_pe_identity(pe.as_ptr() as usize).is_none());
        assert!(read_pe_identity(usize::MAX - 0x20).is_none());
    }

    #[cfg(windows)]
    #[test]
    fn win64_structs_match_abi_and_validate_heap() {
        assert_eq!(std::mem::size_of::<ffi::MemoryBasicInformation>(), 48);
        assert_eq!(std::mem::size_of::<ffi::ThreadEntry32>(), 28);
        assert_eq!(std::mem::size_of::<ffi::ContextAmd64>(), 0x4D0);
        assert_eq!(std::mem::align_of::<ffi::ContextAmd64>(), 16);
        assert_eq!(std::mem::offset_of!(ffi::ContextAmd64, context_flags), 0x30);
        assert_eq!(std::mem::offset_of!(ffi::ContextAmd64, rip), 0xF8);

        let buf = Box::new([42u8; 64]);
        assert!(is_range_readable(buf.as_ptr() as usize, 64));
        assert!(is_range_writable(buf.as_ptr() as usize, 64));
        assert!(!is_range_executable(buf.as_ptr() as usize, 64));
    }

    #[cfg(windows)]
    #[test]
    fn quiesced_threads_reaches_fixed_point_grows_capacity_safely_and_resumes_cleanly_f03() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

        let stop = Arc::new(AtomicBool::new(false));
        let ready = Arc::new(AtomicU64::new(0));
        let mut handles = Vec::new();
        for _ in 0..20 {
            let (stop_bg, ready_bg) = (Arc::clone(&stop), Arc::clone(&ready));
            handles.push(std::thread::spawn(move || {
                ready_bg.fetch_add(1, Ordering::Relaxed);
                while !stop_bg.load(Ordering::Relaxed) {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
            }));
        }
        while ready.load(Ordering::Relaxed) < 20 {
            std::thread::yield_now();
        }

        let dummy_page = alloc_rw_page(4096).expect("alloc dummy page");
        // Start with initial_cap=16 < 20 threads to exercise resume-then-double growth (`F-03`)!
        let res =
            quiesce::with_quiesced_threads_with_cap(&[(dummy_page as usize, 19)], 16, || 0x1337u32)
                .expect("quiesce should grow capacity after resume and reach fixed point");
        assert_eq!(res, 0x1337u32);

        // Also verify default entry point succeeds cleanly.
        let res2 = with_quiesced_threads(&[(dummy_page as usize, 19)], || 0xBEEFu32)
            .expect("default quiesce must succeed");
        assert_eq!(res2, 0xBEEFu32);

        stop.store(true, Ordering::Relaxed);
        for h in handles {
            h.join().expect("sibling thread must join cleanly");
        }
        unsafe { free_page(dummy_page) };
    }
}
