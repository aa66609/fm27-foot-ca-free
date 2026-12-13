//! Bounded `loom 0.7` concurrency protocol models for `B1` publish-before-patch,
//! `HotFootCaConfig` atomic `AtomicU32` publication (`A2`), and the `STARTED`/`RUNTIME` latch (`CE-8`).

use std::sync::Arc as StdArc;
use std::sync::atomic::{AtomicUsize as StdAtomicUsize, Ordering as StdOrdering};

use fm27_foot_ca_core::{FootCaConfig, FootCaMode, FootCaScope};
use loom::cell::UnsafeCell;
use loom::sync::Arc;
use loom::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use loom::thread;

#[inline]
const fn pack_cfg_model(cfg: FootCaConfig) -> u32 {
    let mode_bits = match cfg.mode {
        FootCaMode::Off => 0,
        FootCaMode::Observe => 1,
        FootCaMode::Mild => 2,
        FootCaMode::Full => 3,
        FootCaMode::Custom(v) => 4 | ((v as u32) << 8),
    };
    let scope_bits = match cfg.scope {
        FootCaScope::Global => 0,
        FootCaScope::HumanClub => 1 << 16,
    };
    mode_bits | scope_bits
}

#[inline]
const fn unpack_cfg_model(packed: u32) -> FootCaConfig {
    let mode = match packed & 0xFF {
        0 => FootCaMode::Off,
        1 => FootCaMode::Observe,
        2 => FootCaMode::Mild,
        3 => FootCaMode::Full,
        4 => {
            let v = ((packed >> 8) & 0xFF) as u8;
            if v >= 1 && v <= 20 {
                FootCaMode::Custom(v)
            } else {
                FootCaMode::Off
            }
        }
        _ => FootCaMode::Off,
    };
    let scope = if ((packed >> 16) & 1) != 0 {
        FootCaScope::HumanClub
    } else {
        FootCaScope::Global
    };
    FootCaConfig { mode, scope }
}

// ============================================================================
// Model 1: B1 Publish-Before-Patch (Release / Acquire)
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PublishedRuntime {
    orig_rca_addr: usize,
    orig_alloc_addr: usize,
    profile_tag: u32,
}

struct HookInstallState {
    runtime: UnsafeCell<PublishedRuntime>,
    orig_rca_addr: AtomicUsize,
    orig_alloc_addr: AtomicUsize,
    patched: AtomicBool,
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
            orig_rca_addr: AtomicUsize::new(0),
            orig_alloc_addr: AtomicUsize::new(0),
            patched: AtomicBool::new(false),
        }
    }
}

