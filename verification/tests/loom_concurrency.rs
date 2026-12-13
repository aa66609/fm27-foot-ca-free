//! Bounded `loom 0.7` concurrency models mirroring the `cdylib` native-hook synchronization
//! protocols under `verification/`:
//! 1. **Model 1 — `B1` Publish-Before-Patch (`OnceLock<HookRuntime>` + `armed` + `Release`/`Acquire`)**:
//!    Models pre-publication of `HookRuntime` fields before `PreparedTrampoline::activate_all_quiesced`
//!    exposes the patched entry point (`Release`), racing against concurrent detour readers (`Acquire`).
//! 2. **Model 2 — `HotFootCaConfig` Lock-Free Atomic Writer ↔ Multi-Reader (`Release`/`Acquire`, `A2`)**:
//!    Drives real `fm27_foot_ca_core::{pack_config, unpack_config}` on `AtomicU32`, verifying 0 torn
//!    configs and per-reader monotonicity across all bounded Loom permutations.
//! 3. **Model 3 — `STARTED` / `RUNTIME` / `armed` Fail-Closed Latch (`CE-8`)**:
//!    Models `fm27_foot_ca_start` + `install_hooks` (`OnceLock` + `armed: AtomicBool`), verifying
//!    single-winner exclusivity, pre-`install_hooks` retry, and post-`RUNTIME` fail-closed latching.

use std::sync::Arc as StdArc;
use std::sync::atomic::{AtomicUsize as StdAtomicUsize, Ordering as StdOrdering};

use fm27_foot_ca_core::profiles::STEAM_27_2_0;
use fm27_foot_ca_core::{
    FootCaConfig, FootCaMode, FootCaScope, WeakFootCap, pack_config, unpack_config,
};
use loom::cell::UnsafeCell;
use loom::sync::Arc;
use loom::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use loom::thread;

// ============================================================================
// Model 1: B1 Publish-Before-Patch (OnceLock<HookRuntime> + armed)
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PublishedRuntime {
    orig_rca_addr: usize,
    orig_alloc_addr: usize,
    profile_tag: u32,
}

struct HookInstallState {
    runtime: UnsafeCell<PublishedRuntime>,
    runtime_set: AtomicBool,
    armed: AtomicBool,
}

unsafe impl Sync for HookInstallState {}

impl HookInstallState {
    fn new() -> Self {
        Self {
            runtime: UnsafeCell::new(PublishedRuntime {
                orig_rca_addr: 0,
                orig_alloc_addr: 0,
                profile_tag: 0,
            }),
            runtime_set: AtomicBool::new(false),
            armed: AtomicBool::new(false),
        }
    }
}

#[test]
fn loom_b1_publish_before_patch_zero_torn_or_uninit_reads() {
    const EXPECTED_RCA: usize = 0x1_8000_0000 + STEAM_27_2_0.rva_rca_solver;
    const EXPECTED_ALLOC: usize = 0x1_8000_0000 + STEAM_27_2_0.rva_alloc_wrapper;
    const EXPECTED_TAG: u32 = STEAM_27_2_0.pe_timestamp;

    let permutations = StdArc::new(StdAtomicUsize::new(0));
    let perms_clone = permutations.clone();

    loom::model(move || {
        perms_clone.fetch_add(1, StdOrdering::Relaxed);
        let state = Arc::new(HookInstallState::new());

        let r1_state = state.clone();
        let reader_rca = thread::spawn(move || {
            if r1_state.armed.load(Ordering::Acquire) {
                assert!(r1_state.runtime_set.load(Ordering::Acquire));
                let published = r1_state.runtime.with(|ptr| unsafe { *ptr });
                assert_eq!(published.orig_rca_addr, EXPECTED_RCA);
                assert_eq!(published.orig_alloc_addr, EXPECTED_ALLOC);
                assert_eq!(published.profile_tag, EXPECTED_TAG);
            }
        });

        let r2_state = state.clone();
        let reader_alloc = thread::spawn(move || {
            if r2_state.armed.load(Ordering::Acquire) {
                assert!(r2_state.runtime_set.load(Ordering::Acquire));
                let published = r2_state.runtime.with(|ptr| unsafe { *ptr });
                assert_eq!(published.orig_rca_addr, EXPECTED_RCA);
                assert_eq!(published.orig_alloc_addr, EXPECTED_ALLOC);
                assert_eq!(published.profile_tag, EXPECTED_TAG);
            }
        });

        // Installer: publish OnceLock<HookRuntime> payload BEFORE arming detours (`B1`).
        state.runtime.with_mut(|ptr| unsafe {
            *ptr = PublishedRuntime {
                orig_rca_addr: EXPECTED_RCA,
                orig_alloc_addr: EXPECTED_ALLOC,
                profile_tag: EXPECTED_TAG,
            };
        });
        state.runtime_set.store(true, Ordering::Release);
        state.armed.store(true, Ordering::Release);

        reader_rca.join().unwrap();
        reader_alloc.join().unwrap();
    });

    assert!(permutations.load(StdOrdering::Relaxed) > 0);
}

