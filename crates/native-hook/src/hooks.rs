//! FM27 `27.2.0+2531741` (Steam & Xbox Game Pass) 2-hook native runtime (RCA solver + allocator wrapper).
//!
//! Strictly avoids hooking the inner allocator core (`FUN_1817b6040` / XGP `0x165DC80`), which
//! preserves `fm27-studio`'s `ca_allocator_current` caller guard and `param_8` `asStack_ea`.
//! Implements every converged Round-2 (`R2-01`..`R2-11`), Tri-Review (`B1`..`B3`, `A3`, `A5`),
//! and `/boost` full-call-graph audit invariant across all verified [`BuildProfile`]s:
//! - Strict PE identity gate (`(TimeDateStamp, SizeOfImage)`) + exact per-profile 19B prologue checks.
//! - Publish `RUNTIME` BEFORE activating any live hook patch inside a single thread-quiesced window (`B1`/`B2`).
//! - Capture exact caller return address via Win64 SEH-annotated `global_asm!` thunk on the RCA solver,
//!   passing untouched vanilla real-foot RCA to cross-position ranking & paired injury-delta callers
//!   (`profile.rca_passthrough_ret_rvas`: annual `best_pos`, position retraining, and atomic 3-site injury group).
//! - Never mutates live `param_1` in the RCA solver (always evaluates on `0x50`B stack `shadow_bpd`).
//! - Pre-resolves `best_pos (+0x270)` on untouched real feet via vanilla `orig_rca` before spoofing (`B3`).
//! - Selects virtual feet via exact `dVar90` + boundary dual-shadow check (`|strong - dVar90| <= 5`),
//!   stripping active non-foot temporary modifiers (`player + 0x1B8`) from post-alloc probes (`A3`).
//! - Passes `param_3 = 1` (`step/20 == 0` foot freeze) and forwards `param_4`/`param_5` verbatim.
//! - RAII-guards `player + 0x1B8` (`param_2[0x37]`) temp modifiers against `#39/#40` clobbering.
//! - Copies back ONLY non-foot attribute slots (`15..39` and `41..69`) into live `param_1`.

use std::cell::Cell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};

use fm27_foot_ca_core::math::{
    ATTR_BLOCK_LEN, ATTR_IDX_LEFT_FOOT, ATTR_IDX_RIGHT_FOOT, BPD_ATTRS_OFFSET, BPD_SIZE,
    NATIVE_POS_EVAL_ORDER, compute_dvar90, f2_naive_feet, f2_strong100_feet, select_allocator_feet,
};
use fm27_foot_ca_core::{FootCaConfig, FootCaMode, FootCaScope};

use crate::hot_reload::HotFootCaConfig;
use crate::logger;
#[cfg(all(windows, target_arch = "x86_64"))]
use crate::profiles;
use crate::profiles::BuildProfile;
use crate::scope;
#[cfg(windows)]
use crate::trampoline::Trampoline19;
use crate::win32;

const ACTUAL_PLAYER_TEMP_MODS_OFFSET: usize = 0x1B8; // param_2[0x37] -> std::vector<u16>*
const ACTUAL_PLAYER_STORED_CA_OFFSET: usize = 0x264; // i16
const ACTUAL_PLAYER_BEST_POS_OFFSET: usize = 0x270; // i8 (param_2[0x4e])
const ACTUAL_PLAYER_ATTRS_OFFSET: usize = 0x150; // 69B block inside ACTUAL_PLAYER

pub type RcaSolverFn = extern "C" fn(*const u8, i16, i8, u8) -> u64;
pub type AllocWrapperFn = extern "C" fn(*mut u8, *mut u8, u8, u8, *const u8);

struct HookRuntime {
    module_base: usize,
    profile: &'static BuildProfile,
    config: HotFootCaConfig,
    orig_rca_addr: AtomicUsize,
    orig_alloc_addr: AtomicUsize,
}

static RUNTIME: OnceLock<HookRuntime> = OnceLock::new();
static RCA_HITS: AtomicU64 = AtomicU64::new(0);
static ALLOC_HITS: AtomicU64 = AtomicU64::new(0);
static LAST_MODE_CODE: AtomicU32 = AtomicU32::new(0);

thread_local! {
    /// Prevents recursion when our hooks invoke the original RCA solver or allocator wrapper.
    static IN_RCA_DETOUR: Cell<bool> = const { Cell::new(false) };
    /// True while inside the original allocator wrapper running on an already-spoofed `shadow_bpd`.
    static IN_ALLOC_DETOUR: Cell<bool> = const { Cell::new(false) };
}

struct BoolResetGuard<'a>(&'a Cell<bool>);
impl Drop for BoolResetGuard<'_> {
    fn drop(&mut self) {
        self.0.set(false);
    }
}

/// Returns `true` iff `caller_ret_addr` belongs to a verified `game_plugin.dll` call site in
/// `profile` that requires untouched vanilla real-foot RCA (`best_pos` ranking, position
/// retraining, or the atomic 3-site severe-injury `RCA_after - RCA_before` group).
#[inline]
pub fn should_passthrough_rca_caller(
    profile: &BuildProfile,
    module_base: usize,
    caller_ret_addr: usize,
) -> bool {
    let Some(rva) = caller_ret_addr.checked_sub(module_base) else {
        return false;
    };
    profile.rca_passthrough_ret_rvas.contains(&rva)
}

