//! Verified FM27 `27.2.x` (Steam & Xbox Game Pass) player identity & `HumanClub`
//! playing-club resolution (`Opt-D`: 20 -> 6/7 VQs, zero TLS cache — `F-02` = 0/70 stale).
//!
//! - **Zero-VQ static BSS read** of `*(base + profile.current_human_person)` (verified at install).
//! - **Merged per-struct `VirtualQuery`** (`PERSON` `0xB8`, `CONTRACT` `0x18`, `TEAM` `0x38`,
//!   `ACTUAL_PLAYER` `0x290`, `PLAYER_STAFF` `0x390`) with `checked_add` (`CE-5`) everywhere.
//! - **Single-pass `validate_player_root`** extracting both `person` and `playing_team`.
//! - **`club == human_club` early-out** (safe because `human_club` is freshly vtable-verified on
//!   every call with zero TLS cache!), preserving `MED-01` invalid-`club_vtable` fallback chain.

use fm27_foot_ca_core::profiles::ScopeProfile;

use crate::win32::{self, MIN_VALID_USER_ADDR};

pub const ACTUAL_PLAYER_PLAYING_TEAM_OFFSET: usize = 0x130;
pub const ACTUAL_PLAYER_BPD_OFFSET: usize = 0x148;
pub const ACTUAL_PLAYER_PERSON_OFFSET: usize = 0x288;
pub const PLAYER_STAFF_PERSON_OFFSET: usize = 0x380;

const PERSON_PRIMARY_CONTRACT_OFFSET: usize = 0xA8;
const PERSON_EXTRA_CONTRACTS_OFFSET: usize = 0xB0;
const CONTRACT_PERSON_OFFSET: usize = 0x08;
const CONTRACT_TEAM_OFFSET: usize = 0x10;
const TEAM_IS_NATIONAL_OFFSET: usize = 0x2F;
const TEAM_CLUB_OFFSET: usize = 0x30;

const PERSON_SPAN: usize = 0xB8;
const CONTRACT_SPAN: usize = 0x18;
const TEAM_SPAN: usize = 0x38;
const EXTRA_SLOTS_SPAN: usize = 32; // [CONTRACT*; 4]
const ACTUAL_PLAYER_SPAN: usize = 0x290;
const PLAYER_STAFF_SPAN: usize = 0x390;

#[derive(Clone, Copy)]
struct ValidatedPlayer {
    person: usize,
    playing_team: usize,
}

#[inline]
const fn is_aligned_user_ptr(addr: usize) -> bool {
    addr >= MIN_VALID_USER_ADDR && (addr & 7) == 0
}

#[inline]
unsafe fn read_u64_at(base: usize, offset: usize) -> Option<u64> {
    Some(unsafe { std::ptr::read_unaligned(base.checked_add(offset)? as *const u64) })
}

#[inline]
unsafe fn read_u8_at(base: usize, offset: usize) -> Option<u8> {
    Some(unsafe { std::ptr::read_unaligned(base.checked_add(offset)? as *const u8) })
}

/// Zero-VQ read of `*(base + profile.current_human_person)` (pinned DLL BSS verified at install).
#[inline]
fn read_human_person_ptr(profile: &ScopeProfile, base: usize) -> Option<usize> {
    let slot = base.checked_add(profile.current_human_person)?;
    if !is_aligned_user_ptr(slot) {
        return None;
    }
    let hp = unsafe { std::ptr::read_unaligned(slot as *const usize) };
    is_aligned_user_ptr(hp).then_some(hp)
}

/// Single merged VQ (`TEAM_SPAN = 0x38`): validates `TEAM` vtable and `is_national == 0`,
/// returning its aligned non-null `CLUB*` WITHOUT dereferencing `*club`.
fn read_team_club_ptr(profile: &ScopeProfile, base: usize, team: usize) -> Option<usize> {
    if !is_aligned_user_ptr(team) || !win32::is_range_readable(team, TEAM_SPAN) {
        return None;
    }
    if unsafe { read_u64_at(team, 0)? } as usize != base.checked_add(profile.team_vtable)?
        || unsafe { read_u8_at(team, TEAM_IS_NATIONAL_OFFSET)? } != 0
    {
        return None;
    }
    let club = unsafe { read_u64_at(team, TEAM_CLUB_OFFSET)? } as usize;
    is_aligned_user_ptr(club).then_some(club)
}

