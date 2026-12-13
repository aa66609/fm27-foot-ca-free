//! Thin imperative shell for the FM27 `27.2.0+2531741` (Steam & Xbox Game Pass) 2-hook native
//! runtime (RCA solver + allocator wrapper). All pure math, policy, and profile data lives in
//! `fm27_foot_ca_core`.

use std::cell::Cell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use fm27_foot_ca_core::math::{
    ATTR_IDX_LEFT_FOOT, ATTR_IDX_RIGHT_FOOT, BPD_ATTRS_OFFSET, BPD_LIVE_READ_LEN, BPD_SIZE,
    NON_FOOT_ATTR_HIGH_LEN, NON_FOOT_ATTR_HIGH_START, NON_FOOT_ATTR_LOW_LEN,
    NON_FOOT_ATTR_LOW_START, POS_SLOT_COUNT, compute_dvar90, select_allocator_feet,
};
use fm27_foot_ca_core::policy::{
    choose_dual_shadow_candidate, eval_cliff_safe_rca_policy, is_cached_best_pos_valid,
    resolve_best_pos, should_try_alt_shadow,
};
use fm27_foot_ca_core::profiles::{BuildProfile, should_passthrough_rca_caller};
#[cfg(all(windows, target_arch = "x86_64"))]
use fm27_foot_ca_core::profiles::{find_build_profile, format_supported_builds};
use fm27_foot_ca_core::{FootCaConfig, FootCaMode, FootCaScope};

use crate::hot_reload::HotFootCaConfig;
use crate::logger;
use crate::scope;
use crate::temp_mod_guard::TempModFootGuard;
#[cfg(all(windows, target_arch = "x86_64"))]
use crate::trampoline::PreparedTrampoline;
#[cfg(all(windows, target_arch = "x86_64"))]
use crate::win32;
use crate::win32::MIN_VALID_USER_ADDR;

const ACTUAL_PLAYER_STORED_CA_OFFSET: usize = 0x264;
const ACTUAL_PLAYER_BEST_POS_OFFSET: usize = 0x270;
const ACTUAL_PLAYER_ATTRS_OFFSET: usize = 0x150;

const FALLBACK_UNINIT_RCA: u64 = 10;
const DUAL_SHADOW_PROBE_CA: i16 = 100;
const FIRST_LOG_HIT: u64 = 1;
const OBSERVE_RCA_LOG_INTERVAL: u64 = 5_000;
const ACTIVE_RCA_LOG_INTERVAL: u64 = 25_000;
const OBSERVE_ALLOC_LOG_INTERVAL: u64 = 1_000;
const ACTIVE_ALLOC_LOG_INTERVAL: u64 = 2_000;

pub type RcaSolverFn = extern "C" fn(*const u8, i16, i8, u8) -> u64;
pub type AllocWrapperFn = extern "C" fn(*mut u8, *mut u8, u8, u8, *const u8);

struct HookRuntime {
    module_base: usize,
    profile: &'static BuildProfile,
    config: HotFootCaConfig,
    orig_rca_addr: usize,
    orig_alloc_addr: usize,
    armed: AtomicBool,
}

static RUNTIME: OnceLock<HookRuntime> = OnceLock::new();
static RCA_HITS: AtomicU64 = AtomicU64::new(0);
static ALLOC_HITS: AtomicU64 = AtomicU64::new(0);

thread_local! {
    static IN_RCA_DETOUR: Cell<bool> = const { Cell::new(false) };
    static IN_ALLOC_DETOUR: Cell<bool> = const { Cell::new(false) };
}

struct BoolResetGuard<'a>(&'a Cell<bool>);
impl Drop for BoolResetGuard<'_> {
    fn drop(&mut self) {
        self.0.set(false);
    }
}