#[test]
#[should_panic]
fn loom_b1_negative_control_patch_before_publish_is_caught() {
    loom::model(|| {
        let state = Arc::new(HookInstallState::new());
        let reader_state = state.clone();

        let reader = thread::spawn(move || {
            if reader_state.armed.load(Ordering::Acquire) {
                assert!(reader_state.runtime_set.load(Ordering::Acquire));
            }
        });

        // Buggy v1.0.0 order: arm/patch FIRST, publish RUNTIME SECOND!
        state.armed.store(true, Ordering::Release);
        state.runtime_set.store(true, Ordering::Release);

        reader.join().unwrap();
    });
}

// ============================================================================
// Model 2: HotFootCaConfig Lock-Free Writer <-> Multi-Reader (A2)
// ============================================================================

#[test]
fn loom_hot_config_lock_free_writer_multi_reader_untorn_and_monotone() {
    let cfg0 = FootCaConfig {
        mode: FootCaMode::Full,
        scope: FootCaScope::Global,
    };
    let cfg1 = FootCaConfig {
        mode: FootCaMode::Mild,
        scope: FootCaScope::HumanClub,
    };
    let cfg2 = FootCaConfig {
        mode: FootCaMode::Custom(WeakFootCap::new(7).unwrap()),
        scope: FootCaScope::Global,
    };

    let stage_of = move |cfg: FootCaConfig| -> usize {
        if cfg == cfg0 {
            0
        } else if cfg == cfg1 {
            1
        } else if cfg == cfg2 {
            2
        } else {
            panic!("observed torn/unpublished FootCaConfig: {cfg:?}");
        }
    };

    let permutations = StdArc::new(StdAtomicUsize::new(0));
    let perms_clone = permutations.clone();

    loom::model(move || {
        perms_clone.fetch_add(1, StdOrdering::Relaxed);
        let packed = Arc::new(AtomicU32::new(pack_config(cfg0)));

        let r1 = packed.clone();
        let worker_1 = thread::spawn(move || {
            let raw_a = r1.load(Ordering::Acquire);
            let a = unpack_config(raw_a);
            assert_eq!(pack_config(a), raw_a);
            let raw_b = r1.load(Ordering::Acquire);
            let b = unpack_config(raw_b);
            assert_eq!(pack_config(b), raw_b);
            assert!(stage_of(b) >= stage_of(a));
        });

        let r2 = packed.clone();
        let worker_2 = thread::spawn(move || {
            let raw_a = r2.load(Ordering::Acquire);
            let a = unpack_config(raw_a);
            assert_eq!(pack_config(a), raw_a);
            let raw_b = r2.load(Ordering::Acquire);
            let b = unpack_config(raw_b);
            assert_eq!(pack_config(b), raw_b);
            assert!(stage_of(b) >= stage_of(a));
        });

        packed.store(pack_config(cfg1), Ordering::Release);
        packed.store(pack_config(cfg2), Ordering::Release);

        worker_1.join().unwrap();
        worker_2.join().unwrap();
        assert_eq!(unpack_config(packed.load(Ordering::Acquire)), cfg2);
    });

    assert!(permutations.load(StdOrdering::Relaxed) > 0);
}

#[test]
#[should_panic]
fn loom_hot_config_negative_control_split_atomics_tear_mode_and_scope() {
    loom::model(|| {
        let mode_atom = Arc::new(AtomicU32::new(3));
        let scope_atom = Arc::new(AtomicU32::new(0));

        let rm = mode_atom.clone();
        let rs = scope_atom.clone();
        let reader = thread::spawn(move || {
            let m = rm.load(Ordering::Acquire);
            let s = rs.load(Ordering::Acquire);
            assert!((m == 3 && s == 0) || (m == 2 && s == 1));
        });

        mode_atom.store(2, Ordering::Release);
        scope_atom.store(1, Ordering::Release);
        reader.join().unwrap();
    });
}

// ============================================================================
// Model 3: STARTED / RUNTIME / armed Fail-Closed Latch (CE-8)
// ============================================================================

const START_OK: i32 = 0;
const START_PRE_INSTALL_ERR: i32 = 1;
const START_ALREADY_RUNNING: i32 = 3;
const START_ACTIVATE_FAILED_LATCHED: i32 = 4;

struct StartupLatchModel {
    started: AtomicBool,
    runtime_ready: AtomicBool,
    armed: AtomicBool,
    runtime_owner: UnsafeCell<Option<usize>>,
    runtime_publishes: AtomicUsize,
}

unsafe impl Sync for StartupLatchModel {}

impl StartupLatchModel {
    fn new() -> Self {
        Self {
            started: AtomicBool::new(false),
            runtime_ready: AtomicBool::new(false),
            armed: AtomicBool::new(false),
            runtime_owner: UnsafeCell::new(None),
            runtime_publishes: AtomicUsize::new(0),
        }
    }

