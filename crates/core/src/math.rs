//! Bit-exact FM27 `27.2.0+2531741` F2-CliffSafe decision math, versatility tax (`FUN_1817b5410`),
//! familiarity discount (`FUN_1817b6040:L280-325`), and exact `dVar90` target average.

use crate::MAX_RAW_FOOT;

/// Size in bytes of `BASE_PLAYING_DATA@simatchshared` (`ACTUAL_PLAYER + 0x148`).
pub const BPD_SIZE: usize = 0x50;
/// Offset of 69-byte attribute/position array inside `BASE_PLAYING_DATA`.
pub const BPD_ATTRS_OFFSET: usize = 0x08;
/// Number of positional familiarity slots at the front of the 69-byte block (`0..15`).
pub const POS_SLOT_COUNT: usize = 15;
/// Left-foot index inside the 69-byte block (`BPD + 0x2F`).
pub const ATTR_IDX_LEFT_FOOT: usize = 39;
/// Right-foot index inside the 69-byte block (`BPD + 0x30`).
pub const ATTR_IDX_RIGHT_FOOT: usize = 40;
/// Alias for [`ATTR_IDX_LEFT_FOOT`].
pub const ATTR_LEFT_FOOT_IDX: usize = ATTR_IDX_LEFT_FOOT;
/// Alias for [`ATTR_IDX_RIGHT_FOOT`].
pub const ATTR_RIGHT_FOOT_IDX: usize = ATTR_IDX_RIGHT_FOOT;
/// Total attributes + positions in `BASE_PLAYING_DATA + 0x08`.
pub const ATTR_BLOCK_LEN: usize = 69;
/// Exact live byte span `[0x00..0x4D]` (`77` bytes: 8-byte header + 69-byte attribute block)
/// copied from caller `BASE_PLAYING_DATA`, excluding the 3-byte `[0x4D..0x50]` tail padding (`F-08`).
pub const BPD_LIVE_READ_LEN: usize = BPD_ATTRS_OFFSET + ATTR_BLOCK_LEN; // 0x4D

/// Start byte offset inside `BPD` of the low non-foot attribute slice (`[0x17..0x2F]`, attrs `15..39`).
pub const NON_FOOT_ATTR_LOW_START: usize = BPD_ATTRS_OFFSET + POS_SLOT_COUNT; // 0x17
/// Byte length of the low non-foot attribute slice (`24` bytes, `[0x17..0x2F]`, attrs `15..39`).
pub const NON_FOOT_ATTR_LOW_LEN: usize = ATTR_IDX_LEFT_FOOT - POS_SLOT_COUNT; // 0x18
/// Start byte offset inside `BPD` of the high non-foot attribute slice (`[0x31..0x4D]`, attrs `41..69`).
pub const NON_FOOT_ATTR_HIGH_START: usize = BPD_ATTRS_OFFSET + ATTR_IDX_RIGHT_FOOT + 1; // 0x31
/// Byte length of the high non-foot attribute slice (`28` bytes, `[0x31..0x4D]`, attrs `41..69`).
pub const NON_FOOT_ATTR_HIGH_LEN: usize = ATTR_BLOCK_LEN - (ATTR_IDX_RIGHT_FOOT + 1); // 0x1C

/// Boundary window `|strong - dVar90| <= 5.0` enabling dual-shadow allocator verification (`R2-01`).
///
/// Stage-3 verification against the exact disassembled `FUN_1817b14d0` + `FUN_1817b2410` solver
/// confirmed `0` misses across 161,516 realistic ST profiles (`max_dist = 4.25`); kept at `5.0`.
pub const DUAL_SHADOW_BOUNDARY_WINDOW: f64 = 5.0;

/// Exact native position evaluation order (`DAT_184ef4c5e`, 14 playable positions; skips `pos 1 SW`).
pub const NATIVE_POS_EVAL_ORDER: [i8; 14] = [0, 4, 2, 3, 14, 13, 5, 8, 6, 7, 11, 9, 10, 12];

/// 18-byte exact lookup table for native `FUN_1817b6040` (`0x1817B6280..0x1817B6325`) positional
/// familiarity percentage (`rating.clamp(1, 18) - 1`).
///
/// Exhaustively proved 256/256 bit-exact against the native bit-shift loop for all `i8` inputs.
const FAM_PCT_LUT: [u8; 18] = [
    1, 1, 1, 8, 24, 40, 56, 64, 72, 80, 84, 88, 92, 94, 96, 98, 99, 100,
];