// Win64 SEH-annotated entry thunk for the RCA solver (`profile.rva_rca_solver`).
// Captures `[rsp]` (exact caller return address inside `game_plugin.dll`) into the 5th argument
// slot with a 16-byte-aligned 40-byte frame and valid `.pdata`/`.xdata` unwind metadata.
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
    RUNTIME
        .get()
        .filter(|rt| rt.armed.load(Ordering::Acquire))
        .map(|rt| rt.config.active_abi_code())
        .unwrap_or(0)
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn resolve_verified_profile(
    module_base: usize,
) -> Result<(&'static BuildProfile, usize, usize), String> {
    let pe = win32::read_pe_identity(module_base)
        .ok_or_else(|| format!("failed to read PE header at {module_base:#x}"))?;
    let Some(profile) = find_build_profile(pe.time_date_stamp, pe.size_of_image) else {
        return Err(format!(
            "unsupported game_plugin.dll build (TS={:#x} SOI={:#x}; supported: {}) — refusing to patch safely",
            pe.time_date_stamp,
            pe.size_of_image,
            format_supported_builds()
        ));
    };
    let ptr_sz = std::mem::size_of::<usize>();
    let bss_end = profile
        .scope
        .current_human_person
        .checked_add(ptr_sz)
        .ok_or("current_human_person RVA overflow")?;
    let bss_addr = module_base
        .checked_add(profile.scope.current_human_person)
        .ok_or("current_human_person address overflow")?;
    if bss_end > pe.size_of_image as usize || !win32::is_range_readable(bss_addr, ptr_sz) {
        return Err(format!(
            "current_human_person BSS slot {bss_addr:#x} is out of bounds or unreadable"
        ));
    }
    let rca_addr = module_base
        .checked_add(profile.rva_rca_solver)
        .ok_or("RCA solver address overflow")?;
    let alloc_addr = module_base
        .checked_add(profile.rva_alloc_wrapper)
        .ok_or("allocator wrapper address overflow")?;
    Ok((profile, rca_addr, alloc_addr))
}

/// Validates PE/profile, prepares typestate trampolines, publishes `RUNTIME` BEFORE patching
/// (`B1`), and activates both hooks inside ONE quiesced window (`B2`, `CE-2`).
#[cfg(all(windows, target_arch = "x86_64"))]
pub fn install_hooks(module_base: usize, config: HotFootCaConfig) -> Result<(), String> {
    let (profile, rca_addr, alloc_addr) = resolve_verified_profile(module_base)?;

    // Phase 1: Prepare both trampolines (unarmed Drop automatically frees on error).
    let rca_tramp = unsafe {
        PreparedTrampoline::prepare(
            rca_addr,
            fm27_foot_ca_rca_entry as *const () as usize,
            Some(&profile.prologue_rca),
        )?
    };
    let alloc_tramp = unsafe {
        PreparedTrampoline::prepare(
            alloc_addr,
            detour_alloc_wrapper as *const () as usize,
            Some(&profile.prologue_alloc),
        )?
    };

    let rt = HookRuntime {
        module_base,
        profile,
        config,
        orig_rca_addr: rca_tramp.trampoline_addr(),
        orig_alloc_addr: alloc_tramp.trampoline_addr(),
        armed: AtomicBool::new(false),
    };
    RUNTIME
        .set(rt)
        .map_err(|_| "hook runtime was already initialized".to_string())?;
    let rt = RUNTIME
        .get()
        .ok_or("hook runtime missing after initialization")?;

    // Phase 2: Consume both PreparedTrampolines inside ONE fixed-point quiesced window (`B2`, `CE-2`).
    let _armed = unsafe { PreparedTrampoline::activate_all_quiesced([rca_tramp, alloc_tramp])? };
    let initial_cfg = rt.config.poll_now(None);
    rt.armed.store(true, Ordering::Release);

    logger::info(&format!(
        "Installed {} Foot-Free CA v{} hooks on game_plugin.dll @ {module_base:#x}: {:#x} + {:#x} (mode={}, scope={})",
        rt.profile.display_name,
        env!("CARGO_PKG_VERSION"),
        rt.profile.rva_rca_solver,
        rt.profile.rva_alloc_wrapper,
        initial_cfg.mode,
        initial_cfg.scope
    ));
    Ok(())
}