// Win64 SEH-annotated entry thunk for the RCA solver (`profile.rva_rca_solver`).
//
// Because `Trampoline19` tail-jumps (`FF 25`) directly here without modifying `RSP`,
// `[rsp]` on entry is the exact caller return address inside `game_plugin.dll`.
// This thunk preserves `RCX/RDX/R8/R9`, allocates a 16-byte-aligned 40-byte Win64 frame
// (`32B` shadow space + `8B` 5th arg), forwards `[rsp + 0x28]` as `caller_ret_addr`, and
// registers valid `.pdata`/`.xdata` unwind metadata via `.seh_*` directives.
#[cfg(all(windows, target_arch = "x86_64"))]
std::arch::global_asm!(
    ".text",
    ".p2align 4",
    ".globl fm27_foot_ca_rca_entry",
    ".seh_proc fm27_foot_ca_rca_entry",
    "fm27_foot_ca_rca_entry:",
    "sub rsp, 0x28",
    ".seh_stackalloc 0x28",
    ".seh_endprologue",
    "mov rax, qword ptr [rsp + 0x28]",
    "mov qword ptr [rsp + 0x20], rax",
    "call {impl_fn}",
    "add rsp, 0x28",
    "ret",
    ".seh_endproc",
    impl_fn = sym detour_rca_solver_impl,
);

#[cfg(all(windows, target_arch = "x86_64"))]
unsafe extern "C" {
    fn fm27_foot_ca_rca_entry(param_1: *const u8, param_2: i16, param_3: i8, param_4: u8) -> u64;
}

/// RAII guard that snapshots `player + 0x1B8` (`param_2[0x37]` temp attribute modifier vector),
/// zeros any modifier targeting slots `#39/#40` so virtual feet are never distorted or clobbered
/// (`decomp_0x1817bc2d0.c:136, 251`), strips active non-foot modifiers for boundary RCA probes (`A3`),
/// and allows clean rollback between dual-shadow trials.
struct TempModFootGuard {
    data_ptr: *mut u16,
    entry_count: usize,
    saved_foot_entries: Vec<(usize, u16)>,
    full_snapshot: Option<Vec<u16>>,
}

impl TempModFootGuard {
    unsafe fn acquire(player_ptr: *mut u8, snapshot_all: bool) -> Self {
        let mut guard = Self {
            data_ptr: std::ptr::null_mut(),
            entry_count: 0,
            saved_foot_entries: Vec::new(),
            full_snapshot: None,
        };
        let vec_ptr_addr = (player_ptr as usize).saturating_add(ACTUAL_PLAYER_TEMP_MODS_OFFSET);
        if !win32::is_range_readable(vec_ptr_addr, 8) {
            return guard;
        }
        let vec_hdr = unsafe { std::ptr::read_unaligned(vec_ptr_addr as *const usize) };
        if vec_hdr < 0x10000 || !win32::is_range_readable(vec_hdr, 16) {
            return guard;
        }
        let begin = unsafe { std::ptr::read_unaligned(vec_hdr as *const usize) };
        let end = unsafe { std::ptr::read_unaligned((vec_hdr + 8) as *const usize) };
        if begin < 0x10000 || end <= begin {
            return guard;
        }
        let byte_len = end - begin;
        if (byte_len & 1) != 0 || byte_len > 256 || !win32::is_range_writable(begin, byte_len) {
            return guard;
        }
        let count = byte_len / 2;
        let ptr = begin as *mut u16;
        guard.data_ptr = ptr;
        guard.entry_count = count;

        if snapshot_all {
            let mut full = Vec::with_capacity(count);
            for i in 0..count {
                full.push(unsafe { std::ptr::read_unaligned(ptr.add(i)) });
            }
            guard.full_snapshot = Some(full);
        }

        for i in 0..count {
            let entry = unsafe { std::ptr::read_unaligned(ptr.add(i)) };
            let attr_idx = (entry & 0xFF) as usize;
            if (attr_idx == ATTR_IDX_LEFT_FOOT || attr_idx == ATTR_IDX_RIGHT_FOOT) && entry > 0xFF {
                guard.saved_foot_entries.push((i, entry));
                // Keep low byte (attr idx), zero signed delta high byte so bc2d0 skips `0xFF < uVar4`!
                unsafe { std::ptr::write_unaligned(ptr.add(i), attr_idx as u16) };
            }
        }

        guard
    }

    /// Subtracts the currently active non-foot temporary modifiers (`player + 0x1B8`, post-alloc
    /// including any clamped negative deltas written back at `decomp_0x1817bc2d0.c:251`) from a
    /// boundary probe copy so `eval_cliff_safe_rca` scores true base allocated attributes (`A3`).
    unsafe fn strip_current_non_foot_mods(&self, bpd: &mut [u8; BPD_SIZE]) {
        if self.data_ptr.is_null() || self.entry_count == 0 {
            return;
        }
        let mut seen = [false; ATTR_BLOCK_LEN];
        for i in 0..self.entry_count {
            let entry = unsafe { std::ptr::read_unaligned(self.data_ptr.add(i)) };
            let attr_idx = (entry & 0xFF) as usize;
            if attr_idx < 15
                || attr_idx >= ATTR_BLOCK_LEN
                || attr_idx == ATTR_IDX_LEFT_FOOT
                || attr_idx == ATTR_IDX_RIGHT_FOOT
                || seen[attr_idx]
            {
                continue;
            }
            // Match `decomp_0x1817bc2d0.c:231-241`: first entry for each slot wins.
            seen[attr_idx] = true;
            if entry > 0xFF {
                let delta = ((entry >> 8) as u8 as i8) as i32;
                let cur = (bpd[BPD_ATTRS_OFFSET + attr_idx] as i8) as i32;
                bpd[BPD_ATTRS_OFFSET + attr_idx] = (cur - delta).clamp(1, 100) as i8 as u8;
            }
        }
    }

    /// Restores full vector state before running a second dual-shadow trial, re-zeroing foot deltas.
    unsafe fn restore_for_retry(&self) {
        if self.data_ptr.is_null() {
            return;
        }
        if let Some(ref full) = self.full_snapshot {
            for (i, &val) in full.iter().enumerate() {
                unsafe { std::ptr::write_unaligned(self.data_ptr.add(i), val) };
            }
            for &(i, orig) in &self.saved_foot_entries {
                unsafe { std::ptr::write_unaligned(self.data_ptr.add(i), orig & 0xFF) };
            }
        }
    }

