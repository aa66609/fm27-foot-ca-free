//! Hardcoded reference-oracle regression tests (`F-05` mutation killers) and stateless/metamorphic
//! property tests for `fm27_foot_ca_core`.
//!
//! Covers bugfix genealogy & counterexamples: `R2-01..R2-11`, `G-01..G-30`, `B3`, `A6`, `M1`/`M3`/`M4`,
//! `CE-1`, `CE-4`, `CE-6`, `CE-9`, `CE-10`, `CE-12`, and `F-05`.

use std::collections::{HashMap, HashSet};

use fm27_foot_ca_core::math::{
    ATTR_BLOCK_LEN, ATTR_IDX_LEFT_FOOT, ATTR_IDX_RIGHT_FOOT, AllocatorFootPlan, BPD_ATTRS_OFFSET,
    BPD_SIZE, DUAL_SHADOW_BOUNDARY_WINDOW, NATIVE_POS_EVAL_ORDER, NON_FOOT_ATTR_HIGH_LEN,
    NON_FOOT_ATTR_HIGH_START, NON_FOOT_ATTR_LOW_LEN, NON_FOOT_ATTR_LOW_START, POS_SLOT_COUNT,
    compute_dvar90, compute_pos_tax, copy_non_foot_attributes, f2_naive_feet, f2_strong100_feet,
    fam_rating_to_pct, select_allocator_feet, versatility_tax_raw,
};
use fm27_foot_ca_core::policy::{
    DUAL_SHADOW_RETRY_ERR_THRESHOLD, TEMP_MOD_MAX_BYTES, TEMP_MOD_MAX_ENTRIES,
    choose_dual_shadow_candidate, eval_cliff_safe_rca_policy, fnv1a_64, is_cached_best_pos_valid,
    resolve_best_pos, should_try_alt_shadow,
};
use fm27_foot_ca_core::profiles::{
    PROFILES, STEAM_27_2_0, STEAM_27_2_1, TRAMPOLINE_PROLOGUE_LEN, XGP_27_2_0, XGP_27_2_1,
    find_build_profile, format_supported_builds, select_profile, should_passthrough_rca_caller,
};
use fm27_foot_ca_core::{
    DEFAULT_FULL_CFG, DEFAULT_MILD_CFG, FootCaConfig, FootCaMode, FootCaScope, MAX_RAW_FOOT,
    MAX_WEAK_FOOT_RATING, MIN_WEAK_FOOT_RATING, RAW_FOOT_SCALE, WeakFootCap, format_parse_errors,
    pack_config, unpack_config,
};
use proptest::prelude::*;

/// Hardcoded golden thresholds (NEVER read from SUT constants so mutations ALWAYS fail!).
const EXPECTED_BOUNDARY_WINDOW: f64 = 5.0;
const EXPECTED_RETRY_ERR_THRESHOLD: u16 = 1;

fn prop_cfg() -> ProptestConfig {
    ProptestConfig {
        cases: 512,
        failure_persistence: None,
        ..ProptestConfig::default()
    }
}

// ============================================================================
// Reusable Strategies
// ============================================================================

fn arb_weak_foot_cap() -> impl Strategy<Value = WeakFootCap> {
    (MIN_WEAK_FOOT_RATING..=MAX_WEAK_FOOT_RATING)
        .prop_map(|r| WeakFootCap::new(r).expect("1..=20 must construct WeakFootCap"))
}

fn arb_mode() -> impl Strategy<Value = FootCaMode> {
    prop_oneof![
        1 => Just(FootCaMode::Off),
        1 => Just(FootCaMode::Observe),
        1 => Just(FootCaMode::Full),
        1 => Just(FootCaMode::Mild),
        4 => arb_weak_foot_cap().prop_map(FootCaMode::Custom),
    ]
}

fn arb_scope() -> impl Strategy<Value = FootCaScope> {
    prop_oneof![Just(FootCaScope::Global), Just(FootCaScope::HumanClub)]
}

fn arb_config() -> impl Strategy<Value = FootCaConfig> {
    (arb_mode(), arb_scope()).prop_map(|(mode, scope)| FootCaConfig { mode, scope })
}

fn arb_valid_positions() -> impl Strategy<Value = [i8; POS_SLOT_COUNT]> {
    prop::array::uniform15(1i8..=20i8)
}

fn arb_any_positions() -> impl Strategy<Value = [i8; POS_SLOT_COUNT]> {
    prop::array::uniform15(any::<i8>())
}

fn arb_edge_i32() -> impl Strategy<Value = i32> {
    prop_oneof![
        1 => Just(i32::MIN),
        1 => Just(i32::MIN + 1),
        1 => Just(-1_000_000),
        1 => Just(0),
        1 => Just(40),
        1 => Just(140),
        1 => Just(1638),
        1 => Just(i32::MAX - 1),
        1 => Just(i32::MAX),
        6 => any::<i32>(),
    ]
}

fn arb_edge_i16() -> impl Strategy<Value = i16> {
    prop_oneof![
        1 => Just(i16::MIN),
        1 => Just(-32767),
        1 => Just(-32568),
        1 => Just(-1),
        1 => Just(0),
        1 => Just(1),
        1 => Just(10),
        1 => Just(11),
        1 => Just(112),
        1 => Just(139),
        1 => Just(160),
        1 => Just(200),
        1 => Just(i16::MAX),
        8 => any::<i16>(),
    ]
}

fn arb_bpd() -> impl Strategy<Value = [u8; BPD_SIZE]> {
    prop::collection::vec(any::<u8>(), BPD_SIZE).prop_map(|v| {
        let mut arr = [0u8; BPD_SIZE];
        arr.copy_from_slice(&v);
        arr
    })
}

// ============================================================================
// Independent Reference Oracles (NEVER call SUT functions inside oracle!)
// ============================================================================

/// Verbatim native `FUN_1817b6040` (`0x1817B6280..0x1817B6325`) bit-shift familiarity loop.
fn ref_native_fam_rating_to_pct(rating: i8) -> f64 {
    if rating >= 18 {
        return 100.0;
    }
    let r = rating.max(1) as u8;
    let diff = 18u8 - r;
    let mut c83: i32 = 100;
    let mut c80: i32 = 1;
    let mut c75: u8 = 0;

    let mut rem = diff & 0xfe;
    while rem != 0 {
        let mut c77 = c75 + 2;
        if c75 == 2 {
            c77 = 1;
        }
        if c75 == 2 {
            c80 <<= 1;
        }
        c83 = (c83 - c80).max(1);
        c75 = if c77 == 3 { 0 } else { c77 };
        if c77 == 3 {
            c80 <<= 1;
        }
        c83 = (c83 - c80).max(1);
        rem -= 2;
    }
    if (diff & 1) != 0 {
        let shift = u32::from(c75 == 2);
        c83 = (c83 - (c80 << shift)).max(1);
    }
    c83 as f64
}