#[inline]
fn orig_rca_fn(rt: &HookRuntime) -> RcaSolverFn {
    unsafe { std::mem::transmute(rt.orig_rca_addr) }
}

#[inline]
fn orig_alloc_fn(rt: &HookRuntime) -> AllocWrapperFn {
    unsafe { std::mem::transmute(rt.orig_alloc_addr) }
}

fn eval_cliff_safe_rca(
    orig: RcaSolverFn,
    live_bpd: &[u8; BPD_SIZE],
    current_ca: i16,
    target_pos: i8,
    ignore_fam: u8,
    f_ref_raw: i8,
) -> i16 {
    let lf = live_bpd[BPD_ATTRS_OFFSET + ATTR_IDX_LEFT_FOOT] as i8;
    let rf = live_bpd[BPD_ATTRS_OFFSET + ATTR_IDX_RIGHT_FOOT] as i8;
    eval_cliff_safe_rca_policy(lf, rf, f_ref_raw, |v_lf, v_rf| {
        let mut shadow = *live_bpd;
        shadow[BPD_ATTRS_OFFSET + ATTR_IDX_LEFT_FOOT] = v_lf as u8;
        shadow[BPD_ATTRS_OFFSET + ATTR_IDX_RIGHT_FOOT] = v_rf as u8;
        orig(shadow.as_ptr(), current_ca, target_pos, ignore_fam) as i16
    })
}

/// Copies ONLY `[0x00..0x4D]` (`BPD_LIVE_READ_LEN = 77` B) from caller `BASE_PLAYING_DATA` into
/// a zero-initialized `0x50` B stack shadow, never reading `[0x4D..0x50]` struct tail padding (`F-08`).
#[inline]
unsafe fn copy_live_bpd_to_shadow(src: *const u8) -> [u8; BPD_SIZE] {
    let mut live_bpd = [0u8; BPD_SIZE];
    unsafe { std::ptr::copy_nonoverlapping(src, live_bpd.as_mut_ptr(), BPD_LIVE_READ_LEN) };
    live_bpd
}

/// Resolves & caches `best_pos (+0x270)` on untouched real feet via vanilla `orig_rca` (`B3`).
fn resolve_best_pos_with_solver(
    orig_rca: RcaSolverFn,
    player_ptr: *mut u8,
    stored_ca: i16,
) -> Option<i8> {
    let p_addr = player_ptr as usize;
    if p_addr < MIN_VALID_USER_ADDR {
        return None;
    }
    let best_pos_addr = p_addr.checked_add(ACTUAL_PLAYER_BEST_POS_OFFSET)?;
    let attrs_addr = p_addr.checked_add(ACTUAL_PLAYER_ATTRS_OFFSET)?;
    let bpd_addr = p_addr.checked_add(scope::ACTUAL_PLAYER_BPD_OFFSET)?;
    attrs_addr.checked_add(POS_SLOT_COUNT)?;
    bpd_addr.checked_add(BPD_LIVE_READ_LEN)?;

    let mut positions = [0i8; POS_SLOT_COUNT];
    unsafe {
        std::ptr::copy_nonoverlapping(
            attrs_addr as *const i8,
            positions.as_mut_ptr(),
            POS_SLOT_COUNT,
        )
    };
    let cached = unsafe { std::ptr::read_unaligned(best_pos_addr as *const i8) };
    if is_cached_best_pos_valid(cached, &positions) {
        return Some(cached);
    }

    let live_bpd = unsafe { copy_live_bpd_to_shadow(bpd_addr as *const u8) };
    let resolved = resolve_best_pos(&positions, |pos| {
        orig_rca(live_bpd.as_ptr(), stored_ca, pos, 0) as i16
    });
    unsafe { std::ptr::write_unaligned(best_pos_addr as *mut i8, resolved) };
    Some(resolved)
}

