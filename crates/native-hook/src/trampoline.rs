//! Safe 19-byte x86-64 absolute indirect jump trampoline (`FF 25 00 00 00 00 <u64> + 5× NOP`).
//!
//! Across all verified FM27 `27.2.0` [`crate::profiles::BuildProfile`] targets (Steam and
//! Xbox Game Pass), both the RCA solver and allocator wrapper begin with a 19-byte
//! RIP-independent `8× push` + `sub rsp, imm32` prologue (checked per-profile), allowing
//! zero-relocation detours anywhere in the 64-bit address space without ±2 GiB near-allocation
//! failure risks.
//!
//! Two-phase installation (`prepare` -> publish runtime -> `activate_all_quiesced`) guarantees:
//! 1. `RUNTIME` is fully initialized BEFORE any live instruction byte is overwritten (`B1`).
//! 2. All sibling threads are suspended with `Rip` verified outside `[target..target+19)`,
//!    tail bytes `[2..19]` are written before head `[0..2]`, and rollback occurs inside the same
//!    quiesced window without freeing trampoline pages (`B2`).

use crate::win32;

pub const PATCH_LEN: usize = 19;
const ABS_JMP_LEN: usize = 14;
const TRAMPOLINE_LEN: usize = PATCH_LEN + ABS_JMP_LEN; // 33 bytes

/// Encodes `jmp qword ptr [rip + 0]; dq target` (14 bytes).
#[inline]
pub fn encode_abs_jmp(target: usize) -> [u8; ABS_JMP_LEN] {
    let mut buf = [0u8; ABS_JMP_LEN];
    buf[0] = 0xFF;
    buf[1] = 0x25;
    // disp32 = 0 (buf[2..6] already 0)
    buf[6..14].copy_from_slice(&(target as u64).to_le_bytes());
    buf
}

/// Encodes the 19-byte entry patch (`14B abs jmp` + `5× 0x90 NOP`).
#[inline]
pub fn encode_entry_patch(detour: usize) -> [u8; PATCH_LEN] {
    let mut patch = [0x90u8; PATCH_LEN];
    patch[..ABS_JMP_LEN].copy_from_slice(&encode_abs_jmp(detour));
    patch
}

/// Prepared or active 19-byte x64 inline detour with executable trampoline to call the original function.
pub struct Trampoline19 {
    target_addr: usize,
    trampoline_ptr: *mut u8,
    original_bytes: [u8; PATCH_LEN],
    entry_patch: [u8; PATCH_LEN],
    installed: bool,
}

unsafe impl Send for Trampoline19 {}
unsafe impl Sync for Trampoline19 {}

impl Trampoline19 {
    /// Phase 1: Verifies committed executable memory & exact 19-byte prologue, allocates & populates
    /// the 33-byte `PAGE_EXECUTE_READ` trampoline page, and computes `entry_patch` WITHOUT writing
    /// any byte to `target_addr`.
    ///
    /// # Safety
    /// `target_addr` must point to the start of a valid x64 function whose first 19 bytes are
    /// RIP-independent instructions matching `expected_prologue` (if `Some`), and `detour_addr`
    /// must be an ABI-compatible detour function.
    #[cfg(windows)]
    pub unsafe fn prepare(
        target_addr: usize,
        detour_addr: usize,
        expected_prologue: Option<&[u8; PATCH_LEN]>,
    ) -> Result<Self, String> {
        if !win32::is_range_readable(target_addr, PATCH_LEN)
            || !win32::is_range_executable(target_addr, PATCH_LEN)
        {
            return Err(format!(
                "target {target_addr:#x} is not committed executable memory"
            ));
        }

        let mut original_bytes = [0u8; PATCH_LEN];
        unsafe {
            std::ptr::copy_nonoverlapping(
                target_addr as *const u8,
                original_bytes.as_mut_ptr(),
                PATCH_LEN,
            );
        }

        if let Some(expected) = expected_prologue
            && &original_bytes != expected
        {
            return Err(format!(
                "prologue mismatch at {target_addr:#x}: found {:02x?}, expected {:02x?}",
                original_bytes, expected
            ));
        }

        let tramp_ptr = win32::alloc_rw_page(4096)
            .ok_or_else(|| format!("VirtualAlloc failed for trampoline at {target_addr:#x}"))?;

        let resume_addr = target_addr + PATCH_LEN;
        let back_jmp = encode_abs_jmp(resume_addr);
        unsafe {
            std::ptr::copy_nonoverlapping(original_bytes.as_ptr(), tramp_ptr, PATCH_LEN);
            std::ptr::copy_nonoverlapping(back_jmp.as_ptr(), tramp_ptr.add(PATCH_LEN), ABS_JMP_LEN);
            if !win32::make_page_rx(tramp_ptr, TRAMPOLINE_LEN) {
                win32::free_page(tramp_ptr);
                return Err(format!(
                    "VirtualProtect(RX) failed for trampoline at {target_addr:#x}"
                ));
            }
        }

        let entry_patch = encode_entry_patch(detour_addr);
        Ok(Self {
            target_addr,
            trampoline_ptr: tramp_ptr,
            original_bytes,
            entry_patch,
            installed: false,
        })
    }

