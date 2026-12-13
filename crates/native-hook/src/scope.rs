//! Verified FM27 `27.2.0+2531741` (Steam & Xbox Game Pass) player identity & `HumanClub`
//! playing-club resolution.
//!
//! Per-build RVAs (`current_human_person` + 13 RTTI vtables) live in [`crate::profiles::ScopeProfile`].
//! All struct field offsets below are verified identical across Steam (`TS=0x6B132166`) and
//! Xbox Game Pass (`TS=0x6B1323E5`) `game_plugin.dll` builds:
//! - `ACTUAL_PLAYER`: `+0x130` -> `playing_team*`, `+0x148` -> `BPD`, `+0x288` -> `PERSON` sub-object
//! - `PLAYER_STAFF` (`ACTUAL_PLAYER_AND_NON_PLAYER`): `+0x130` -> `playing_team*`, `+0x380` -> `PERSON`
//! - `TEAM`: `+0x2F` u8 `is_national_team == 0` for clubs; `+0x30` -> `CLUB*`
//! - All 6 concrete `CONTRACT@db` subclasses (`PERSON_DATA::attach_contract`):
//!   - `PERSON + 0xA8`: `FULL_CONTRACT`, `BASIC_CONTRACT`
//!   - `*(PERSON + 0xB0)[0]`: `LOAN_CONTRACT`, `TRIAL_CONTRACT`, `YOUTH_TRIAL_CONTRACT`
//!   - `*(PERSON + 0xB0)[1]` / `[3]`: `B_CLUB_CONTRACT`

use crate::profiles::ScopeProfile;
use crate::win32;

pub const ACTUAL_PLAYER_PLAYING_TEAM_OFFSET: usize = 0x130; // vt[0x228] on ACTUAL_PLAYER & PLAYER_STAFF
pub const ACTUAL_PLAYER_BPD_OFFSET: usize = 0x148;
pub const ACTUAL_PLAYER_PERSON_OFFSET: usize = 0x288;
pub const PLAYER_STAFF_PERSON_OFFSET: usize = 0x380;

const PERSON_PRIMARY_CONTRACT_OFFSET: usize = 0xA8; // 168: FULL / BASIC club contract
const PERSON_EXTRA_CONTRACTS_OFFSET: usize = 0xB0; // 176: -> *[CONTRACT*; 4] ([0]=LOAN/TRIAL/YOUTH_TRIAL, [1]/[3]=B_CLUB, [2]=NT)
const CONTRACT_PERSON_OFFSET: usize = 0x08;
const CONTRACT_TEAM_OFFSET: usize = 0x10;
const TEAM_IS_NATIONAL_OFFSET: usize = 0x2F; // 0 for club teams, non-zero for national teams
const TEAM_CLUB_OFFSET: usize = 0x30; // 48

#[inline]
fn read_u64_safe(addr: usize) -> Option<u64> {
    if !win32::is_range_readable(addr, 8) {
        return None;
    }
    Some(unsafe { std::ptr::read_unaligned(addr as *const u64) })
}

#[inline]
fn read_u8_safe(addr: usize) -> Option<u8> {
    if !win32::is_range_readable(addr, 1) {
        return None;
    }
    Some(unsafe { std::ptr::read_unaligned(addr as *const u8) })
}

/// Validates a `TEAM*` pointer and returns its non-national `CLUB*` (`TEAM + 0x2F == 0`, `TEAM + 0x30`).
fn resolve_club_from_team(profile: &ScopeProfile, base: usize, team: usize) -> Option<usize> {
    if team < 0x10000 || (team & 7) != 0 {
        return None;
    }
    if read_u64_safe(team)? as usize != base + profile.team_vtable {
        return None;
    }
    if read_u8_safe(team + TEAM_IS_NATIONAL_OFFSET)? != 0 {
        return None;
    }
    let club = read_u64_safe(team + TEAM_CLUB_OFFSET)? as usize;
    if club < 0x10000 || (club & 7) != 0 {
        return None;
    }
    if read_u64_safe(club)? as usize != base + profile.club_vtable {
        return None;
    }
    Some(club)
}

