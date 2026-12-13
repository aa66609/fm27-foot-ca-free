//! Platform-independent, zero-`unsafe` functional policy for FM27 Foot-Free CA:
//! - `resolve_best_pos` exact native port (`B3`, `CE-12`)
//! - `eval_cliff_safe_rca_policy` exact `strong == 100` gate (`G-02`, `G-25`)
//! - Overflow-free dual-shadow candidate selection (`CE-1`)
//! - Pure `+0x1B8` temporary attribute modifier decoding & first-match stripping (`A3`, `CE-7`)
//! - 64-bit FNV-1a content hash for hot-reload change detection (`CE-4`)

use crate::MAX_RAW_FOOT;
use crate::math::{
    ATTR_BLOCK_LEN, ATTR_IDX_LEFT_FOOT, ATTR_IDX_RIGHT_FOOT, BPD_ATTRS_OFFSET, BPD_SIZE,
    NATIVE_POS_EVAL_ORDER, POS_SLOT_COUNT, f2_naive_feet, f2_strong100_feet,
};

/// Maximum number of `u16` temporary attribute modifier entries guarded in `player + 0x1B8`.
pub const TEMP_MOD_MAX_ENTRIES: usize = 128;

/// Maximum byte span (`128 * 2 = 256`) accepted by the fail-closed temp-mod guard.
pub const TEMP_MOD_MAX_BYTES: usize = TEMP_MOD_MAX_ENTRIES * 2;

/// Primary dual-shadow RCA error threshold (`err_primary > 1`) triggering the alternate trial.
pub const DUAL_SHADOW_RETRY_ERR_THRESHOLD: u16 = 1;

/// Returns `true` iff a cached `best_pos (+0x270)` is a valid playable position (never `1` `SW`)
/// whose current positional familiarity is still `>= 12`.
#[inline]
pub const fn is_cached_best_pos_valid(cached: i8, positions: &[i8; POS_SLOT_COUNT]) -> bool {
    cached >= 0 && cached < POS_SLOT_COUNT as i8 && cached != 1 && positions[cached as usize] >= 12
}

