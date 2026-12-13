//! `proptest-state-machine` shrinking protocol models for the `+0x1B8` `TempModFootGuard`
//! fail-closed lifecycle (`A3`, `F-01`) and `HotFootCaConfig` file watcher (`M2`, `CE-4`, `34feedf`).

use std::sync::atomic::{AtomicU32, Ordering};

use fm27_foot_ca_core::math::{
    ATTR_BLOCK_LEN, ATTR_IDX_LEFT_FOOT, ATTR_IDX_RIGHT_FOOT, BPD_ATTRS_OFFSET, BPD_SIZE,
};
use fm27_foot_ca_core::{FootCaConfig, FootCaMode, FootCaScope};
use proptest::prelude::*;
use proptest_state_machine::{ReferenceStateMachine, StateMachineTest, prop_state_machine};

const POS_SLOT_COUNT: usize = 15;
const TEMP_MOD_MAX_ENTRIES: usize = 128;
const TEMP_MOD_MAX_BYTES: usize = TEMP_MOD_MAX_ENTRIES * 2;

#[inline]
const fn encode_temp_mod_entry(slot: u8, delta: i8) -> u16 {
    (slot as u16) | (((delta as u8) as u16) << 8)
}

#[inline]
const fn decode_temp_mod_entry(raw: u16) -> (u8, i8) {
    ((raw & 0xFF) as u8, (raw >> 8) as u8 as i8)
}

#[inline]
const fn is_foot_slot(slot: u8) -> bool {
    let idx = slot as usize;
    idx == ATTR_IDX_LEFT_FOOT || idx == ATTR_IDX_RIGHT_FOOT
}