/// Validates a `CONTRACT*` pointer against `allowed_vtable_rvas` and owner `expected_person`,
/// then returns its non-national `CLUB*`.
fn resolve_club_from_contract(
    profile: &ScopeProfile,
    base: usize,
    con: usize,
    expected_person: usize,
    allowed_vtable_rvas: &[usize],
) -> Option<usize> {
    if con < 0x10000 || (con & 7) != 0 {
        return None;
    }
    let vt = read_u64_safe(con)? as usize;
    if !allowed_vtable_rvas.iter().any(|&rva| vt == base + rva) {
        return None;
    }
    if read_u64_safe(con + CONTRACT_PERSON_OFFSET)? as usize != expected_person {
        return None;
    }
    let team = read_u64_safe(con + CONTRACT_TEAM_OFFSET)? as usize;
    resolve_club_from_team(profile, base, team)
}

/// Reads contract slot `slot_idx` (`0..4`) from `*(person + 0xB0)`.
fn resolve_club_from_extra_slot(
    profile: &ScopeProfile,
    base: usize,
    person: usize,
    slot_idx: usize,
    allowed_vtable_rvas: &[usize],
) -> Option<usize> {
    let links = read_u64_safe(person + PERSON_EXTRA_CONTRACTS_OFFSET)? as usize;
    if links < 0x10000 || (links & 7) != 0 {
        return None;
    }
    let con = read_u64_safe(links.checked_add(slot_idx * 8)?)? as usize;
    resolve_club_from_contract(profile, base, con, person, allowed_vtable_rvas)
}

/// Returns the `PERSON*` address if `player_root` is a valid `ACTUAL_PLAYER` or `PLAYER_STAFF`.
pub fn resolve_person_from_player(
    profile: &ScopeProfile,
    base: usize,
    player_root: usize,
) -> Option<usize> {
    let vt = read_u64_safe(player_root)? as usize;
    let (person_off, expected_person_vt) = if vt == base + profile.player_vtable {
        (
            ACTUAL_PLAYER_PERSON_OFFSET,
            base + profile.player_person_vtable,
        )
    } else if vt == base + profile.player_staff_vtable {
        (
            PLAYER_STAFF_PERSON_OFFSET,
            base + profile.player_staff_person_vtable,
        )
    } else {
        return None;
    };
    let person = player_root.checked_add(person_off)?;
    let person_vt = read_u64_safe(person)? as usize;
    if person_vt == expected_person_vt {
        Some(person)
    } else {
        None
    }
}

/// Resolves the active human manager's `CLUB*` address (returns `None` on main menu, unemployed,
/// or managing a national team only).
///
/// NOTE: `HUMAN_NON_PLAYER::vt[0x228]` always returns `NULL`, so human manager club resolution
/// MUST read contracts (`FULL_CONTRACT` / `BASIC_CONTRACT` at `+0xA8`, plus `B_CLUB_CONTRACT` at
/// `*(+0xB0)[1]/[3]` if managing a standalone B club).
pub fn resolve_human_club(profile: &ScopeProfile, base: usize) -> Option<usize> {
    let human_person = read_u64_safe(base + profile.current_human_person)? as usize;
    if human_person < 0x10000 || (human_person & 7) != 0 {
        return None;
    }
    if read_u64_safe(human_person)? as usize != base + profile.human_vtable {
        return None;
    }

    if let Some(con) = read_u64_safe(human_person + PERSON_PRIMARY_CONTRACT_OFFSET)
        && let Some(club) = resolve_club_from_contract(
            profile,
            base,
            con as usize,
            human_person,
            &[profile.full_vtable, profile.basic_vtable],
        )
    {
        return Some(club);
    }

    for slot in [1usize, 3usize] {
        if let Some(club) = resolve_club_from_extra_slot(
            profile,
            base,
            human_person,
            slot,
            &[profile.b_club_vtable],
        ) {
            return Some(club);
        }
    }

    None
}