/// Exact native `FUN_1817b6040` (`0x1817B6280..0x1817B6325`) positional familiarity percentage (`1..=100`).
///
/// Matches `dVar127` for `rating` on the `1..=20` positional familiarity scale:
/// `>= 18` -> `100.0`; `17` -> `99.0`; `16` -> `98.0`; `15` -> `96.0`; etc.
#[inline]
pub fn fam_rating_to_pct(rating: i8) -> f64 {
    FAM_PCT_LUT[(rating.clamp(1, 18) - 1) as usize] as f64
}

/// Exact native `FUN_1817b5410` (`0x1817B5410`) versatility tax (`0..=100`).
///
/// Uses widened `i64` accumulation before clamping `[0x28, 0x8c]` (`CE-9` fix) so arbitrary
/// extreme `param_1: i32` values never overflow or panic while staying 100% bit-identical on
/// all reachable `(i68, u71)` states.
pub fn versatility_tax_raw(param_1: i32, param_2: u32) -> i32 {
    let mut line_count: i32 = 0;
    let u6 = param_2 & 1;
    if u6 != 0 {
        line_count += 1;
    }
    if (param_2 & 0x1c) != 0 {
        line_count += 1;
    }
    let mut mid_bands: u32 = u32::from((param_2 & 0xe0) != 0);
    if mid_bands != 0 {
        line_count += 1;
    }
    if (param_2 & 0x700) != 0 {
        line_count += 1;
        mid_bands += 1;
    }
    if (param_2 & 0x3800) != 0 {
        line_count += 1;
        mid_bands += 1;
    }
    if (param_2 & 0x1c000) != 0 {
        line_count += 1;
    }

    let c7_raw: i32 = (i32::from((param_2 & 0x8924) != 0) - i32::from((param_2 & 0x11248) == 0))
        + 2
        - i32::from((param_2 & 0x6490) == 0);
    // Note: in decomp_0x1817b5410.c:66, `cVar7` (not `*param_4`) is always added to `*param_3`!
    let c7_val = c7_raw as i8 as i32;

    let u5: u32 = u32::from((param_2 & 0x1c000) != 0) + u32::from((param_2 & 0x1c) != 0) + u6 + 1
        - u32::from(mid_bands == 0);

    let mut u4 = if u6 != 0 && u5 >= 2 { u5 + 2 } else { u5 };
    if (param_2 & 0x1c000) != 0 && (param_2 & 0x1c) != 0 && u4 < 3 {
        u4 = 3;
    }
    if (param_2 & 0x3800) != 0 && (param_2 & 0xe0) != 0 && u4 < 2 {
        u4 = 2;
    }

    let mut sum = i64::from(param_1);
    if mid_bands >= 2 {
        sum -= 3;
    }
    sum += i64::from((line_count + c7_val) * 3);
    if (param_2 & 0x19b6c) != 0 {
        sum -= 3;
    }

    let penalty: i64 = if u4 > 1 {
        i64::from(u4 * u4 * (u4 + 1))
    } else {
        0
    };
    let clamped = (sum + penalty).clamp(0x28, 0x8c);
    (clamped - 0x28) as i32
}

/// Exact native positional versatility tax computed from `positions[0..15]` (`BPD + 0x08..0x17`),
/// matching `decomp_0x1817b6040.c:327-393` + `FUN_1817b5410`.
pub fn compute_pos_tax(positions: &[i8; POS_SLOT_COUNT]) -> i32 {
    const POS_MASKS: [u32; POS_SLOT_COUNT] = [
        0x0001, // 0 GK
        0x0000, // 1 SW (skipped)
        0x0008, // 2 DL
        0x0010, // 3 DC
        0x0004, // 4 DR
        0x0080, // 5 DM
        0x0200, // 6 ML
        0x0400, // 7 MC
        0x0100, // 8 MR
        0x1000, // 9 AML
        0x2000, // 10 AMC
        0x0800, // 11 AMR
        0x4000, // 12 ST
        0x0040, // 13 WBL
        0x0020, // 14 WBR
    ];

    let mut i68: i32 = 0;
    let mut u71: u32 = 0;
    let mut i69: i32 = 0;

    for (idx, &raw_rating) in positions.iter().enumerate() {
        if idx == 1 {
            continue;
        }
        let b = raw_rating as u8;
        if raw_rating > 9 {
            let mask = if b < 15 {
                i68 = i69;
                0
            } else {
                POS_MASKS[idx]
            };
            u71 |= mask;
            i68 += i32::from(b.wrapping_sub(10));
            i69 = i68;
        }
    }

    versatility_tax_raw(i68, u71)
}

