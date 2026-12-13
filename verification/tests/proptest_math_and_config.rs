//! Hardcoded reference-oracle regression tests (`F-05` mutation killers) and stateless/metamorphic
//! property tests for `fm27_foot_ca_core`.

use std::collections::HashSet;

use fm27_foot_ca_core::math::{
    ATTR_BLOCK_LEN, ATTR_IDX_LEFT_FOOT, ATTR_IDX_RIGHT_FOOT, AllocatorFootPlan, BPD_ATTRS_OFFSET,
    BPD_SIZE, NATIVE_POS_EVAL_ORDER, compute_dvar90, compute_pos_tax, copy_non_foot_attributes,
    f2_naive_feet, f2_strong100_feet, fam_rating_to_pct, select_allocator_feet,
    versatility_tax_raw,
};
use fm27_foot_ca_core::{
    DEFAULT_FULL_CFG, DEFAULT_MILD_CFG, FootCaConfig, FootCaMode, FootCaScope,
};
use proptest::prelude::*;

/// Hardcoded golden dual-shadow boundary window (NEVER imported from SUT so `= 0.0` mutation dies!).
const EXPECTED_BOUNDARY_WINDOW: f64 = 5.0;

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

fn arb_mode() -> impl Strategy<Value = FootCaMode> {
    prop_oneof![
        1 => Just(FootCaMode::Off),
        1 => Just(FootCaMode::Observe),
        1 => Just(FootCaMode::Full),
        1 => Just(FootCaMode::Mild),
        4 => (2u8..=20u8)
            .prop_filter("non-alias custom rating", |&r| r != 10)
            .prop_map(FootCaMode::Custom),
    ]
}

fn arb_scope() -> impl Strategy<Value = FootCaScope> {
    prop_oneof![Just(FootCaScope::Global), Just(FootCaScope::HumanClub)]
}

fn arb_config() -> impl Strategy<Value = FootCaConfig> {
    (arb_mode(), arb_scope()).prop_map(|(mode, scope)| FootCaConfig { mode, scope })
}

fn arb_valid_positions() -> impl Strategy<Value = [i8; 15]> {
    prop::array::uniform15(1i8..=20i8)
}

fn arb_any_positions() -> impl Strategy<Value = [i8; 15]> {
    prop::array::uniform15(any::<i8>())
}

fn arb_safe_i32() -> impl Strategy<Value = i32> {
    prop_oneof![
        1 => Just(-100_000),
        1 => Just(-500),
        1 => Just(0),
        1 => Just(40),
        1 => Just(60),
        1 => Just(140),
        1 => Just(1638),
        6 => -100_000i32..=100_000i32,
    ]
}