/// Resolves a player's **current playing `CLUB*`** matching native `PERSON::vt[0x238]`:
/// 1. Fast path: `*(player_root + 0x130)` (`playing_team*`, identical on `ACTUAL_PLAYER` and `PLAYER_STAFF`),
///    skipping national teams (`TEAM + 0x2F != 0`).
/// 2. Fallback: active temporary contract `*(PERSON + 0xB0)[0]` (`LOAN` / `TRIAL` / `YOUTH_TRIAL`),
///    then primary contract `PERSON + 0xA8` (`FULL` / `BASIC`), then `B_CLUB_CONTRACT` (`[1]`/`[3]`).
pub fn resolve_player_playing_club(
    profile: &ScopeProfile,
    base: usize,
    player_root: usize,
) -> Option<usize> {
    let person = resolve_person_from_player(profile, base, player_root)?;

    // 1. Fast path matching `PERSON::vt[0x238]` -> `vt[0x228]` (`*(player_root + 0x130)`).
    if let Some(playing_team) = read_u64_safe(player_root + ACTUAL_PLAYER_PLAYING_TEAM_OFFSET)
        && let Some(club) = resolve_club_from_team(profile, base, playing_team as usize)
    {
        return Some(club);
    }

    // 2. Active temporary playing contract (`LOAN` / `TRIAL` / `YOUTH_TRIAL` at `*(PERSON + 0xB0)[0]`).
    if let Some(club) = resolve_club_from_extra_slot(
        profile,
        base,
        person,
        0,
        &[
            profile.loan_vtable,
            profile.trial_vtable,
            profile.youth_trial_vtable,
        ],
    ) {
        return Some(club);
    }

    // 3. Primary club contract (`FULL` / `BASIC` at `PERSON + 0xA8`).
    if let Some(con) = read_u64_safe(person + PERSON_PRIMARY_CONTRACT_OFFSET)
        && let Some(club) = resolve_club_from_contract(
            profile,
            base,
            con as usize,
            person,
            &[profile.full_vtable, profile.basic_vtable],
        )
    {
        return Some(club);
    }

    // 4. Standalone B-club contract (`*(PERSON + 0xB0)[1]` or `[3]`).
    for slot in [1usize, 3usize] {
        if let Some(club) = resolve_club_from_extra_slot(
            profile,
            base,
            person,
            slot,
            &[profile.b_club_vtable],
        ) {
            return Some(club);
        }
    }

    None
}

/// Returns `true` iff `player_root` is currently playing for the active human manager's club.
pub fn is_player_in_human_club(profile: &ScopeProfile, base: usize, player_root: usize) -> bool {
    let Some(human_club) = resolve_human_club(profile, base) else {
        return false;
    };
    resolve_player_playing_club(profile, base, player_root) == Some(human_club)
}