    /// Frees an unarmed trampoline page whose `target_addr` was never patched into live code.
    #[cfg(windows)]
    pub unsafe fn discard_unarmed(mut self) {
        if !self.installed && !self.trampoline_ptr.is_null() {
            unsafe { win32::free_page(self.trampoline_ptr) };
            self.trampoline_ptr = std::ptr::null_mut();
        }
    }

    /// Phase 2: Activates all prepared trampolines atomically inside ONE thread-quiesced window
    /// (all sibling threads suspended with `Rip` verified outside `[target..target+19)`).
    ///
    /// If any patch fails, all earlier patches in the batch are restored while sibling threads
    /// remain suspended, and trampoline pages are intentionally retained (never `VirtualFree`d).
    #[cfg(windows)]
    pub unsafe fn activate_all_quiesced(tramps: &mut [&mut Trampoline19]) -> Result<(), String> {
        let ranges: Vec<(usize, usize)> =
            tramps.iter().map(|t| (t.target_addr, PATCH_LEN)).collect();

        let batch_res =
            win32::with_quiesced_threads(&ranges, || -> Result<(), (usize, usize, u32)> {
                for i in 0..tramps.len() {
                    if tramps[i].installed {
                        continue;
                    }
                    match unsafe {
                        win32::patch_code_bytes_no_alloc(
                            tramps[i].target_addr,
                            &tramps[i].entry_patch,
                        )
                    } {
                        Ok(()) => {
                            tramps[i].installed = true;
                        }
                        Err(win32_err) => {
                            // Roll back already-patched targets while threads remain suspended;
                            // deliberately do NOT call VirtualFree on live trampoline pages.
                            for j in (0..i).rev() {
                                if tramps[j].installed {
                                    let _ = unsafe {
                                        win32::patch_code_bytes_no_alloc(
                                            tramps[j].target_addr,
                                            &tramps[j].original_bytes,
                                        )
                                    };
                                    tramps[j].installed = false;
                                }
                            }
                            return Err((i, tramps[i].target_addr, win32_err));
                        }
                    }
                }
                Ok(())
            })?;

        batch_res.map_err(|(idx, addr, err)| {
            format!(
                "VirtualProtect(RWX) failed activating hook #{idx} at {addr:#x} (win32 err={err})"
            )
        })
    }

    #[inline]
    pub fn trampoline_addr(&self) -> usize {
        self.trampoline_ptr as usize
    }