    /// Mirrors `lib.rs:fm27_foot_ca_start` + `worker_main` + `hooks::install_hooks`:
    /// - Pre-`install_hooks` failures (bad paths, bad config, spawn failure, module-wait timeout)
    ///   cleanly reset `started = false` before `RUNTIME` is ever touched.
    /// - Once `install_hooks` latches `RUNTIME`, activation failure leaves `armed = false`
    ///   (`active_mode_code() == 0`) and keeps `started = true` fail-closed (`CE-8`).
    fn try_start(&self, caller_id: usize, pre_install_ok: bool, activate_ok: bool) -> i32 {
        if self
            .started
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return START_ALREADY_RUNNING;
        }

        if !pre_install_ok {
            self.started.store(false, Ordering::Release);
            return START_PRE_INSTALL_ERR;
        }

        assert!(!self.runtime_ready.load(Ordering::Acquire));
        self.runtime_owner
            .with_mut(|ptr| unsafe { *ptr = Some(caller_id) });
        self.runtime_publishes.fetch_add(1, Ordering::Relaxed);
        self.runtime_ready.store(true, Ordering::Release);

        if !activate_ok {
            // Stay fail-closed (`armed` remains false -> active_mode_code() == 0).
            return START_ACTIVATE_FAILED_LATCHED;
        }

        self.armed.store(true, Ordering::Release);
        START_OK
    }
}

#[test]
fn loom_ce8_concurrent_start_single_winner_and_once_runtime_publish() {
    loom::model(|| {
        let latch = Arc::new(StartupLatchModel::new());

        let l1 = latch.clone();
        let t1 = thread::spawn(move || l1.try_start(1, true, true));

        let l2 = latch.clone();
        let t2 = thread::spawn(move || l2.try_start(2, true, true));

        let results = [
            latch.try_start(0, true, true),
            t1.join().unwrap(),
            t2.join().unwrap(),
        ];

        assert_eq!(results.iter().filter(|&&r| r == START_OK).count(), 1);
        assert_eq!(
            results
                .iter()
                .filter(|&&r| r == START_ALREADY_RUNNING)
                .count(),
            2
        );
        assert_eq!(latch.runtime_publishes.load(Ordering::Acquire), 1);
        assert!(latch.armed.load(Ordering::Acquire));
        let winning_caller = results.iter().position(|&r| r == START_OK).unwrap();
        assert_eq!(
            latch.runtime_owner.with(|ptr| unsafe { *ptr }),
            Some(winning_caller)
        );
    });
}

#[test]
fn loom_ce8_pre_install_retry_safe_and_post_publish_failure_keeps_armed_false() {
    loom::model(|| {
        let latch = Arc::new(StartupLatchModel::new());

        let l1 = latch.clone();
        let t1 = thread::spawn(move || l1.try_start(1, false, true));

        let l2 = latch.clone();
        let t2 = thread::spawn(move || l2.try_start(2, true, false));

        let r3 = latch.try_start(3, true, true);
        let r1 = t1.join().unwrap();
        let r2 = t2.join().unwrap();

        if r2 == START_ALREADY_RUNNING && r3 == START_ALREADY_RUNNING {
            assert_eq!(r1, START_PRE_INSTALL_ERR);
            assert!(!latch.runtime_ready.load(Ordering::Acquire));
            assert!(!latch.armed.load(Ordering::Acquire));

            assert_eq!(latch.try_start(99, true, true), START_OK);
            assert!(latch.armed.load(Ordering::Acquire));
            assert_eq!(latch.try_start(100, true, true), START_ALREADY_RUNNING);
        } else {
            assert_eq!(latch.runtime_publishes.load(Ordering::Acquire), 1);
            assert!(latch.runtime_ready.load(Ordering::Acquire));
            assert_eq!(latch.try_start(99, true, true), START_ALREADY_RUNNING);
            match (r2, r3) {
                (START_ACTIVATE_FAILED_LATCHED, START_ALREADY_RUNNING) => {
                    assert!(!latch.armed.load(Ordering::Acquire));
                }
                (START_ALREADY_RUNNING, START_OK) => {
                    assert!(latch.armed.load(Ordering::Acquire));
                }
                other => panic!("unexpected (r2, r3) outcome: {other:?}"),
            }
        }
    });
}

#[test]
#[should_panic]
fn loom_ce8_negative_control_resetting_started_after_publish_is_caught() {
    loom::model(|| {
        let latch = Arc::new(StartupLatchModel::new());

        let l1 = latch.clone();
        let t1 = thread::spawn(move || {
            if l1
                .started
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                l1.runtime_owner.with_mut(|ptr| unsafe { *ptr = Some(1) });
                l1.runtime_publishes.fetch_add(1, Ordering::Relaxed);
                l1.runtime_ready.store(true, Ordering::Release);
                l1.started.store(false, Ordering::Release);
            }
        });

        let _ = latch.try_start(2, true, true);
        t1.join().unwrap();
    });
}