/// Independent reference transcription of native `FUN_1817b5410` (`0x1817B5410`) in `i64`.
fn ref_versatility_tax_raw(param_1: i32, param_2: u32) -> i32 {
    let has_gk = (param_2 & 1) != 0;
    let has_def = (param_2 & 0x1c) != 0;
    let has_dm = (param_2 & 0xe0) != 0;
    let has_mid = (param_2 & 0x700) != 0;
    let has_am = (param_2 & 0x3800) != 0;
    let has_st = (param_2 & 0x1c000) != 0;

    let line_count = i32::from(has_gk)
        + i32::from(has_def)
        + i32::from(has_dm)
        + i32::from(has_mid)
        + i32::from(has_am)
        + i32::from(has_st);
    let mid_bands = u32::from(has_dm) + u32::from(has_mid) + u32::from(has_am);

    let c7 = (i32::from((param_2 & 0x8924) != 0) - i32::from((param_2 & 0x11248) == 0)) + 2
        - i32::from((param_2 & 0x6490) == 0);
    let u5 =
        u32::from(has_st) + u32::from(has_def) + u32::from(has_gk) + 1 - u32::from(mid_bands == 0);
    let mut u4 = if has_gk && u5 >= 2 { u5 + 2 } else { u5 };
    if has_st && has_def && u4 < 3 {
        u4 = 3;
    }
    if has_am && has_dm && u4 < 2 {
        u4 = 2;
    }

    let mut total = i64::from(param_1) + i64::from((line_count + (c7 as i8 as i32)) * 3);
    if mid_bands >= 2 {
        total -= 3;
    }
    if (param_2 & 0x19b6c) != 0 {
        total -= 3;
    }
    if u4 > 1 {
        total += i64::from(u4 * u4 * (u4 + 1));
    }
    (total.clamp(0x28, 0x8c) - 0x28) as i32
}

/// Independent reference transcription of `compute_pos_tax` (`decomp_0x1817b6040.c:327-393`).
fn ref_compute_pos_tax(positions: &[i8; 15]) -> i32 {
    const MASKS: [u32; 15] = [
        0x0001, 0x0000, 0x0008, 0x0010, 0x0004, 0x0080, 0x0200, 0x0400, 0x0100, 0x1000, 0x2000,
        0x0800, 0x4000, 0x0040, 0x0020,
    ];
    let mut sum: i32 = 0;
    let mut mask_acc: u32 = 0;
    for (idx, &raw) in positions.iter().enumerate() {
        if idx == 1 || raw <= 9 {
            continue;
        }
        let b = raw as u8;
        if b >= 15 {
            mask_acc |= MASKS[idx];
        }
        sum += i32::from(b.wrapping_sub(10));
    }
    ref_versatility_tax_raw(sum, mask_acc)
}

