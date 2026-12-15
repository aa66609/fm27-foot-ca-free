//! `proptest-state-machine` stateful model-based tests with automatic shrinking.
//!
//! 1. **Fail-Closed `TempModFootGuard` & `+0x1B8` Strip Model (`A3`, `CE-7`, `F-01`)**:
//!    Drives real `fm27_foot_ca_core::policy` helpers across arbitrary transitions, proving
//!    zero overflow (`delta = i8::MIN`), exact first-match semantics (`0x1817bc3b5`, incl. `delta == 0`),
//!    exact Drop restoration, and **fail-closed ZERO mutations** whenever `byte_len > 256` (`F-01`).
//!
//! 2. **`HotFootCaConfig` File Watcher Model (`M2`, `CE-4`, `F-04`, `F-11`, `34feedf`, `A2`)**:
//!    Drives real `fm27_foot_ca_core::{pack_config, unpack_config, policy::fnv1a_64}` across
//!    `{WriteValid, WriteSameLenSameMtime, WriteInvalidSyntax, SimulateSharingViolation,
//!    DeleteFile, SimulateTransientIoErr, ClearFaults, Poll}` — proving `M2` lock retry, `CE-4`/`F-04`
//!    same-mtime reload up to 64 KiB, `F-11` ErrorKind-aware warnings, and `34feedf` isolation.

use std::sync::atomic::{AtomicU32, Ordering};

use fm27_foot_ca_core::math::{
    ATTR_BLOCK_LEN, ATTR_IDX_LEFT_FOOT, ATTR_IDX_RIGHT_FOOT, BPD_ATTRS_OFFSET, BPD_SIZE,
    POS_SLOT_COUNT,
};
use fm27_foot_ca_core::policy::{
    TEMP_MOD_MAX_BYTES, TEMP_MOD_MAX_ENTRIES, TempModEntry, decode_temp_mod_entry,
    encode_temp_mod_entry, fnv1a_64, is_foot_temp_mod_slot, strip_non_foot_temp_mods,
    strip_non_foot_temp_mods_in_bpd, temp_mod_entry_count,
};
use fm27_foot_ca_core::{
    FootCaConfig, FootCaMode, FootCaScope, MAX_WEAK_FOOT_RATING, MIN_WEAK_FOOT_RATING, WeakFootCap,
    pack_config, unpack_config,
};
use proptest::prelude::*;
use proptest_state_machine::{ReferenceStateMachine, StateMachineTest, prop_state_machine};

// ============================================================================
// State Machine 1: Fail-Closed TempModFootGuard & +0x1B8 Strip Model (A3, F-01)
// ============================================================================

#[derive(Clone, Debug)]
struct TempModRefState {
    orig_entries: Vec<u16>,
    live_entries: Vec<u16>,
    guard_active: bool,
    failed_closed: bool,
}

#[derive(Clone, Debug)]
enum TempModTransition {
    PushEntry {
        slot: u8,
        delta: i8,
    },
    AcquireGuard,
    StripNonFoot {
        seed: u8,
    },
    RestoreFootMods,
    ExceedMax128 {
        extra: usize,
        foot_delta: i8,
        non_foot_delta: i8,
    },
    Reset,
}

struct TempModRefMachine;

fn arb_biased_slot() -> impl Strategy<Value = u8> {
    prop_oneof![
        3 => Just(ATTR_IDX_LEFT_FOOT as u8),
        3 => Just(ATTR_IDX_RIGHT_FOOT as u8),
        2 => 0u8..15u8,
        6 => 15u8..39u8,
        6 => 41u8..69u8,
        2 => 69u8..=255u8,
    ]
}

fn arb_biased_delta() -> impl Strategy<Value = i8> {
    prop_oneof![
        3 => Just(0i8),
        3 => Just(i8::MIN),
        2 => Just(i8::MAX),
        2 => Just(-1i8),
        2 => Just(1i8),
        6 => any::<i8>(),
    ]
}

fn make_base_attrs(seed: u8) -> [i8; ATTR_BLOCK_LEN] {
    let mut attrs = [0i8; ATTR_BLOCK_LEN];
    for (i, slot) in attrs.iter_mut().enumerate() {
        *slot = match (i + usize::from(seed)) % 19 {
            0 => i8::MIN,
            1 => i8::MAX,
            2 => 0,
            3 => 1,
            4 => 100,
            _ => ((((i as u16 * 17) + u16::from(seed) * 13) % 100) + 1) as i8,
        };
    }
    attrs
}