fn verify_club_vtable(profile: &ScopeProfile, base: usize, club: usize) -> bool {
    let Some(expected_vt) = base.checked_add(profile.club_vtable) else {
        return false;
    };
    is_aligned_user_ptr(club)
        && win32::is_range_readable(club, 8)
        && unsafe { std::ptr::read_unaligned(club as *const u64) } as usize == expected_vt
}

fn read_contract_club_ptr(
    profile: &ScopeProfile,
    base: usize,
    con: usize,
    expected_person: usize,
    allowed_vtable_rvas: &[usize],
) -> Option<usize> {
    if !is_aligned_user_ptr(con) || !win32::is_range_readable(con, CONTRACT_SPAN) {
        return None;
    }
    let vt = unsafe { read_u64_at(con, 0)? } as usize;
    if !allowed_vtable_rvas
        .iter()
        .any(|&rva| base.checked_add(rva) == Some(vt))
        || unsafe { read_u64_at(con, CONTRACT_PERSON_OFFSET)? } as usize != expected_person
    {
        return None;
    }
    read_team_club_ptr(
        profile,
        base,
        unsafe { read_u64_at(con, CONTRACT_TEAM_OFFSET)? } as usize,
    )
}

fn resolve_club_from_contract(
    profile: &ScopeProfile,
    base: usize,
    con: usize,
    expected_person: usize,
    allowed_vtable_rvas: &[usize],
) -> Option<usize> {
    let club = read_contract_club_ptr(profile, base, con, expected_person, allowed_vtable_rvas)?;
    verify_club_vtable(profile, base, club).then_some(club)
}

/// Validates `ACTUAL_PLAYER` (1 VQ of `0x290` B) or `PLAYER_STAFF` (`0x290` + `0x390` B) and
/// extracts both `PERSON*` and `playing_team*` in a single pass.
fn validate_player_root(
    profile: &ScopeProfile,
    base: usize,
    player_root: usize,
) -> Option<ValidatedPlayer> {
    if !is_aligned_user_ptr(player_root)
        || !win32::is_range_readable(player_root, ACTUAL_PLAYER_SPAN)
    {
        return None;
    }
    let vt = unsafe { read_u64_at(player_root, 0)? } as usize;
    let (person_off, expected_person_vt) = if Some(vt) == base.checked_add(profile.player_vtable) {
        (
            ACTUAL_PLAYER_PERSON_OFFSET,
            base.checked_add(profile.player_person_vtable)?,
        )
    } else if Some(vt) == base.checked_add(profile.player_staff_vtable) {
        if !win32::is_range_readable(player_root, PLAYER_STAFF_SPAN) {
            return None;
        }
        (
            PLAYER_STAFF_PERSON_OFFSET,
            base.checked_add(profile.player_staff_person_vtable)?,
        )
    } else {
        return None;
    };
    if unsafe { read_u64_at(player_root, person_off)? } as usize != expected_person_vt {
        return None;
    }
    Some(ValidatedPlayer {
        person: player_root.checked_add(person_off)?,
        playing_team: unsafe { read_u64_at(player_root, ACTUAL_PLAYER_PLAYING_TEAM_OFFSET)? }
            as usize,
    })
}

/// Resolves active human manager's freshly verified `CLUB*` (4 VQs, zero TLS cache -> zero staleness).
fn resolve_human_club_from_hp(profile: &ScopeProfile, base: usize, hp: usize) -> Option<usize> {
    if !win32::is_range_readable(hp, PERSON_SPAN)
        || unsafe { read_u64_at(hp, 0)? } as usize != base.checked_add(profile.human_vtable)?
    {
        return None;
    }

    let con0 = unsafe { read_u64_at(hp, PERSON_PRIMARY_CONTRACT_OFFSET)? } as usize;
    if let Some(club) = resolve_club_from_contract(
        profile,
        base,
        con0,
        hp,
        &[profile.full_vtable, profile.basic_vtable],
    ) {
        return Some(club);
    }

    let extra = unsafe { read_u64_at(hp, PERSON_EXTRA_CONTRACTS_OFFSET)? } as usize;
    if !is_aligned_user_ptr(extra) || !win32::is_range_readable(extra, EXTRA_SLOTS_SPAN) {
        return None;
    }
    for slot in [1usize, 3usize] {
        let con = unsafe { read_u64_at(extra, slot * 8)? } as usize;
        if let Some(club) =
            resolve_club_from_contract(profile, base, con, hp, &[profile.b_club_vtable])
        {
            return Some(club);
        }
    }
    None
}