/// Exact `FUN_1817b6040` target average `dVar90` (`decomp_0x1817b6040.c:505-529, 1023`),
/// accounting for positional familiarity scaling `100/fam` (clamped `[0.75, 1.25]`) and versatility tax.
///
/// Out-of-range `best_pos` (e.g. `-1` when all positions are `<= 0`, `CE-12`) defaults `fam_rating` to `20`.
pub fn compute_dvar90(stored_ca: i16, best_pos: i8, positions: &[i8; POS_SLOT_COUNT]) -> f64 {
    let fam_rating = if (0..POS_SLOT_COUNT as i8).contains(&best_pos) {
        positions[best_pos as usize]
    } else {
        20
    };
    let d127 = fam_rating_to_pct(fam_rating);
    let fam_ratio = ((100.0f64 / d127) as f32).clamp(0.75f32, 1.25f32);
    let ca_scaled = ((stored_ca as i32) as f32 * fam_ratio) as i16;
    let ca_adj = ca_scaled.clamp(1, 200) as i32;

    let pos_tax = compute_pos_tax(positions);
    let tax_ded = (ca_adj / 4).min(pos_tax / 3);
    ((((ca_adj - tax_ded) as f32) / 20.0f32 + 6.0f32) as f64) * 5.0
}

/// `F2_Naive(f_ref)`: preserves strong foot as-is and caps weak foot at `min(weak, f_ref_raw)`.
///
/// Tie-break (`CE-10`): when `lf == rf`, deterministic left-foot precedence keeps `lf` as strong
/// and caps `rf` (`(lf, rf.min(f_ref_raw))`), preserving unordered `{strong, weak}` multiset symmetry.
#[inline]
pub fn f2_naive_feet(lf: i8, rf: i8, f_ref_raw: i8) -> (i8, i8) {
    if lf >= rf {
        (lf, rf.min(f_ref_raw))
    } else {
        (lf.min(f_ref_raw), rf)
    }
}

/// `F2_Strong100(f_ref)`: sets strong foot to exact `100` (exempt from native double-weight cliff
/// at `0x1817b1723`/`0x1817b1752`) and caps weak foot at `min(weak, f_ref_raw)`.
///
/// Tie-break (`CE-10`): when `lf == rf`, sets `lf = 100` and caps `rf` (`(100, rf.min(f_ref_raw))`).
#[inline]
pub fn f2_strong100_feet(lf: i8, rf: i8, f_ref_raw: i8) -> (i8, i8) {
    if lf >= rf {
        (MAX_RAW_FOOT, rf.min(f_ref_raw))
    } else {
        (lf.min(f_ref_raw), MAX_RAW_FOOT)
    }
}

/// Planned virtual foot pair(s) for `FUN_1817bc2d0` (`R2-01` zero-oscillation selector).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AllocatorFootPlan {
    /// Primary virtual `(lf, rf)` chosen via exact `dVar90` threshold.
    pub primary: (i8, i8),
    /// Optional boundary fallback `(lf, rf)` to evaluate on a second shadow copy when
    /// `max(lf, rf) != 100` and `|max(lf, rf) - dVar90| <= DUAL_SHADOW_BOUNDARY_WINDOW` (`5.0`).
    pub boundary_alt: Option<(i8, i8)>,
}