fn oracle_strip_non_foot(orig: &[i8; ATTR_BLOCK_LEN], entries: &[u16]) -> [i8; ATTR_BLOCK_LEN] {
    let mut out = *orig;
    for slot in POS_SLOT_COUNT..ATTR_BLOCK_LEN {
        if slot == ATTR_IDX_LEFT_FOOT || slot == ATTR_IDX_RIGHT_FOOT {
            continue;
        }
        let first = entries
            .iter()
            .copied()
            .map(decode_temp_mod_entry)
            .find(|e| usize::from(e.slot) == slot);
        if let Some(entry) = first
            && entry.delta != 0
        {
            out[slot] = (i32::from(orig[slot]) - i32::from(entry.delta)).clamp(1, 100) as i8;
        }
    }
    out
}

impl ReferenceStateMachine for TempModRefMachine {
    type State = TempModRefState;
    type Transition = TempModTransition;

    fn init_state() -> BoxedStrategy<Self::State> {
        Just(TempModRefState {
            orig_entries: Vec::new(),
            live_entries: Vec::new(),
            guard_active: false,
            failed_closed: false,
        })
        .boxed()
    }

    fn transitions(state: &Self::State) -> BoxedStrategy<Self::Transition> {
        if state.guard_active {
            prop_oneof![
                5 => any::<u8>().prop_map(|seed| TempModTransition::StripNonFoot { seed }),
                4 => Just(TempModTransition::RestoreFootMods),
                1 => Just(TempModTransition::Reset),
            ]
            .boxed()
        } else {
            prop_oneof![
                6 => (arb_biased_slot(), arb_biased_delta())
                    .prop_map(|(slot, delta)| TempModTransition::PushEntry { slot, delta }),
                4 => Just(TempModTransition::AcquireGuard),
                3 => any::<u8>().prop_map(|seed| TempModTransition::StripNonFoot { seed }),
                2 => (1usize..=12usize, arb_biased_delta(), arb_biased_delta()).prop_map(
                    |(extra, foot_delta, non_foot_delta)| TempModTransition::ExceedMax128 {
                        extra,
                        foot_delta,
                        non_foot_delta,
                    },
                ),
                1 => Just(TempModTransition::Reset),
            ]
            .boxed()
        }
    }

    fn preconditions(state: &Self::State, transition: &Self::Transition) -> bool {
        match transition {
            TempModTransition::PushEntry { .. }
            | TempModTransition::AcquireGuard
            | TempModTransition::ExceedMax128 { .. } => !state.guard_active,
            TempModTransition::RestoreFootMods => state.guard_active,
            TempModTransition::StripNonFoot { .. } | TempModTransition::Reset => true,
        }
    }

    fn apply(mut state: Self::State, transition: &Self::Transition) -> Self::State {
        match *transition {
            TempModTransition::PushEntry { slot, delta } => {
                let raw = encode_temp_mod_entry(slot, delta);
                state.orig_entries.push(raw);
                state.live_entries.push(raw);
            }
            TempModTransition::AcquireGuard => {
                let byte_len = state.orig_entries.len() * 2;
                state.live_entries = state.orig_entries.clone();
                match temp_mod_entry_count(byte_len) {
                    Some(count) => {
                        state.failed_closed = false;
                        for raw in state.live_entries.iter_mut().take(count) {
                            let e = decode_temp_mod_entry(*raw);
                            if is_foot_temp_mod_slot(e.slot) && e.delta != 0 {
                                *raw = encode_temp_mod_entry(e.slot, 0);
                            }
                        }
                    }
                    None => {
                        // F-01: fail closed with ZERO mutations when byte_len > 256!
                        state.failed_closed = true;
                    }
                }
                state.guard_active = true;
            }
            TempModTransition::StripNonFoot { .. } => {}
            TempModTransition::RestoreFootMods => {
                state.live_entries = state.orig_entries.clone();
                state.guard_active = false;
                state.failed_closed = false;
            }
            TempModTransition::ExceedMax128 {
                extra,
                foot_delta,
                non_foot_delta,
            } => {
                while state.orig_entries.len() < TEMP_MOD_MAX_ENTRIES - 2 {
                    let idx = state.orig_entries.len();
                    let slot = (15 + (idx % 24)) as u8;
                    state
                        .orig_entries
                        .push(encode_temp_mod_entry(slot, non_foot_delta));
                }
                state
                    .orig_entries
                    .push(encode_temp_mod_entry(ATTR_IDX_LEFT_FOOT as u8, foot_delta));
                state
                    .orig_entries
                    .push(encode_temp_mod_entry(ATTR_IDX_RIGHT_FOOT as u8, foot_delta));
                for k in 0..extra {
                    let slot = if k % 2 == 0 {
                        ATTR_IDX_LEFT_FOOT as u8
                    } else {
                        45u8
                    };
                    state
                        .orig_entries
                        .push(encode_temp_mod_entry(slot, foot_delta));
                }
                state.live_entries = state.orig_entries.clone();
            }
            TempModTransition::Reset => {
                state.orig_entries.clear();
                state.live_entries.clear();
                state.guard_active = false;
                state.failed_closed = false;
            }
        }
        state
    }
}