    /// Captures current non-foot modifier mutations from the winning trial so we can re-apply them if needed.
    unsafe fn capture_current(&self) -> Option<Vec<u16>> {
        if self.data_ptr.is_null() {
            return None;
        }
        let full = self.full_snapshot.as_ref()?;
        let mut cur = Vec::with_capacity(full.len());
        for i in 0..full.len() {
            cur.push(unsafe { std::ptr::read_unaligned(self.data_ptr.add(i)) });
        }
        Some(cur)
    }

    unsafe fn write_all(&self, vals: &[u16]) {
        if self.data_ptr.is_null() {
            return;
        }
        for (i, &v) in vals.iter().enumerate() {
            unsafe { std::ptr::write_unaligned(self.data_ptr.add(i), v) };
        }
    }
}

impl Drop for TempModFootGuard {
    fn drop(&mut self) {
        if self.data_ptr.is_null() {
            return;
        }
        for &(i, orig) in &self.saved_foot_entries {
            unsafe { std::ptr::write_unaligned(self.data_ptr.add(i), orig) };
        }
    }
}

#[inline]
pub fn rca_hits() -> u64 {
    RCA_HITS.load(Ordering::Relaxed)
}

#[inline]
pub fn alloc_hits() -> u64 {
    ALLOC_HITS.load(Ordering::Relaxed)
}

#[inline]
pub fn active_mode_code() -> u32 {
    LAST_MODE_CODE.load(Ordering::Relaxed)
}

/// Validates PE identity, prepares both trampolines, publishes `RUNTIME` BEFORE touching any live
/// instruction byte (`B1`), and activates both patches in one thread-quiesced window (`B2`).
#[cfg(all(windows, target_arch = "x86_64"))]
pub fn install_hooks(module_base: usize, config: HotFootCaConfig) -> Result<(), String> {
    let pe = win32::read_pe_identity(module_base)
        .ok_or_else(|| format!("failed to read PE header at {module_base:#x}"))?;

    let Some(profile) = profiles::find_build_profile(pe.time_date_stamp, pe.size_of_image) else {
        return Err(format!(
            "unsupported game_plugin.dll build (TS={:#x} SOI={:#x}; supported: {}) — refusing to patch safely",
            pe.time_date_stamp,
            pe.size_of_image,
            profiles::format_supported_builds()
        ));
    };

    let rca_addr = module_base + profile.rva_rca_solver;
    let alloc_addr = module_base + profile.rva_alloc_wrapper;

    // Phase 1: Prepare both trampolines without modifying any byte of game_plugin.dll.
    let mut rca_tramp = unsafe {
        Trampoline19::prepare(
            rca_addr,
            fm27_foot_ca_rca_entry as *const () as usize,
            Some(&profile.prologue_rca),
        )?
    };

    let mut alloc_tramp = match unsafe {
        Trampoline19::prepare(
            alloc_addr,
            detour_alloc_wrapper as *const () as usize,
            Some(&profile.prologue_alloc),
        )
    } {
        Ok(t) => t,
        Err(e) => {
            unsafe { rca_tramp.discard_unarmed() };
            return Err(e);
        }
    };

    // Publish RUNTIME + trampoline pointers with Release ordering BEFORE patching live code (B1).
    let initial_cfg = config.current(None);
    LAST_MODE_CODE.store(initial_cfg.mode.abi_code(), Ordering::Relaxed);

    let rt = RUNTIME.get_or_init(|| HookRuntime {
        module_base,
        profile,
        config,
        orig_rca_addr: AtomicUsize::new(0),
        orig_alloc_addr: AtomicUsize::new(0),
    });
    rt.orig_rca_addr
        .store(rca_tramp.trampoline_addr(), Ordering::Release);
    rt.orig_alloc_addr
        .store(alloc_tramp.trampoline_addr(), Ordering::Release);

    // Phase 2: Suspend sibling threads, verify Rip outside prologues, patch both tail-then-head (B2).
    unsafe {
        Trampoline19::activate_all_quiesced(&mut [&mut rca_tramp, &mut alloc_tramp])?;
    }

    logger::info(&format!(
        "Installed {} Foot-Free CA v{} hooks on game_plugin.dll @ {module_base:#x}: {:#x} + {:#x} (mode={}, scope={})",
        rt.profile.display_name,
        env!("CARGO_PKG_VERSION"),
        rt.profile.rva_rca_solver,
        rt.profile.rva_alloc_wrapper,
        initial_cfg.mode.format_value(),
        initial_cfg.scope.as_str()
    ));
    Ok(())
}

#[inline]
fn orig_rca_fn(rt: &HookRuntime) -> RcaSolverFn {
    unsafe { std::mem::transmute(rt.orig_rca_addr.load(Ordering::Acquire)) }
}

#[inline]
fn orig_alloc_fn(rt: &HookRuntime) -> AllocWrapperFn {
    unsafe { std::mem::transmute(rt.orig_alloc_addr.load(Ordering::Acquire)) }
}