#[test]
fn loom_b1_publish_before_patch_zero_torn_or_uninit_reads() {
    const EXPECTED_RCA: usize = 0x1_817B_2410;
    const EXPECTED_ALLOC: usize = 0x1_817B_C2D0;
    const EXPECTED_TAG: u32 = 0x6B13_2166;

    let permutations = StdArc::new(StdAtomicUsize::new(0));
    let perms_clone = permutations.clone();

    loom::model(move || {
        perms_clone.fetch_add(1, StdOrdering::Relaxed);
        let state = Arc::new(HookInstallState::new());

        let r1_state = state.clone();
        let reader_rca = thread::spawn(move || {
            if r1_state.patched.load(Ordering::Acquire) {
                let published = r1_state.runtime.with(|ptr| unsafe { *ptr });
                assert_eq!(published.orig_rca_addr, EXPECTED_RCA);
                assert_eq!(published.orig_alloc_addr, EXPECTED_ALLOC);
                assert_eq!(published.profile_tag, EXPECTED_TAG);
                assert_eq!(r1_state.orig_rca_addr.load(Ordering::Acquire), EXPECTED_RCA);
            }
        });

        let r2_state = state.clone();
        let reader_alloc = thread::spawn(move || {
            if r2_state.patched.load(Ordering::Acquire) {
                let published = r2_state.runtime.with(|ptr| unsafe { *ptr });
                assert_eq!(published.orig_rca_addr, EXPECTED_RCA);
                assert_eq!(published.orig_alloc_addr, EXPECTED_ALLOC);
                assert_eq!(published.profile_tag, EXPECTED_TAG);
                assert_eq!(
                    r2_state.orig_alloc_addr.load(Ordering::Acquire),
                    EXPECTED_ALLOC
                );
            }
        });

        state.runtime.with_mut(|ptr| unsafe {
            *ptr = PublishedRuntime {
                orig_rca_addr: EXPECTED_RCA,
                orig_alloc_addr: EXPECTED_ALLOC,
                profile_tag: EXPECTED_TAG,
            };
        });
        state.orig_rca_addr.store(EXPECTED_RCA, Ordering::Release);
        state
            .orig_alloc_addr
            .store(EXPECTED_ALLOC, Ordering::Release);
        state.patched.store(true, Ordering::Release);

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
            if reader_state.patched.load(Ordering::Acquire) {
                let rca = reader_state.orig_rca_addr.load(Ordering::Acquire);
                assert_ne!(rca, 0);
            }
        });

        state.patched.store(true, Ordering::Release);
        state.orig_rca_addr.store(0x1_817B_2410, Ordering::Release);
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
        mode: FootCaMode::Custom(7),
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
            panic!("observed torn FootCaConfig: {cfg:?}");
        }
    };

    let permutations = StdArc::new(StdAtomicUsize::new(0));
    let perms_clone = permutations.clone();

    loom::model(move || {
        perms_clone.fetch_add(1, StdOrdering::Relaxed);
        let packed = Arc::new(AtomicU32::new(pack_cfg_model(cfg0)));

        let r1 = packed.clone();
        let worker_1 = thread::spawn(move || {
            let s_a = stage_of(unpack_cfg_model(r1.load(Ordering::Acquire)));
            let s_b = stage_of(unpack_cfg_model(r1.load(Ordering::Acquire)));
            assert!(s_b >= s_a);
        });

        let r2 = packed.clone();
        let worker_2 = thread::spawn(move || {
            let s_a = stage_of(unpack_cfg_model(r2.load(Ordering::Acquire)));
            let s_b = stage_of(unpack_cfg_model(r2.load(Ordering::Acquire)));
            assert!(s_b >= s_a);
        });

        packed.store(pack_cfg_model(cfg1), Ordering::Release);
        packed.store(pack_cfg_model(cfg2), Ordering::Release);

        worker_1.join().unwrap();
        worker_2.join().unwrap();
        assert_eq!(unpack_cfg_model(packed.load(Ordering::Acquire)), cfg2);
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
// Model 3: STARTED / RUNTIME Latch (CE-8)
// ============================================================================

const START_OK: i32 = 0;
const START_PRE_PUBLISH_ERR: i32 = 1;
const START_ALREADY_RUNNING: i32 = 3;
const START_ACTIVATE_FAILED_LATCHED: i32 = 4;

struct StartupLatchModel {
    started: AtomicBool,
    runtime_ready: AtomicBool,
    runtime_owner: UnsafeCell<Option<usize>>,
    runtime_publishes: AtomicUsize,
}

unsafe impl Sync for StartupLatchModel {}

impl StartupLatchModel {
    fn new() -> Self {
        Self {
            started: AtomicBool::new(false),
            runtime_ready: AtomicBool::new(false),
            runtime_owner: UnsafeCell::new(None),
            runtime_publishes: AtomicUsize::new(0),
        }
    }

    fn try_start(&self, caller_id: usize, pre_publish_ok: bool, activate_ok: bool) -> i32 {
        if self
            .started
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return START_ALREADY_RUNNING;
        }
        if !pre_publish_ok {
            self.started.store(false, Ordering::Release);
            return START_PRE_PUBLISH_ERR;
        }
        assert!(!self.runtime_ready.load(Ordering::Acquire));
        self.runtime_owner
            .with_mut(|ptr| unsafe { *ptr = Some(caller_id) });
        self.runtime_publishes.fetch_add(1, Ordering::Relaxed);
        self.runtime_ready.store(true, Ordering::Release);
        if !activate_ok {
            return START_ACTIVATE_FAILED_LATCHED;
        }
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