struct ModelTempModGuard {
    guarded_count: usize,
    failed_closed: bool,
    saved_foot_entries: Vec<(usize, u16)>,
}

struct TempModSut {
    vec_mem: Vec<u16>,
    guard: Option<ModelTempModGuard>,
}

impl TempModSut {
    fn acquire_guard(&mut self) {
        assert!(self.guard.is_none());
        let byte_len = self.vec_mem.len() * 2;
        let Some(count) = temp_mod_entry_count(byte_len) else {
            self.guard = Some(ModelTempModGuard {
                guarded_count: 0,
                failed_closed: true,
                saved_foot_entries: Vec::new(),
            });
            return;
        };
        let mut saved_foot_entries = Vec::new();
        for (i, entry) in self.vec_mem.iter_mut().enumerate().take(count) {
            let raw = *entry;
            let decoded = decode_temp_mod_entry(raw);
            if is_foot_temp_mod_slot(decoded.slot) && decoded.delta != 0 {
                saved_foot_entries.push((i, raw));
                *entry = encode_temp_mod_entry(decoded.slot, 0);
            }
        }
        self.guard = Some(ModelTempModGuard {
            guarded_count: count,
            failed_closed: false,
            saved_foot_entries,
        });
    }

    fn drop_guard(&mut self) {
        if let Some(g) = self.guard.take() {
            for (idx, orig) in g.saved_foot_entries {
                self.vec_mem[idx] = orig;
            }
        }
    }
}

struct TempModStateMachineTest;

impl StateMachineTest for TempModStateMachineTest {
    type SystemUnderTest = TempModSut;
    type Reference = TempModRefMachine;

    fn init_test(ref_state: &TempModRefState) -> Self::SystemUnderTest {
        TempModSut {
            vec_mem: ref_state.live_entries.clone(),
            guard: None,
        }
    }

    fn apply(
        mut state: Self::SystemUnderTest,
        ref_state: &TempModRefState,
        transition: TempModTransition,
    ) -> Self::SystemUnderTest {
        match transition {
            TempModTransition::PushEntry { slot, delta } => {
                let raw = encode_temp_mod_entry(slot, delta);
                assert_eq!(decode_temp_mod_entry(raw), TempModEntry { slot, delta });
                state.vec_mem.push(raw);
            }
            TempModTransition::AcquireGuard => state.acquire_guard(),
            TempModTransition::StripNonFoot { seed } => {
                let base_attrs = make_base_attrs(seed);
                let active_len = state
                    .guard
                    .as_ref()
                    .map_or(state.vec_mem.len().min(TEMP_MOD_MAX_ENTRIES), |g| {
                        g.guarded_count
                    });
                let active_slice = &state.vec_mem[..active_len];

                let mut attrs = base_attrs;
                strip_non_foot_temp_mods(&mut attrs, active_slice);

                let expected = oracle_strip_non_foot(&base_attrs, active_slice);
                assert_eq!(attrs, expected);
                assert_eq!(&attrs[..POS_SLOT_COUNT], &base_attrs[..POS_SLOT_COUNT]);
                assert_eq!(attrs[ATTR_IDX_LEFT_FOOT], base_attrs[ATTR_IDX_LEFT_FOOT]);
                assert_eq!(attrs[ATTR_IDX_RIGHT_FOOT], base_attrs[ATTR_IDX_RIGHT_FOOT]);

                let mut bpd = [0xCCu8; BPD_SIZE];
                for (i, &val) in base_attrs.iter().enumerate() {
                    bpd[BPD_ATTRS_OFFSET + i] = val as u8;
                }
                strip_non_foot_temp_mods_in_bpd(&mut bpd, active_slice);
                assert_eq!(&bpd[0..BPD_ATTRS_OFFSET], &[0xCCu8; BPD_ATTRS_OFFSET]);
                assert_eq!(
                    &bpd[BPD_ATTRS_OFFSET + ATTR_BLOCK_LEN..BPD_SIZE],
                    &[0xCCu8; BPD_SIZE - (BPD_ATTRS_OFFSET + ATTR_BLOCK_LEN)]
                );
                for (i, &expected_attr) in expected.iter().enumerate() {
                    assert_eq!(bpd[BPD_ATTRS_OFFSET + i] as i8, expected_attr);
                }
            }
            TempModTransition::RestoreFootMods => {
                state.drop_guard();
                assert_eq!(state.vec_mem, ref_state.orig_entries);
            }
            TempModTransition::ExceedMax128 {
                extra,
                foot_delta,
                non_foot_delta,
            } => {
                while state.vec_mem.len() < TEMP_MOD_MAX_ENTRIES - 2 {
                    let idx = state.vec_mem.len();
                    let slot = (15 + (idx % 24)) as u8;
                    state
                        .vec_mem
                        .push(encode_temp_mod_entry(slot, non_foot_delta));
                }
                state
                    .vec_mem
                    .push(encode_temp_mod_entry(ATTR_IDX_LEFT_FOOT as u8, foot_delta));
                state
                    .vec_mem
                    .push(encode_temp_mod_entry(ATTR_IDX_RIGHT_FOOT as u8, foot_delta));
                for k in 0..extra {
                    let slot = if k % 2 == 0 {
                        ATTR_IDX_LEFT_FOOT as u8
                    } else {
                        45u8
                    };
                    state.vec_mem.push(encode_temp_mod_entry(slot, foot_delta));
                }
                let byte_len = state.vec_mem.len() * 2;
                assert!(byte_len > TEMP_MOD_MAX_BYTES);
                assert_eq!(temp_mod_entry_count(byte_len), None);
                assert_eq!(temp_mod_entry_count(byte_len + 1), None);
            }
            TempModTransition::Reset => {
                state.drop_guard();
                state.vec_mem.clear();
            }
        }
        state
    }

