//! Zero-dependency Windows memory safety guards (`VirtualQuery`), PE validation, and module lookup.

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

    #[link(name = "kernel32")]
    unsafe extern "system" {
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
        pub fn GetModuleHandleW(lp_module_name: *const u16) -> *mut c_void;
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

/// Checks that `[addr, addr + len)` is committed executable memory (`PAGE_EXECUTE*`).
pub fn is_range_executable(addr: usize, len: usize) -> bool {
    if addr < 0x10000 || len == 0 {
        return false;
    }
    #[cfg(windows)]
    {
        let mut mbi: ffi::MemoryBasicInformation = unsafe { std::mem::zeroed() };
        let ret = unsafe {
            ffi::VirtualQuery(
                addr as *const _,
                &mut mbi,
                std::mem::size_of::<ffi::MemoryBasicInformation>(),
            )
        };
        if ret == 0 || mbi.state != ffi::MEM_COMMIT {
            return false;
        }
        let base = mbi.protect & 0xFF;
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

/// Writes `bytes` into an executable code address using `VirtualProtect` (`RWX` -> write -> restore + icache flush).
#[cfg(windows)]
pub unsafe fn patch_code_bytes(addr: usize, bytes: &[u8]) -> Result<(), String> {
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
        return Err(format!("VirtualProtect(RWX) failed at {addr:#x}"));
    }
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), addr as *mut u8, bytes.len());
    }
    let mut dummy = 0u32;
    let _ = unsafe { ffi::VirtualProtect(addr as *const _, bytes.len(), old_protect, &mut dummy) };
    unsafe {
        let _ = ffi::FlushInstructionCache(ffi::GetCurrentProcess(), addr as *const _, bytes.len());
    }
    Ok(())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn mbi_struct_matches_win64_48_bytes_and_validates_heap() {
        assert_eq!(std::mem::size_of::<ffi::MemoryBasicInformation>(), 48);
        let buf = vec![42u8; 64];
        assert!(is_range_readable(buf.as_ptr() as usize, 64));
        assert!(is_range_writable(buf.as_ptr() as usize, 64));
        assert!(!is_range_readable(0, 8));
        assert!(!is_range_writable(0x100, 8));
    }
}