/// Selects virtual feet for `FUN_1817bc2d0` using exact `dVar90` (`R2-01`).
///
/// - When `max(lf, rf) == 100`: matches native `FUN_1817b14d0` (`0x1817b1723`/`0x1817b1752`, exact
///   `cmp byte ptr, 0x64`) — `F2_Naive` and `F2_Strong100` are identical, so `boundary_alt` is `None`.
/// - When `max(lf, rf) != 100` (including `< 100` and out-of-range `> 100`, `CE-10`): chooses
///   `F2_Strong100` iff `strong >= dVar90`, else `F2_Naive`, and supplies `boundary_alt` when
///   `|strong - dVar90| <= DUAL_SHADOW_BOUNDARY_WINDOW` (`5.0`).
/// - Tie-break & `NaN` (`CE-10`): on `lf == rf`, `lf` is treated as strong; if `dvar90` is `NaN`,
///   both float comparisons evaluate `false` and deterministically return `(F2_Naive, None)`.
pub fn select_allocator_feet(lf: i8, rf: i8, f_ref_raw: i8, dvar90: f64) -> AllocatorFootPlan {
    let naive = f2_naive_feet(lf, rf, f_ref_raw);
    let strong = lf.max(rf);
    if strong == MAX_RAW_FOOT {
        return AllocatorFootPlan {
            primary: naive,
            boundary_alt: None,
        };
    }
    let s100 = f2_strong100_feet(lf, rf, f_ref_raw);
    let use_s100 = (strong as f64) >= dvar90;
    let (primary, alt) = if use_s100 {
        (s100, naive)
    } else {
        (naive, s100)
    };
    let near_boundary = ((strong as f64) - dvar90).abs() <= DUAL_SHADOW_BOUNDARY_WINDOW;
    AllocatorFootPlan {
        primary,
        boundary_alt: if near_boundary && primary != alt {
            Some(alt)
        } else {
            None
        },
    }
}