/// Hook 1: Player RCA Fixed-Point Solver (`profile.rva_rca_solver`) with exact `caller_ret_addr`.
#[cfg_attr(not(all(windows, target_arch = "x86_64")), allow(dead_code))]
extern "C" fn detour_rca_solver_impl(
    param_1: *const u8,
    param_2: i16,
    param_3: i8,
    param_4: u8,
    caller_ret_addr: usize,
) -> u64 {
    let Some(rt) = RUNTIME.get() else {
        return FALLBACK_UNINIT_RCA;
    };
    let orig = orig_rca_fn(rt);
    let bpd_addr = param_1 as usize;
    if IN_RCA_DETOUR.with(Cell::get)
        || IN_ALLOC_DETOUR.with(Cell::get)
        || bpd_addr < MIN_VALID_USER_ADDR
        || bpd_addr.checked_add(BPD_LIVE_READ_LEN).is_none()
        || should_passthrough_rca_caller(rt.profile, rt.module_base, caller_ret_addr)
    {
        return orig(param_1, param_2, param_3, param_4);
    }

    let cfg = rt.config.current(None);
    if cfg.mode == FootCaMode::Off {
        return orig(param_1, param_2, param_3, param_4);
    }
    if cfg.scope == FootCaScope::HumanClub
        && !scope::is_bpd_in_human_club(&rt.profile.scope, rt.module_base, bpd_addr)
    {
        return orig(param_1, param_2, param_3, param_4);
    }

    let hits = RCA_HITS.fetch_add(1, Ordering::Relaxed) + 1;
    let Some(f_ref_raw) = cfg.mode.f_ref_raw() else {
        if hits == FIRST_LOG_HIT || hits.is_multiple_of(OBSERVE_RCA_LOG_INTERVAL) {
            logger::info(&format!(
                "Observe [{:#x}]: rca_hits={hits} scope={} (dry-run, 0 bytes mutated)",
                rt.profile.rva_rca_solver, cfg.scope
            ));
        }
        return orig(param_1, param_2, param_3, param_4);
    };

    let live_bpd = unsafe { copy_live_bpd_to_shadow(param_1) };

    IN_RCA_DETOUR.with(|flag| {
        flag.set(true);
        let _guard = BoolResetGuard(flag);
        let rca = eval_cliff_safe_rca(orig, &live_bpd, param_2, param_3, param_4, f_ref_raw);
        if hits == FIRST_LOG_HIT || hits.is_multiple_of(ACTIVE_RCA_LOG_INTERVAL) {
            logger::info(&format!(
                "Active [{:#x}]: rca_hits={hits} mode={} scope={} last_rca={rca}",
                rt.profile.rva_rca_solver, cfg.mode, cfg.scope
            ));
        }
        u64::from(rca as u16)
    })
}

struct AllocCall<'a> {
    rt: &'a HookRuntime,
    orig_alloc: AllocWrapperFn,
    param_1: *mut u8,
    param_2: *mut u8,
    param_4: u8,
    param_5: *const u8,
    stored_ca: i16,
    best_pos: i8,
    f_ref_raw: i8,
}

fn probe_shadow_rca(
    call: &AllocCall<'_>,
    mod_guard: &TempModFootGuard,
    shadow: &[u8; BPD_SIZE],
    real_feet: (i8, i8),
) -> i16 {
    let mut probe = *shadow;
    unsafe { mod_guard.strip_current_non_foot_mods(&mut probe) };
    probe[BPD_ATTRS_OFFSET + ATTR_IDX_LEFT_FOOT] = real_feet.0 as u8;
    probe[BPD_ATTRS_OFFSET + ATTR_IDX_RIGHT_FOOT] = real_feet.1 as u8;
    eval_cliff_safe_rca(
        orig_rca_fn(call.rt),
        &probe,
        DUAL_SHADOW_PROBE_CA,
        call.best_pos,
        0,
        call.f_ref_raw,
    )
}