/// Evaluates scalar `F2-CliffSafe(f_ref) = min(R_Naive, R_Strong100)` on a stack copy of `bpd`.
fn eval_cliff_safe_rca(
    orig: RcaSolverFn,
    live_bpd: &[u8; BPD_SIZE],
    current_ca: i16,
    target_pos: i8,
    ignore_fam: u8,
    f_ref_raw: i8,
) -> u64 {
    let lf = live_bpd[BPD_ATTRS_OFFSET + ATTR_IDX_LEFT_FOOT] as i8;
    let rf = live_bpd[BPD_ATTRS_OFFSET + ATTR_IDX_RIGHT_FOOT] as i8;

    let (n_lf, n_rf) = f2_naive_feet(lf, rf, f_ref_raw);
    let mut shadow_n = *live_bpd;
    shadow_n[BPD_ATTRS_OFFSET + ATTR_IDX_LEFT_FOOT] = n_lf as u8;
    shadow_n[BPD_ATTRS_OFFSET + ATTR_IDX_RIGHT_FOOT] = n_rf as u8;
    let r_naive = orig(shadow_n.as_ptr(), current_ca, target_pos, ignore_fam);

    // Match native `FUN_1817b14d0` (`0x1817B1683`): only exact `100` ('d') avoids the double-weight cliff.
    if lf.max(rf) == 100 {
        return r_naive;
    }

    let (s_lf, s_rf) = f2_strong100_feet(lf, rf, f_ref_raw);
    if (s_lf, s_rf) == (n_lf, n_rf) {
        return r_naive;
    }
    let mut shadow_s = *live_bpd;
    shadow_s[BPD_ATTRS_OFFSET + ATTR_IDX_LEFT_FOOT] = s_lf as u8;
    shadow_s[BPD_ATTRS_OFFSET + ATTR_IDX_RIGHT_FOOT] = s_rf as u8;
    let r_s100 = orig(shadow_s.as_ptr(), current_ca, target_pos, ignore_fam);

    if (r_s100 as i16) < (r_naive as i16) {
        r_s100
    } else {
        r_naive
    }
}

/// Exact port of `decomp_0x1817bc2d0.c:71-120` to resolve & cache `best_pos (+0x270)` on untouched
/// real feet using vanilla `orig_rca` (`B3`: never rank multi-position players on spoofed feet!).
fn resolve_best_pos_with_solver(
    orig_rca: RcaSolverFn,
    player_ptr: *mut u8,
    stored_ca: i16,
) -> Option<i8> {
    let p_addr = player_ptr as usize;
    if !win32::is_range_writable(p_addr + ACTUAL_PLAYER_BEST_POS_OFFSET, 1)
        || !win32::is_range_readable(p_addr + ACTUAL_PLAYER_ATTRS_OFFSET, 15)
        || !win32::is_range_readable(p_addr + scope::ACTUAL_PLAYER_BPD_OFFSET, BPD_SIZE)
    {
        return None;
    }

    let cached = unsafe { *(player_ptr.add(ACTUAL_PLAYER_BEST_POS_OFFSET) as *const i8) };
    if (0..15).contains(&cached) && cached != 1 {
        let fam =
            unsafe { *(player_ptr.add(ACTUAL_PLAYER_ATTRS_OFFSET + cached as usize) as *const i8) };
        if fam >= 12 {
            return Some(cached);
        }
    }

    let gk_rating = unsafe { *(player_ptr.add(ACTUAL_PLAYER_ATTRS_OFFSET) as *const i8) };
    let resolved = if gk_rating >= 15 {
        0i8
    } else {
        let mut live_bpd = [0u8; BPD_SIZE];
        unsafe {
            std::ptr::copy_nonoverlapping(
                player_ptr.add(scope::ACTUAL_PLAYER_BPD_OFFSET),
                live_bpd.as_mut_ptr(),
                BPD_SIZE,
            );
        }
        let mut best_pos: i8 = -1;
        let mut best_rca: i16 = 0;
        let mut best_fam_fallback: i8 = 1;
        let mut c21: i8 = 1;

        for &pos in &NATIVE_POS_EVAL_ORDER {
            if pos == 1 {
                continue;
            }
            let fam = unsafe {
                *(player_ptr.add(ACTUAL_PLAYER_ATTRS_OFFSET + pos as usize) as *const i8)
            };
            let mut c16 = best_fam_fallback;
            if fam > 11 {
                // Evaluate vanilla real-foot RCA directly (matching decomp_0x1817bc2d0.c:89).
                let r = orig_rca(live_bpd.as_ptr(), stored_ca, pos, 0) as i16;
                if r < best_rca {
                    best_fam_fallback = c21;
                } else {
                    best_pos = pos;
                    best_fam_fallback = fam;
                }
                c21 = best_fam_fallback;
                if best_rca < r {
                    best_rca = r;
                }
                c16 = best_fam_fallback;
            }
            if best_pos == -1 {
                if fam >= best_fam_fallback {
                    c16 = fam;
                    best_pos = pos;
                }
                c21 = c16;
            }
            best_fam_fallback = c16;
        }
        best_pos
    };

    unsafe {
        *(player_ptr.add(ACTUAL_PLAYER_BEST_POS_OFFSET) as *mut i8) = resolved;
    }
    Some(resolved)
}

#[inline]
fn resolve_best_pos_if_needed(rt: &HookRuntime, player_ptr: *mut u8, stored_ca: i16) -> Option<i8> {
    resolve_best_pos_with_solver(orig_rca_fn(rt), player_ptr, stored_ca)
}

#[inline]
fn should_apply_rca_scope(rt: &HookRuntime, cfg: FootCaConfig, bpd_ptr: usize) -> bool {
    match cfg.scope {
        FootCaScope::Global => true,
        FootCaScope::HumanClub => {
            if let Some(root) =
                scope::try_player_root_from_bpd(&rt.profile.scope, rt.module_base, bpd_ptr)
            {
                scope::is_player_in_human_club(&rt.profile.scope, rt.module_base, root)
            } else {
                false
            }
        }
    }
}