#[inline]
const fn fnv1a_64_model(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut i = 0;
    while i < bytes.len() {
        hash ^= bytes[i] as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        i += 1;
    }
    hash
}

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
// State Machine 1: Fail-Closed TempModFootGuard Protocol Model (A3, F-01)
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
            .find(|&(s, _)| usize::from(s) == slot);
        if let Some((_, delta)) = first
            && delta != 0
        {
            out[slot] = (i32::from(orig[slot]) - i32::from(delta)).clamp(1, 100) as i8;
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
                if byte_len > TEMP_MOD_MAX_BYTES {
                    // F-01 fail-closed: ZERO mutations when byte_len > 256!
                    state.failed_closed = true;
                } else {
                    state.failed_closed = false;
                    for raw in &mut state.live_entries {
                        let (slot, delta) = decode_temp_mod_entry(*raw);
                        if is_foot_slot(slot) && delta != 0 {
                            *raw = encode_temp_mod_entry(slot, 0);
                        }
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
                while state.orig_entries.len() < TEMP_MOD_MAX_ENTRIES - 1 {
                    let idx = state.orig_entries.len();
                    let slot = (15 + (idx % 24)) as u8;
                    state
                        .orig_entries
                        .push(encode_temp_mod_entry(slot, non_foot_delta));
                }
                state
                    .orig_entries
                    .push(encode_temp_mod_entry(ATTR_IDX_LEFT_FOOT as u8, foot_delta));
                for k in 0..extra {
                    let slot = if k % 2 == 0 {
                        ATTR_IDX_RIGHT_FOOT as u8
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
        if byte_len > TEMP_MOD_MAX_BYTES {
            self.guard = Some(ModelTempModGuard {
                failed_closed: true,
                saved_foot_entries: Vec::new(),
            });
            return;
        }
        let mut saved_foot_entries = Vec::new();
        for i in 0..self.vec_mem.len() {
            let raw = self.vec_mem[i];
            let (slot, delta) = decode_temp_mod_entry(raw);
            if is_foot_slot(slot) && delta != 0 {
                saved_foot_entries.push((i, raw));
                self.vec_mem[i] = encode_temp_mod_entry(slot, 0);
            }
        }
        self.guard = Some(ModelTempModGuard {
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
                assert_eq!(decode_temp_mod_entry(raw), (slot, delta));
                state.vec_mem.push(raw);
            }
            TempModTransition::AcquireGuard => state.acquire_guard(),
            TempModTransition::StripNonFoot { seed } => {
                let base_attrs = make_base_attrs(seed);
                let active_slice = if state.guard.as_ref().is_some_and(|g| g.failed_closed) {
                    &[][..]
                } else {
                    &state.vec_mem[..]
                };
                let expected = oracle_strip_non_foot(&base_attrs, active_slice);
                assert_eq!(&expected[..POS_SLOT_COUNT], &base_attrs[..POS_SLOT_COUNT]);
                assert_eq!(expected[ATTR_IDX_LEFT_FOOT], base_attrs[ATTR_IDX_LEFT_FOOT]);
                assert_eq!(
                    expected[ATTR_IDX_RIGHT_FOOT],
                    base_attrs[ATTR_IDX_RIGHT_FOOT]
                );
                let mut bpd = [0xCCu8; BPD_SIZE];
                for (i, &v) in expected.iter().enumerate() {
                    bpd[BPD_ATTRS_OFFSET + i] = v as u8;
                }
                assert_eq!(&bpd[0..BPD_ATTRS_OFFSET], &[0xCCu8; BPD_ATTRS_OFFSET]);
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
                while state.vec_mem.len() < TEMP_MOD_MAX_ENTRIES - 1 {
                    let idx = state.vec_mem.len();
                    let slot = (15 + (idx % 24)) as u8;
                    state
                        .vec_mem
                        .push(encode_temp_mod_entry(slot, non_foot_delta));
                }
                state
                    .vec_mem
                    .push(encode_temp_mod_entry(ATTR_IDX_LEFT_FOOT as u8, foot_delta));
                for k in 0..extra {
                    let slot = if k % 2 == 0 {
                        ATTR_IDX_RIGHT_FOOT as u8
                    } else {
                        45u8
                    };
                    state.vec_mem.push(encode_temp_mod_entry(slot, foot_delta));
                }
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
            if g.failed_closed {
                assert_eq!(state.vec_mem, ref_state.orig_entries);
            } else {
                for &raw in &state.vec_mem {
                    let (slot, delta) = decode_temp_mod_entry(raw);
                    if is_foot_slot(slot) {
                        assert_eq!(delta, 0);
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
// State Machine 2: HotFootCaConfig File Watcher Protocol Model (M2, CE-4, 34feedf)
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
        3 => (2u8..=20u8)
            .prop_filter("non-alias custom rating", |&r| r != 10)
            .prop_map(FootCaMode::Custom),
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
                let hash = fnv1a_64_model(text.as_bytes());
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
                    let hash = fnv1a_64_model(content.as_bytes());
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
}

impl ModelHotConfigWatcher {
    fn new(initial: FootCaConfig) -> Self {
        let text = initial.serialize();
        let sig = (1u64, text.len());
        let hash = fnv1a_64_model(text.as_bytes());
        Self {
            disk: DiskFile::Present {
                content: text,
                mtime: 1,
                sharing_violation: false,
                transient_stat_err: false,
            },
            clock_mtime: 1,
            packed_cfg: AtomicU32::new(pack_cfg_model(initial)),
            current: initial,
            last_sig: Some(sig),
            last_hash: Some(hash),
            missing_logged: false,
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
        unpack_cfg_model(self.packed_cfg.load(Ordering::Acquire))
    }

    fn poll_now(&mut self) -> FootCaConfig {
        match self.stat() {
            Ok(sig) => {
                self.missing_logged = false;
                if let Ok(text) = self.read_to_string() {
                    let hash = fnv1a_64_model(text.as_bytes());
                    if self.last_sig == Some(sig) && self.last_hash == Some(hash) {
                        return self.current;
                    }
                    self.last_sig = Some(sig);
                    self.last_hash = Some(hash);
                    if let Ok(next) = FootCaConfig::parse_strict(&text)
                        && next != self.current
                    {
                        self.current = next;
                        self.packed_cfg
                            .store(pack_cfg_model(next), Ordering::Release);
                    }
                }
            }
            Err(FsError::NotFound) => {
                if !self.missing_logged || self.current.mode != FootCaMode::Off {
                    self.missing_logged = true;
                    self.last_sig = None;
                    self.last_hash = None;
                    if self.current.mode != FootCaMode::Off {
                        self.current = FootCaConfig::default();
                        self.packed_cfg
                            .store(pack_cfg_model(self.current), Ordering::Release);
                    }
                }
            }
            Err(FsError::TransientIo | FsError::SharingViolation) => {}
        }
        self.current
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
                let polled = state.poll_now();
                assert_eq!(polled, ref_state.active);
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