fn maybe_run_alt_shadow(
    call: &AllocCall<'_>,
    mod_guard: &TempModFootGuard,
    live_bpd: &[u8; BPD_SIZE],
    shadow_primary: &[u8; BPD_SIZE],
    real_feet: (i8, i8),
    alt_feet: (i8, i8),
) -> Option<[u8; BPD_SIZE]> {
    let rca_p = probe_shadow_rca(call, mod_guard, shadow_primary, real_feet);
    if !should_try_alt_shadow(call.stored_ca, rca_p) {
        return None;
    }
    let mods_primary = unsafe { mod_guard.capture_current() };
    unsafe { mod_guard.restore_for_retry() };

    let mut shadow_alt = *live_bpd;
    shadow_alt[BPD_ATTRS_OFFSET + ATTR_IDX_LEFT_FOOT] = alt_feet.0 as u8;
    shadow_alt[BPD_ATTRS_OFFSET + ATTR_IDX_RIGHT_FOOT] = alt_feet.1 as u8;
    (call.orig_alloc)(
        shadow_alt.as_mut_ptr(),
        call.param_2,
        1,
        call.param_4,
        call.param_5,
    );

    let rca_a = probe_shadow_rca(call, mod_guard, &shadow_alt, real_feet);
    if choose_dual_shadow_candidate(call.stored_ca, rca_p, rca_a) {
        return Some(shadow_alt);
    }
    if let Some(ref mp) = mods_primary {
        unsafe { mod_guard.write_all(mp) };
    }
    None
}