/// Attempts to recover `ACTUAL_PLAYER*` from `bpd_ptr` (`param_1` of the RCA solver).
///
/// Bare `0x50`B stack `BASE_PLAYING_DATA` copies fail vtable validation and return `None` here;
/// full stack-constructed `ACTUAL_PLAYER` temporaries inside `ACTUAL_PLAYER::get_property` return
/// `Some(temp_root)` and are safely rejected by `resolve_player_playing_club`'s team/contract/owner
/// checks (`NULL` stack team & contract pointers).
pub fn try_player_root_from_bpd(
    profile: &ScopeProfile,
    base: usize,
    bpd_ptr: usize,
) -> Option<usize> {
    let root = bpd_ptr.checked_sub(ACTUAL_PLAYER_BPD_OFFSET)?;
    let _ = resolve_person_from_player(profile, base, root)?;
    Some(root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profiles::{STEAM_27_2_0, XGP_27_2_0};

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

    fn assert_playing_club_resolution_for_profile(
        profile: &ScopeProfile,
        other_profile: &ScopeProfile,
    ) {
        let base = 0usize;
        let club_a = make_club(profile);
        let club_b = make_club(profile);
        let club_c = make_club(profile);
        let team_a = make_team(profile, &club_a, 0);
        let team_b = make_team(profile, &club_b, 0);
        let team_c = make_team(profile, &club_c, 0);
        let team_nt = make_team(profile, &club_c, 1); // national team must be ignored!

        let mut player = vec![0u8; 0x400];
        player[0..8].copy_from_slice(&(profile.player_vtable as u64).to_le_bytes());
        player[ACTUAL_PLAYER_PERSON_OFFSET..ACTUAL_PLAYER_PERSON_OFFSET + 8]
            .copy_from_slice(&(profile.player_person_vtable as u64).to_le_bytes());
        let person_addr = player.as_ptr() as usize + ACTUAL_PLAYER_PERSON_OFFSET;

        let mut full_con = make_contract(profile.full_vtable, person_addr, &team_a);
        player[ACTUAL_PLAYER_PERSON_OFFSET + PERSON_PRIMARY_CONTRACT_OFFSET
            ..ACTUAL_PLAYER_PERSON_OFFSET + PERSON_PRIMARY_CONTRACT_OFFSET + 8]
            .copy_from_slice(&(full_con.as_ptr() as u64).to_le_bytes());

        // 1. Owned by Club A, no +0x130 yet -> FULL_CONTRACT resolves Club A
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
        // Cross-profile vtables must be rejected cleanly!
        assert_eq!(
            resolve_player_playing_club(other_profile, base, player.as_ptr() as usize),
            None
        );
        assert_eq!(
            try_player_root_from_bpd(
                other_profile,
                base,
                player.as_ptr() as usize + ACTUAL_PLAYER_BPD_OFFSET
            ),
            None
        );

        // 2. Fast path `*(player + 0x130)` pointing to Club C wins immediately
        player[ACTUAL_PLAYER_PLAYING_TEAM_OFFSET..ACTUAL_PLAYER_PLAYING_TEAM_OFFSET + 8]
            .copy_from_slice(&(team_c.as_ptr() as u64).to_le_bytes());
        assert_eq!(
            resolve_player_playing_club(profile, base, player.as_ptr() as usize),
            Some(club_c.as_ptr() as usize)
        );

        // 3. If `*(player + 0x130)` points to a national team (flag +0x2F = 1), skip it and fall back!
        player[ACTUAL_PLAYER_PLAYING_TEAM_OFFSET..ACTUAL_PLAYER_PLAYING_TEAM_OFFSET + 8]
            .copy_from_slice(&(team_nt.as_ptr() as u64).to_le_bytes());
        assert_eq!(
            resolve_player_playing_club(profile, base, player.as_ptr() as usize),
            Some(club_a.as_ptr() as usize)
        );

        // 4. Attach LOAN / TRIAL / YOUTH_TRIAL at `*(PERSON + 0xB0)[0]` -> overrides parent FULL_CONTRACT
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

        // 5. Clear temporary slot & test BASIC_CONTRACT at +0xA8
        unsafe { std::ptr::write_volatile(extra_ptr, 0u64) };
        let basic_con = make_contract(profile.basic_vtable, person_addr, &team_b);
        player[ACTUAL_PLAYER_PERSON_OFFSET + PERSON_PRIMARY_CONTRACT_OFFSET
            ..ACTUAL_PLAYER_PERSON_OFFSET + PERSON_PRIMARY_CONTRACT_OFFSET + 8]
            .copy_from_slice(&(basic_con.as_ptr() as u64).to_le_bytes());
        assert_eq!(
            resolve_player_playing_club(profile, base, player.as_ptr() as usize),
            Some(club_b.as_ptr() as usize)
        );
        // Verify human-manager contract helper also accepts BASIC_CONTRACT and rejects national teams
        assert_eq!(
            resolve_club_from_contract(
                profile,
                base,
                basic_con.as_ptr() as usize,
                person_addr,
                &[profile.full_vtable, profile.basic_vtable]
            ),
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

        // 6. Clear +0xA8 & test B_CLUB_CONTRACT at `*(PERSON + 0xB0)[1]` and `[3]`
        player[ACTUAL_PLAYER_PERSON_OFFSET + PERSON_PRIMARY_CONTRACT_OFFSET
            ..ACTUAL_PLAYER_PERSON_OFFSET + PERSON_PRIMARY_CONTRACT_OFFSET + 8]
            .copy_from_slice(&0u64.to_le_bytes());
        let b_con = make_contract(profile.b_club_vtable, person_addr, &team_c);
        unsafe { std::ptr::write_volatile(extra_ptr.add(3), b_con.as_ptr() as u64) };
        assert_eq!(
            resolve_player_playing_club(profile, base, player.as_ptr() as usize),
            Some(club_c.as_ptr() as usize)
        );

        // 7. Corrupt FULL_CONTRACT owner pointer -> must be rejected cleanly (A4)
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

        // 8. Verify PLAYER_STAFF (`+0x380` PERSON sub-object) resolution via fast path & BPD recovery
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
        assert_eq!(
            resolve_player_playing_club(other_profile, base, staff.as_ptr() as usize),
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
}