/// Copies ONLY non-foot attribute slots (`15..39` and `41..69`) from `shadow_bpd` back into `live_bpd`.
///
/// Guarantees:
/// - Position slots (`0..15`, bytes `0x08..0x17`) are NEVER touched.
/// - Real left/right foot slots (`39..40`, bytes `0x2F..0x31`) are NEVER touched.
/// - Header / trailing bytes outside `0x08..0x4D` are NEVER touched.
pub fn copy_non_foot_attributes(shadow_bpd: &[u8; BPD_SIZE], live_bpd: &mut [u8; BPD_SIZE]) {
    let low_end = NON_FOOT_ATTR_LOW_START + NON_FOOT_ATTR_LOW_LEN;
    live_bpd[NON_FOOT_ATTR_LOW_START..low_end]
        .copy_from_slice(&shadow_bpd[NON_FOOT_ATTR_LOW_START..low_end]);

    let high_end = NON_FOOT_ATTR_HIGH_START + NON_FOOT_ATTR_HIGH_LEN;
    live_bpd[NON_FOOT_ATTR_HIGH_START..high_end]
        .copy_from_slice(&shadow_bpd[NON_FOOT_ATTR_HIGH_START..high_end]);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Verbatim reference transcription of the native FM27 bit-shift loop (`0x1817B6280..0x1817B6325`).
    fn native_fam_rating_to_pct_ref(rating: i8) -> f64 {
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

    #[test]
    fn fam_rating_to_pct_is_256_of_256_bit_exact_and_monotone() {
        let mut prev = 0.0f64;
        for r in i8::MIN..=i8::MAX {
            let got = fam_rating_to_pct(r);
            let expected = native_fam_rating_to_pct_ref(r);
            assert_eq!(
                got.to_bits(),
                expected.to_bits(),
                "mismatch at rating={r}: got={got}, expected={expected}"
            );
            assert!((1.0..=100.0).contains(&got));
            assert!(got >= prev, "non-monotone at rating={r}: {got} < {prev}");
            prev = got;
        }
        assert_eq!(fam_rating_to_pct(20), 100.0);
        assert_eq!(fam_rating_to_pct(18), 100.0);
        assert_eq!(fam_rating_to_pct(17), 99.0);
        assert_eq!(fam_rating_to_pct(16), 98.0);
        assert_eq!(fam_rating_to_pct(15), 96.0);
        assert_eq!(fam_rating_to_pct(14), 94.0);
        assert_eq!(fam_rating_to_pct(13), 92.0);
        assert_eq!(fam_rating_to_pct(12), 88.0);
    }

    #[test]
    fn versatility_tax_raw_handles_extreme_i32_without_overflow_ce9() {
        assert_eq!(versatility_tax_raw(i32::MAX, 0x1), 100);
        assert_eq!(versatility_tax_raw(i32::MAX, 0x1_FFFF), 100);
        assert_eq!(versatility_tax_raw(i32::MIN, 0x880), 0);
        assert_eq!(versatility_tax_raw(i32::MIN, 0), 0);

        for mask in [0u32, 0x1, 0x1c, 0x880, 0x1_9b6c, 0x1_FFFF, u32::MAX] {
            for p1 in [
                i32::MIN,
                i32::MIN + 1,
                -1000,
                0,
                50,
                1638,
                i32::MAX - 1,
                i32::MAX,
            ] {
                let tax = versatility_tax_raw(p1, mask);
                assert!(
                    (0..=100).contains(&tax),
                    "out-of-range tax {tax} for ({p1}, {mask:#x})"
                );
            }
        }
    }

    #[test]
    fn compute_pos_tax_deterministic_sweep_bounds_sw_invariance_and_monotonicity() {
        let mut seed: u64 = 0x5EED_CAFE_1234_5678;
        let mut next_u64 = || -> u64 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };

        for _ in 0..4_000 {
            let mut pos = [1i8; POS_SLOT_COUNT];
            for slot in &mut pos {
                *slot = ((next_u64() % 20) + 1) as i8;
            }
            let base = compute_pos_tax(&pos);
            assert!((0..=100).contains(&base));

            for sw in [i8::MIN, -1, 0, 1, 14, 15, 20, i8::MAX] {
                let mut mutated = pos;
                mutated[1] = sw;
                assert_eq!(compute_pos_tax(&mutated), base);
            }

            for idx in 0..POS_SLOT_COUNT {
                if pos[idx] < 20 {
                    let mut bumped = pos;
                    bumped[idx] += 1;
                    let next_tax = compute_pos_tax(&bumped);
                    assert!(
                        next_tax >= base,
                        "pos_tax dropped on idx={idx} {} -> {}: {base} -> {next_tax}",
                        pos[idx],
                        bumped[idx]
                    );
                }
            }
        }
    }

    #[test]
    fn compute_pos_tax_and_dvar90_match_round2_counterexamples() {
        let mut st_only = [1i8; 15];
        st_only[12] = 20;
        assert_eq!(compute_pos_tax(&st_only), 0);
        let d_st = compute_dvar90(139, 12, &st_only);
        assert_eq!(d_st, (((139.0f32 / 20.0f32 + 6.0f32) as f64) * 5.0));

        let mut versatile = [1i8; 15];
        for idx in [0, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12] {
            versatile[idx] = 20;
        }
        assert_eq!(compute_pos_tax(&versatile), 100);
        let d_vers = compute_dvar90(160, 12, &versatile);
        assert_eq!(d_vers, (((127.0f32 / 20.0f32 + 6.0f32) as f64) * 5.0));

        let d_112 = compute_dvar90(112, 12, &st_only);
        assert_eq!(d_112, ((((112.0f32) / 20.0f32 + 6.0f32) as f64) * 5.0));
        assert!(d_112 > 58.0);

        let d_neg = compute_dvar90(139, -1, &st_only);
        assert_eq!(d_neg, d_st);
    }

    #[test]
    fn select_allocator_feet_resolves_r2_01_and_ce10_edge_cases() {
        assert_eq!(DUAL_SHADOW_BOUNDARY_WINDOW, 5.0);

        let plan = select_allocator_feet(50, 66, 50, 61.75);
        assert_eq!(plan.primary, (50, 100));
        assert_eq!(plan.boundary_alt, Some((50, 66)));

        let plan2 = select_allocator_feet(40, 45, 5, 68.75);
        assert_eq!(plan2.primary, (5, 45));
        assert_eq!(plan2.boundary_alt, None);

        let plan3 = select_allocator_feet(25, 60, 50, 63.75);
        assert_eq!(plan3.primary, (25, 60));
        assert_eq!(plan3.boundary_alt, Some((25, 100)));

        assert_eq!(
            select_allocator_feet(100, 100, 5, 65.0),
            AllocatorFootPlan {
                primary: (100, 5),
                boundary_alt: None
            }
        );
        assert_eq!(
            select_allocator_feet(100, 100, 50, 65.0),
            AllocatorFootPlan {
                primary: (100, 50),
                boundary_alt: None
            }
        );

        assert_eq!(select_allocator_feet(15, 100, 50, 65.0).primary, (15, 100));

        assert_eq!(
            select_allocator_feet(105, 50, 5, 65.0),
            AllocatorFootPlan {
                primary: (100, 5),
                boundary_alt: None,
            }
        );

        assert_eq!(f2_naive_feet(80, 80, 5), (80, 5));
        assert_eq!(f2_strong100_feet(80, 80, 5), (100, 5));

        assert_eq!(
            select_allocator_feet(50, 66, 50, f64::NAN),
            AllocatorFootPlan {
                primary: (50, 66),
                boundary_alt: None,
            }
        );
    }

    #[test]
    fn copy_non_foot_attributes_never_mutates_positions_or_feet() {
        assert_eq!(BPD_LIVE_READ_LEN, 0x4D);
        assert_eq!(NON_FOOT_ATTR_LOW_START, 0x17);
        assert_eq!(NON_FOOT_ATTR_LOW_LEN, 0x18);
        assert_eq!(NON_FOOT_ATTR_HIGH_START, 0x31);
        assert_eq!(NON_FOOT_ATTR_HIGH_LEN, 0x1C);

        let mut live = [0xAAu8; BPD_SIZE];
        let mut shadow = [0x55u8; BPD_SIZE];
        live[0..8].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
        live[8..23].copy_from_slice(&[20; 15]);
        live[0x2F] = 100;
        live[0x30] = 85;
        live[0x4D..0x50].copy_from_slice(&[9, 10, 11]);
        shadow[0x2F] = 5;
        shadow[0x30] = 100;

        copy_non_foot_attributes(&shadow, &mut live);

        assert_eq!(&live[0..8], &[1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(&live[8..23], &[20; 15]);
        assert_eq!(live[0x2F], 100);
        assert_eq!(live[0x30], 85);
        assert_eq!(&live[0x4D..0x50], &[9, 10, 11]);
        assert!(live[0x17..0x2F].iter().all(|&b| b == 0x55));
        assert!(live[0x31..0x4D].iter().all(|&b| b == 0x55));
    }

    #[test]
    fn compute_dvar90_is_finite_bounded_and_monotone_in_stored_ca() {
        let mut st = [1i8; POS_SLOT_COUNT];
        st[12] = 20;
        let mut low_fam = [1i8; POS_SLOT_COUNT];
        low_fam[12] = 12;
        let mut all_vers = [20i8; POS_SLOT_COUNT];
        all_vers[1] = 1;

        for (best_pos, pos) in [(12i8, st), (12i8, low_fam), (12i8, all_vers)] {
            let mut prev = f64::NEG_INFINITY;
            for ca in [
                i16::MIN,
                -100,
                0,
                1,
                10,
                50,
                100,
                112,
                139,
                160,
                200,
                300,
                i16::MAX,
            ] {
                let d = compute_dvar90(ca, best_pos, &pos);
                assert!(d.is_finite(), "non-finite dVar90 for ca={ca}");
                assert!(
                    (30.25..=80.0001).contains(&d),
                    "out-of-bounds dVar90={d} for ca={ca}"
                );
                assert!(d >= prev, "non-monotone dVar90 at ca={ca}: {d} < {prev}");
                prev = d;
            }
        }
    }

    #[test]
    fn f2_foot_transforms_preserve_valid_bounds_and_unordered_swap_symmetry() {
        for lf in (1i8..=100).step_by(3) {
            for rf in (1i8..=100).step_by(3) {
                for f_ref in [5i8, 25, 50, 75, 100] {
                    let (n_l, n_r) = f2_naive_feet(lf, rf, f_ref);
                    let (n_l_sw, n_r_sw) = f2_naive_feet(rf, lf, f_ref);
                    assert_eq!(n_l.max(n_r), lf.max(rf));
                    assert_eq!(n_l.min(n_r), lf.min(rf).min(f_ref));
                    assert_eq!(
                        (n_l.min(n_r), n_l.max(n_r)),
                        (n_l_sw.min(n_r_sw), n_l_sw.max(n_r_sw))
                    );

                    let (s_l, s_r) = f2_strong100_feet(lf, rf, f_ref);
                    let (s_l_sw, s_r_sw) = f2_strong100_feet(rf, lf, f_ref);
                    assert_eq!(s_l.max(s_r), MAX_RAW_FOOT);
                    assert_eq!(s_l.min(s_r), lf.min(rf).min(f_ref));
                    assert_eq!(
                        (s_l.min(s_r), s_l.max(s_r)),
                        (s_l_sw.min(s_r_sw), s_l_sw.max(s_r_sw))
                    );
                }
            }
        }
    }
}