fn run_allocator_on_shadow(call: &AllocCall<'_>, cfg: FootCaConfig, hits: u64) {
    let live_bpd = unsafe { copy_live_bpd_to_shadow(call.param_1) };
    let positions: [i8; POS_SLOT_COUNT] =
        std::array::from_fn(|i| live_bpd[BPD_ATTRS_OFFSET + i] as i8);
    let (lf, rf) = (
        live_bpd[BPD_ATTRS_OFFSET + ATTR_IDX_LEFT_FOOT] as i8,
        live_bpd[BPD_ATTRS_OFFSET + ATTR_IDX_RIGHT_FOOT] as i8,
    );
    let plan = select_allocator_feet(
        lf,
        rf,
        call.f_ref_raw,
        compute_dvar90(call.stored_ca, call.best_pos, &positions),
    );

    IN_ALLOC_DETOUR.with(|flag| {
        flag.set(true);
        let _alloc_guard = BoolResetGuard(flag);
        let mod_guard = unsafe { TempModFootGuard::acquire(call.param_2, plan.boundary_alt.is_some()) };

        let mut shadow_primary = live_bpd;
        shadow_primary[BPD_ATTRS_OFFSET + ATTR_IDX_LEFT_FOOT] = plan.primary.0 as u8;
        shadow_primary[BPD_ATTRS_OFFSET + ATTR_IDX_RIGHT_FOOT] = plan.primary.1 as u8;
        (call.orig_alloc)(shadow_primary.as_mut_ptr(), call.param_2, 1, call.param_4, call.param_5);

        let (winner, chosen) = match plan.boundary_alt {
            Some(alt) => match maybe_run_alt_shadow(call, &mod_guard, &live_bpd, &shadow_primary, (lf, rf), alt) {
                Some(alt_bpd) => (alt_bpd, alt),
                None => (shadow_primary, plan.primary),
            },
            None => (shadow_primary, plan.primary),
        };

        // Write back ONLY non-foot attribute slices (`[0x17..0x2F]` 24B and `[0x31..0x4D]` 28B)
        // via narrow raw copies so no `&mut` reference is formed over untouched C++ fields (`ADV-02`).
        unsafe {
            std::ptr::copy_nonoverlapping(
                winner.as_ptr().add(NON_FOOT_ATTR_LOW_START),
                call.param_1.add(NON_FOOT_ATTR_LOW_START),
                NON_FOOT_ATTR_LOW_LEN,
            );
            std::ptr::copy_nonoverlapping(
                winner.as_ptr().add(NON_FOOT_ATTR_HIGH_START),
                call.param_1.add(NON_FOOT_ATTR_HIGH_START),
                NON_FOOT_ATTR_HIGH_LEN,
            );
        }
        drop(mod_guard);

        if hits == FIRST_LOG_HIT || hits.is_multiple_of(ACTIVE_ALLOC_LOG_INTERVAL) {
            logger::info(&format!(
                "Active [{:#x}]: alloc_hits={hits} mode={} scope={} pos={} ca={} real_feet=({lf},{rf}) virt_feet=({},{})",
                call.rt.profile.rva_alloc_wrapper, cfg.mode, cfg.scope, call.best_pos, call.stored_ca, chosen.0, chosen.1
            ));
        }
    });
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
    let (bpd_addr, player_addr) = (param_1 as usize, param_2 as usize);
    if IN_ALLOC_DETOUR.with(Cell::get)
        || bpd_addr < MIN_VALID_USER_ADDR
        || bpd_addr.checked_add(BPD_LIVE_READ_LEN).is_none()
        || player_addr < MIN_VALID_USER_ADDR
    {
        orig_alloc(param_1, param_2, param_3, param_4, param_5);
        return;
    }

    let cfg = rt.config.current(None);
    if cfg.mode == FootCaMode::Off {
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
        if hits == FIRST_LOG_HIT || hits.is_multiple_of(OBSERVE_ALLOC_LOG_INTERVAL) {
            logger::info(&format!(
                "Observe [{:#x}]: alloc_hits={hits} scope={} (dry-run, 0 bytes mutated)",
                rt.profile.rva_alloc_wrapper, cfg.scope
            ));
        }
        orig_alloc(param_1, param_2, param_3, param_4, param_5);
        return;
    };

    let Some(ca_addr) = player_addr.checked_add(ACTUAL_PLAYER_STORED_CA_OFFSET) else {
        orig_alloc(param_1, param_2, param_3, param_4, param_5);
        return;
    };
    let stored_ca = unsafe { std::ptr::read_unaligned(ca_addr as *const i16) };
    let Some(best_pos) = resolve_best_pos_with_solver(orig_rca_fn(rt), param_2, stored_ca) else {
        orig_alloc(param_1, param_2, param_3, param_4, param_5);
        return;
    };

    let call = AllocCall {
        rt,
        orig_alloc,
        param_1,
        param_2,
        param_4,
        param_5,
        stored_ca,
        best_pos,
        f_ref_raw,
    };
    run_allocator_on_shadow(&call, cfg, hits);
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
        let lf = unsafe { *bpd.add(BPD_ATTRS_OFFSET + ATTR_IDX_LEFT_FOOT) } as i8;
        let rf = unsafe { *bpd.add(BPD_ATTRS_OFFSET + ATTR_IDX_RIGHT_FOOT) } as i8;
        match (pos, lf == 100 && rf == 100) {
            (3, true) => 155,
            (12, true) => 159,
            (3, false) => 131,
            (12, false) => 125,
            _ => 10,
        }
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn win64_seh_asm_thunk_captures_exact_caller_ret_addr_and_forwards_four_args() {
        use std::sync::atomic::AtomicUsize;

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

        let page = win32::alloc_rw_page(4096).expect("alloc test code page");
        let mut thunk = Vec::new();
        thunk.extend_from_slice(&[
            0x48, 0x83, 0xEC, 0x28, 0x48, 0x8B, 0x44, 0x24, 0x28, 0x48, 0x89, 0x44, 0x24, 0x20,
            0x48, 0xB8,
        ]);
        thunk.extend_from_slice(&(probe_impl as *const () as u64).to_le_bytes());
        thunk.extend_from_slice(&[0xFF, 0xD0, 0x48, 0x83, 0xC4, 0x28, 0xC3]);

        let caller_off = 0x80usize;
        let mut caller = Vec::new();
        caller.extend_from_slice(&[0x48, 0x83, 0xEC, 0x28, 0x48, 0xB8]);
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
        assert_eq!(caller_fn(0x1000 as *const u8, 140, 12, 1), 0xCAFE_BABEu64);
        assert_eq!(CAPTURED_RET.load(Ordering::Acquire), expected_ret);
        assert_eq!(CAPTURED_SUM.load(Ordering::Acquire), 0x1000 + 140 + 12 + 1);
        assert_eq!(
            unsafe { fm27_foot_ca_rca_entry(std::ptr::null(), 100, 12, 0) },
            FALLBACK_UNINIT_RCA
        );
        unsafe { win32::free_page(page) };
    }

    #[test]
    fn resolve_best_pos_uses_real_foot_vanilla_rca_on_dc_st_counterexample_and_rejects_ce5() {
        let mut player = vec![0u8; 0x300];
        player[ACTUAL_PLAYER_BEST_POS_OFFSET] = (-1i8) as u8;
        for i in 0..POS_SLOT_COUNT {
            player[ACTUAL_PLAYER_ATTRS_OFFSET + i] = 1;
        }
        player[ACTUAL_PLAYER_ATTRS_OFFSET + 3] = 20;
        player[ACTUAL_PLAYER_ATTRS_OFFSET + 12] = 20;
        player[scope::ACTUAL_PLAYER_BPD_OFFSET + BPD_ATTRS_OFFSET + ATTR_IDX_LEFT_FOOT] = 100;
        player[scope::ACTUAL_PLAYER_BPD_OFFSET + BPD_ATTRS_OFFSET + ATTR_IDX_RIGHT_FOOT] = 100;

        let best = resolve_best_pos_with_solver(mock_dc_st_vanilla_rca, player.as_mut_ptr(), 140)
            .expect("resolve best_pos");
        assert_eq!(best, 12);
        assert_eq!(player[ACTUAL_PLAYER_BEST_POS_OFFSET] as i8, 12);
        assert_eq!(
            resolve_best_pos_with_solver(mock_dc_st_vanilla_rca, std::ptr::null_mut(), 140),
            None
        );
        assert_eq!(
            resolve_best_pos_with_solver(mock_dc_st_vanilla_rca, usize::MAX as *mut u8, 140),
            None
        );
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn copy_live_bpd_to_shadow_survives_page_noaccess_at_0x4d_tail_padding_f08() {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn VirtualProtect(
                lp_address: *const std::ffi::c_void,
                dw_size: usize,
                fl_new_protect: u32,
                lpfl_old_protect: *mut u32,
            ) -> i32;
        }
        const PAGE_NOACCESS: u32 = 0x01;

        let pages = win32::alloc_rw_page(8192).expect("alloc 2 pages");
        let page2 = unsafe { pages.add(4096) };
        let mut old = 0u32;
        assert_ne!(
            unsafe { VirtualProtect(page2 as *const _, 4096, PAGE_NOACCESS, &mut old) },
            0
        );

        // Place BPD so [0x00..0x4D] is RW in page 1 and [0x4D..0x50] sits in PAGE_NOACCESS page 2!
        let edge_bpd = unsafe { page2.sub(BPD_LIVE_READ_LEN) };
        unsafe {
            std::ptr::write_bytes(edge_bpd, 0x33, BPD_LIVE_READ_LEN);
            *edge_bpd.add(BPD_ATTRS_OFFSET + ATTR_IDX_LEFT_FOOT) = 100;
            *edge_bpd.add(BPD_ATTRS_OFFSET + ATTR_IDX_RIGHT_FOOT) = 80;
        }
        let shadow = unsafe { copy_live_bpd_to_shadow(edge_bpd) };
        assert_eq!(shadow[BPD_ATTRS_OFFSET + ATTR_IDX_LEFT_FOOT], 100);
        assert_eq!(shadow[BPD_ATTRS_OFFSET + ATTR_IDX_RIGHT_FOOT], 80);
        assert_eq!(&shadow[BPD_LIVE_READ_LEN..BPD_SIZE], &[0, 0, 0]);

        unsafe { win32::free_page(pages) };
    }
}