    /// Restores the original 19 prologue bytes and frees the trampoline page.
    /// Strictly test-only: in-game hooks stay installed for process lifetime and rollback never frees.
    #[cfg(all(test, windows))]
    pub unsafe fn uninstall_for_test(&mut self) -> Result<(), String> {
        if !self.installed {
            return Ok(());
        }
        let ranges = [(self.target_addr, PATCH_LEN)];
        let res = win32::with_quiesced_threads(&ranges, || unsafe {
            win32::patch_code_bytes_no_alloc(self.target_addr, &self.original_bytes)
        })?;
        res.map_err(|e| {
            format!(
                "VirtualProtect(RWX) failed restoring {:#x} (err={e})",
                self.target_addr
            )
        })?;
        self.installed = false;
        unsafe { win32::free_page(self.trampoline_ptr) };
        self.trampoline_ptr = std::ptr::null_mut();
        Ok(())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static ORIG_TRAMP: AtomicUsize = AtomicUsize::new(0);
    static INTERCEPT_COUNT: AtomicUsize = AtomicUsize::new(0);

    type FiveArgFn = extern "C" fn(u64, u64, u64, u64, u64) -> u64;

    extern "C" fn test_detour(a: u64, b: u64, c: u64, d: u64, e: u64) -> u64 {
        INTERCEPT_COUNT.fetch_add(1, Ordering::Relaxed);
        let orig: FiveArgFn = unsafe { std::mem::transmute(ORIG_TRAMP.load(Ordering::Acquire)) };
        orig(a, b, c + 10, d, e)
    }

    #[test]
    fn prepare_publish_activate_intercepts_five_args_and_restores_cleanly() {
        // Synthetic x64 function with an exact 19-byte RIP-independent prologue matching 0x17BC2D0:
        let expected_prologue: [u8; PATCH_LEN] = [
            0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81,
            0xEC, 0xA8, 0x01, 0x00, 0x00,
        ];
        let body: &[u8] = &[
            0x48, 0x89, 0xC8, // mov rax, rcx
            0x48, 0x01, 0xD0, // add rax, rdx
            0x4C, 0x01, 0xC0, // add rax, r8
            0x4C, 0x01, 0xC8, // add rax, r9
            0x48, 0x03, 0x84, 0x24, 0x10, 0x02, 0x00, 0x00, // add rax, [rsp+0x210]
            0x48, 0x81, 0xC4, 0xA8, 0x01, 0x00, 0x00, // add rsp, 0x1A8
            0x5B, 0x5D, 0x5F, 0x5E, 0x41, 0x5C, 0x41, 0x5D, 0x41, 0x5E, 0x41, 0x5F, 0xC3,
        ];

        let page = win32::alloc_rw_page(4096).expect("alloc test code page");
        unsafe {
            std::ptr::copy_nonoverlapping(expected_prologue.as_ptr(), page, PATCH_LEN);
            std::ptr::copy_nonoverlapping(body.as_ptr(), page.add(PATCH_LEN), body.len());
            assert!(win32::make_page_rx(page, PATCH_LEN + body.len()));
        }

        let target_fn: FiveArgFn = unsafe { std::mem::transmute(page) };
        assert_eq!(target_fn(1, 2, 3, 4, 5), 15);

        // Wrong prologue must be rejected cleanly during prepare
        let bad_expected = [0x90u8; PATCH_LEN];
        assert!(
            unsafe {
                Trampoline19::prepare(
                    page as usize,
                    test_detour as *const () as usize,
                    Some(&bad_expected),
                )
            }
            .is_err()
        );

        // Phase 1: Prepare leaves target_fn completely untouched!
        let mut tramp = unsafe {
            Trampoline19::prepare(
                page as usize,
                test_detour as *const () as usize,
                Some(&expected_prologue),
            )
            .expect("trampoline prepare must succeed")
        };
        assert_eq!(target_fn(1, 2, 3, 4, 5), 15);

        // Publish trampoline pointer BEFORE activation (eliminates B1 hook-before-publish race!)
        ORIG_TRAMP.store(tramp.trampoline_addr(), Ordering::Release);
        INTERCEPT_COUNT.store(0, Ordering::Relaxed);

        // Phase 2: Quiesced activation -> detour adds +10 to arg3 -> sum becomes 25!
        unsafe {
            Trampoline19::activate_all_quiesced(&mut [&mut tramp])
                .expect("quiesced activation must succeed");
        }
        assert_eq!(target_fn(1, 2, 3, 4, 5), 25);
        assert_eq!(INTERCEPT_COUNT.load(Ordering::Relaxed), 1);

        // Uninstall restores exact original behavior (15)
        unsafe {
            tramp.uninstall_for_test().expect("uninstall must succeed");
        }
        assert_eq!(target_fn(1, 2, 3, 4, 5), 15);
        assert_eq!(INTERCEPT_COUNT.load(Ordering::Relaxed), 1);

        unsafe { win32::free_page(page) };
    }
}