/// Compares a candidate `CLUB*` against the freshly verified `human_club`:
/// - `Some(true)`: exact match with `human_club` (**0 extra VQs** on happy path)
/// - `Some(false)`: valid non-human `CLUB` (`club_vtable` verified) — stop fallback chain
/// - `None`: invalid `CLUB*` — continue contract fallback chain (`MED-01`)
#[inline]
fn matches_candidate_club(
    profile: &ScopeProfile,
    base: usize,
    club: usize,
    human_club: usize,
) -> Option<bool> {
    if club == human_club {
        Some(true)
    } else if verify_club_vtable(profile, base, club) {
        Some(false)
    } else {
        None
    }
}

fn contract_matches_human_club(
    profile: &ScopeProfile,
    base: usize,
    con: usize,
    expected_person: usize,
    allowed_vtable_rvas: &[usize],
    human_club: usize,
) -> Option<bool> {
    let club = read_contract_club_ptr(profile, base, con, expected_person, allowed_vtable_rvas)?;
    matches_candidate_club(profile, base, club, human_club)
}

/// Evaluates whether a validated player's current playing club matches the freshly verified `human_club`
/// (fast `+0x130`, then `LOAN`/`TRIAL`/`YOUTH_TRIAL`, then `FULL`/`BASIC`, then `B_CLUB` `[1]`/`[3]`).
fn player_matches_human_club(
    profile: &ScopeProfile,
    base: usize,
    vp: ValidatedPlayer,
    human_club: usize,
) -> bool {
    if let Some(club) = read_team_club_ptr(profile, base, vp.playing_team)
        && let Some(matched) = matches_candidate_club(profile, base, club, human_club)
    {
        return matched;
    }
    if !win32::is_range_readable(vp.person, PERSON_SPAN) {
        return false;
    }
    let Some(con0) = (unsafe { read_u64_at(vp.person, PERSON_PRIMARY_CONTRACT_OFFSET) }) else {
        return false;
    };
    let Some(extra) = (unsafe { read_u64_at(vp.person, PERSON_EXTRA_CONTRACTS_OFFSET) }) else {
        return false;
    };
    let (con0, extra) = (con0 as usize, extra as usize);
    let extra_ok = is_aligned_user_ptr(extra) && win32::is_range_readable(extra, EXTRA_SLOTS_SPAN);

    if extra_ok
        && let Some(temp_con) = (unsafe { read_u64_at(extra, 0) })
        && let Some(m) = contract_matches_human_club(
            profile,
            base,
            temp_con as usize,
            vp.person,
            &[
                profile.loan_vtable,
                profile.trial_vtable,
                profile.youth_trial_vtable,
            ],
            human_club,
        )
    {
        return m;
    }
    if let Some(m) = contract_matches_human_club(
        profile,
        base,
        con0,
        vp.person,
        &[profile.full_vtable, profile.basic_vtable],
        human_club,
    ) {
        return m;
    }
    if extra_ok {
        for slot in [1usize, 3usize] {
            if let Some(b_con) = (unsafe { read_u64_at(extra, slot * 8) })
                && let Some(m) = contract_matches_human_club(
                    profile,
                    base,
                    b_con as usize,
                    vp.person,
                    &[profile.b_club_vtable],
                    human_club,
                )
            {
                return m;
            }
        }
    }
    false
}

/// Returns `true` iff `player_root` is currently playing for the active human manager's club
/// (`6` VQs on match, `7` VQs on AI-reject; 0 TLS cache, 0 stale-club window).
pub fn is_player_in_human_club(profile: &ScopeProfile, base: usize, player_root: usize) -> bool {
    let Some(hp) = read_human_person_ptr(profile, base) else {
        return false;
    };
    let Some(vp) = validate_player_root(profile, base, player_root) else {
        return false;
    };
    let Some(human_club) = resolve_human_club_from_hp(profile, base, hp) else {
        return false;
    };
    player_matches_human_club(profile, base, vp, human_club)
}