/// Hook 1 implementation: Player RCA Fixed-Point Solver (`profile.rva_rca_solver`) with exact `caller_ret_addr`.
#[cfg_attr(not(all(windows, target_arch = "x86_64")), allow(dead_code))]
extern "C" fn detour_rca_solver_impl(
    param_1: *const u8,
    param_2: i16,
    param_3: i8,
    param_4: u8,
    caller_ret_addr: usize,
) -> u64 {
    let Some(rt) = RUNTIME.get() else {
        return 10;
    };
    let orig = orig_rca_fn(rt);

    let bypass = IN_RCA_DETOUR.with(|f| f.get())
        || IN_ALLOC_DETOUR.with(|f| f.get())
        || param_1.is_null()
        || should_passthrough_rca_caller(rt.profile, rt.module_base, caller_ret_addr);
    if bypass {
        return orig(param_1, param_2, param_3, param_4);
    }

    let cfg = rt.config.current(None);
    LAST_MODE_CODE.store(cfg.mode.abi_code(), Ordering::Relaxed);
    if cfg.mode == FootCaMode::Off {
        return orig(param_1, param_2, param_3, param_4);
    }

    let bpd_addr = param_1 as usize;
    if !win32::is_range_readable(bpd_addr, BPD_SIZE) {
        return orig(param_1, param_2, param_3, param_4);
    }
    if !should_apply_rca_scope(rt, cfg, bpd_addr) {
        return orig(param_1, param_2, param_3, param_4);
    }

    let hits = RCA_HITS.fetch_add(1, Ordering::Relaxed) + 1;
    let Some(f_ref_raw) = cfg.mode.f_ref_raw() else {
        // Observe mode: strictly 0 mutations, log periodic telemetry
        if hits == 1 || hits % 5000 == 0 {
            logger::info(&format!(
                "Observe [{:#x}]: rca_hits={hits} scope={} (dry-run, 0 bytes mutated)",
                rt.profile.rva_rca_solver,
                cfg.scope.as_str()
            ));
        }
        return orig(param_1, param_2, param_3, param_4);
    };

    let mut live_bpd = [0u8; BPD_SIZE];
    unsafe {
        std::ptr::copy_nonoverlapping(param_1, live_bpd.as_mut_ptr(), BPD_SIZE);
    }

    IN_RCA_DETOUR.with(|flag| {
        flag.set(true);
        let _guard = BoolResetGuard(flag);
        let rca = eval_cliff_safe_rca(orig, &live_bpd, param_2, param_3, param_4, f_ref_raw);
        if hits == 1 || hits % 25000 == 0 {
            logger::info(&format!(
                "Active [{:#x}]: rca_hits={hits} mode={} scope={} last_rca={}",
                rt.profile.rva_rca_solver,
                cfg.mode.format_value(),
                cfg.scope.as_str(),
                rca as i16
            ));
        }
        rca
    })
}