    fn check_invariants(state: &Self::SystemUnderTest, ref_state: &TempModRefState) {
        assert_eq!(state.vec_mem, ref_state.live_entries);
        assert_eq!(state.guard.is_some(), ref_state.guard_active);

        if let Some(ref g) = state.guard {
            assert_eq!(g.failed_closed, ref_state.failed_closed);
            assert_eq!(
                g.failed_closed,
                ref_state.orig_entries.len() * 2 > TEMP_MOD_MAX_BYTES
            );
            if g.failed_closed {
                assert_eq!(g.guarded_count, 0);
                assert_eq!(state.vec_mem, ref_state.orig_entries);
            } else {
                assert_eq!(g.guarded_count, ref_state.orig_entries.len());
                for &raw in &state.vec_mem {
                    let entry = decode_temp_mod_entry(raw);
                    if is_foot_temp_mod_slot(entry.slot) {
                        assert_eq!(entry.delta, 0);
                    }
                }
            }
        }
    }

    fn teardown(mut state: Self::SystemUnderTest, ref_state: TempModRefState) {
        state.drop_guard();
        assert_eq!(state.vec_mem, ref_state.orig_entries);
    }
}

// ============================================================================
// State Machine 2: HotFootCaConfig File Watcher Model (M2, CE-4, F-04, F-11)
// ============================================================================

#[derive(Clone, Debug, PartialEq, Eq)]
enum DiskFile {
    Missing,
    Present {
        content: String,
        mtime: u64,
        sharing_violation: bool,
        transient_stat_err: bool,
    },
}

#[derive(Clone, Debug)]
struct WatcherRefState {
    disk: DiskFile,
    clock_mtime: u64,
    active: FootCaConfig,
    last_observed_sig: Option<(u64, usize)>,
    last_observed_hash: Option<u64>,
    missing_logged: bool,
}

#[derive(Clone, Debug)]
enum WatcherTransition {
    WriteValid(FootCaConfig),
    WriteSameLenSameMtime { use_mild: bool },
    WriteInvalidSyntax(String),
    SimulateSharingViolation,
    DeleteFile,
    SimulateTransientIoErr,
    ClearFaults,
    Poll,
}

fn arb_cfg_for_watcher() -> impl Strategy<Value = FootCaConfig> {
    let mode = prop_oneof![
        1 => Just(FootCaMode::Off),
        1 => Just(FootCaMode::Observe),
        2 => Just(FootCaMode::Full),
        2 => Just(FootCaMode::Mild),
        3 => (MIN_WEAK_FOOT_RATING..=MAX_WEAK_FOOT_RATING)
            .prop_map(|r| FootCaMode::Custom(WeakFootCap::new(r).unwrap())),
    ];
    let scope = prop_oneof![Just(FootCaScope::Global), Just(FootCaScope::HumanClub)];
    (mode, scope).prop_map(|(mode, scope)| FootCaConfig { mode, scope })
}

fn arb_bad_cfg_text() -> impl Strategy<Value = String> {
    prop_oneof![
        Just("mode invalid_token\n".to_string()),
        Just("mode custom 0\nscope global\n".to_string()),
        Just("mode custom 21\nscope global\n".to_string()),
        Just("mode full\nmode mild\n".to_string()),
        Just("scope global\nscope human_club\n".to_string()),
        Just("unknown_directive 123\n".to_string()),
    ]
}

struct WatcherRefMachine;

impl ReferenceStateMachine for WatcherRefMachine {
    type State = WatcherRefState;
    type Transition = WatcherTransition;

    fn init_state() -> BoxedStrategy<Self::State> {
        arb_cfg_for_watcher()
            .prop_map(|initial| {
                let text = initial.serialize();
                let sig = (1u64, text.len());
                let hash = fnv1a_64(text.as_bytes());
                WatcherRefState {
                    disk: DiskFile::Present {
                        content: text,
                        mtime: 1,
                        sharing_violation: false,
                        transient_stat_err: false,
                    },
                    clock_mtime: 1,
                    active: initial,
                    last_observed_sig: Some(sig),
                    last_observed_hash: Some(hash),
                    missing_logged: false,
                }
            })
            .boxed()
    }