/// Un-optimized verbatim reference transcription of native `FUN_1817bc2d0` best_pos loop.
fn ref_native_resolve_best_pos<F: FnMut(i8) -> i16>(
    positions: &[i8; POS_SLOT_COUNT],
    mut eval_rca: F,
) -> i8 {
    if positions[0] >= 15 {
        return 0;
    }
    let mut best_pos: i8 = -1;
    let mut best_rca: i16 = 0;
    let mut best_fam_fallback: i8 = 1;
    let mut c21: i8 = 1;
    for &pos in &[0i8, 4, 2, 3, 14, 13, 5, 8, 6, 7, 11, 9, 10, 12] {
        let fam = positions[pos as usize];
        let mut c16 = best_fam_fallback;
        if fam > 11 {
            let r = eval_rca(pos);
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
}

fn all_valid_modes() -> Vec<FootCaMode> {
    let mut modes = vec![
        FootCaMode::Off,
        FootCaMode::Observe,
        FootCaMode::Full,
        FootCaMode::Mild,
    ];
    for r in MIN_WEAK_FOOT_RATING..=MAX_WEAK_FOOT_RATING {
        modes.push(FootCaMode::Custom(WeakFootCap::new(r).unwrap()));
    }
    modes
}

// ============================================================================
// 0. Hardcoded Golden Oracles (F-05 Non-Vacuous Mutation Killers!)
// ============================================================================

#[test]
fn golden_constants_thresholds_and_eval_order_kill_constant_mutations_f05() {
    assert_eq!(BPD_SIZE, 0x50);
    assert_eq!(BPD_ATTRS_OFFSET, 0x08);
    assert_eq!(POS_SLOT_COUNT, 15);
    assert_eq!(ATTR_BLOCK_LEN, 69);
    assert_eq!(ATTR_IDX_LEFT_FOOT, 39);
    assert_eq!(ATTR_IDX_RIGHT_FOOT, 40);
    assert_eq!(NON_FOOT_ATTR_LOW_START, 0x17);
    assert_eq!(NON_FOOT_ATTR_LOW_LEN, 0x18);
    assert_eq!(NON_FOOT_ATTR_HIGH_START, 0x31);
    assert_eq!(NON_FOOT_ATTR_HIGH_LEN, 0x1C);
    assert_eq!(TEMP_MOD_MAX_ENTRIES, 128);
    assert_eq!(TEMP_MOD_MAX_BYTES, 256);
    assert_eq!(TRAMPOLINE_PROLOGUE_LEN, 19);
    assert_eq!(
        NATIVE_POS_EVAL_ORDER,
        [0, 4, 2, 3, 14, 13, 5, 8, 6, 7, 11, 9, 10, 12]
    );
    assert!(!NATIVE_POS_EVAL_ORDER.contains(&1));

    // Kills Mutant 2: DUAL_SHADOW_BOUNDARY_WINDOW = 0.0
    assert_eq!(DUAL_SHADOW_BOUNDARY_WINDOW, EXPECTED_BOUNDARY_WINDOW);
    assert_eq!(
        select_allocator_feet(50, 65, 50, 60.0),
        AllocatorFootPlan {
            primary: (50, 100),
            boundary_alt: Some((50, 65)),
        }
    );
    assert_eq!(
        select_allocator_feet(50, 65, 50, 59.99),
        AllocatorFootPlan {
            primary: (50, 100),
            boundary_alt: None,
        }
    );
    assert_eq!(
        select_allocator_feet(50, 60, 50, 65.0),
        AllocatorFootPlan {
            primary: (50, 60),
            boundary_alt: Some((50, 100)),
        }
    );
    assert_eq!(
        select_allocator_feet(50, 60, 50, 65.01),
        AllocatorFootPlan {
            primary: (50, 60),
            boundary_alt: None,
        }
    );

    // Kills Mutant 5: DUAL_SHADOW_RETRY_ERR_THRESHOLD = 999
    assert_eq!(
        DUAL_SHADOW_RETRY_ERR_THRESHOLD,
        EXPECTED_RETRY_ERR_THRESHOLD
    );
    assert!(!should_try_alt_shadow(140, 140));
    assert!(!should_try_alt_shadow(140, 141));
    assert!(!should_try_alt_shadow(140, 139));
    assert!(should_try_alt_shadow(140, 142));
    assert!(should_try_alt_shadow(140, 138));
}

#[test]
fn golden_versatility_tax_and_pos_tax_kill_zero_return_mutation_f05() {
    // Kills Mutant 1: versatility_tax_raw() -> 0
    assert_eq!(versatility_tax_raw(10, 0x4000), 0);
    assert_eq!(versatility_tax_raw(30, 0x4410), 38);
    assert_eq!(versatility_tax_raw(20, 0x4001), 69);
    assert_eq!(versatility_tax_raw(120, 0x7FFD), 100);
    assert_eq!(versatility_tax_raw(i32::MAX, 0x1), 100);
    assert_eq!(versatility_tax_raw(i32::MIN, 0x880), 0);

    let mut dc_mc_st = [1i8; 15];
    dc_mc_st[3] = 20;
    dc_mc_st[7] = 20;
    dc_mc_st[12] = 20;
    assert_eq!(compute_pos_tax(&dc_mc_st), 38);

    let mut gk_st = [1i8; 15];
    gk_st[0] = 20;
    gk_st[12] = 20;
    assert_eq!(compute_pos_tax(&gk_st), 69);

    let mut versatile = [1i8; 15];
    for idx in [0, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12] {
        versatile[idx] = 20;
    }
    assert_eq!(compute_pos_tax(&versatile), 100);
    assert_eq!(
        compute_dvar90(160, 12, &versatile).to_bits(),
        0x404E_E000_1000_0000u64
    );
}

#[test]
fn golden_verified_27_2_0_steam_and_xgp_rvas_kill_any_rva_perturbation_f05() {
    // Kills Mutant 6: STEAM_27_2_0.rva_rca_solver += 0x10 (and any bit flip in either 27.2.0 build).
    assert_eq!(STEAM_27_2_0.pe_timestamp, 0x6B13_2166);
    assert_eq!(STEAM_27_2_0.size_of_image, 0x17FC_C000);
    assert_eq!(STEAM_27_2_0.rva_rca_solver, 0x017B_2410);
    assert_eq!(STEAM_27_2_0.rva_alloc_wrapper, 0x017B_C2D0);
    assert_eq!(
        STEAM_27_2_0.all_rvas(),
        [
            0x017B_2410,
            0x017B_C2D0,
            0x037C_61D7,
            0x0177_11F2,
            0x02F9_3AF5,
            0x02F9_3B4E,
            0x02F9_5435,
            0x058C_9E40,
            0x04E7_BFE8,
            0x04E9_D6B8,
            0x04E9_6948,
            0x04EE_5638,
            0x04EE_5B68,
            0x0514_1848,
            0x0514_1D78,
            0x04CB_5E48,
            0x04CB_63B8,
            0x04F8_4D08,
            0x04E5_BDB8,
            0x04F6_FD88,
            0x0512_8D58,
        ]
    );

    assert_eq!(XGP_27_2_0.pe_timestamp, 0x6B13_23E5);
    assert_eq!(XGP_27_2_0.size_of_image, 0x1758_7000);
    assert_eq!(XGP_27_2_0.rva_rca_solver, 0x0165_A1A0);
    assert_eq!(XGP_27_2_0.rva_alloc_wrapper, 0x0166_4E90);
    assert_eq!(
        XGP_27_2_0.all_rvas(),
        [
            0x0165_A1A0,
            0x0166_4E90,
            0x0343_E872,
            0x0161_F26A,
            0x02CB_7728,
            0x02CB_778D,
            0x02CB_A139,
            0x0544_F1D0,
            0x04AA_8A98,
            0x04AC_4A98,
            0x04AB_FE38,
            0x04AF_83C8,
            0x04AF_88F8,
            0x04CF_C938,
            0x04CF_CE68,
            0x048F_6948,
            0x048F_6EB8,
            0x04B8_C3C8,
            0x04A8_A888,
            0x04B7_B028,
            0x04CE_6278,
        ]
    );
}

#[test]
fn golden_verified_27_2_1_steam_identity_prologues_and_rvas_f05() {
    assert_eq!(STEAM_27_2_1.id, "steam-27.2.1");
    assert_eq!(STEAM_27_2_1.display_name, "FM27 27.2.1 (Steam)");
    assert_eq!(STEAM_27_2_1.pe_timestamp, 0x6B1B_D38E);
    assert_eq!(STEAM_27_2_1.size_of_image, 0x188F_F000);
    assert_eq!(
        STEAM_27_2_1.prologue_rca,
        [
            0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81,
            0xEC, 0x68, 0x04, 0x00, 0x00,
        ]
    );
    assert_eq!(
        STEAM_27_2_1.prologue_alloc,
        [
            0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81,
            0xEC, 0xA8, 0x01, 0x00, 0x00,
        ]
    );
    assert_eq!(STEAM_27_2_1.rva_rca_solver, 0x017B_2850);
    assert_eq!(STEAM_27_2_1.rva_alloc_wrapper, 0x017B_C710);
    assert_eq!(
        STEAM_27_2_1.all_rvas(),
        [
            0x017B_2850,
            0x017B_C710,
            0x037C_6547,
            0x0177_1632,
            0x02F9_3E65,
            0x02F9_3EBE,
            0x02F9_57A5,
            0x058C_AE40,
            0x04E7_CFE8,
            0x04E9_E6B8,
            0x04E9_7948,
            0x04EE_6638,
            0x04EE_6B68,
            0x0514_2848,
            0x0514_2D78,
            0x04CB_6E48,
            0x04CB_73B8,
            0x04F8_5D08,
            0x04E5_CDB8,
            0x04F7_0D88,
            0x0512_9D58,
        ]
    );
}

#[test]
fn golden_verified_27_2_1_xgp_identity_prologues_and_rvas_f05() {
    assert_eq!(XGP_27_2_1.id, "xgp-27.2.1");
    assert_eq!(XGP_27_2_1.display_name, "FM27 27.2.1 (Xbox Game Pass)");
    assert_eq!(XGP_27_2_1.pe_timestamp, 0x6B1B_D113);
    assert_eq!(XGP_27_2_1.size_of_image, 0x178F_4000);
    assert_eq!(
        XGP_27_2_1.prologue_rca,
        [
            0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81,
            0xEC, 0x68, 0x04, 0x00, 0x00,
        ]
    );
    assert_eq!(
        XGP_27_2_1.prologue_alloc,
        [
            0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81,
            0xEC, 0x98, 0x01, 0x00, 0x00,
        ]
    );
    assert_eq!(XGP_27_2_1.rva_rca_solver, 0x0165_B3E0);
    assert_eq!(XGP_27_2_1.rva_alloc_wrapper, 0x0166_60D0);
    assert_eq!(
        XGP_27_2_1.all_rvas(),
        [
            0x0165_B3E0,
            0x0166_60D0,
            0x0343_FA12,
            0x0162_04AA,
            0x02CB_88C8,
            0x02CB_892D,
            0x02CB_B2D9,
            0x0544_F1D0,
            0x04AA_8AD8,
            0x04AC_4AD8,
            0x04AB_FE78,
            0x04AF_8408,
            0x04AF_8938,
            0x04CF_C978,
            0x04CF_CEA8,
            0x048F_6948,
            0x048F_6EB8,
            0x04B8_C408,
            0x04A8_A8C8,
            0x04B7_B068,
            0x04CE_62B8,
        ]
    );
}

// ============================================================================
// 1. Config, WeakFootCap, Packing & Strict Parser (CE-6, G-09, A6)
// ============================================================================

#[test]
fn config_abi_codes_and_48_state_bijection_are_globally_unique_ce6() {
    let modes = all_valid_modes();
    assert_eq!(modes.len(), 24);
    let scopes = [FootCaScope::Global, FootCaScope::HumanClub];

    let mut abi_codes = HashSet::new();
    let mut packed_set = HashSet::new();
    let mut serialized_set = HashSet::new();
    let mut hash_set = HashSet::new();

    for &mode in &modes {
        assert!(abi_codes.insert(mode.abi_code()));
        assert_eq!(mode.label(), mode.format_value());
        assert_eq!(mode.label(), mode.to_string());
        assert_eq!(mode.is_mutating(), mode.f_ref_raw().is_some());
        if let Some(f_ref) = mode.f_ref_raw() {
            assert!((5..=100).contains(&f_ref));
            assert_eq!(f_ref % (RAW_FOOT_SCALE as i8), 0);
        }

        for &scope in &scopes {
            let cfg = FootCaConfig { mode, scope };
            let ser = cfg.serialize();
            assert!(serialized_set.insert(ser.clone()));
            assert_eq!(FootCaConfig::parse_strict(&ser), Ok(cfg));

            let packed = pack_config(cfg);
            assert!(packed_set.insert(packed));
            assert_eq!(unpack_config(packed), cfg);

            assert!(hash_set.insert(fnv1a_64(ser.as_bytes())));
        }
    }

    assert_eq!(abi_codes.len(), 24);
    assert_eq!(packed_set.len(), 48);
    assert_eq!(serialized_set.len(), 48);
    assert_eq!(hash_set.len(), 48);
    assert_eq!(pack_config(FootCaConfig::default()), 0);
    assert_eq!(unpack_config(0), FootCaConfig::default());
}

#[test]
fn bundled_presets_match_embedded_defaults_a6() {
    let full = FootCaConfig::parse_strict(DEFAULT_FULL_CFG).expect("DEFAULT_FULL_CFG");
    let mild = FootCaConfig::parse_strict(DEFAULT_MILD_CFG).expect("DEFAULT_MILD_CFG");
    assert_eq!(
        full,
        FootCaConfig {
            mode: FootCaMode::Full,
            scope: FootCaScope::Global
        }
    );
    assert_eq!(
        mild,
        FootCaConfig {
            mode: FootCaMode::Mild,
            scope: FootCaScope::Global
        }
    );
    assert_eq!(
        FootCaConfig::parse_strict(include_str!("../../presets/foot_ca_free.full.cfg")),
        Ok(full)
    );
    assert_eq!(
        FootCaConfig::parse_strict(include_str!("../../presets/foot_ca_free.mild.cfg")),
        Ok(mild)
    );
    assert_eq!(
        FootCaConfig::parse_strict(include_str!("../../presets/foot_ca_free.observe.cfg")),
        Ok(FootCaConfig {
            mode: FootCaMode::Observe,
            scope: FootCaScope::Global
        })
    );
}

proptest! {
    #![proptest_config(prop_cfg())]

    #[test]
    fn prop_weak_foot_cap_validation_clamping_and_raw_scaling(raw in any::<u8>()) {
        let cap = WeakFootCap::new(raw);
        let clamped = WeakFootCap::clamped(raw);
        prop_assert!((MIN_WEAK_FOOT_RATING..=MAX_WEAK_FOOT_RATING).contains(&clamped.get()));
        prop_assert!((5..=MAX_RAW_FOOT).contains(&clamped.raw_foot()));

        if (MIN_WEAK_FOOT_RATING..=MAX_WEAK_FOOT_RATING).contains(&raw) {
            let c = cap.expect("1..=20 must be valid");
            prop_assert_eq!(c.get(), raw);
            prop_assert_eq!(c.raw_foot(), (raw * RAW_FOOT_SCALE) as i8);
            prop_assert_eq!(WeakFootCap::try_from(raw), Ok(c));
            prop_assert_eq!(clamped, c);
            prop_assert_eq!(c.to_string(), raw.to_string());
        } else {
            prop_assert!(cap.is_none());
            prop_assert_eq!(WeakFootCap::try_from(raw), Err(raw));
            if raw < MIN_WEAK_FOOT_RATING {
                prop_assert_eq!(clamped, WeakFootCap::MIN);
            } else {
                prop_assert_eq!(clamped, WeakFootCap::MAX);
            }
        }
    }

    #[test]
    fn prop_config_serialize_parse_and_pack_unpack_roundtrip(
        cfg in arb_config(),
        use_bom in any::<bool>(),
        use_crlf in any::<bool>(),
        uppercase in any::<bool>(),
        upper_noise in any::<u16>(),
    ) {
        let canonical = cfg.serialize();
        prop_assert_eq!(FootCaConfig::parse_strict(&canonical), Ok(cfg));

        let mut mode_tok = cfg.mode.label();
        let mut scope_tok = cfg.scope.as_str().to_string();
        if uppercase {
            mode_tok.make_ascii_uppercase();
            scope_tok.make_ascii_uppercase();
        }
        let nl = if use_crlf { "\r\n" } else { "\n" };
        let bom = if use_bom { "\u{FEFF}" } else { "" };
        let decorated = format!(
            "{bom}# comment header{nl}  MODE\t{mode_tok} # inline mode{nl}SCOPE {scope_tok} # inline scope{nl}"
        );
        prop_assert_eq!(FootCaConfig::parse_strict(&decorated), Ok(cfg));

        let packed = pack_config(cfg);
        prop_assert_eq!(packed & 0xFFFE_0000, 0);
        prop_assert_eq!(unpack_config(packed), cfg);
        let noisy = packed | ((u32::from(upper_noise) << 17) & 0xFFFE_0000);
        prop_assert_eq!(unpack_config(noisy), cfg);
    }

    #[test]
    fn prop_unpack_config_total_and_fails_closed_on_invalid_tags_or_caps(raw in any::<u32>()) {
        let cfg = unpack_config(raw);
        let tag = raw & 0xFF;
        let payload = ((raw >> 8) & 0xFF) as u8;
        let expected_mode = match tag {
            0 => FootCaMode::Off,
            1 => FootCaMode::Observe,
            2 => FootCaMode::Mild,
            3 => FootCaMode::Full,
            4 => match WeakFootCap::new(payload) {
                Some(cap) => FootCaMode::Custom(cap),
                None => FootCaMode::Off,
            },
            _ => FootCaMode::Off,
        };
        let expected_scope = if ((raw >> 16) & 1) != 0 {
            FootCaScope::HumanClub
        } else {
            FootCaScope::Global
        };
        prop_assert_eq!(cfg, FootCaConfig { mode: expected_mode, scope: expected_scope });
        prop_assert_eq!(unpack_config(pack_config(cfg)), cfg);
    }

    #[test]
    fn prop_parse_strict_fuzz_never_panics_and_rejects_malformed_constructs(
        fuzz in ".*",
        bad_custom in prop_oneof![Just(0u16), 21u16..=65535u16],
        bad_token in "[a-zA-Z0-9_]{1,12}".prop_filter("not a valid mode", |s| {
            !matches!(s.to_ascii_lowercase().as_str(), "off" | "disabled" | "observe" | "dry_run" | "full" | "1" | "mild" | "10" | "custom")
        }),
        cfg1 in arb_config(),
        cfg2 in arb_config(),
    ) {
        match FootCaConfig::parse_strict(&fuzz) {
            Ok(parsed) => {
                prop_assert_eq!(FootCaConfig::parse_strict(&parsed.serialize()), Ok(parsed));
                prop_assert_eq!(unpack_config(pack_config(parsed)), parsed);
            }
            Err(errs) => {
                prop_assert!(!errs.is_empty());
                for e in &errs {
                    prop_assert!(e.line >= 1);
                    prop_assert!(!e.message.is_empty());
                }
                let formatted = format_parse_errors(&errs);
                prop_assert!(formatted.contains("line "));
            }
        }

        let out_of_range = format!("mode custom {bad_custom}\n");
        prop_assert!(FootCaConfig::parse_strict(&out_of_range).is_err());

        let bad_mode = format!("mode {bad_token}\n");
        prop_assert!(FootCaConfig::parse_strict(&bad_mode).is_err());

        let dup_mode = format!("mode {}\nmode {}\n", cfg1.mode, cfg2.mode);
        prop_assert!(FootCaConfig::parse_strict(&dup_mode).is_err());

        let dup_scope = format!("scope {}\nscope {}\n", cfg1.scope, cfg2.scope);
        prop_assert!(FootCaConfig::parse_strict(&dup_scope).is_err());

        let extra_tok = format!("mode {} extra\n", cfg1.mode);
        prop_assert!(FootCaConfig::parse_strict(&extra_tok).is_err());

        let double_bom = format!("\u{FEFF}\u{FEFF}{}", cfg1.serialize());
        prop_assert!(FootCaConfig::parse_strict(&double_bom).is_err());

        let bare_cr = format!("mode {}\rscope {}", cfg1.mode, cfg1.scope);
        prop_assert!(FootCaConfig::parse_strict(&bare_cr).is_err());
    }
}

// ============================================================================
// 2. Familiarity Percentage, Versatility Tax & dVar90 (CE-9, M4)
// ============================================================================

#[test]
fn fam_rating_to_pct_exhaustive_256_bit_exact_to_native_loop() {
    const GOLDEN_1_TO_18: [f64; 18] = [
        1.0, 1.0, 1.0, 8.0, 24.0, 40.0, 56.0, 64.0, 72.0, 80.0, 84.0, 88.0, 92.0, 94.0, 96.0, 98.0,
        99.0, 100.0,
    ];
    for (idx, &expected) in GOLDEN_1_TO_18.iter().enumerate() {
        assert_eq!(fam_rating_to_pct((idx + 1) as i8), expected);
    }

    let mut prev = 0.0f64;
    for r in i8::MIN..=i8::MAX {
        let got = fam_rating_to_pct(r);
        let expected = ref_native_fam_rating_to_pct(r);
        assert_eq!(got.to_bits(), expected.to_bits(), "mismatch at r={r}");
        assert!((1.0..=100.0).contains(&got));
        assert!(got >= prev);
        prev = got;
    }
}

proptest! {
    #![proptest_config(prop_cfg())]

    #[test]
    fn prop_fam_rating_to_pct_monotone_bounded_and_bit_exact(a in any::<i8>(), b in any::<i8>()) {
        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
        let flo = fam_rating_to_pct(lo);
        let fhi = fam_rating_to_pct(hi);
        prop_assert!((1.0..=100.0).contains(&flo));
        prop_assert!((1.0..=100.0).contains(&fhi));
        prop_assert_eq!(flo.fract(), 0.0);
        prop_assert_eq!(fhi.fract(), 0.0);
        prop_assert!(flo <= fhi);
        prop_assert_eq!(flo.to_bits(), ref_native_fam_rating_to_pct(lo).to_bits());
        prop_assert_eq!(fhi.to_bits(), ref_native_fam_rating_to_pct(hi).to_bits());
    }

    #[test]
    fn prop_versatility_tax_raw_matches_oracle_no_overflow_ce9_and_monotone(
        p1_a in arb_edge_i32(),
        p1_b in arb_edge_i32(),
        mask in any::<u32>(),
        high_noise in any::<u16>(),
    ) {
        let (lo, hi) = if p1_a <= p1_b { (p1_a, p1_b) } else { (p1_b, p1_a) };
        let t_lo = versatility_tax_raw(lo, mask);
        let t_hi = versatility_tax_raw(hi, mask);
        prop_assert_eq!(t_lo, ref_versatility_tax_raw(lo, mask));
        prop_assert_eq!(t_hi, ref_versatility_tax_raw(hi, mask));
        prop_assert!((0..=100).contains(&t_lo));
        prop_assert!((0..=100).contains(&t_hi));
        prop_assert!(t_lo <= t_hi);

        let masked_hi = (mask & 0x1_FFFF) | ((u32::from(high_noise) << 17) & !0x1_FFFF);
        prop_assert_eq!(versatility_tax_raw(lo, masked_hi), t_lo);
    }

    #[test]
    fn prop_compute_pos_tax_matches_oracle_sw_invariant_and_monotone(
        valid_pos in arb_valid_positions(),
        any_pos in arb_any_positions(),
        sw_override in any::<i8>(),
        bump_idx in (0usize..POS_SLOT_COUNT).prop_filter("non-SW slot", |&i| i != 1),
        bump_delta in 0i8..=19i8,
    ) {
        let tax_any = compute_pos_tax(&any_pos);
        prop_assert_eq!(tax_any, ref_compute_pos_tax(&any_pos));
        prop_assert!((0..=100).contains(&tax_any));

        let mut sw_mut = any_pos;
        sw_mut[1] = sw_override;
        prop_assert_eq!(compute_pos_tax(&sw_mut), tax_any);

        let base = compute_pos_tax(&valid_pos);
        let mut raised = valid_pos;
        raised[bump_idx] = (valid_pos[bump_idx].saturating_add(bump_delta)).min(20);
        prop_assert!(compute_pos_tax(&raised) >= base);
    }

    #[test]
    fn prop_compute_dvar90_finite_bounded_monotone_and_independent_oracle_m4(
        ca_a in arb_edge_i16(),
        ca_b in arb_edge_i16(),
        best_pos in any::<i8>(),
        positions in arb_any_positions(),
    ) {
        let (ca_lo, ca_hi) = if ca_a <= ca_b { (ca_a, ca_b) } else { (ca_b, ca_a) };
        let d_lo = compute_dvar90(ca_lo, best_pos, &positions);
        let d_hi = compute_dvar90(ca_hi, best_pos, &positions);

        prop_assert!(d_lo.is_finite());
        prop_assert!(d_hi.is_finite());
        prop_assert!((30.25..=80.0).contains(&d_lo));
        prop_assert!((30.25..=80.0).contains(&d_hi));
        prop_assert!(d_lo <= d_hi);

        let fam = if (0..POS_SLOT_COUNT as i8).contains(&best_pos) {
            positions[best_pos as usize]
        } else {
            20
        };
        let ratio = ((100.0f64 / ref_native_fam_rating_to_pct(fam)) as f32).clamp(0.75f32, 1.25f32);
        let ca_adj = (((ca_lo as i32) as f32 * ratio) as i16).clamp(1, 200) as i32;
        let tax_ded = (ca_adj / 4).min(ref_compute_pos_tax(&positions) / 3);
        let expected = ((((ca_adj - tax_ded) as f32) / 20.0f32 + 6.0f32) as f64) * 5.0;
        prop_assert_eq!(d_lo.to_bits(), expected.to_bits());
    }
}

#[test]
fn compute_dvar90_preserves_m4_ca112_f32_rounding_witness() {
    let mut st = [1i8; POS_SLOT_COUNT];
    st[12] = 20;
    let d112 = compute_dvar90(112, 12, &st);
    assert!(d112 > 58.0);
    assert_eq!(
        d112.to_bits(),
        ((((112.0f32 / 20.0f32) + 6.0f32) as f64) * 5.0).to_bits()
    );
}

// ============================================================================
// 3. F2 Foot Transforms & Allocator Foot Selector (R2-01, CE-10, G-01, G-25)
// ============================================================================

proptest! {
    #![proptest_config(prop_cfg())]

    #[test]
    fn prop_f2_feet_and_selector_metamorphic_properties(
        lf in 1i8..=100i8,
        rf in 1i8..=100i8,
        f_ref in 5i8..=100i8,
        dvar90 in 30.25f64..=80.0f64,
    ) {
        let naive = f2_naive_feet(lf, rf, f_ref);
        let s100 = f2_strong100_feet(lf, rf, f_ref);

        prop_assert_eq!(naive.0.max(naive.1), lf.max(rf));
        prop_assert_eq!(s100.0.max(s100.1), MAX_RAW_FOOT);

        let expected_weak = lf.min(rf).min(f_ref);
        prop_assert_eq!(naive.0.min(naive.1), expected_weak);
        prop_assert_eq!(s100.0.min(s100.1), expected_weak);
        prop_assert!(naive.0.min(naive.1) <= f_ref);
        prop_assert!(s100.0.min(s100.1) <= f_ref);

        prop_assert_eq!(f2_naive_feet(naive.0, naive.1, f_ref), naive);
        prop_assert_eq!(f2_strong100_feet(s100.0, s100.1, f_ref), s100);

        let plan = select_allocator_feet(lf, rf, f_ref, dvar90);
        let plan_sw = select_allocator_feet(rf, lf, f_ref, dvar90);
        if lf != rf {
            let naive_sw = f2_naive_feet(rf, lf, f_ref);
            let s100_sw = f2_strong100_feet(rf, lf, f_ref);
            prop_assert_eq!(naive_sw, (naive.1, naive.0));
            prop_assert_eq!(s100_sw, (s100.1, s100.0));
            prop_assert_eq!(plan_sw.primary, (plan.primary.1, plan.primary.0));
            prop_assert_eq!(plan_sw.boundary_alt, plan.boundary_alt.map(|(a, b)| (b, a)));
        } else {
            prop_assert_eq!(plan, plan_sw);
            prop_assert!(plan.primary.0 == lf || plan.primary.0 == MAX_RAW_FOOT);
            prop_assert_eq!(plan.primary.1, lf.min(f_ref));
        }

        let strong = lf.max(rf);
        if strong == MAX_RAW_FOOT {
            prop_assert_eq!(
                plan,
                AllocatorFootPlan {
                    primary: naive,
                    boundary_alt: None,
                }
            );
        } else {
            let expected_primary = if (strong as f64) >= dvar90 { s100 } else { naive };
            let expected_alt = if ((strong as f64) - dvar90).abs() <= EXPECTED_BOUNDARY_WINDOW {
                Some(if (strong as f64) >= dvar90 { naive } else { s100 })
            } else {
                None
            };
            prop_assert_eq!(plan.primary, expected_primary);
            prop_assert_eq!(plan.boundary_alt, expected_alt);
        }
    }

    #[test]
    fn prop_select_allocator_feet_ce10_above_100_and_nan_handling(
        over in 101i8..=127i8,
        weak in 1i8..=100i8,
        f_ref in 5i8..=100i8,
        dvar90 in 30.25f64..=80.0f64,
        swap in any::<bool>(),
    ) {
        let (lf, rf) = if swap { (weak, over) } else { (over, weak) };

        let plan = select_allocator_feet(lf, rf, f_ref, dvar90);
        prop_assert_eq!(plan.primary, f2_strong100_feet(lf, rf, f_ref));
        prop_assert_eq!(plan.primary.0.max(plan.primary.1), MAX_RAW_FOOT);
        prop_assert_eq!(plan.boundary_alt, None);

        let nan_plan = select_allocator_feet(lf, rf, f_ref, f64::NAN);
        prop_assert_eq!(
            nan_plan,
            AllocatorFootPlan {
                primary: f2_naive_feet(lf, rf, f_ref),
                boundary_alt: None,
            }
        );
    }
}

// ============================================================================
// 4. Non-Foot Attribute Mask Preservation (G-04)
// ============================================================================

proptest! {
    #![proptest_config(prop_cfg())]

    #[test]
    fn prop_copy_non_foot_attributes_disjoint_mask_and_idempotence(
        shadow in arb_bpd(),
        live_init in arb_bpd(),
    ) {
        let mut live = live_init;
        copy_non_foot_attributes(&shadow, &mut live);

        prop_assert_eq!(&live[0x00..0x17], &live_init[0x00..0x17]);
        prop_assert_eq!(live[0x2F], live_init[0x2F]);
        prop_assert_eq!(live[0x30], live_init[0x30]);
        prop_assert_eq!(&live[0x4D..0x50], &live_init[0x4D..0x50]);

        prop_assert_eq!(&live[0x17..0x2F], &shadow[0x17..0x2F]);
        prop_assert_eq!(&live[0x31..0x4D], &shadow[0x31..0x4D]);

        let after_first = live;
        copy_non_foot_attributes(&shadow, &mut live);
        prop_assert_eq!(live, after_first);

        let mut self_copy = live_init;
        copy_non_foot_attributes(&live_init, &mut self_copy);
        prop_assert_eq!(self_copy, live_init);
    }
}

// ============================================================================
// 5. Policy: resolve_best_pos, eval_cliff_safe_rca_policy & Dual-Shadow (B3, CE-1, CE-12)
// ============================================================================

proptest! {
    #![proptest_config(prop_cfg())]

    #[test]
    fn prop_resolve_best_pos_matches_native_reference_without_sw_trap(
        positions in prop::array::uniform15(-5i8..=20i8),
        scores in prop::array::uniform15(1i16..=200i16),
    ) {
        let expected = ref_native_resolve_best_pos(&positions, |p| scores[p as usize]);
        let mut calls = Vec::new();
        let got = resolve_best_pos(&positions, |p| {
            calls.push(p);
            scores[p as usize]
        });

        prop_assert_eq!(got, expected);
        prop_assert_ne!(got, 1);

        for &p in &calls {
            prop_assert_ne!(p, 1);
            prop_assert!(positions[p as usize] >= 12);
        }

        let eligible: Vec<i8> = NATIVE_POS_EVAL_ORDER
            .iter()
            .copied()
            .filter(|&p| positions[p as usize] >= 12)
            .collect();
        if positions[0] >= 15 {
            prop_assert_eq!(got, 0);
            prop_assert!(calls.is_empty());
        } else if eligible.len() == 1 {
            prop_assert_eq!(got, eligible[0]);
            prop_assert!(calls.is_empty() || calls == eligible);
        } else {
            prop_assert_eq!(calls, eligible);
        }
    }

    #[test]
    fn prop_resolve_best_pos_sw_high_never_triggers_false_skip_and_preserves_ce12(
        sw_fam in 12i8..=20i8,
        low_playable in prop::array::uniform15(1i8..=11i8),
        nonpos_playable in prop::array::uniform15(-10i8..=0i8),
    ) {
        let mut pos_low = low_playable;
        pos_low[1] = sw_fam;
        let mut calls = 0usize;
        let res_low = resolve_best_pos(&pos_low, |_| {
            calls += 1;
            100
        });
        prop_assert_eq!(res_low, 0);
        prop_assert_eq!(calls, 0);

        let mut pos_nonpos = nonpos_playable;
        pos_nonpos[1] = sw_fam;
        let res_nonpos = resolve_best_pos(&pos_nonpos, |_| {
            calls += 1;
            100
        });
        prop_assert_eq!(res_nonpos, -1);
        prop_assert_eq!(calls, 0);

        prop_assert!(!is_cached_best_pos_valid(1, &pos_low));
        prop_assert!(!is_cached_best_pos_valid(-1, &pos_low));
        prop_assert!(!is_cached_best_pos_valid(15, &pos_low));
    }

    #[test]
    fn prop_resolve_best_pos_b3_tie_break_and_real_foot_ranking(
        dc_score in 1i16..=200i16,
        st_score in 1i16..=200i16,
    ) {
        let mut pos = [1i8; POS_SLOT_COUNT];
        pos[3] = 20;
        pos[12] = 20;

        let winner = resolve_best_pos(&pos, |p| match p {
            3 => dc_score,
            12 => st_score,
            _ => 1,
        });
        let expected = if st_score >= dc_score { 12 } else { 3 };
        prop_assert_eq!(winner, expected);
    }

    #[test]
    fn prop_eval_cliff_safe_rca_policy_exact_strong100_gate_and_min_bound(
        lf in 1i8..=120i8,
        rf in 1i8..=120i8,
        f_ref in 5i8..=100i8,
        r_naive_score in 1i16..=200i16,
        r_s100_score in 1i16..=200i16,
    ) {
        let expected_naive = f2_naive_feet(lf, rf, f_ref);
        let expected_s100 = f2_strong100_feet(lf, rf, f_ref);
        let mut seen = Vec::new();

        let out = eval_cliff_safe_rca_policy(lf, rf, f_ref, |a, b| {
            seen.push((a, b));
            if seen.len() == 1 {
                r_naive_score
            } else {
                r_s100_score
            }
        });

        prop_assert_eq!(seen[0], expected_naive);
        if lf.max(rf) == 100 {
            prop_assert_eq!(seen.len(), 1);
            prop_assert_eq!(out, r_naive_score);
        } else {
            prop_assert_eq!(seen.len(), 2);
            prop_assert_eq!(seen[1], expected_s100);
            prop_assert_eq!(out, r_naive_score.min(r_s100_score));
        }
    }

    #[test]
    fn prop_dual_shadow_selection_overflow_free_ce1(
        stored_ca in arb_edge_i16(),
        rca_p in arb_edge_i16(),
        rca_a in arb_edge_i16(),
    ) {
        let err_p = (i32::from(rca_p) - i32::from(stored_ca)).unsigned_abs();
        let err_a = (i32::from(rca_a) - i32::from(stored_ca)).unsigned_abs();

        prop_assert_eq!(
            should_try_alt_shadow(stored_ca, rca_p),
            err_p > u32::from(EXPECTED_RETRY_ERR_THRESHOLD)
        );
        prop_assert_eq!(
            choose_dual_shadow_candidate(stored_ca, rca_p, rca_a),
            err_a < err_p
        );
        prop_assert!(!choose_dual_shadow_candidate(stored_ca, rca_p, rca_p));
    }
}

// ============================================================================
// 6. Profiles: Passthrough Underflow Safety, Cross-Profile Isolation & Bounds
// ============================================================================

#[test]
fn profiles_all_rvas_bounds_alignment_and_disjointness() {
    let mut global_rvas = HashMap::new();
    let mut shared_rvas = HashSet::new();
    let mut hook_rvas = HashSet::new();
    let mut passthrough_rvas = HashSet::new();
    let mut pe_ids = HashSet::new();
    let mut ids = HashSet::new();
    let formatted = format_supported_builds();

    for profile in PROFILES {
        assert!(pe_ids.insert((profile.pe_timestamp, profile.size_of_image)));
        assert!(ids.insert(profile.id));
        assert!(formatted.contains(profile.id));
        assert!(formatted.contains(profile.display_name));

        let soi = profile.size_of_image as usize;
        for rva in [profile.rva_rca_solver, profile.rva_alloc_wrapper] {
            assert_eq!(rva & 15, 0);
            assert!(hook_rvas.insert(rva));
        }
        for rva in profile.rca_passthrough_ret_rvas {
            assert!(passthrough_rvas.insert(rva));
        }

        let rvas = profile.all_rvas();
        assert_eq!(rvas.len(), 21);
        let mut local = HashSet::new();
        for &rva in &rvas {
            assert!(rva > 0 && rva + TRAMPOLINE_PROLOGUE_LEN <= soi);
            assert!(local.insert(rva));
            if let Some(first) = global_rvas.insert(rva, profile.id) {
                assert_eq!((first, profile.id), ("xgp-27.2.0", "xgp-27.2.1"));
                assert!(shared_rvas.insert(rva));
            }
        }
        assert_eq!(local.len(), 21);

        for &scope_rva in &profile.scope.all_rvas() {
            assert_eq!(scope_rva & 7, 0);
        }
    }
    assert_eq!(PROFILES.len(), 4);
    assert_eq!(hook_rvas.len(), 8);
    assert_eq!(passthrough_rvas.len(), 20);
    assert!(hook_rvas.is_disjoint(&passthrough_rvas));
    let unchanged = [0x048F_6948, 0x048F_6EB8, 0x0544_F1D0];
    assert_eq!(shared_rvas, HashSet::from(unchanged));
    assert_eq!(global_rvas.len(), 81);
    assert_ne!(STEAM_27_2_0.prologue_alloc, XGP_27_2_0.prologue_alloc);
    assert_eq!(STEAM_27_2_0.prologue_alloc[15], 0xA8);
    assert_eq!(STEAM_27_2_1.prologue_alloc[15], 0xA8);
    assert_eq!(XGP_27_2_0.prologue_alloc[15], 0x98);
    assert_eq!(XGP_27_2_1.prologue_alloc[15], 0x98);
}

proptest! {
    #![proptest_config(prop_cfg())]

    #[test]
    fn prop_profiles_passthrough_underflow_safe_and_cross_isolated(
        module_base in any::<usize>(),
        caller_ret in any::<usize>(),
        safe_base in 0x1000_0000usize..=0x7FFF_0000_0000usize,
    ) {
        for profile in PROFILES {
            let expected = caller_ret
                .checked_sub(module_base)
                .is_some_and(|rva| profile.rca_passthrough_ret_rvas.contains(&rva));
            prop_assert_eq!(
                should_passthrough_rca_caller(profile, module_base, caller_ret),
                expected
            );
        }

        for p in PROFILES {
            for &rva in &p.rca_passthrough_ret_rvas {
                let addr = safe_base + rva;
                for q in PROFILES {
                    prop_assert_eq!(should_passthrough_rca_caller(q, safe_base, addr), p == q);
                }
            }
        }
    }

    #[test]
    fn prop_select_profile_matches_only_exact_verified_pairs(
        ts in prop_oneof![
            1 => Just(0x6B13_2166u32),
            1 => Just(0x6B13_23E5u32),
            1 => Just(0x6B1B_D38Eu32),
            1 => Just(0x6B1B_D113u32),
            4 => any::<u32>(),
        ],
        soi in prop_oneof![
            1 => Just(0x17FC_C000u32),
            1 => Just(0x1758_7000u32),
            1 => Just(0x188F_F000u32),
            1 => Just(0x178F_4000u32),
            4 => any::<u32>(),
        ],
    ) {
        let got = select_profile(ts, soi);
        prop_assert_eq!(got, find_build_profile(ts, soi));

        let expected = if ts == 0x6B13_2166 && soi == 0x17FC_C000 {
            Some(&STEAM_27_2_0)
        } else if ts == 0x6B13_23E5 && soi == 0x1758_7000 {
            Some(&XGP_27_2_0)
        } else if ts == 0x6B1B_D38E && soi == 0x188F_F000 {
            Some(&STEAM_27_2_1)
        } else if ts == 0x6B1B_D113 && soi == 0x178F_4000 {
            Some(&XGP_27_2_1)
        } else {
            None
        };
        prop_assert_eq!(got, expected);
    }
}

// ============================================================================
// 7. FNV-1a 64-bit Content Hash (CE-4 & Avalanche)
// ============================================================================

#[test]
fn fnv1a_64_matches_golden_vectors_and_distinguishes_ce4_23_byte_configs() {
    assert_eq!(fnv1a_64(b""), 0xcbf2_9ce4_8422_2325);
    assert_eq!(fnv1a_64(b"foobar"), 0x8594_4171_f739_67e8);
    let full = b"mode full\nscope global\n";
    let mild = b"mode mild\nscope global\n";
    assert_eq!(full.len(), 23);
    assert_eq!(mild.len(), 23);
    assert_ne!(fnv1a_64(full), fnv1a_64(mild));
}

proptest! {
    #![proptest_config(prop_cfg())]

    #[test]
    fn prop_fnv1a_64_deterministic_single_bit_avalanche_and_length_sensitivity(
        data in prop::collection::vec(any::<u8>(), 1..=256),
        bit_pos in any::<usize>(),
        extra_byte in any::<u8>(),
    ) {
        let h0 = fnv1a_64(&data);
        prop_assert_eq!(fnv1a_64(&data), h0);

        let byte_idx = (bit_pos / 8) % data.len();
        let bit_mask = 1u8 << (bit_pos % 8);
        let mut flipped = data.clone();
        flipped[byte_idx] ^= bit_mask;
        prop_assert_ne!(h0, fnv1a_64(&flipped));

        let mut extended = data;
        extended.push(extra_byte);
        prop_assert_ne!(h0, fnv1a_64(&extended));
    }
}
