//! Bit-exact FM27 `27.2.0+2531741` F2-CliffSafe decision math, versatility tax (`FUN_1817b5410`),
//! familiarity discount (`FUN_1817b6040:L280-325`), and exact `dVar90` target average.

/// Size in bytes of `BASE_PLAYING_DATA@simatchshared` (`ACTUAL_PLAYER + 0x148`).
pub const BPD_SIZE: usize = 0x50;
/// Offset of 69-byte attribute/position array inside `BASE_PLAYING_DATA`.
pub const BPD_ATTRS_OFFSET: usize = 0x08;
/// Left-foot index inside the 69-byte block (`BPD + 0x2F`).
pub const ATTR_IDX_LEFT_FOOT: usize = 39;
/// Right-foot index inside the 69-byte block (`BPD + 0x30`).
pub const ATTR_IDX_RIGHT_FOOT: usize = 40;
/// Total attributes + positions in `BASE_PLAYING_DATA + 0x08`.
pub const ATTR_BLOCK_LEN: usize = 69;

/// Exact native position evaluation order (`DAT_184ef4c5e`, 14 playable positions; skips `pos 1 SW`).
pub const NATIVE_POS_EVAL_ORDER: [i8; 14] = [0, 4, 2, 3, 14, 13, 5, 8, 6, 7, 11, 9, 10, 12];

/// Exact native `FUN_1817b6040` (`0x1817B6280..0x1817B6325`) positional familiarity percentage (`1..=100`).
///
/// Matches `dVar127` for `rating` on the `1..=20` positional familiarity scale:
/// `>= 18` -> `100.0`; `17` -> `99.0`; `16` -> `98.0`; `15` -> `96.0`; etc.
pub fn fam_rating_to_pct(rating: i8) -> f64 {
    if rating >= 18 {
        return 100.0;
    }
    let r = rating.max(1) as u8;
    let diff = 18u8 - r;
    let mut c83: i32 = 100;
    let mut c80: i32 = 1;
    let mut c75: u8 = 0;

    let even_steps = diff & 0xfe;
    let mut rem = even_steps;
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

/// Exact native `FUN_1817b5410` (`0x1817B5410`) versatility tax (`0..=100`).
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

    let u5: u32 = u32::from((param_2 & 0x1c000) != 0)
        + u32::from((param_2 & 0x1c) != 0)
        + u6
        + 1
        - u32::from(mid_bands == 0);

    let mut u4 = if u6 != 0 && u5 >= 2 { u5 + 2 } else { u5 };
    if (param_2 & 0x1c000) != 0 && (param_2 & 0x1c) != 0 && u4 < 3 {
        u4 = 3;
    }

    let i1 = if mid_bands >= 2 {
        param_1 - 3
    } else {
        param_1
    } + (line_count + c7_val) * 3;
    let i2 = if (param_2 & 0x19b6c) != 0 {
        i1 - 3
    } else {
        i1
    };

    if (param_2 & 0x3800) != 0 && (param_2 & 0xe0) != 0 && u4 < 2 {
        u4 = 2;
    }

    let penalty = if u4 > 1 {
        (u4 * u4 * (u4 + 1)) as i32
    } else {
        0
    };
    let clamped = (penalty + i2).clamp(0x28, 0x8c);
    clamped - 0x28
}