    fn transitions(_state: &Self::State) -> BoxedStrategy<Self::Transition> {
        prop_oneof![
            4 => arb_cfg_for_watcher().prop_map(WatcherTransition::WriteValid),
            4 => any::<bool>().prop_map(|use_mild| WatcherTransition::WriteSameLenSameMtime { use_mild }),
            3 => arb_bad_cfg_text().prop_map(WatcherTransition::WriteInvalidSyntax),
            3 => Just(WatcherTransition::SimulateSharingViolation),
            2 => Just(WatcherTransition::DeleteFile),
            3 => Just(WatcherTransition::SimulateTransientIoErr),
            3 => Just(WatcherTransition::ClearFaults),
            8 => Just(WatcherTransition::Poll),
        ]
        .boxed()
    }

    fn apply(mut state: Self::State, transition: &Self::Transition) -> Self::State {
        match transition {
            WatcherTransition::WriteValid(cfg) => {
                state.clock_mtime += 1;
                state.disk = DiskFile::Present {
                    content: cfg.serialize(),
                    mtime: state.clock_mtime,
                    sharing_violation: false,
                    transient_stat_err: false,
                };
            }
            WatcherTransition::WriteSameLenSameMtime { use_mild } => {
                let cfg = FootCaConfig {
                    mode: if *use_mild {
                        FootCaMode::Mild
                    } else {
                        FootCaMode::Full
                    },
                    scope: FootCaScope::Global,
                };
                let same_mtime = match state.disk {
                    DiskFile::Present { mtime, .. } => mtime,
                    DiskFile::Missing => state.clock_mtime,
                };
                state.disk = DiskFile::Present {
                    content: cfg.serialize(),
                    mtime: same_mtime,
                    sharing_violation: false,
                    transient_stat_err: false,
                };
            }
            WatcherTransition::WriteInvalidSyntax(bad) => {
                state.clock_mtime += 1;
                state.disk = DiskFile::Present {
                    content: bad.clone(),
                    mtime: state.clock_mtime,
                    sharing_violation: false,
                    transient_stat_err: false,
                };
            }
            WatcherTransition::SimulateSharingViolation => {
                if let DiskFile::Present {
                    ref mut sharing_violation,
                    ..
                } = state.disk
                {
                    *sharing_violation = true;
                }
            }
            WatcherTransition::DeleteFile => {
                state.disk = DiskFile::Missing;
            }
            WatcherTransition::SimulateTransientIoErr => {
                if let DiskFile::Present {
                    ref mut transient_stat_err,
                    ..
                } = state.disk
                {
                    *transient_stat_err = true;
                }
            }
            WatcherTransition::ClearFaults => {
                if let DiskFile::Present {
                    ref mut sharing_violation,
                    ref mut transient_stat_err,
                    ..
                } = state.disk
                {
                    *sharing_violation = false;
                    *transient_stat_err = false;
                }
            }
            WatcherTransition::Poll => match &state.disk {
                DiskFile::Missing => {
                    state.missing_logged = true;
                    state.last_observed_sig = None;
                    state.last_observed_hash = None;
                    if state.active.mode != FootCaMode::Off {
                        state.active = FootCaConfig::default();
                    }
                }
                DiskFile::Present {
                    transient_stat_err: true,
                    ..
                }
                | DiskFile::Present {
                    sharing_violation: true,
                    ..
                } => {}
                DiskFile::Present { content, mtime, .. } => {
                    state.missing_logged = false;
                    let sig = (*mtime, content.len());
                    let hash = fnv1a_64(content.as_bytes());
                    if state.last_observed_sig != Some(sig)
                        || state.last_observed_hash != Some(hash)
                    {
                        state.last_observed_sig = Some(sig);
                        state.last_observed_hash = Some(hash);
                        if let Ok(parsed) = FootCaConfig::parse_strict(content) {
                            state.active = parsed;
                        }
                    }
                }
            },
        }
        state
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FsError {
    NotFound,
    SharingViolation,
    TransientIo,
}

struct ModelHotConfigWatcher {
    disk: DiskFile,
    clock_mtime: u64,
    packed_cfg: AtomicU32,
    current: FootCaConfig,
    last_sig: Option<(u64, usize)>,
    last_hash: Option<u64>,
    missing_logged: bool,
    last_err: Option<FsError>,
    warn_count: usize,
    bug_commit_sig_before_read_m2: bool,
    bug_skip_content_hash_ce4: bool,
    bug_treat_io_err_as_not_found_34feedf: bool,
}

impl ModelHotConfigWatcher {
    fn new(initial: FootCaConfig) -> Self {
        let text = initial.serialize();
        let sig = (1u64, text.len());
        let hash = fnv1a_64(text.as_bytes());
        Self {
            disk: DiskFile::Present {
                content: text,
                mtime: 1,
                sharing_violation: false,
                transient_stat_err: false,
            },
            clock_mtime: 1,
            packed_cfg: AtomicU32::new(pack_config(initial)),
            current: initial,
            last_sig: Some(sig),
            last_hash: Some(hash),
            missing_logged: false,
            last_err: None,
            warn_count: 0,
            bug_commit_sig_before_read_m2: false,
            bug_skip_content_hash_ce4: false,
            bug_treat_io_err_as_not_found_34feedf: false,
        }
    }

    fn stat(&self) -> Result<(u64, usize), FsError> {
        match &self.disk {
            DiskFile::Missing => Err(FsError::NotFound),
            DiskFile::Present {
                transient_stat_err: true,
                ..
            } => Err(FsError::TransientIo),
            DiskFile::Present { content, mtime, .. } => Ok((*mtime, content.len())),
        }
    }

    fn read_to_string(&self) -> Result<String, FsError> {
        match &self.disk {
            DiskFile::Missing => Err(FsError::NotFound),
            DiskFile::Present {
                sharing_violation: true,
                ..
            } => Err(FsError::SharingViolation),
            DiskFile::Present { content, .. } => Ok(content.clone()),
        }
    }

    fn current_atomic(&self) -> FootCaConfig {
        unpack_config(self.packed_cfg.load(Ordering::Acquire))
    }

    fn poll_now(&mut self) -> FootCaConfig {
        match self.stat() {
            Ok(sig) => {
                self.missing_logged = false;
                if self.bug_skip_content_hash_ce4 && self.last_sig == Some(sig) {
                    return self.current;
                }
                if self.bug_commit_sig_before_read_m2 {
                    self.last_sig = Some(sig);
                }
                match self.read_to_string() {
                    Ok(text) => {
                        self.last_err = None;
                        let hash = fnv1a_64(text.as_bytes());
                        if self.last_sig == Some(sig) && self.last_hash == Some(hash) {
                            return self.current;
                        }
                        self.last_sig = Some(sig);
                        self.last_hash = Some(hash);
                        if let Ok(next) = FootCaConfig::parse_strict(&text)
                            && next != self.current
                        {
                            self.current = next;
                            self.packed_cfg.store(pack_config(next), Ordering::Release);
                        }
                    }
                    Err(e) => {
                        if self.last_err != Some(e) {
                            self.last_err = Some(e);
                            self.warn_count += 1;
                        }
                    }
                }
            }
            Err(FsError::NotFound) => {
                self.last_err = None;
                self.handle_not_found();
            }
            Err(e @ (FsError::TransientIo | FsError::SharingViolation)) => {
                if self.last_err != Some(e) {
                    self.last_err = Some(e);
                    self.warn_count += 1;
                }
                if self.bug_treat_io_err_as_not_found_34feedf {
                    self.handle_not_found();
                }
            }
        }
        self.current
    }

    fn handle_not_found(&mut self) {
        if !self.missing_logged || self.current.mode != FootCaMode::Off {
            self.missing_logged = true;
            self.last_sig = None;
            self.last_hash = None;
            if self.current.mode != FootCaMode::Off {
                self.current = FootCaConfig::default();
                self.packed_cfg
                    .store(pack_config(self.current), Ordering::Release);
            }
        }
    }
}

struct WatcherStateMachineTest;

impl StateMachineTest for WatcherStateMachineTest {
    type SystemUnderTest = ModelHotConfigWatcher;
    type Reference = WatcherRefMachine;

    fn init_test(ref_state: &WatcherRefState) -> Self::SystemUnderTest {
        ModelHotConfigWatcher::new(ref_state.active)
    }

    fn apply(
        mut state: Self::SystemUnderTest,
        ref_state: &WatcherRefState,
        transition: WatcherTransition,
    ) -> Self::SystemUnderTest {
        match transition {
            WatcherTransition::WriteValid(cfg) => {
                state.clock_mtime += 1;
                state.disk = DiskFile::Present {
                    content: cfg.serialize(),
                    mtime: state.clock_mtime,
                    sharing_violation: false,
                    transient_stat_err: false,
                };
            }
            WatcherTransition::WriteSameLenSameMtime { use_mild } => {
                let cfg = FootCaConfig {
                    mode: if use_mild {
                        FootCaMode::Mild
                    } else {
                        FootCaMode::Full
                    },
                    scope: FootCaScope::Global,
                };
                let same_mtime = match state.disk {
                    DiskFile::Present { mtime, .. } => mtime,
                    DiskFile::Missing => state.clock_mtime,
                };
                state.disk = DiskFile::Present {
                    content: cfg.serialize(),
                    mtime: same_mtime,
                    sharing_violation: false,
                    transient_stat_err: false,
                };
            }
            WatcherTransition::WriteInvalidSyntax(bad) => {
                state.clock_mtime += 1;
                state.disk = DiskFile::Present {
                    content: bad,
                    mtime: state.clock_mtime,
                    sharing_violation: false,
                    transient_stat_err: false,
                };
            }
            WatcherTransition::SimulateSharingViolation => {
                if let DiskFile::Present {
                    ref mut sharing_violation,
                    ..
                } = state.disk
                {
                    *sharing_violation = true;
                }
            }
            WatcherTransition::DeleteFile => {
                state.disk = DiskFile::Missing;
            }
            WatcherTransition::SimulateTransientIoErr => {
                if let DiskFile::Present {
                    ref mut transient_stat_err,
                    ..
                } = state.disk
                {
                    *transient_stat_err = true;
                }
            }
            WatcherTransition::ClearFaults => {
                if let DiskFile::Present {
                    ref mut sharing_violation,
                    ref mut transient_stat_err,
                    ..
                } = state.disk
                {
                    *sharing_violation = false;
                    *transient_stat_err = false;
                }
            }
            WatcherTransition::Poll => {
                let before_sig = state.last_sig;
                let before_hash = state.last_hash;
                let before_cfg = state.current;
                let is_locked = matches!(
                    state.disk,
                    DiskFile::Present {
                        sharing_violation: true,
                        transient_stat_err: false,
                        ..
                    }
                );
                let is_transient_stat = matches!(
                    state.disk,
                    DiskFile::Present {
                        transient_stat_err: true,
                        ..
                    }
                );

                let polled = state.poll_now();
                assert_eq!(polled, ref_state.active);

                if is_locked || is_transient_stat {
                    assert_eq!(state.last_sig, before_sig);
                    assert_eq!(state.last_hash, before_hash);
                    assert_eq!(state.current, before_cfg);
                }
                if let DiskFile::Present {
                    ref content,
                    sharing_violation: false,
                    transient_stat_err: false,
                    ..
                } = state.disk
                    && let Ok(expected_valid) = FootCaConfig::parse_strict(content)
                {
                    assert_eq!(state.current, expected_valid);
                }
            }
        }
        state
    }

    fn check_invariants(state: &Self::SystemUnderTest, ref_state: &WatcherRefState) {
        assert_eq!(state.current, ref_state.active);
        assert_eq!(state.current_atomic(), ref_state.active);
        assert_eq!(state.last_sig, ref_state.last_observed_sig);
        assert_eq!(state.last_hash, ref_state.last_observed_hash);
    }
}

fn state_machine_cfg() -> ProptestConfig {
    ProptestConfig {
        cases: 256,
        failure_persistence: None,
        ..ProptestConfig::default()
    }
}

prop_state_machine! {
    #![proptest_config(state_machine_cfg())]

    #[test]
    fn stateful_temp_mod_foot_guard_and_strip_model(sequential 1..40 => TempModStateMachineTest);

    #[test]
    fn stateful_hot_foot_ca_config_watcher_model(sequential 1..40 => WatcherStateMachineTest);
}

#[test]
fn temp_mod_deterministic_witnesses_cover_a3_first_match_i8_min_and_f01_fail_closed() {
    let mut sut = TempModSut {
        vec_mem: vec![
            encode_temp_mod_entry(16, 0),
            encode_temp_mod_entry(16, 25),
            encode_temp_mod_entry(17, i8::MIN),
            encode_temp_mod_entry(ATTR_IDX_LEFT_FOOT as u8, i8::MIN),
            encode_temp_mod_entry(ATTR_IDX_RIGHT_FOOT as u8, 12),
        ],
        guard: None,
    };
    let orig_vec = sut.vec_mem.clone();
    sut.acquire_guard();
    assert!(!sut.guard.as_ref().unwrap().failed_closed);
    assert_eq!(decode_temp_mod_entry(sut.vec_mem[3]).delta, 0);
    assert_eq!(decode_temp_mod_entry(sut.vec_mem[4]).delta, 0);

    let mut attrs = [50i8; ATTR_BLOCK_LEN];
    attrs[16] = 60;
    attrs[17] = 10;
    attrs[ATTR_IDX_LEFT_FOOT] = 100;
    attrs[ATTR_IDX_RIGHT_FOOT] = 80;
    strip_non_foot_temp_mods(&mut attrs, &sut.vec_mem);
    assert_eq!(attrs[16], 60);
    assert_eq!(attrs[17], 100);
    assert_eq!(attrs[ATTR_IDX_LEFT_FOOT], 100);
    assert_eq!(attrs[ATTR_IDX_RIGHT_FOOT], 80);

    sut.drop_guard();
    assert_eq!(sut.vec_mem, orig_vec);

    // F-01: byte_len > 256 MUST fail closed with ZERO mutations (never mutate prefix 0..128!)
    assert_eq!(
        temp_mod_entry_count(TEMP_MOD_MAX_BYTES),
        Some(TEMP_MOD_MAX_ENTRIES)
    );
    assert_eq!(temp_mod_entry_count(TEMP_MOD_MAX_BYTES + 2), None);
    assert_eq!(temp_mod_entry_count(3), None);

    let mut over_vec = vec![encode_temp_mod_entry(20, 5); TEMP_MOD_MAX_ENTRIES + 2];
    over_vec[10] = encode_temp_mod_entry(ATTR_IDX_LEFT_FOOT as u8, -15);
    over_vec[TEMP_MOD_MAX_ENTRIES] = encode_temp_mod_entry(ATTR_IDX_RIGHT_FOOT as u8, 20);
    let orig_over = over_vec.clone();

    let mut over_sut = TempModSut {
        vec_mem: over_vec,
        guard: None,
    };
    over_sut.acquire_guard();
    let g = over_sut.guard.as_ref().unwrap();
    assert!(g.failed_closed);
    assert_eq!(g.guarded_count, 0);
    assert_eq!(over_sut.vec_mem, orig_over);
    over_sut.drop_guard();
    assert_eq!(over_sut.vec_mem, orig_over);
}

#[test]
fn mutation_witnesses_prove_m2_ce4_f11_and_34feedf_are_strictly_enforced() {
    let full = FootCaConfig {
        mode: FootCaMode::Full,
        scope: FootCaScope::Global,
    };
    let mild = FootCaConfig {
        mode: FootCaMode::Mild,
        scope: FootCaScope::Global,
    };
    let custom6 = FootCaConfig {
        mode: FootCaMode::Custom(WeakFootCap::new(6).unwrap()),
        scope: FootCaScope::HumanClub,
    };

    // 1. M2 witness + F-11 distinct-error warn check
    let mut fixed = ModelHotConfigWatcher::new(full);
    let mut buggy_m2 = ModelHotConfigWatcher::new(full);
    buggy_m2.bug_commit_sig_before_read_m2 = true;
    buggy_m2.bug_skip_content_hash_ce4 = true;

    for w in [&mut fixed, &mut buggy_m2] {
        w.clock_mtime += 1;
        w.disk = DiskFile::Present {
            content: custom6.serialize(),
            mtime: w.clock_mtime,
            sharing_violation: true,
            transient_stat_err: false,
        };
        assert_eq!(w.poll_now(), full);
        assert_eq!(w.poll_now(), full); // repeated same error deduplicates
    }
    assert_eq!(fixed.warn_count, 1);
    // Distinct sequential error (TransientIo after SharingViolation) MUST emit a fresh warn (`F-11`)!
    if let DiskFile::Present {
        ref mut transient_stat_err,
        ..
    } = fixed.disk
    {
        *transient_stat_err = true;
    }
    assert_eq!(fixed.poll_now(), full);
    assert_eq!(fixed.warn_count, 2);

    for w in [&mut fixed, &mut buggy_m2] {
        if let DiskFile::Present {
            ref mut sharing_violation,
            ref mut transient_stat_err,
            ..
        } = w.disk
        {
            *sharing_violation = false;
            *transient_stat_err = false;
        }
    }
    assert_eq!(fixed.poll_now(), custom6);
    assert_eq!(buggy_m2.poll_now(), full);

    // 2. CE-4 witness: 23B "full" -> 23B "mild" at IDENTICAL mtime
    let mut fixed_ce4 = ModelHotConfigWatcher::new(full);
    let mut buggy_ce4 = ModelHotConfigWatcher::new(full);
    buggy_ce4.bug_skip_content_hash_ce4 = true;
    for w in [&mut fixed_ce4, &mut buggy_ce4] {
        w.disk = DiskFile::Present {
            content: mild.serialize(),
            mtime: 1,
            sharing_violation: false,
            transient_stat_err: false,
        };
    }
    assert_eq!(fixed_ce4.poll_now(), mild);
    assert_eq!(buggy_ce4.poll_now(), full);

    // 3. 34feedf witness: transient stat error MUST NOT flip Full -> Off
    let mut fixed_io = ModelHotConfigWatcher::new(full);
    let mut buggy_io = ModelHotConfigWatcher::new(full);
    buggy_io.bug_treat_io_err_as_not_found_34feedf = true;
    for w in [&mut fixed_io, &mut buggy_io] {
        w.disk = DiskFile::Present {
            content: full.serialize(),
            mtime: 1,
            sharing_violation: false,
            transient_stat_err: true,
        };
    }
    assert_eq!(fixed_io.poll_now(), full);
    assert_eq!(buggy_io.poll_now().mode, FootCaMode::Off);
}
