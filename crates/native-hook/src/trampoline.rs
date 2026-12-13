//! Safe 19-byte x86-64 absolute indirect jump trampoline (`FF 25 00 00 00 00 <u64> + 5× NOP`).
//!
//! Across all verified FM27 `27.2.0` [`fm27_foot_ca_core::profiles::BuildProfile`] targets (Steam
//! and Xbox Game Pass), both the RCA solver and allocator wrapper begin with a 19-byte
//! RIP-independent `8× push` + `sub rsp, imm32` prologue, allowing zero-relocation detours
//! anywhere in the 64-bit address space without ±2 GiB near-allocation risks.
//!
//! Compile-time typestate ([`PreparedTrampoline`] -> [`ArmedTrampoline`]) enforces `B1`/`B2`:
//! 1. `PreparedTrampoline::prepare` validates executable code & allocates an RX trampoline page
//!    without modifying target code; dropping an unarmed `PreparedTrampoline` frees its page.
//! 2. `PreparedTrampoline::activate_all_quiesced` consumes `[PreparedTrampoline; N]` by value
//!    inside ONE fixed-point thread-quiesced window (`CE-2`), returning `[ArmedTrampoline; N]`.
//!    Double-arming is impossible at compile time, and rollback restores patched bytes inside the
//!    same quiesced window WITHOUT calling `VirtualFree` on trampoline pages (`B2`).

use fm27_foot_ca_core::profiles::TRAMPOLINE_PROLOGUE_LEN;

#[cfg(windows)]
use crate::win32;

#[cfg_attr(not(windows), allow(dead_code))]
const ABS_JMP_LEN: usize = 14;
#[cfg(windows)]
const TRAMPOLINE_LEN: usize = TRAMPOLINE_PROLOGUE_LEN + ABS_JMP_LEN; // 33 bytes
#[cfg(windows)]
const TRAMPOLINE_PAGE_SIZE: usize = 4096;

/// Encodes `jmp qword ptr [rip + 0]; dq target` (14 bytes).
#[inline]
#[cfg_attr(not(windows), allow(dead_code))]
pub fn encode_abs_jmp(target: usize) -> [u8; ABS_JMP_LEN] {
    let mut buf = [0u8; ABS_JMP_LEN];
    buf[0] = 0xFF;
    buf[1] = 0x25;
    buf[6..14].copy_from_slice(&(target as u64).to_le_bytes());
    buf
}

/// Encodes the 19-byte entry patch (`14B abs jmp` + `5× 0x90 NOP`).
#[inline]
#[cfg_attr(not(windows), allow(dead_code))]
pub fn encode_entry_patch(detour: usize) -> [u8; TRAMPOLINE_PROLOGUE_LEN] {
    let mut patch = [0x90u8; TRAMPOLINE_PROLOGUE_LEN];
    patch[..ABS_JMP_LEN].copy_from_slice(&encode_abs_jmp(detour));
    patch
}

#[cfg(windows)]
struct TrampolineCore {
    target_addr: usize,
    trampoline_ptr: *mut u8,
    original_bytes: [u8; TRAMPOLINE_PROLOGUE_LEN],
    entry_patch: [u8; TRAMPOLINE_PROLOGUE_LEN],
}

/// Phase-1 typestate: verified executable prologue + RX trampoline page, NOT yet patched live.
///
/// Dropping a `PreparedTrampoline` before activation automatically frees its unused RX page.
#[cfg(windows)]
pub struct PreparedTrampoline {
    core: TrampolineCore,
}

#[cfg(windows)]
unsafe impl Send for PreparedTrampoline {}
#[cfg(windows)]
unsafe impl Sync for PreparedTrampoline {}

/// Phase-2 typestate: armed 19-byte inline detour live in target code.
///
/// Intentionally has NO `Drop` freeing `trampoline_ptr` (`B2`: live trampoline pages stay mapped
/// for process lifetime; rollback never frees executable trampoline pages).
#[cfg(windows)]
pub struct ArmedTrampoline {
    #[cfg(test)]
    core: TrampolineCore,
}

#[cfg(windows)]
unsafe impl Send for ArmedTrampoline {}
#[cfg(windows)]
unsafe impl Sync for ArmedTrampoline {}

#[cfg(windows)]
impl Drop for PreparedTrampoline {
    fn drop(&mut self) {
        if !self.core.trampoline_ptr.is_null() {
            unsafe { win32::free_page(self.core.trampoline_ptr) };
            self.core.trampoline_ptr = std::ptr::null_mut();
        }
    }
}