/// Single-pass `HumanClub` scope check from RCA solver's `bpd_ptr` (`param_1`):
/// crash-preventing VQ on `bpd_ptr - 0x148` rejects bare stack `BPD` in 1 VQ and completes real
/// players in `6/7` VQs total.
pub fn is_bpd_in_human_club(profile: &ScopeProfile, base: usize, bpd_ptr: usize) -> bool {
    let Some(root) = bpd_ptr.checked_sub(ACTUAL_PLAYER_BPD_OFFSET) else {
        return false;
    };
    is_player_in_human_club(profile, base, root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm27_foot_ca_core::profiles::{STEAM_27_2_0, STEAM_27_2_1, XGP_27_2_0, XGP_27_2_1};
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn resolve_human_club(profile: &ScopeProfile, base: usize) -> Option<usize> {
        let hp = read_human_person_ptr(profile, base)?;
        resolve_human_club_from_hp(profile, base, hp)
    }

    fn resolve_player_playing_club(
        profile: &ScopeProfile,
        base: usize,
        player_root: usize,
    ) -> Option<usize> {
        let vp = validate_player_root(profile, base, player_root)?;
        if let Some(club) = read_team_club_ptr(profile, base, vp.playing_team)
            && verify_club_vtable(profile, base, club)
        {
            return Some(club);
        }
        if !win32::is_range_readable(vp.person, PERSON_SPAN) {
            return None;
        }
        let con0 = unsafe { read_u64_at(vp.person, PERSON_PRIMARY_CONTRACT_OFFSET)? } as usize;
        let extra = unsafe { read_u64_at(vp.person, PERSON_EXTRA_CONTRACTS_OFFSET)? } as usize;
        let extra_ok =
            is_aligned_user_ptr(extra) && win32::is_range_readable(extra, EXTRA_SLOTS_SPAN);
        if extra_ok {
            let temp_con = unsafe { read_u64_at(extra, 0)? } as usize;
            let temp_vts = [
                profile.loan_vtable,
                profile.trial_vtable,
                profile.youth_trial_vtable,
            ];
            if let Some(club) =
                resolve_club_from_contract(profile, base, temp_con, vp.person, &temp_vts)
            {
                return Some(club);
            }
        }
        if let Some(club) = resolve_club_from_contract(
            profile,
            base,
            con0,
            vp.person,
            &[profile.full_vtable, profile.basic_vtable],
        ) {
            return Some(club);
        }
        if extra_ok {
            for slot in [1usize, 3usize] {
                let b_con = unsafe { read_u64_at(extra, slot * 8)? } as usize;
                if let Some(club) = resolve_club_from_contract(
                    profile,
                    base,
                    b_con,
                    vp.person,
                    &[profile.b_club_vtable],
                ) {
                    return Some(club);
                }
            }
        }
        None
    }

    fn try_player_root_from_bpd(
        profile: &ScopeProfile,
        base: usize,
        bpd_ptr: usize,
    ) -> Option<usize> {
        let root = bpd_ptr.checked_sub(ACTUAL_PLAYER_BPD_OFFSET)?;
        let _ = validate_player_root(profile, base, root)?;
        Some(root)
    }

    fn make_club(profile: &ScopeProfile) -> Vec<u8> {
        let mut c = vec![0u8; 0x40];
        c[0..8].copy_from_slice(&(profile.club_vtable as u64).to_le_bytes());
        c
    }

    fn make_team(profile: &ScopeProfile, club: &[u8], is_national: u8) -> Vec<u8> {
        let mut t = vec![0u8; 0x40];
        t[0..8].copy_from_slice(&(profile.team_vtable as u64).to_le_bytes());
        t[TEAM_IS_NATIONAL_OFFSET] = is_national;
        t[TEAM_CLUB_OFFSET..TEAM_CLUB_OFFSET + 8]
            .copy_from_slice(&(club.as_ptr() as u64).to_le_bytes());
        t
    }

    fn make_contract(vtable_rva: usize, person_addr: usize, team: &[u8]) -> Vec<u8> {
        let mut c = vec![0u8; 0x30];
        c[0..8].copy_from_slice(&(vtable_rva as u64).to_le_bytes());
        c[CONTRACT_PERSON_OFFSET..CONTRACT_PERSON_OFFSET + 8]
            .copy_from_slice(&(person_addr as u64).to_le_bytes());
        c[CONTRACT_TEAM_OFFSET..CONTRACT_TEAM_OFFSET + 8]
            .copy_from_slice(&(team.as_ptr() as u64).to_le_bytes());
        c
    }

    fn make_human_person(
        profile: &ScopeProfile,
        primary_con: usize,
        extra_links: usize,
    ) -> Vec<u8> {
        let mut h = vec![0u8; 0xC0];
        h[0..8].copy_from_slice(&(profile.human_vtable as u64).to_le_bytes());
        h[PERSON_PRIMARY_CONTRACT_OFFSET..PERSON_PRIMARY_CONTRACT_OFFSET + 8]
            .copy_from_slice(&(primary_con as u64).to_le_bytes());
        h[PERSON_EXTRA_CONTRACTS_OFFSET..PERSON_EXTRA_CONTRACTS_OFFSET + 8]
            .copy_from_slice(&(extra_links as u64).to_le_bytes());
        h
    }

    fn assert_playing_club_resolution_for_profile(
        profile: &ScopeProfile,
        other_profile: &ScopeProfile,
    ) {
        let base = 0usize;
        let (club_a, club_b, club_c) = (make_club(profile), make_club(profile), make_club(profile));
        let (team_a, team_b, team_c) = (
            make_team(profile, &club_a, 0),
            make_team(profile, &club_b, 0),
            make_team(profile, &club_c, 0),
        );
        let team_nt = make_team(profile, &club_c, 1);

        let mut player = vec![0u8; 0x400];
        player[0..8].copy_from_slice(&(profile.player_vtable as u64).to_le_bytes());
        player[ACTUAL_PLAYER_PERSON_OFFSET..ACTUAL_PLAYER_PERSON_OFFSET + 8]
            .copy_from_slice(&(profile.player_person_vtable as u64).to_le_bytes());
        let person_addr = player.as_ptr() as usize + ACTUAL_PLAYER_PERSON_OFFSET;

        let mut full_con = make_contract(profile.full_vtable, person_addr, &team_a);
        player[ACTUAL_PLAYER_PERSON_OFFSET + PERSON_PRIMARY_CONTRACT_OFFSET
            ..ACTUAL_PLAYER_PERSON_OFFSET + PERSON_PRIMARY_CONTRACT_OFFSET + 8]
            .copy_from_slice(&(full_con.as_ptr() as u64).to_le_bytes());

        assert_eq!(
            resolve_player_playing_club(profile, base, player.as_ptr() as usize),
            Some(club_a.as_ptr() as usize)
        );
        assert_eq!(
            try_player_root_from_bpd(
                profile,
                base,
                player.as_ptr() as usize + ACTUAL_PLAYER_BPD_OFFSET
            ),
            Some(player.as_ptr() as usize)
        );
        assert_eq!(
            resolve_player_playing_club(other_profile, base, player.as_ptr() as usize),
            None
        );

        player[ACTUAL_PLAYER_PLAYING_TEAM_OFFSET..ACTUAL_PLAYER_PLAYING_TEAM_OFFSET + 8]
            .copy_from_slice(&(team_c.as_ptr() as u64).to_le_bytes());
        assert_eq!(
            resolve_player_playing_club(profile, base, player.as_ptr() as usize),
            Some(club_c.as_ptr() as usize)
        );

        player[ACTUAL_PLAYER_PLAYING_TEAM_OFFSET..ACTUAL_PLAYER_PLAYING_TEAM_OFFSET + 8]
            .copy_from_slice(&(team_nt.as_ptr() as u64).to_le_bytes());
        assert_eq!(
            resolve_player_playing_club(profile, base, player.as_ptr() as usize),
            Some(club_a.as_ptr() as usize)
        );

        let mut extra_slots = [0u64; 4];
        let extra_ptr = extra_slots.as_mut_ptr();
        player[ACTUAL_PLAYER_PERSON_OFFSET + PERSON_EXTRA_CONTRACTS_OFFSET
            ..ACTUAL_PLAYER_PERSON_OFFSET + PERSON_EXTRA_CONTRACTS_OFFSET + 8]
            .copy_from_slice(&(extra_ptr as u64).to_le_bytes());

        for temp_vt in [
            profile.loan_vtable,
            profile.trial_vtable,
            profile.youth_trial_vtable,
        ] {
            let temp_con = make_contract(temp_vt, person_addr, &team_b);
            unsafe { std::ptr::write_volatile(extra_ptr, temp_con.as_ptr() as u64) };
            assert_eq!(
                resolve_player_playing_club(profile, base, player.as_ptr() as usize),
                Some(club_b.as_ptr() as usize)
            );
        }

        unsafe { std::ptr::write_volatile(extra_ptr, 0u64) };
        let basic_con = make_contract(profile.basic_vtable, person_addr, &team_b);
        player[ACTUAL_PLAYER_PERSON_OFFSET + PERSON_PRIMARY_CONTRACT_OFFSET
            ..ACTUAL_PLAYER_PERSON_OFFSET + PERSON_PRIMARY_CONTRACT_OFFSET + 8]
            .copy_from_slice(&(basic_con.as_ptr() as u64).to_le_bytes());
        assert_eq!(
            resolve_player_playing_club(profile, base, player.as_ptr() as usize),
            Some(club_b.as_ptr() as usize)
        );

        let nt_con = make_contract(profile.full_vtable, person_addr, &team_nt);
        assert_eq!(
            resolve_club_from_contract(
                profile,
                base,
                nt_con.as_ptr() as usize,
                person_addr,
                &[profile.full_vtable, profile.basic_vtable]
            ),
            None
        );

        player[ACTUAL_PLAYER_PERSON_OFFSET + PERSON_PRIMARY_CONTRACT_OFFSET
            ..ACTUAL_PLAYER_PERSON_OFFSET + PERSON_PRIMARY_CONTRACT_OFFSET + 8]
            .copy_from_slice(&0u64.to_le_bytes());
        let b_con = make_contract(profile.b_club_vtable, person_addr, &team_c);
        unsafe { std::ptr::write_volatile(extra_ptr.add(3), b_con.as_ptr() as u64) };
        assert_eq!(
            resolve_player_playing_club(profile, base, player.as_ptr() as usize),
            Some(club_c.as_ptr() as usize)
        );

        unsafe { std::ptr::write_volatile(extra_ptr.add(3), 0u64) };
        full_con[CONTRACT_PERSON_OFFSET..CONTRACT_PERSON_OFFSET + 8]
            .copy_from_slice(&0xDEAD_BEEFu64.to_le_bytes());
        player[ACTUAL_PLAYER_PERSON_OFFSET + PERSON_PRIMARY_CONTRACT_OFFSET
            ..ACTUAL_PLAYER_PERSON_OFFSET + PERSON_PRIMARY_CONTRACT_OFFSET + 8]
            .copy_from_slice(&(full_con.as_ptr() as u64).to_le_bytes());
        assert_eq!(
            resolve_player_playing_club(profile, base, player.as_ptr() as usize),
            None
        );

        let mut staff = vec![0u8; 0x480];
        staff[0..8].copy_from_slice(&(profile.player_staff_vtable as u64).to_le_bytes());
        staff[PLAYER_STAFF_PERSON_OFFSET..PLAYER_STAFF_PERSON_OFFSET + 8]
            .copy_from_slice(&(profile.player_staff_person_vtable as u64).to_le_bytes());
        staff[ACTUAL_PLAYER_PLAYING_TEAM_OFFSET..ACTUAL_PLAYER_PLAYING_TEAM_OFFSET + 8]
            .copy_from_slice(&(team_a.as_ptr() as u64).to_le_bytes());
        assert_eq!(
            resolve_player_playing_club(profile, base, staff.as_ptr() as usize),
            Some(club_a.as_ptr() as usize)
        );
        assert_eq!(
            try_player_root_from_bpd(
                profile,
                base,
                staff.as_ptr() as usize + ACTUAL_PLAYER_BPD_OFFSET
            ),
            Some(staff.as_ptr() as usize)
        );

        let bare_region = vec![0u64; ACTUAL_PLAYER_SPAN / 8];
        assert_eq!(
            try_player_root_from_bpd(
                profile,
                base,
                bare_region.as_ptr() as usize + ACTUAL_PLAYER_BPD_OFFSET
            ),
            None
        );
        assert_eq!(
            try_player_root_from_bpd(profile, base, ACTUAL_PLAYER_BPD_OFFSET - 8),
            None
        );
        assert_eq!(
            resolve_player_playing_club(profile, base, usize::MAX - 8),
            None
        );
        let _ = std::hint::black_box(&extra_slots);
    }

    #[test]
    fn resolves_playing_club_for_steam_27_2_0_profile() {
        assert_playing_club_resolution_for_profile(&STEAM_27_2_0.scope, &XGP_27_2_0.scope);
    }

    #[test]
    fn resolves_playing_club_for_xgp_27_2_0_profile() {
        assert_playing_club_resolution_for_profile(&XGP_27_2_0.scope, &STEAM_27_2_0.scope);
    }

    #[test]
    fn resolves_playing_club_for_steam_27_2_1_profile() {
        assert_playing_club_resolution_for_profile(&STEAM_27_2_1.scope, &STEAM_27_2_0.scope);
        assert_playing_club_resolution_for_profile(&STEAM_27_2_1.scope, &XGP_27_2_0.scope);
    }

    #[test]
    fn resolves_playing_club_for_xgp_27_2_1_profile() {
        assert_playing_club_resolution_for_profile(&XGP_27_2_1.scope, &STEAM_27_2_0.scope);
        assert_playing_club_resolution_for_profile(&XGP_27_2_1.scope, &XGP_27_2_0.scope);
        assert_playing_club_resolution_for_profile(&XGP_27_2_1.scope, &STEAM_27_2_1.scope);
    }

    #[test]
    fn human_club_reflects_inplace_contract_and_team_mutations_immediately_zero_stale_f02() {
        let bss_hp = AtomicUsize::new(0);
        let mut profile = STEAM_27_2_0.scope;
        profile.current_human_person = &bss_hp as *const AtomicUsize as usize;
        let base = 0usize;

        let (club_a, club_b) = (make_club(&profile), make_club(&profile));
        let (mut team_a, mut team_b) = (
            make_team(&profile, &club_a, 0),
            make_team(&profile, &club_b, 0),
        );

        let mut human = make_human_person(&profile, 0, 0);
        let hp_addr = human.as_ptr() as usize;
        let mut con_a = make_contract(profile.full_vtable, hp_addr, &team_a);
        human[PERSON_PRIMARY_CONTRACT_OFFSET..PERSON_PRIMARY_CONTRACT_OFFSET + 8]
            .copy_from_slice(&(con_a.as_ptr() as u64).to_le_bytes());

        let mut player_a = vec![0u8; 0x400];
        player_a[0..8].copy_from_slice(&(profile.player_vtable as u64).to_le_bytes());
        player_a[ACTUAL_PLAYER_PERSON_OFFSET..ACTUAL_PLAYER_PERSON_OFFSET + 8]
            .copy_from_slice(&(profile.player_person_vtable as u64).to_le_bytes());
        player_a[ACTUAL_PLAYER_PLAYING_TEAM_OFFSET..ACTUAL_PLAYER_PLAYING_TEAM_OFFSET + 8]
            .copy_from_slice(&(team_a.as_ptr() as u64).to_le_bytes());
        let mut player_b = player_a.clone();
        player_b[ACTUAL_PLAYER_PLAYING_TEAM_OFFSET..ACTUAL_PLAYER_PLAYING_TEAM_OFFSET + 8]
            .copy_from_slice(&(team_b.as_ptr() as u64).to_le_bytes());

        assert_eq!(resolve_human_club(&profile, base), None);
        bss_hp.store(hp_addr, Ordering::SeqCst);
        assert_eq!(
            resolve_human_club(&profile, base),
            Some(club_a.as_ptr() as usize)
        );
        assert!(is_player_in_human_club(
            &profile,
            base,
            player_a.as_ptr() as usize
        ));
        assert!(is_bpd_in_human_club(
            &profile,
            base,
            player_a.as_ptr() as usize + ACTUAL_PLAYER_BPD_OFFSET
        ));
        assert!(!is_player_in_human_club(
            &profile,
            base,
            player_b.as_ptr() as usize
        ));

        // F-02a: Mutate `*(con_a + 0x10)` in place (same `hp` AND `con0`) -> call #1 sees Club B!
        con_a[CONTRACT_TEAM_OFFSET..CONTRACT_TEAM_OFFSET + 8]
            .copy_from_slice(&(team_b.as_ptr() as u64).to_le_bytes());
        assert_eq!(
            resolve_human_club(&profile, base),
            Some(club_b.as_ptr() as usize)
        );
        assert!(is_player_in_human_club(
            &profile,
            base,
            player_b.as_ptr() as usize
        ));
        assert!(!is_player_in_human_club(
            &profile,
            base,
            player_a.as_ptr() as usize
        ));

        // F-02b: Mutate `*(team_b + 0x30)` in place (club_b -> club_a) -> call #1 sees Club A!
        team_b[TEAM_CLUB_OFFSET..TEAM_CLUB_OFFSET + 8]
            .copy_from_slice(&(club_a.as_ptr() as u64).to_le_bytes());
        assert_eq!(
            resolve_human_club(&profile, base),
            Some(club_a.as_ptr() as usize)
        );
        assert!(is_player_in_human_club(
            &profile,
            base,
            player_a.as_ptr() as usize
        ));

        // Corrupt `team_a` club pointer -> fails cleanly
        team_a[TEAM_CLUB_OFFSET..TEAM_CLUB_OFFSET + 8].copy_from_slice(&0u64.to_le_bytes());
        assert!(!is_player_in_human_club(
            &profile,
            base,
            player_a.as_ptr() as usize
        ));
    }

    #[test]
    fn invalid_playing_team_club_vtable_falls_back_to_contract_med01() {
        let bss_hp = AtomicUsize::new(0);
        let mut profile = STEAM_27_2_0.scope;
        profile.current_human_person = &bss_hp as *const AtomicUsize as usize;
        let base = 0usize;

        let club_human = make_club(&profile);
        let team_human = make_team(&profile, &club_human, 0);
        let mut bad_club = vec![0u8; 0x40];
        bad_club[0..8].copy_from_slice(&0xBAD0_C10Bu64.to_le_bytes());
        let team_with_bad_club = make_team(&profile, &bad_club, 0);

        let mut human = make_human_person(&profile, 0, 0);
        let hp_addr = human.as_ptr() as usize;
        let con_human = make_contract(profile.full_vtable, hp_addr, &team_human);
        human[PERSON_PRIMARY_CONTRACT_OFFSET..PERSON_PRIMARY_CONTRACT_OFFSET + 8]
            .copy_from_slice(&(con_human.as_ptr() as u64).to_le_bytes());
        bss_hp.store(hp_addr, Ordering::SeqCst);

        let mut player = vec![0u8; 0x400];
        player[0..8].copy_from_slice(&(profile.player_vtable as u64).to_le_bytes());
        player[ACTUAL_PLAYER_PERSON_OFFSET..ACTUAL_PLAYER_PERSON_OFFSET + 8]
            .copy_from_slice(&(profile.player_person_vtable as u64).to_le_bytes());
        let person_addr = player.as_ptr() as usize + ACTUAL_PLAYER_PERSON_OFFSET;
        let con_player = make_contract(profile.full_vtable, person_addr, &team_human);
        player[ACTUAL_PLAYER_PLAYING_TEAM_OFFSET..ACTUAL_PLAYER_PLAYING_TEAM_OFFSET + 8]
            .copy_from_slice(&(team_with_bad_club.as_ptr() as u64).to_le_bytes());
        player[ACTUAL_PLAYER_PERSON_OFFSET + PERSON_PRIMARY_CONTRACT_OFFSET
            ..ACTUAL_PLAYER_PERSON_OFFSET + PERSON_PRIMARY_CONTRACT_OFFSET + 8]
            .copy_from_slice(&(con_player.as_ptr() as u64).to_le_bytes());

        assert_eq!(
            resolve_player_playing_club(&profile, base, player.as_ptr() as usize),
            Some(club_human.as_ptr() as usize)
        );
        assert!(is_player_in_human_club(
            &profile,
            base,
            player.as_ptr() as usize
        ));
    }
}