fn arb_edge_i16() -> impl Strategy<Value = i16> {
    prop_oneof![
        1 => Just(i16::MIN),
        1 => Just(-32767),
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

fn arb_bpd() -> impl Strategy<Value = [u8; 0x50]> {
    prop::collection::vec(any::<u8>(), 0x50).prop_map(|v| {
        let mut arr = [0u8; 0x50];
        arr.copy_from_slice(&v);
        arr
    })
}

// ============================================================================
// Independent Reference Oracles (NEVER call SUT inside oracle!)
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

// ============================================================================
// 1. Hardcoded Golden & Constant Invariant Oracles (F-05 Mutation Killers)
// ============================================================================

#[test]
fn golden_core_layout_constants_and_eval_order_are_exact() {
    assert_eq!(BPD_SIZE, 0x50);
    assert_eq!(BPD_ATTRS_OFFSET, 0x08);
    assert_eq!(ATTR_BLOCK_LEN, 69);
    assert_eq!(ATTR_IDX_LEFT_FOOT, 39);
    assert_eq!(ATTR_IDX_RIGHT_FOOT, 40);
    assert_eq!(
        NATIVE_POS_EVAL_ORDER,
        [0, 4, 2, 3, 14, 13, 5, 8, 6, 7, 11, 9, 10, 12]
    );
    assert!(!NATIVE_POS_EVAL_ORDER.contains(&1));
}

#[test]
fn golden_versatility_tax_and_pos_tax_kill_zero_return_mutation() {
    // Concrete non-zero golden vectors independently derived from FUN_1817b5410:
    // Single ST (mask=0x4000, sum=10): line=1, c7=0, u4=1, total=10+3-3=10 -> clamped 40 -> 0
    assert_eq!(versatility_tax_raw(10, 0x4000), 0);
    // DC + MC + ST (mask=0x4410, sum=30): all center-column -> (0x4410 & 0x19b6c) == 0,
    // line=3, mid=1, c7=1, u4=3, penalty=36, total=30+12+36=78 -> 78-40=38
    assert_eq!(versatility_tax_raw(30, 0x4410), 38);
    // GK + ST (mask=0x4001, sum=20): line=2, mid=0, c7=1, u5=2 -> u4=4, penalty=80, total=20+9+80=109 -> 109-40=69
    assert_eq!(versatility_tax_raw(20, 0x4001), 69);
    // Saturated multi-position utility player -> exact 100
    assert_eq!(versatility_tax_raw(120, 0x7FFD), 100);

    let mut dc_mc_st = [1i8; 15];
    dc_mc_st[3] = 20;
    dc_mc_st[7] = 20;
    dc_mc_st[12] = 20;
    assert_eq!(compute_pos_tax(&dc_mc_st), 38);
    assert_eq!(compute_pos_tax(&dc_mc_st), ref_compute_pos_tax(&dc_mc_st));

    let mut gk_st = [1i8; 15];
    gk_st[0] = 20;
    gk_st[12] = 20;
    assert_eq!(compute_pos_tax(&gk_st), 69);

    let mut all_20 = [20i8; 15];
    all_20[1] = 1;
    assert_eq!(compute_pos_tax(&all_20), 100);
}

#[test]
fn golden_allocator_boundary_window_and_f2_transforms_kill_zero_window_mutation() {
    // Exact ±5.0 boundary window assertions (kills DUAL_SHADOW_BOUNDARY_WINDOW = 0.0!)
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

    // Concrete golden F2 transforms & Neon/Codex R2-01 counterexamples
    assert_eq!(f2_naive_feet(100, 80, 5), (100, 5));
    assert_eq!(f2_naive_feet(40, 45, 5), (5, 45));
    assert_eq!(f2_naive_feet(80, 80, 50), (80, 50));
    assert_eq!(f2_strong100_feet(40, 45, 5), (5, 100));
    assert_eq!(f2_strong100_feet(80, 80, 50), (100, 50));

    let mut versatile = [1i8; 15];
    for idx in [0, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12] {
        versatile[idx] = 20;
    }
    // Native f32 intermediate: ((127.0f32 / 20.0f32) + 6.0f32) as f64 * 5.0 == 61.75000190734863
    assert_eq!(
        compute_dvar90(160, 12, &versatile).to_bits(),
        0x404E_E000_1000_0000u64
    );
}

#[test]
fn golden_fam_rating_to_pct_table_and_256_exhaustive_parity() {
    const GOLDEN_1_TO_18: [f64; 18] = [
        1.0, 1.0, 1.0, 8.0, 24.0, 40.0, 56.0, 64.0, 72.0, 80.0, 84.0, 88.0, 92.0, 94.0, 96.0, 98.0,
        99.0, 100.0,
    ];
    for (idx, &expected) in GOLDEN_1_TO_18.iter().enumerate() {
        let rating = (idx + 1) as i8;
        assert_eq!(fam_rating_to_pct(rating), expected, "rating={rating}");
    }
    assert_eq!(fam_rating_to_pct(19), 100.0);
    assert_eq!(fam_rating_to_pct(20), 100.0);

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

#[test]
fn golden_copy_non_foot_attributes_exact_mask() {
    let mut live = [0xAAu8; BPD_SIZE];
    let shadow = [0x55u8; BPD_SIZE];
    copy_non_foot_attributes(&shadow, &mut live);

    assert!(live[0x00..0x17].iter().all(|&b| b == 0xAA));
    assert!(live[0x17..0x2F].iter().all(|&b| b == 0x55));
    assert_eq!(live[0x2F], 0xAA);
    assert_eq!(live[0x30], 0xAA);
    assert!(live[0x31..0x4D].iter().all(|&b| b == 0x55));
    assert!(live[0x4D..0x50].iter().all(|&b| b == 0xAA));
}

// ============================================================================
// 2. Config & Strict Parser Properties (A6)
// ============================================================================

#[test]
fn config_presets_and_distinct_modes_roundtrip() {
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

    let mut abi_codes = HashSet::new();
    let mut modes = vec![
        FootCaMode::Off,
        FootCaMode::Observe,
        FootCaMode::Mild,
        FootCaMode::Full,
    ];
    for r in 2u8..=20 {
        if r != 10 {
            modes.push(FootCaMode::Custom(r));
        }
    }
    for m in modes {
        assert!(abi_codes.insert(m.abi_code()));
        for scope in [FootCaScope::Global, FootCaScope::HumanClub] {
            let cfg = FootCaConfig { mode: m, scope };
            assert_eq!(FootCaConfig::parse_strict(&cfg.serialize()), Ok(cfg));
        }
    }
}

proptest! {
    #![proptest_config(prop_cfg())]

    #[test]
    fn prop_config_serialize_and_decorated_parse_roundtrip(
        cfg in arb_config(),
        use_bom in any::<bool>(),
        use_crlf in any::<bool>(),
        uppercase in any::<bool>(),
    ) {
        let canonical = cfg.serialize();
        prop_assert_eq!(FootCaConfig::parse_strict(&canonical), Ok(cfg));

        let mut mode_tok = cfg.mode.format_value();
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
    }

    #[test]
    fn prop_parse_strict_fuzz_never_panics_and_rejects_malformed(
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
            }
            Err(errs) => {
                prop_assert!(!errs.is_empty());
                for e in &errs {
                    prop_assert!(e.line >= 1);
                    prop_assert!(!e.message.is_empty());
                }
            }
        }

        let out_of_range = format!("mode custom {bad_custom}\n");
        prop_assert!(FootCaConfig::parse_strict(&out_of_range).is_err());

        let bad_mode = format!("mode {bad_token}\n");
        prop_assert!(FootCaConfig::parse_strict(&bad_mode).is_err());

        let dup_mode = format!(
            "mode {}\nmode {}\n",
            cfg1.mode.format_value(),
            cfg2.mode.format_value()
        );
        prop_assert!(FootCaConfig::parse_strict(&dup_mode).is_err());

        let dup_scope = format!(
            "scope {}\nscope {}\n",
            cfg1.scope.as_str(),
            cfg2.scope.as_str()
        );
        prop_assert!(FootCaConfig::parse_strict(&dup_scope).is_err());

        let extra_tok = format!("mode {} extra\n", cfg1.mode.format_value());
        prop_assert!(FootCaConfig::parse_strict(&extra_tok).is_err());

        let double_bom = format!("\u{FEFF}\u{FEFF}{}", cfg1.serialize());
        prop_assert!(FootCaConfig::parse_strict(&double_bom).is_err());

        let bare_cr = format!(
            "mode {}\rscope {}",
            cfg1.mode.format_value(),
            cfg1.scope.as_str()
        );
        prop_assert!(FootCaConfig::parse_strict(&bare_cr).is_err());
    }

    // ========================================================================
    // 3. Familiarity, Versatility Tax & dVar90 Properties (Independent Oracles)
    // ========================================================================

    #[test]
    fn prop_fam_rating_to_pct_monotone_bounded_and_bit_exact(a in any::<i8>(), b in any::<i8>()) {
        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
        let flo = fam_rating_to_pct(lo);
        let fhi = fam_rating_to_pct(hi);
        prop_assert!((1.0..=100.0).contains(&flo));
        prop_assert!((1.0..=100.0).contains(&fhi));
        prop_assert!(flo <= fhi);
        prop_assert_eq!(flo.to_bits(), ref_native_fam_rating_to_pct(lo).to_bits());
        prop_assert_eq!(fhi.to_bits(), ref_native_fam_rating_to_pct(hi).to_bits());
    }

    #[test]
    fn prop_versatility_tax_raw_matches_independent_oracle_and_monotone(
        p1_a in arb_safe_i32(),
        p1_b in arb_safe_i32(),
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
    fn prop_compute_pos_tax_matches_independent_oracle_sw_invariant_and_monotone(
        valid_pos in arb_valid_positions(),
        any_pos in arb_any_positions(),
        sw_override in any::<i8>(),
        bump_idx in (0usize..15).prop_filter("non-SW slot", |&i| i != 1),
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
    fn prop_compute_dvar90_matches_independent_oracle_and_monotone(
        ca_a in arb_edge_i16(),
        ca_b in arb_edge_i16(),
        best_pos in any::<i8>(),
        positions in arb_any_positions(),
    ) {
        let (ca_lo, ca_hi) = if ca_a <= ca_b { (ca_a, ca_b) } else { (ca_b, ca_a) };
        let d_lo = compute_dvar90(ca_lo, best_pos, &positions);
        let d_hi = compute_dvar90(ca_hi, best_pos, &positions);

        prop_assert!(d_lo.is_finite() && d_hi.is_finite());
        prop_assert!((30.25..=80.0).contains(&d_lo));
        prop_assert!((30.25..=80.0).contains(&d_hi));
        prop_assert!(d_lo <= d_hi);

        let fam = if (0..15).contains(&best_pos) {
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

    // ========================================================================
    // 4. F2 Foot Transforms, Allocator Foot Selector & Non-Foot Mask
    // ========================================================================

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
        prop_assert_eq!(s100.0.max(s100.1), 100);

        let expected_weak = lf.min(rf).min(f_ref);
        prop_assert_eq!(naive.0.min(naive.1), expected_weak);
        prop_assert_eq!(s100.0.min(s100.1), expected_weak);

        // Idempotence
        prop_assert_eq!(f2_naive_feet(naive.0, naive.1, f_ref), naive);
        prop_assert_eq!(f2_strong100_feet(s100.0, s100.1, f_ref), s100);

        let plan = select_allocator_feet(lf, rf, f_ref, dvar90);
        let plan_sw = select_allocator_feet(rf, lf, f_ref, dvar90);
        if lf != rf {
            prop_assert_eq!(plan_sw.primary, (plan.primary.1, plan.primary.0));
            prop_assert_eq!(plan_sw.boundary_alt, plan.boundary_alt.map(|(a, b)| (b, a)));
        } else {
            prop_assert_eq!(plan, plan_sw);
            prop_assert!(plan.primary.0 == lf || plan.primary.0 == 100);
            prop_assert_eq!(plan.primary.1, lf.min(f_ref));
        }

        let strong = lf.max(rf);
        if strong == 100 {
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
    }
}