#[cfg(windows)]
impl PreparedTrampoline {
    /// Phase 1: Verifies committed executable memory & exact 19-byte prologue, allocates &
    /// populates the 33-byte `PAGE_EXECUTE_READ` trampoline page, and computes `entry_patch`
    /// WITHOUT modifying any byte at `target_addr`.
    ///
    /// # Safety
    /// `target_addr` must point to an x64 function whose first 19 bytes are RIP-independent
    /// instructions matching `expected_prologue` (if `Some`), and `detour_addr` must be an
    /// ABI-compatible detour entry point.
    pub unsafe fn prepare(
        target_addr: usize,
        detour_addr: usize,
        expected_prologue: Option<&[u8; TRAMPOLINE_PROLOGUE_LEN]>,
    ) -> Result<Self, String> {
        if !win32::is_range_readable(target_addr, TRAMPOLINE_PROLOGUE_LEN)
            || !win32::is_range_executable(target_addr, TRAMPOLINE_PROLOGUE_LEN)
        {
            return Err(format!(
                "target {target_addr:#x} is not committed executable memory"
            ));
        }
        let resume_addr = target_addr
            .checked_add(TRAMPOLINE_PROLOGUE_LEN)
            .ok_or_else(|| format!("target address overflow at {target_addr:#x}"))?;

        let mut original_bytes = [0u8; TRAMPOLINE_PROLOGUE_LEN];
        unsafe {
            std::ptr::copy_nonoverlapping(
                target_addr as *const u8,
                original_bytes.as_mut_ptr(),
                TRAMPOLINE_PROLOGUE_LEN,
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

        let tramp_ptr = win32::alloc_rw_page(TRAMPOLINE_PAGE_SIZE)
            .ok_or_else(|| format!("VirtualAlloc failed for trampoline at {target_addr:#x}"))?;
        let back_jmp = encode_abs_jmp(resume_addr);

        unsafe {
            std::ptr::copy_nonoverlapping(
                original_bytes.as_ptr(),
                tramp_ptr,
                TRAMPOLINE_PROLOGUE_LEN,
            );
            std::ptr::copy_nonoverlapping(
                back_jmp.as_ptr(),
                tramp_ptr.add(TRAMPOLINE_PROLOGUE_LEN),
                ABS_JMP_LEN,
            );
            if !win32::make_page_rx(tramp_ptr, TRAMPOLINE_LEN) {
                win32::free_page(tramp_ptr);
                return Err(format!(
                    "VirtualProtect(RX) failed for trampoline at {target_addr:#x}"
                ));
            }
        }

        Ok(Self {
            core: TrampolineCore {
                target_addr,
                trampoline_ptr: tramp_ptr,
                original_bytes,
                entry_patch: encode_entry_patch(detour_addr),
            },
        })
    }

    /// Executable trampoline address used to publish original function pointers before arming (`B1`).
    #[inline]
    pub fn trampoline_addr(&self) -> usize {
        self.core.trampoline_ptr as usize
    }

    /// Transfers ownership of `TrampolineCore` without running `PreparedTrampoline::drop`.
    fn into_core(self) -> TrampolineCore {
        let this = std::mem::ManuallyDrop::new(self);
        unsafe { std::ptr::read(&this.core) }
    }

    /// Phase 2: Consumes `[PreparedTrampoline; N]` and activates every patch atomically inside
    /// ONE fixed-point thread-quiesced window (`B2`, `CE-2`).
    ///
    /// On partial failure, all already-patched entries are restored inside the same quiesced
    /// window and trampoline RX pages are intentionally retained (never `VirtualFree`d).
    pub unsafe fn activate_all_quiesced<const N: usize>(
        prepared: [Self; N],
    ) -> Result<[ArmedTrampoline; N], String> {
        let cores = prepared.map(Self::into_core);
        let ranges: [(usize, usize); N] =
            std::array::from_fn(|i| (cores[i].target_addr, TRAMPOLINE_PROLOGUE_LEN));

        let batch_res =
            win32::with_quiesced_threads(&ranges, || -> Result<(), (usize, usize, u32)> {
                for (i, core) in cores.iter().enumerate() {
                    if let Err(win32_err) = unsafe {
                        win32::patch_code_bytes_no_alloc(core.target_addr, &core.entry_patch)
                    } {
                        for prev in cores[..i].iter().rev() {
                            let _ = unsafe {
                                win32::patch_code_bytes_no_alloc(
                                    prev.target_addr,
                                    &prev.original_bytes,
                                )
                            };
                        }
                        return Err((i, core.target_addr, win32_err));
                    }
                }
                Ok(())
            })?;

        batch_res.map_err(|(idx, addr, err)| {
            format!(
                "VirtualProtect(RWX) failed activating hook #{idx} at {addr:#x} (win32 err={err})"
            )
        })?;

        Ok(cores.map(|core| {
            #[cfg(test)]
            {
                ArmedTrampoline { core }
            }
            #[cfg(not(test))]
            {
                let _ = core;
                ArmedTrampoline {}
            }
        }))
    }
}

#[cfg(all(test, windows))]
impl ArmedTrampoline {
    /// Restores the original 19 prologue bytes and frees the trampoline page (test-only).
    pub unsafe fn uninstall_for_test(self) -> Result<(), String> {
        let ranges = [(self.core.target_addr, TRAMPOLINE_PROLOGUE_LEN)];
        let res = win32::with_quiesced_threads(&ranges, || unsafe {
            win32::patch_code_bytes_no_alloc(self.core.target_addr, &self.core.original_bytes)
        })?;
        res.map_err(|e| {
            format!(
                "VirtualProtect(RWX) failed restoring {:#x} (err={e})",
                self.core.target_addr
            )
        })?;
        unsafe { win32::free_page(self.core.trampoline_ptr) };
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abs_jmp_and_entry_patch_match_x64_encoding() {
        let target = 0x0000_7FF7_1234_5678usize;
        let jmp = encode_abs_jmp(target);
        assert_eq!(&jmp[0..6], &[0xFF, 0x25, 0x00, 0x00, 0x00, 0x00]);
        assert_eq!(&jmp[6..14], &(target as u64).to_le_bytes());

        let patch = encode_entry_patch(target);
        assert_eq!(patch.len(), TRAMPOLINE_PROLOGUE_LEN);
        assert_eq!(&patch[..ABS_JMP_LEN], &jmp);
        assert_eq!(&patch[ABS_JMP_LEN..], &[0x90; 5]);
    }

    #[cfg(windows)]
    #[test]
    fn typestate_prepare_publish_activate_intercepts_five_args_and_restores_cleanly() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        static ORIG_TRAMP: AtomicUsize = AtomicUsize::new(0);
        static INTERCEPT_COUNT: AtomicUsize = AtomicUsize::new(0);

        type FiveArgFn = extern "C" fn(u64, u64, u64, u64, u64) -> u64;

        extern "C" fn test_detour(a: u64, b: u64, c: u64, d: u64, e: u64) -> u64 {
            INTERCEPT_COUNT.fetch_add(1, Ordering::Relaxed);
            let orig: FiveArgFn =
                unsafe { std::mem::transmute(ORIG_TRAMP.load(Ordering::Acquire)) };
            orig(a, b, c + 10, d, e)
        }

        let expected_prologue: [u8; TRAMPOLINE_PROLOGUE_LEN] = [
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
            std::ptr::copy_nonoverlapping(
                expected_prologue.as_ptr(),
                page,
                TRAMPOLINE_PROLOGUE_LEN,
            );
            std::ptr::copy_nonoverlapping(
                body.as_ptr(),
                page.add(TRAMPOLINE_PROLOGUE_LEN),
                body.len(),
            );
            assert!(win32::make_page_rx(
                page,
                TRAMPOLINE_PROLOGUE_LEN + body.len()
            ));
        }

        let target_fn: FiveArgFn = unsafe { std::mem::transmute(page) };
        assert_eq!(target_fn(1, 2, 3, 4, 5), 15);

        let bad_expected = [0x90u8; TRAMPOLINE_PROLOGUE_LEN];
        assert!(
            unsafe {
                PreparedTrampoline::prepare(
                    page as usize,
                    test_detour as *const () as usize,
                    Some(&bad_expected),
                )
            }
            .is_err()
        );

        let prepared = unsafe {
            PreparedTrampoline::prepare(
                page as usize,
                test_detour as *const () as usize,
                Some(&expected_prologue),
            )
            .expect("prepare must succeed")
        };
        assert_eq!(target_fn(1, 2, 3, 4, 5), 15);

        ORIG_TRAMP.store(prepared.trampoline_addr(), Ordering::Release);
        INTERCEPT_COUNT.store(0, Ordering::Relaxed);

        let [armed] = unsafe {
            PreparedTrampoline::activate_all_quiesced([prepared])
                .expect("quiesced activation must succeed")
        };
        assert_eq!(target_fn(1, 2, 3, 4, 5), 25);
        assert_eq!(INTERCEPT_COUNT.load(Ordering::Relaxed), 1);

        unsafe { armed.uninstall_for_test().expect("uninstall must succeed") };
        assert_eq!(target_fn(1, 2, 3, 4, 5), 15);
        assert_eq!(INTERCEPT_COUNT.load(Ordering::Relaxed), 1);

        unsafe { win32::free_page(page) };
    }
}