/// Hook 2: CA-to-Attributes Allocator Wrapper (`profile.rva_alloc_wrapper`).
#[cfg_attr(not(all(windows, target_arch = "x86_64")), allow(dead_code))]
extern "C" fn detour_alloc_wrapper(
    param_1: *mut u8,
    param_2: *mut u8,
    param_3: u8,
    param_4: u8,
    param_5: *const u8,
) {
    let Some(rt) = RUNTIME.get() else {
        return;
    };
    let orig_alloc = orig_alloc_fn(rt);

    if IN_ALLOC_DETOUR.with(|f| f.get()) || param_1.is_null() || param_2.is_null() {
        orig_alloc(param_1, param_2, param_3, param_4, param_5);
        return;
    }

    let cfg = rt.config.current(None);
    LAST_MODE_CODE.store(cfg.mode.abi_code(), Ordering::Relaxed);
    if cfg.mode == FootCaMode::Off {
        orig_alloc(param_1, param_2, param_3, param_4, param_5);
        return;
    }

    let bpd_addr = param_1 as usize;
    let player_addr = param_2 as usize;
    if !win32::is_range_writable(bpd_addr, BPD_SIZE)
        || !win32::is_range_readable(player_addr + ACTUAL_PLAYER_STORED_CA_OFFSET, 2)
        || !win32::is_range_readable(player_addr + ACTUAL_PLAYER_ATTRS_OFFSET, 15)
    {
        orig_alloc(param_1, param_2, param_3, param_4, param_5);
        return;
    }

    if cfg.scope == FootCaScope::HumanClub
        && !scope::is_player_in_human_club(&rt.profile.scope, rt.module_base, player_addr)
    {
        orig_alloc(param_1, param_2, param_3, param_4, param_5);
        return;
    }

    let hits = ALLOC_HITS.fetch_add(1, Ordering::Relaxed) + 1;
    let Some(f_ref_raw) = cfg.mode.f_ref_raw() else {
        if hits == 1 || hits % 1000 == 0 {
            logger::info(&format!(
                "Observe [{:#x}]: alloc_hits={hits} scope={} (dry-run, 0 bytes mutated)",
                rt.profile.rva_alloc_wrapper,
                cfg.scope.as_str()
            ));
        }
        orig_alloc(param_1, param_2, param_3, param_4, param_5);
        return;
    };

    let stored_ca = unsafe {
        std::ptr::read_unaligned(param_2.add(ACTUAL_PLAYER_STORED_CA_OFFSET) as *const i16)
    };

    // 1. Resolve & cache best_pos (+0x270) on untouched real feet via vanilla orig_rca (`B3`).
    let Some(best_pos) = resolve_best_pos_if_needed(rt, param_2, stored_ca) else {
        orig_alloc(param_1, param_2, param_3, param_4, param_5);
        return;
    };

    // 2. Read live BPD and compute exact `dVar90` (`R2-01`).
    let mut live_bpd = [0u8; BPD_SIZE];
    unsafe {
        std::ptr::copy_nonoverlapping(param_1, live_bpd.as_mut_ptr(), BPD_SIZE);
    }
    let mut positions = [0i8; 15];
    for i in 0..15 {
        positions[i] = live_bpd[BPD_ATTRS_OFFSET + i] as i8;
    }
    let lf = live_bpd[BPD_ATTRS_OFFSET + ATTR_IDX_LEFT_FOOT] as i8;
    let rf = live_bpd[BPD_ATTRS_OFFSET + ATTR_IDX_RIGHT_FOOT] as i8;

    let dvar90 = compute_dvar90(stored_ca, best_pos, &positions);
    let plan = select_allocator_feet(lf, rf, f_ref_raw, dvar90);

    // 3. Execute on `0x50`B stack shadow copy with RAII temp-modifier guard & `param_3 = 1` (foot freeze).
    IN_ALLOC_DETOUR.with(|flag| {
        flag.set(true);
        let _alloc_guard = BoolResetGuard(flag);
        let mod_guard = unsafe { TempModFootGuard::acquire(param_2, plan.boundary_alt.is_some()) };

        let mut shadow_primary = live_bpd;
        shadow_primary[BPD_ATTRS_OFFSET + ATTR_IDX_LEFT_FOOT] = plan.primary.0 as u8;
        shadow_primary[BPD_ATTRS_OFFSET + ATTR_IDX_RIGHT_FOOT] = plan.primary.1 as u8;

        // `param_3 = 1` freezes feet (`step/20 == 0`); `param_4` (protected_attr) & `param_5` (mask) preserved verbatim!
        orig_alloc(
            shadow_primary.as_mut_ptr(),
            param_2,
            1,
            param_4,
            param_5,
        );

        let mut winner = shadow_primary;
        let mut chosen_feet = plan.primary;

        // 4. Boundary Dual-Shadow Check (`R2-01` + `A3`): if `max(lf, rf) != 100` within ±5.0 of `dVar90`,
        //    strip active non-foot temporary modifiers from the probe copy and check whether the
        //    alternate tuple lands closer to `stored_ca` under scalar F2-CliffSafe.
        if let Some(alt_feet) = plan.boundary_alt {
            let orig_rca = orig_rca_fn(rt);
            let mut probe_p = shadow_primary;
            unsafe { mod_guard.strip_current_non_foot_mods(&mut probe_p) };
            probe_p[BPD_ATTRS_OFFSET + ATTR_IDX_LEFT_FOOT] = lf as u8;
            probe_p[BPD_ATTRS_OFFSET + ATTR_IDX_RIGHT_FOOT] = rf as u8;
            let rca_p = eval_cliff_safe_rca(orig_rca, &probe_p, 100, best_pos, 0, f_ref_raw) as i16;
            let err_p = (rca_p - stored_ca).abs();

            if err_p > 1 {
                let mods_primary = unsafe { mod_guard.capture_current() };
                unsafe { mod_guard.restore_for_retry() };

                let mut shadow_alt = live_bpd;
                shadow_alt[BPD_ATTRS_OFFSET + ATTR_IDX_LEFT_FOOT] = alt_feet.0 as u8;
                shadow_alt[BPD_ATTRS_OFFSET + ATTR_IDX_RIGHT_FOOT] = alt_feet.1 as u8;
                orig_alloc(shadow_alt.as_mut_ptr(), param_2, 1, param_4, param_5);

                let mut probe_a = shadow_alt;
                unsafe { mod_guard.strip_current_non_foot_mods(&mut probe_a) };
                probe_a[BPD_ATTRS_OFFSET + ATTR_IDX_LEFT_FOOT] = lf as u8;
                probe_a[BPD_ATTRS_OFFSET + ATTR_IDX_RIGHT_FOOT] = rf as u8;
                let rca_a =
                    eval_cliff_safe_rca(orig_rca, &probe_a, 100, best_pos, 0, f_ref_raw) as i16;
                let err_a = (rca_a - stored_ca).abs();

                if err_a < err_p {
                    winner = shadow_alt;
                    chosen_feet = alt_feet;
                } else if let Some(ref mp) = mods_primary {
                    unsafe { mod_guard.write_all(mp) };
                }
            }
        }

        // 5. Copy back ONLY non-foot attribute slots (`15..39` and `41..69`) directly into live `param_1`,
        //    never writing header (`0..8`), positions (`8..23`), feet (`0x2F..0x31`), or tail (`0x4D..0x50`).
        unsafe {
            let pre_off = BPD_ATTRS_OFFSET + 15; // 0x17
            let pre_len = ATTR_IDX_LEFT_FOOT - 15; // 24 bytes (slots 15..39)
            std::ptr::copy_nonoverlapping(
                winner.as_ptr().add(pre_off),
                param_1.add(pre_off),
                pre_len,
            );

            let post_off = BPD_ATTRS_OFFSET + ATTR_IDX_RIGHT_FOOT + 1; // 0x31
            let post_len = 69 - (ATTR_IDX_RIGHT_FOOT + 1); // 28 bytes (slots 41..69)
            std::ptr::copy_nonoverlapping(
                winner.as_ptr().add(post_off),
                param_1.add(post_off),
                post_len,
            );
        }
        drop(mod_guard);

        if hits == 1 || hits % 2000 == 0 {
            logger::info(&format!(
                "Active [{:#x}]: alloc_hits={hits} mode={} scope={} pos={best_pos} ca={stored_ca} real_feet=({lf},{rf}) virt_feet=({},{})",
                rt.profile.rva_alloc_wrapper,
                cfg.mode.format_value(),
                cfg.scope.as_str(),
                chosen_feet.0,
                chosen_feet.1
            ));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    extern "C" fn mock_dc_st_vanilla_rca(
        bpd: *const u8,
        _ca: i16,
        pos: i8,
        _ignore_fam: u8,
    ) -> u64 {
        // Reproduces Codex B3 counterexample: DC=20, ST=20, real feet=(100,100) -> ST=159 > DC=155;
        // whereas spoofed feet=(100,5) -> DC=131 > ST=125!
        let lf = unsafe { *bpd.add(BPD_ATTRS_OFFSET + ATTR_IDX_LEFT_FOOT) } as i8;
        let rf = unsafe { *bpd.add(BPD_ATTRS_OFFSET + ATTR_IDX_RIGHT_FOOT) } as i8;
        let both_100 = lf == 100 && rf == 100;
        match (pos, both_100) {
            (3, true) => 155,   // DC on real feet
            (12, true) => 159,  // ST on real feet (vanilla winner!)
            (3, false) => 131,  // DC on spoofed feet
            (12, false) => 125, // ST on spoofed feet
            _ => 10,
        }
    }

    #[test]
    fn passthrough_filter_matches_exact_five_vanilla_call_sites_per_profile() {
        use crate::profiles::{STEAM_27_2_0, XGP_27_2_0};

        let base = 0x1_8000_0000usize;
        let steam_sites = [0x37C_61D7, 0x177_11F2, 0x2F9_3AF5, 0x2F9_3B4E, 0x2F9_5435];
        let xgp_sites = [0x343_E872, 0x161_F26A, 0x2CB_7728, 0x2CB_778D, 0x2CB_A139];

        // Steam sites match under Steam profile and MUST NOT match under XGP profile
        for rva in steam_sites {
            assert!(
                should_passthrough_rca_caller(&STEAM_27_2_0, base, base + rva),
                "expected Steam passthrough for RVA {rva:#x}"
            );
            assert!(
                !should_passthrough_rca_caller(&XGP_27_2_0, base, base + rva),
                "Steam RVA {rva:#x} must NOT match under XGP profile"
            );
        }

        // XGP sites match under XGP profile and MUST NOT match under Steam profile
        for rva in xgp_sites {
            assert!(
                should_passthrough_rca_caller(&XGP_27_2_0, base, base + rva),
                "expected XGP passthrough for RVA {rva:#x}"
            );
            assert!(
                !should_passthrough_rca_caller(&STEAM_27_2_0, base, base + rva),
                "XGP RVA {rva:#x} must NOT match under Steam profile"
            );
        }

        // UI/IGE RCA preview & monthly growth cap MUST NOT be passed through in either build
        for rva in [0x16D_773A, 0x37D_1BFC, 0x37D_1C36] {
            assert!(!should_passthrough_rca_caller(
                &STEAM_27_2_0,
                base,
                base + rva
            ));
        }
        for rva in [0x158_AAC6, 0x344_A54B, 0x344_A591] {
            assert!(!should_passthrough_rca_caller(
                &XGP_27_2_0,
                base,
                base + rva
            ));
        }
        assert!(!should_passthrough_rca_caller(
            &STEAM_27_2_0,
            base,
            base - 16
        ));
        assert!(!should_passthrough_rca_caller(&XGP_27_2_0, base, base - 16));
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn win64_seh_asm_thunk_captures_exact_caller_ret_addr_and_forwards_four_args() {
        static CAPTURED_RET: AtomicUsize = AtomicUsize::new(0);
        static CAPTURED_SUM: AtomicU64 = AtomicU64::new(0);

        extern "C" fn probe_impl(p1: *const u8, p2: i16, p3: i8, p4: u8, caller_ret: usize) -> u64 {
            CAPTURED_RET.store(caller_ret, Ordering::Release);
            let sum = (p1 as u64)
                .wrapping_add(p2 as u16 as u64)
                .wrapping_add(p3 as u8 as u64)
                .wrapping_add(p4 as u64);
            CAPTURED_SUM.store(sum, Ordering::Release);
            0xCAFE_BABEu64
        }

        // Build an exact copy of our Win64 SEH thunk calling `probe_impl`, and a synthetic caller
        // page that performs `call rax` at a known offset so we verify `[rsp]` == exact return site!
        let page = win32::alloc_rw_page(4096).expect("alloc test code page");
        // Thunk @ page + 0x00:
        //   48 83 EC 28              sub rsp, 0x28
        //   48 8B 44 24 28           mov rax, [rsp+0x28]
        //   48 89 44 24 20           mov [rsp+0x20], rax
        //   48 B8 <probe_impl u64>   mov rax, probe_impl
        //   FF D0                    call rax
        //   48 83 C4 28              add rsp, 0x28
        //   C3                       ret
        let mut thunk = Vec::new();
        thunk.extend_from_slice(&[0x48, 0x83, 0xEC, 0x28]);
        thunk.extend_from_slice(&[0x48, 0x8B, 0x44, 0x24, 0x28]);
        thunk.extend_from_slice(&[0x48, 0x89, 0x44, 0x24, 0x20]);
        thunk.extend_from_slice(&[0x48, 0xB8]);
        thunk.extend_from_slice(&(probe_impl as *const () as u64).to_le_bytes());
        thunk.extend_from_slice(&[0xFF, 0xD0, 0x48, 0x83, 0xC4, 0x28, 0xC3]);

        // Caller @ page + 0x80:
        //   48 83 EC 28              sub rsp, 0x28
        //   48 B8 <thunk_addr u64>   mov rax, page+0x00
        //   FF D0                    call rax          ; return address = page + 0x80 + 16!
        //   48 83 C4 28              add rsp, 0x28
        //   C3                       ret
        let caller_off = 0x80usize;
        let mut caller = Vec::new();
        caller.extend_from_slice(&[0x48, 0x83, 0xEC, 0x28]);
        caller.extend_from_slice(&[0x48, 0xB8]);
        caller.extend_from_slice(&(page as u64).to_le_bytes());
        caller.extend_from_slice(&[0xFF, 0xD0]);
        let expected_ret = page as usize + caller_off + caller.len();
        caller.extend_from_slice(&[0x48, 0x83, 0xC4, 0x28, 0xC3]);

        unsafe {
            std::ptr::copy_nonoverlapping(thunk.as_ptr(), page, thunk.len());
            std::ptr::copy_nonoverlapping(caller.as_ptr(), page.add(caller_off), caller.len());
            assert!(win32::make_page_rx(page, 0x100));
        }

        let caller_fn: RcaSolverFn = unsafe { std::mem::transmute(page.add(caller_off)) };
        let rv = caller_fn(0x1000 as *const u8, 140, 12, 1);
        assert_eq!(rv, 0xCAFE_BABEu64);
        assert_eq!(CAPTURED_RET.load(Ordering::Acquire), expected_ret);
        assert_eq!(CAPTURED_SUM.load(Ordering::Acquire), 0x1000 + 140 + 12 + 1);

        // Also invoke the real `fm27_foot_ca_rca_entry` symbol (RUNTIME unset -> returns 10 safely)
        assert_eq!(
            unsafe { fm27_foot_ca_rca_entry(std::ptr::null(), 100, 12, 0) },
            10
        );

        unsafe { win32::free_page(page) };
    }

    #[test]
    fn resolve_best_pos_uses_real_foot_vanilla_rca_on_dc_st_counterexample() {
        let mut player = vec![0u8; 0x300];
        player[ACTUAL_PLAYER_BEST_POS_OFFSET] = (-1i8) as u8;
        for i in 0..15 {
            player[ACTUAL_PLAYER_ATTRS_OFFSET + i] = 1;
        }
        player[ACTUAL_PLAYER_ATTRS_OFFSET + 3] = 20; // DC
        player[ACTUAL_PLAYER_ATTRS_OFFSET + 12] = 20; // ST
        player[scope::ACTUAL_PLAYER_BPD_OFFSET + BPD_ATTRS_OFFSET + ATTR_IDX_LEFT_FOOT] = 100;
        player[scope::ACTUAL_PLAYER_BPD_OFFSET + BPD_ATTRS_OFFSET + ATTR_IDX_RIGHT_FOOT] = 100;

        let best = resolve_best_pos_with_solver(mock_dc_st_vanilla_rca, player.as_mut_ptr(), 140)
            .expect("resolve best_pos");
        assert_eq!(
            best, 12,
            "vanilla real-foot ranking must pick ST (12), not DC (3)"
        );
        assert_eq!(player[ACTUAL_PLAYER_BEST_POS_OFFSET] as i8, 12);
    }

    #[test]
    fn temp_mod_foot_guard_isolates_feet_and_strips_current_non_foot_mods() {
        // Synthetic player buffer with temp modifier vector at +0x1B8:
        // entries: (slot 16 Dribbling, +10), (slot 17 Finishing, -4), (slot 39 LF, +4), (slot 40 RF, -2)
        let mut entries: [u16; 4] = [
            (16u16) | ((10i8 as u8 as u16) << 8),
            (17u16) | (((-4i8) as u8 as u16) << 8),
            (ATTR_IDX_LEFT_FOOT as u16) | ((4i8 as u8 as u16) << 8),
            (ATTR_IDX_RIGHT_FOOT as u16) | (((-2i8) as u8 as u16) << 8),
        ];
        let hdr: [usize; 2] = [
            entries.as_mut_ptr() as usize,
            entries.as_mut_ptr() as usize + std::mem::size_of_val(&entries),
        ];
        let mut player = vec![0u8; 0x300];
        player[ACTUAL_PLAYER_TEMP_MODS_OFFSET..ACTUAL_PLAYER_TEMP_MODS_OFFSET + 8]
            .copy_from_slice(&(hdr.as_ptr() as usize).to_ne_bytes());

        {
            let guard = unsafe { TempModFootGuard::acquire(player.as_mut_ptr(), true) };
            // Non-foot entries untouched, both foot deltas zeroed (<= 0xFF so bc2d0 skips them)
            assert_eq!(entries[0], (16u16) | ((10u16) << 8));
            assert_eq!(entries[2], ATTR_IDX_LEFT_FOOT as u16);
            assert_eq!(entries[3], ATTR_IDX_RIGHT_FOOT as u16);

            // Simulate post-alloc probe with +10 baked into slot 16 (base 60 -> 70) and -4 baked into slot 17 (base 5 -> 1)
            let mut probe = [50u8; BPD_SIZE];
            probe[BPD_ATTRS_OFFSET + 16] = 70;
            probe[BPD_ATTRS_OFFSET + 17] = 1;
            probe[BPD_ATTRS_OFFSET + ATTR_IDX_LEFT_FOOT] = 100;
            unsafe { guard.strip_current_non_foot_mods(&mut probe) };
            assert_eq!(probe[BPD_ATTRS_OFFSET + 16], 60);
            assert_eq!(probe[BPD_ATTRS_OFFSET + 17], 5);
            assert_eq!(probe[BPD_ATTRS_OFFSET + ATTR_IDX_LEFT_FOOT], 100);

            // Simulate non-foot mutation during trial 1, then rollback for dual-shadow trial 2
            entries[0] = (16u16) | ((1u16) << 8);
            unsafe { guard.restore_for_retry() };
            assert_eq!(entries[0], (16u16) | ((10u16) << 8));
            assert_eq!(entries[2], ATTR_IDX_LEFT_FOOT as u16);
        }

        // After Drop, both foot modifiers are restored bit-for-bit!
        assert_eq!(
            entries[2],
            (ATTR_IDX_LEFT_FOOT as u16) | ((4i8 as u8 as u16) << 8)
        );
        assert_eq!(
            entries[3],
            (ATTR_IDX_RIGHT_FOOT as u16) | (((-2i8) as u8 as u16) << 8)
        );
    }
}