/// Pure port of native `FUN_1817bc2d0` (`0x1817bc312..0x1817bc58c`) best-position resolution (`B3`).
///
/// Preserves exact native parity (including `CE-12`: `GK >= 15` returns `0`; all playable positions
/// `<= 0` returns `-1`; all playable positions `1..=11` returns the first `>= 1` position in
/// `NATIVE_POS_EVAL_ORDER`, i.e. `0 (GK)` when `GK >= 1`).
///
/// Stage-3 verified 0-call skip (`Opt-G2`): when `positions[0] < 15` and **strictly over
/// `NATIVE_POS_EVAL_ORDER`** (skipping `pos == 1` `SW`) exactly one position has `fam >= 12`,
/// returns that position immediately with `0` `eval_rca` calls (relying on native `orig_rca >= 0`,
/// clamped to `1..=200` at `0x1817b2d7e`).
pub fn resolve_best_pos<F: FnMut(i8) -> i16>(
    positions: &[i8; POS_SLOT_COUNT],
    mut eval_rca: F,
) -> i8 {
    if positions[0] >= 15 {
        return 0;
    }

    let mut eligible_count = 0usize;
    let mut unique_pos = -1i8;
    for &pos in &NATIVE_POS_EVAL_ORDER {
        if positions[pos as usize] >= 12 {
            eligible_count += 1;
            unique_pos = pos;
        }
    }
    if eligible_count == 1 {
        return unique_pos;
    }

    let mut best_pos: i8 = -1;
    let mut best_rca: i16 = 0;
    let mut best_fam_fallback: i8 = 1;
    let mut c21: i8 = 1;

    for &pos in &NATIVE_POS_EVAL_ORDER {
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

/// Pure scalar `F2-CliffSafe(f_ref) = min(R_Naive, R_Strong100)` policy.
///
/// Matches native `FUN_1817b14d0` (`0x1817b1723`/`0x1817b1752`, exact `cmp byte ptr, 0x64`):
/// skips the second `Strong100` call iff `max(lf, rf) == 100` (where `F2_Naive == F2_Strong100`).
pub fn eval_cliff_safe_rca_policy<F: FnMut(i8, i8) -> i16>(
    lf: i8,
    rf: i8,
    f_ref: i8,
    mut eval_rca: F,
) -> i16 {
    let (n_lf, n_rf) = f2_naive_feet(lf, rf, f_ref);
    let r_naive = eval_rca(n_lf, n_rf);

    if lf.max(rf) == MAX_RAW_FOOT {
        return r_naive;
    }

    let (s_lf, s_rf) = f2_strong100_feet(lf, rf, f_ref);
    let r_s100 = eval_rca(s_lf, s_rf);
    r_naive.min(r_s100)
}

/// Returns `true` when the primary shadow's RCA error exceeds `1` CA (`err_primary > 1`),
/// warranting a second dual-shadow allocator trial (`CE-1` overflow-free `abs_diff`).
#[inline]
pub const fn should_try_alt_shadow(stored_ca: i16, rca_primary: i16) -> bool {
    rca_primary.abs_diff(stored_ca) > DUAL_SHADOW_RETRY_ERR_THRESHOLD
}

/// Returns `true` iff `rca_alt` is strictly closer to `stored_ca` than `rca_primary`
/// (`CE-1` fix: uses `i16::abs_diff` -> `u16`, immune to `i16` subtraction/`abs` overflow).
#[inline]
pub const fn choose_dual_shadow_candidate(stored_ca: i16, rca_primary: i16, rca_alt: i16) -> bool {
    rca_alt.abs_diff(stored_ca) < rca_primary.abs_diff(stored_ca)
}

/// Decoded `player + 0x1B8` temporary attribute modifier entry (`low byte = slot`, `high byte = signed delta`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TempModEntry {
    pub slot: u8,
    pub delta: i8,
}

/// Decodes a packed `u16` entry from FM27's `player + 0x1B8` `std::vector<u16>`.
#[inline]
pub const fn decode_temp_mod_entry(raw: u16) -> TempModEntry {
    TempModEntry {
        slot: (raw & 0xFF) as u8,
        delta: (raw >> 8) as u8 as i8,
    }
}

/// Encodes `(slot, delta)` back into FM27's packed `u16` format.
#[inline]
pub const fn encode_temp_mod_entry(slot: u8, delta: i8) -> u16 {
    (slot as u16) | (((delta as u8) as u16) << 8)
}

/// Returns `true` iff `slot` targets left foot (`39`) or right foot (`40`).
#[inline]
pub const fn is_foot_temp_mod_slot(slot: u8) -> bool {
    let idx = slot as usize;
    idx == ATTR_IDX_LEFT_FOOT || idx == ATTR_IDX_RIGHT_FOOT
}

/// Validates a `+0x1B8` `std::vector<u16>` byte span (`CE-7`): must be even and `<= TEMP_MOD_MAX_BYTES`.
#[inline]
pub const fn temp_mod_entry_count(byte_len: usize) -> Option<usize> {
    if (byte_len & 1) == 0 && byte_len <= TEMP_MOD_MAX_BYTES {
        Some(byte_len / 2)
    } else {
        None
    }
}

/// Subtracts active non-foot temporary modifiers from a 69-slot attribute block (`A3`), matching
/// native `FUN_1817bc2d0` (`0x1817bc3b5..0x1817bc3cd`) first-match precedence (even when the first
/// matching entry has `delta == 0`) and clamping adjusted values to `1..=100` with zero overflow.
pub fn strip_non_foot_temp_mods(attrs: &mut [i8; ATTR_BLOCK_LEN], entries: &[u16]) {
    let mut seen = [false; ATTR_BLOCK_LEN];
    for &raw in entries {
        let entry = decode_temp_mod_entry(raw);
        let idx = usize::from(entry.slot);
        if !(POS_SLOT_COUNT..ATTR_BLOCK_LEN).contains(&idx)
            || is_foot_temp_mod_slot(entry.slot)
            || seen[idx]
        {
            continue;
        }
        seen[idx] = true;
        if entry.delta != 0 {
            let stripped =
                (i32::from(attrs[idx]) - i32::from(entry.delta)).clamp(1, i32::from(MAX_RAW_FOOT));
            attrs[idx] = stripped as i8;
        }
    }
}

/// Convenience wrapper applying [`strip_non_foot_temp_mods`] directly to a raw `0x50`-byte `BPD` buffer.
pub fn strip_non_foot_temp_mods_in_bpd(bpd: &mut [u8; BPD_SIZE], entries: &[u16]) {
    let mut attrs = [0i8; ATTR_BLOCK_LEN];
    for (dst, &src) in attrs
        .iter_mut()
        .zip(&bpd[BPD_ATTRS_OFFSET..BPD_ATTRS_OFFSET + ATTR_BLOCK_LEN])
    {
        *dst = src as i8;
    }
    strip_non_foot_temp_mods(&mut attrs, entries);
    for (dst, &src) in bpd[BPD_ATTRS_OFFSET..BPD_ATTRS_OFFSET + ATTR_BLOCK_LEN]
        .iter_mut()
        .zip(&attrs)
    {
        *dst = src as u8;
    }
}

/// 64-bit FNV-1a content hash for hot-reload change detection (`CE-4` fix).
#[inline]
pub const fn fnv1a_64(bytes: &[u8]) -> u64 {
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut hash = OFFSET_BASIS;
    let mut i = 0;
    while i < bytes.len() {
        hash ^= bytes[i] as u64;
        hash = hash.wrapping_mul(PRIME);
        i += 1;
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un-optimized verbatim reference loop from `HEAD:hooks.rs:429-478` / native `0x1817bc312..0x1817bc58c`.
    fn reference_resolve_best_pos<F: FnMut(i8) -> i16>(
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
        for &pos in &NATIVE_POS_EVAL_ORDER {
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

    #[test]
    fn resolve_best_pos_honors_gk_fast_path_sw_trap_ce12_and_b3() {
        // 1. GK >= 15 returns 0 with 0 calls
        let mut gk = [1i8; POS_SLOT_COUNT];
        gk[0] = 15;
        gk[12] = 20;
        let mut calls = 0usize;
        assert_eq!(
            resolve_best_pos(&gk, |_| {
                calls += 1;
                100
            }),
            0
        );
        assert_eq!(calls, 0);

        // 2. Single playable pos >= 12 (Opt-G2 Stage-3 verified 0-call skip)
        let mut single_st = [1i8; POS_SLOT_COUNT];
        single_st[12] = 20;
        single_st[1] = 20; // SW ignored!
        calls = 0;
        assert_eq!(
            resolve_best_pos(&single_st, |_| {
                calls += 1;
                100
            }),
            12
        );
        assert_eq!(calls, 0);

        // 3. Stage-3 SW trap: SW=20, ST=11, others=1 MUST return 0 (GK), NEVER 1 (SW)!
        let mut sw_trap = [1i8; POS_SLOT_COUNT];
        sw_trap[1] = 20;
        sw_trap[12] = 11;
        calls = 0;
        assert_eq!(
            resolve_best_pos(&sw_trap, |_| {
                calls += 1;
                100
            }),
            0
        );
        assert_eq!(calls, 0);

        // 4. CE-12: all <= 0 returns -1 (even if SW=20!), all 1..=11 returns 0 (GK)
        let mut all_zero = [0i8; POS_SLOT_COUNT];
        all_zero[1] = 20;
        assert_eq!(resolve_best_pos(&all_zero, |_| 100), -1);

        let mut all_low = [1i8; POS_SLOT_COUNT];
        all_low[12] = 11;
        assert_eq!(resolve_best_pos(&all_low, |_| 100), 0);

        // 5. Codex B3 multi-position DC=20 + ST=20: calls eval_rca for both & picks highest!
        let mut dc_st = [1i8; POS_SLOT_COUNT];
        dc_st[3] = 20;
        dc_st[12] = 20;
        let mut visited = Vec::new();
        let winner = resolve_best_pos(&dc_st, |pos| {
            visited.push(pos);
            match pos {
                3 => 155,
                12 => 159,
                _ => 10,
            }
        });
        assert_eq!(winner, 12);
        assert_eq!(visited, vec![3, 12]);

        // 6. Cached best_pos helper rejects SW=1 and fam < 12
        assert!(is_cached_best_pos_valid(12, &dc_st));
        assert!(!is_cached_best_pos_valid(1, &sw_trap));
        assert!(!is_cached_best_pos_valid(12, &sw_trap));
        assert!(!is_cached_best_pos_valid(-1, &dc_st));
        assert!(!is_cached_best_pos_valid(15, &dc_st));
    }

    #[test]
    fn resolve_best_pos_matches_reference_loop_across_5000_random_profiles() {
        let mut seed: u64 = 0xB3_C0DE_1234_9876;
        let mut next = || -> u64 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..5_000 {
            let mut pos = [0i8; POS_SLOT_COUNT];
            let sparse = (next() % 3) == 0;
            for slot in &mut pos {
                *slot = if sparse {
                    match next() % 6 {
                        0 => -1,
                        1 => 0,
                        2..=4 => ((next() % 11) + 1) as i8,
                        _ => ((next() % 9) + 12) as i8,
                    }
                } else {
                    ((next() % 22) as i8) - 1
                };
            }
            let mut scores = [1i16; POS_SLOT_COUNT];
            for s in &mut scores {
                *s = ((next() % 200) + 1) as i16;
            }
            let expected = reference_resolve_best_pos(&pos, |p| scores[p as usize]);
            let got = resolve_best_pos(&pos, |p| scores[p as usize]);
            assert_eq!(got, expected, "mismatch for pos={pos:?}, scores={scores:?}");
        }
    }

    #[test]
    fn eval_cliff_safe_rca_policy_matches_head_exact_strong100_gate() {
        // strong == 100 -> 1 call
        let mut calls = 0;
        let r = eval_cliff_safe_rca_policy(100, 80, 5, |lf, rf| {
            calls += 1;
            assert_eq!((lf, rf), (100, 5));
            110
        });
        assert_eq!((r, calls), (110, 1));

        // strong < 100 -> ALWAYS 2 calls (Opt-G1 pruned; 1:1 parity with HEAD!)
        let mut seen = Vec::new();
        let r = eval_cliff_safe_rca_policy(70, 50, 5, |lf, rf| {
            seen.push((lf, rf));
            if lf == 100 { 92 } else { 98 }
        });
        assert_eq!(r, 92);
        assert_eq!(seen, vec![(70, 5), (100, 5)]);

        // Even when r_naive == 1, Opt-G1 is pruned -> still evaluates Strong100 and takes min
        seen.clear();
        let r = eval_cliff_safe_rca_policy(70, 50, 5, |lf, rf| {
            seen.push((lf, rf));
            1
        });
        assert_eq!(r, 1);
        assert_eq!(seen, vec![(70, 5), (100, 5)]);

        // Non-skip when strong > 100 (G-25 / CE-10 exact `== 100` gate!) -> 2 calls!
        seen.clear();
        let r = eval_cliff_safe_rca_policy(105, 50, 5, |lf, rf| {
            seen.push((lf, rf));
            if lf == 100 { 130 } else { 142 }
        });
        assert_eq!(r, 130);
        assert_eq!(seen, vec![(105, 5), (100, 5)]);
    }

    #[test]
    fn dual_shadow_selection_is_overflow_free_across_ce1_extremes() {
        assert!(should_try_alt_shadow(-32767, 1));
        assert!(choose_dual_shadow_candidate(-32767, 1, -32766));
        assert!(!choose_dual_shadow_candidate(-32767, 1, 200));

        for stored_ca in [i16::MIN, -32767, -32568, -1, 0, 1, 140, 200, i16::MAX] {
            for rca_p in 1i16..=200 {
                let err_p = (i32::from(rca_p) - i32::from(stored_ca)).unsigned_abs();
                assert_eq!(should_try_alt_shadow(stored_ca, rca_p), err_p > 1);
                let rca_a = rca_p.saturating_sub(1).max(1);
                let err_a = (i32::from(rca_a) - i32::from(stored_ca)).unsigned_abs();
                assert_eq!(
                    choose_dual_shadow_candidate(stored_ca, rca_p, rca_a),
                    err_a < err_p
                );
            }
        }

        assert!(!choose_dual_shadow_candidate(140, 142, 138));
        assert!(!should_try_alt_shadow(140, 141));
        assert!(should_try_alt_shadow(140, 142));
    }

    #[test]
    fn temp_mod_helpers_enforce_a3_first_match_ce7_bounds_and_exhaustive_65536_arithmetic() {
        assert_eq!(temp_mod_entry_count(0), Some(0));
        assert_eq!(temp_mod_entry_count(8), Some(4));
        assert_eq!(
            temp_mod_entry_count(TEMP_MOD_MAX_BYTES),
            Some(TEMP_MOD_MAX_ENTRIES)
        );
        assert_eq!(temp_mod_entry_count(TEMP_MOD_MAX_BYTES + 2), None);
        assert_eq!(temp_mod_entry_count(3), None);

        assert!(is_foot_temp_mod_slot(ATTR_IDX_LEFT_FOOT as u8));
        assert!(is_foot_temp_mod_slot(ATTR_IDX_RIGHT_FOOT as u8));
        assert!(!is_foot_temp_mod_slot(16));
        assert!(!is_foot_temp_mod_slot(0));

        for cur in i8::MIN..=i8::MAX {
            for delta in i8::MIN..=i8::MAX {
                let mut attrs = [50i8; ATTR_BLOCK_LEN];
                attrs[16] = cur;
                let raw = encode_temp_mod_entry(16, delta);
                assert_eq!(decode_temp_mod_entry(raw), TempModEntry { slot: 16, delta });
                strip_non_foot_temp_mods(&mut attrs, &[raw]);
                if delta == 0 {
                    assert_eq!(attrs[16], cur);
                } else {
                    let expected = (i32::from(cur) - i32::from(delta)).clamp(1, 100) as i8;
                    assert_eq!(attrs[16], expected);
                    assert!((1..=100).contains(&attrs[16]));
                }
            }
        }

        let entries = [
            encode_temp_mod_entry(0, 10),
            encode_temp_mod_entry(14, -5),
            encode_temp_mod_entry(16, 10),
            encode_temp_mod_entry(16, -20),
            encode_temp_mod_entry(17, 0),
            encode_temp_mod_entry(17, 15),
            encode_temp_mod_entry(18, -128),
            encode_temp_mod_entry(39, 8),
            encode_temp_mod_entry(40, -6),
            encode_temp_mod_entry(69, 5),
            encode_temp_mod_entry(255, 5),
        ];
        let mut bpd = [50u8; BPD_SIZE];
        bpd[BPD_ATTRS_OFFSET] = 20;
        bpd[BPD_ATTRS_OFFSET + 14] = 15;
        bpd[BPD_ATTRS_OFFSET + 16] = 70;
        bpd[BPD_ATTRS_OFFSET + 17] = 60;
        bpd[BPD_ATTRS_OFFSET + 18] = 10;
        bpd[BPD_ATTRS_OFFSET + ATTR_IDX_LEFT_FOOT] = 100;
        bpd[BPD_ATTRS_OFFSET + ATTR_IDX_RIGHT_FOOT] = 85;

        strip_non_foot_temp_mods_in_bpd(&mut bpd, &entries);

        assert_eq!(bpd[BPD_ATTRS_OFFSET], 20);
        assert_eq!(bpd[BPD_ATTRS_OFFSET + 14], 15);
        assert_eq!(bpd[BPD_ATTRS_OFFSET + 16], 60);
        assert_eq!(bpd[BPD_ATTRS_OFFSET + 17], 60);
        assert_eq!(bpd[BPD_ATTRS_OFFSET + 18], 100);
        assert_eq!(bpd[BPD_ATTRS_OFFSET + ATTR_IDX_LEFT_FOOT], 100);
        assert_eq!(bpd[BPD_ATTRS_OFFSET + ATTR_IDX_RIGHT_FOOT], 85);
    }

    #[test]
    fn fnv1a_64_matches_reference_vectors_and_distinguishes_ce4_equal_length_configs() {
        assert_eq!(fnv1a_64(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a_64(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a_64(b"foobar"), 0x8594_4171_f739_67e8);

        let full = b"mode full\nscope global\n";
        let mild = b"mode mild\nscope global\n";
        assert_eq!(full.len(), 23);
        assert_eq!(mild.len(), 23);
        assert_ne!(fnv1a_64(full), fnv1a_64(mild));
    }

    #[test]
    fn strip_non_foot_temp_mods_deterministic_stateful_2000_sequences() {
        let mut seed: u64 = 0xA3_7E4D_01B8_9999;
        let mut next = || -> u64 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };

        for _ in 0..2_000 {
            let mut attrs = [0i8; ATTR_BLOCK_LEN];
            for slot in &mut attrs {
                *slot = ((next() % 100) + 1) as i8;
            }
            let orig = attrs;

            let len = (next() as usize) % (TEMP_MOD_MAX_ENTRIES + 1);
            let mut entries = Vec::with_capacity(len);
            for _ in 0..len {
                let slot = match next() % 10 {
                    0 => ATTR_IDX_LEFT_FOOT as u8,
                    1 => ATTR_IDX_RIGHT_FOOT as u8,
                    2 => (next() % 15) as u8,
                    3 => (69 + (next() % 187)) as u8,
                    _ => (15 + (next() % 54)) as u8,
                };
                let delta = match next() % 8 {
                    0 => 0i8,
                    1 => i8::MIN,
                    2 => i8::MAX,
                    _ => (next() as u8) as i8,
                };
                entries.push(encode_temp_mod_entry(slot, delta));
            }

            strip_non_foot_temp_mods(&mut attrs, &entries);

            assert_eq!(&attrs[..POS_SLOT_COUNT], &orig[..POS_SLOT_COUNT]);
            assert_eq!(attrs[ATTR_IDX_LEFT_FOOT], orig[ATTR_IDX_LEFT_FOOT]);
            assert_eq!(attrs[ATTR_IDX_RIGHT_FOOT], orig[ATTR_IDX_RIGHT_FOOT]);

            for slot in POS_SLOT_COUNT..ATTR_BLOCK_LEN {
                if slot == ATTR_IDX_LEFT_FOOT || slot == ATTR_IDX_RIGHT_FOOT {
                    continue;
                }
                let first = entries
                    .iter()
                    .copied()
                    .map(decode_temp_mod_entry)
                    .find(|e| usize::from(e.slot) == slot);
                let expected = match first {
                    Some(e) if e.delta != 0 => {
                        (i32::from(orig[slot]) - i32::from(e.delta)).clamp(1, 100) as i8
                    }
                    _ => orig[slot],
                };
                assert_eq!(attrs[slot], expected, "slot {slot} mismatch");
            }
        }
    }
}