/// Exact native positional versatility tax computed from `positions[0..15]` (`BPD + 0x08..0x17`),
/// matching `decomp_0x1817b6040.c:327-393` + `FUN_1817b5410`.
pub fn compute_pos_tax(positions: &[i8; 15]) -> i32 {
    const POS_MASKS: [u32; 15] = [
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
pub fn compute_dvar90(stored_ca: i16, best_pos: i8, positions: &[i8; 15]) -> f64 {
    let fam_rating = if (0..15).contains(&best_pos) {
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

/// `F2_Naive(f_ref)`: preserves strong foot as-is, caps weak foot at `min(weak, f_ref_raw)`.
///
/// Note: when `lf == rf`, caps both? NO — preserving one foot (`lf` or `rf`) as strong and capping
/// only the weak foot matches `r1_verify_math_arch.md` / `foot_ca_calc.py`:
/// - `lf >= rf` -> `(lf, rf.min(f_ref_raw))`
/// - `rf > lf`  -> `(lf.min(f_ref_raw), rf)`
#[inline]
pub fn f2_naive_feet(lf: i8, rf: i8, f_ref_raw: i8) -> (i8, i8) {
    if lf >= rf {
        (lf, rf.min(f_ref_raw))
    } else {
        (lf.min(f_ref_raw), rf)
    }
}

/// `F2_Strong100(f_ref)`: elevates strong foot to `100` (free in `FUN_1817b14d0`) and caps weak foot at `f_ref_raw`.
///
/// Eliminates the native `< 100` double-weight cliff when `max(lf, rf) < 100`.
#[inline]
pub fn f2_strong100_feet(lf: i8, rf: i8, f_ref_raw: i8) -> (i8, i8) {
    if lf >= rf {
        (100, rf.min(f_ref_raw))
    } else {
        (lf.min(f_ref_raw), 100)
    }
}

/// Planned virtual foot pair(s) for `FUN_1817bc2d0` (`R2-01` zero-oscillation selector).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AllocatorFootPlan {
    /// Primary virtual `(lf, rf)` chosen via exact `dVar90` threshold.
    pub primary: (i8, i8),
    /// Optional boundary fallback `(lf, rf)` to evaluate on a second shadow copy when
    /// `max(lf, rf) < 100` and `|max(lf, rf) - dVar90| <= 5.0`.
    pub boundary_alt: Option<(i8, i8)>,
}

/// Selects virtual feet for `FUN_1817bc2d0` using exact `dVar90` (`R2-01`).
///
/// - When `max(lf, rf) >= 100`: `F2_Naive` and `F2_Strong100` are identical (`strong == 100`).
/// - When `max(lf, rf) < 100`: chooses `F2_Strong100` iff `strong >= dVar90`, else `F2_Naive`,
///   and supplies `boundary_alt` within `±5.0` of `dVar90` for optional dual-shadow verification.
pub fn select_allocator_feet(lf: i8, rf: i8, f_ref_raw: i8, dvar90: f64) -> AllocatorFootPlan {
    let naive = f2_naive_feet(lf, rf, f_ref_raw);
    let strong = lf.max(rf);
    if strong == 100 {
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
    let near_boundary = ((strong as f64) - dvar90).abs() <= 5.0;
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
    let pre_start = BPD_ATTRS_OFFSET + 15; // 0x17
    let pre_end = BPD_ATTRS_OFFSET + ATTR_IDX_LEFT_FOOT; // 0x2F
    live_bpd[pre_start..pre_end].copy_from_slice(&shadow_bpd[pre_start..pre_end]);

    let post_start = BPD_ATTRS_OFFSET + ATTR_IDX_RIGHT_FOOT + 1; // 0x31
    let post_end = BPD_ATTRS_OFFSET + ATTR_BLOCK_LEN; // 0x4D
    live_bpd[post_start..post_end].copy_from_slice(&shadow_bpd[post_start..post_end]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fam_rating_to_pct_matches_native_loop() {
        assert_eq!(fam_rating_to_pct(20), 100.0);
        assert_eq!(fam_rating_to_pct(18), 100.0);
        assert_eq!(fam_rating_to_pct(17), 99.0);
        assert_eq!(fam_rating_to_pct(16), 98.0);
        assert_eq!(fam_rating_to_pct(15), 96.0);
        assert_eq!(fam_rating_to_pct(14), 94.0);
        assert_eq!(fam_rating_to_pct(13), 92.0);
        assert_eq!(fam_rating_to_pct(12), 88.0);
        assert!(fam_rating_to_pct(1) >= 1.0);
    }

    #[test]
    fn compute_pos_tax_and_dvar90_match_round2_counterexamples() {
        // Pure natural ST (pos 12 = 20, all others 1): pos_tax = 0
        let mut st_only = [1i8; 15];
        st_only[12] = 20;
        assert_eq!(compute_pos_tax(&st_only), 0);
        let d_st = compute_dvar90(139, 12, &st_only);
        assert_eq!(d_st, (((139.0f32 / 20.0f32 + 6.0f32) as f64) * 5.0));

        // Highly versatile player (GK+DC+DM+MC+AMC+ST = 20) -> pos_tax saturates at 100
        let mut versatile = [1i8; 15];
        for idx in [0, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12] {
            versatile[idx] = 20;
        }
        assert_eq!(compute_pos_tax(&versatile), 100);
        // CA 160, tax_ded = min(40, 33) = 33 -> ((160 - 33)f32/20f32 + 6f32)*5 = 61.75 (Neon B-1 repro!)
        let d_vers = compute_dvar90(160, 12, &versatile);
        assert_eq!(d_vers, (((127.0f32 / 20.0f32 + 6.0f32) as f64) * 5.0));

        // Native f32 intermediate parity (0x1817B6B2B): CA=112, tax=0 -> ((112f32/20f32 + 6f32) as f64)*5.0 = 58.00000190734863 > 58.0
        let d_112 = compute_dvar90(112, 12, &st_only);
        assert_eq!(d_112, ((((112.0f32) / 20.0f32 + 6.0f32) as f64) * 5.0));
        assert!(d_112 > 58.0);
    }

    #[test]
    fn select_allocator_feet_resolves_r2_01_counterexamples() {
        // Case 1 (Neon B-1): versatile player CA=160, dVar90=61.75, feet=(50,66), f_ref=50
        // Naive target_avg (70.0) would wrongly pick Naive; exact dVar90 (61.75) picks Strong100!
        let plan = select_allocator_feet(50, 66, 50, 61.75);
        assert_eq!(plan.primary, (50, 100));
        assert_eq!(plan.boundary_alt, Some((50, 66))); // within ±5.0 -> dual-shadow verified!

        // Case 2 (Codex R2-01): ST base 45, feet=(40,45), f_ref=5, target_CA=155 -> dVar90=68.75
        // Strong (45) < dVar90 (68.75) -> picks Naive (5, 45) directly, avoiding Strong100 -7 CA bug!
        let plan2 = select_allocator_feet(40, 45, 5, 68.75);
        assert_eq!(plan2.primary, (5, 45));
        assert_eq!(plan2.boundary_alt, None);

        // Case 3 (Neon B-1 oscillation repro): MC feet=(25,60), f_ref=50, target_CA=135 -> dVar90=63.75
        // Strong (60) < 63.75 -> stably picks Naive (25, 60) with boundary_alt (25, 100)
        let plan3 = select_allocator_feet(25, 60, 50, 63.75);
        assert_eq!(plan3.primary, (25, 60));
        assert_eq!(plan3.boundary_alt, Some((25, 100)));

        // Case 4: Standard strong=100 player (20/20 ST) under Full (5) & Mild (50)
        let p_full = select_allocator_feet(100, 100, 5, 65.0);
        assert_eq!(p_full.primary, (100, 5));
        assert_eq!(p_full.boundary_alt, None);

        let p_mild = select_allocator_feet(100, 100, 50, 65.0);
        assert_eq!(p_mild.primary, (100, 50));
        assert_eq!(p_mild.boundary_alt, None);

        // Case 5: One-footed player (20/3 = 100/15) under Mild (50) -> stays (100, 15) untouched!
        let p_one = select_allocator_feet(15, 100, 50, 65.0);
        assert_eq!(p_one.primary, (15, 100));
    }

    #[test]
    fn copy_non_foot_attributes_never_mutates_positions_or_feet() {
        let mut live = [0xAAu8; BPD_SIZE];
        let mut shadow = [0x55u8; BPD_SIZE];
        // Distinct sentinels in header, positions, feet, and tail
        live[0..8].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
        live[8..23].copy_from_slice(&[20; 15]);
        live[0x2F] = 100; // LF
        live[0x30] = 85; // RF
        live[0x4D..0x50].copy_from_slice(&[9, 10, 11]);
        shadow[0x2F] = 5;
        shadow[0x30] = 100;

        copy_non_foot_attributes(&shadow, &mut live);

        assert_eq!(&live[0..8], &[1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(&live[8..23], &[20; 15]);
        assert_eq!(live[0x2F], 100);
        assert_eq!(live[0x30], 85);
        assert_eq!(&live[0x4D..0x50], &[9, 10, 11]);
        // Non-foot attrs updated cleanly
        assert!(live[0x17..0x2F].iter().all(|&b| b == 0x55));
        assert!(live[0x31..0x4D].iter().all(|&b| b == 0x55));
    }
}
