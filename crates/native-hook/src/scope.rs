//! Verified FM27 `27.2.0+2531741` player identity & `HumanClub` playing-club resolution.
//!
//! All RVAs verified directly against `game_plugin.dll` (`TS=0x6B132166`, `SizeOfImage=0x17FCC000`),
//! `PERSON::vt[0x238]` (`0x180FFF920`), `PERSON_DATA::attach_contract` (`0x1819F4150`), and
//! `fm27-studio/assets/formal_layout_2720.json`:
//! - `CURRENT_HUMAN_PERSON`: `0x58C9E40`
//! - `HUMAN_VTABLE`: `0x4E7BFE8` (note: `HUMAN_NON_PLAYER::vt[0x228]` `0x1806213B0` always returns NULL)
//! - `TEAM_VTABLE`: `0x4E9D6B8` (`+0x2F` u8 `is_national_team == 0` for clubs; `+0x30` -> `CLUB*`)
//! - `CLUB_VTABLE`: `0x4E96948`
//! - `PLAYER_VTABLE`: `0x4EE5638` (`+0x130` -> `playing_team*`, `+0x288` -> `PERSON` vtable `0x4EE5B68`)
//! - `PLAYER_STAFF_VTABLE`: `0x5141848` (`+0x130` -> `playing_team*`, `+0x380` -> `PERSON` vtable `0x5141D78`)
//! - All 6 concrete `CONTRACT@db` subclasses (`PERSON_DATA::attach_contract` `0x1819F4150`):
//!   - `PERSON + 0xA8`: `FULL_CONTRACT` (`0x4CB5E48`), `BASIC_CONTRACT` (`0x4CB63B8`)
//!   - `*(PERSON + 0xB0)[0]`: `LOAN_CONTRACT` (`0x4F84D08`), `TRIAL_CONTRACT` (`0x4E5BDB8`), `YOUTH_TRIAL_CONTRACT` (`0x4F6FD88`)
//!   - `*(PERSON + 0xB0)[1]` / `[3]`: `B_CLUB_CONTRACT` (`0x5128D58`)

use crate::win32;

pub const RVA_CURRENT_HUMAN_PERSON: usize = 0x58C_9E40;
pub const RVA_HUMAN_VTABLE: usize = 0x4E7_BFE8;
pub const RVA_TEAM_VTABLE: usize = 0x4E9_D6B8;
pub const RVA_CLUB_VTABLE: usize = 0x4E9_6948;
pub const RVA_PLAYER_VTABLE: usize = 0x4EE_5638;
pub const RVA_PLAYER_PERSON_VTABLE: usize = 0x4EE_5B68;
pub const RVA_PLAYER_STAFF_VTABLE: usize = 0x514_1848;
pub const RVA_PLAYER_STAFF_PERSON_VTABLE: usize = 0x514_1D78;

pub const RVA_FULL_VTABLE: usize = 0x4CB_5E48;
pub const RVA_BASIC_VTABLE: usize = 0x4CB_63B8;
pub const RVA_LOAN_VTABLE: usize = 0x4F8_4D08;
pub const RVA_TRIAL_VTABLE: usize = 0x4E5_BDB8;
pub const RVA_YOUTH_TRIAL_VTABLE: usize = 0x4F6_FD88;
pub const RVA_B_CLUB_VTABLE: usize = 0x512_8D58;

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
fn resolve_club_from_team(base: usize, team: usize) -> Option<usize> {
    if team < 0x10000 || (team & 7) != 0 {
        return None;
    }
    if read_u64_safe(team)? as usize != base + RVA_TEAM_VTABLE {
        return None;
    }
    if read_u8_safe(team + TEAM_IS_NATIONAL_OFFSET)? != 0 {
        return None;
    }
    let club = read_u64_safe(team + TEAM_CLUB_OFFSET)? as usize;
    if club < 0x10000 || (club & 7) != 0 {
        return None;
    }
    if read_u64_safe(club)? as usize != base + RVA_CLUB_VTABLE {
        return None;
    }
    Some(club)
}

/// Validates a `CONTRACT*` pointer against `allowed_vtables` and owner `expected_person`,
/// then returns its non-national `CLUB*`.
fn resolve_club_from_contract(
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
    resolve_club_from_team(base, team)
}

/// Reads contract slot `slot_idx` (`0..4`) from `*(person + 0xB0)`.
fn resolve_club_from_extra_slot(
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
    resolve_club_from_contract(base, con, person, allowed_vtable_rvas)
}

/// Returns the `PERSON*` address if `player_root` is a valid `ACTUAL_PLAYER` or `PLAYER_STAFF`.
pub fn resolve_person_from_player(base: usize, player_root: usize) -> Option<usize> {
    let vt = read_u64_safe(player_root)? as usize;
    let (person_off, expected_person_vt) = if vt == base + RVA_PLAYER_VTABLE {
        (ACTUAL_PLAYER_PERSON_OFFSET, base + RVA_PLAYER_PERSON_VTABLE)
    } else if vt == base + RVA_PLAYER_STAFF_VTABLE {
        (PLAYER_STAFF_PERSON_OFFSET, base + RVA_PLAYER_STAFF_PERSON_VTABLE)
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
/// NOTE: `HUMAN_NON_PLAYER::vt[0x228]` (`0x1806213B0`) always returns `NULL`, so human manager
/// club resolution MUST read contracts (`FULL_CONTRACT` / `BASIC_CONTRACT` at `+0xA8`, plus
/// `B_CLUB_CONTRACT` at `*(+0xB0)[1]/[3]` if managing a standalone B club).
pub fn resolve_human_club(base: usize) -> Option<usize> {
    let human_person = read_u64_safe(base + RVA_CURRENT_HUMAN_PERSON)? as usize;
    if human_person < 0x10000 || (human_person & 7) != 0 {
        return None;
    }
    if read_u64_safe(human_person)? as usize != base + RVA_HUMAN_VTABLE {
        return None;
    }

    if let Some(con) = read_u64_safe(human_person + PERSON_PRIMARY_CONTRACT_OFFSET)
        && let Some(club) = resolve_club_from_contract(
            base,
            con as usize,
            human_person,
            &[RVA_FULL_VTABLE, RVA_BASIC_VTABLE],
        )
    {
        return Some(club);
    }

    for slot in [1usize, 3usize] {
        if let Some(club) =
            resolve_club_from_extra_slot(base, human_person, slot, &[RVA_B_CLUB_VTABLE])
        {
            return Some(club);
        }
    }

    None
}

/// Resolves a player's **current playing `CLUB*`** matching native `PERSON::vt[0x238]` (`0x180FFF920`):
/// 1. Fast path: `*(player_root + 0x130)` (`playing_team*`, identical on `ACTUAL_PLAYER` and `PLAYER_STAFF`),
///    skipping national teams (`TEAM + 0x2F != 0`).
/// 2. Fallback: active temporary contract `*(PERSON + 0xB0)[0]` (`LOAN` / `TRIAL` / `YOUTH_TRIAL`),
///    then `B_CLUB_CONTRACT` (`[1]`/`[3]`), then primary contract `PERSON + 0xA8` (`FULL` / `BASIC`).
pub fn resolve_player_playing_club(base: usize, player_root: usize) -> Option<usize> {
    let person = resolve_person_from_player(base, player_root)?;

    // 1. Fast path matching `PERSON::vt[0x238]` -> `vt[0x228]` (`*(player_root + 0x130)`).
    if let Some(playing_team) = read_u64_safe(player_root + ACTUAL_PLAYER_PLAYING_TEAM_OFFSET)
        && let Some(club) = resolve_club_from_team(base, playing_team as usize)
    {
        return Some(club);
    }

    // 2. Active temporary playing contract (`LOAN` / `TRIAL` / `YOUTH_TRIAL` at `*(PERSON + 0xB0)[0]`).
    if let Some(club) = resolve_club_from_extra_slot(
        base,
        person,
        0,
        &[RVA_LOAN_VTABLE, RVA_TRIAL_VTABLE, RVA_YOUTH_TRIAL_VTABLE],
    ) {
        return Some(club);
    }

    // 3. Primary club contract (`FULL` / `BASIC` at `PERSON + 0xA8`).
    if let Some(con) = read_u64_safe(person + PERSON_PRIMARY_CONTRACT_OFFSET)
        && let Some(club) = resolve_club_from_contract(
            base,
            con as usize,
            person,
            &[RVA_FULL_VTABLE, RVA_BASIC_VTABLE],
        )
    {
        return Some(club);
    }

    // 4. Standalone B-club contract (`*(PERSON + 0xB0)[1]` or `[3]`).
    for slot in [1usize, 3usize] {
        if let Some(club) = resolve_club_from_extra_slot(base, person, slot, &[RVA_B_CLUB_VTABLE]) {
            return Some(club);
        }
    }

    None
}

/// Returns `true` iff `player_root` is currently playing for the active human manager's club.
pub fn is_player_in_human_club(base: usize, player_root: usize) -> bool {
    let Some(human_club) = resolve_human_club(base) else {
        return false;
    };
    resolve_player_playing_club(base, player_root) == Some(human_club)
}

/// Attempts to recover `ACTUAL_PLAYER*` from `bpd_ptr` (`param_1` of `FUN_1817b2410`).
///
/// Bare `0x50`B stack `BASE_PLAYING_DATA` copies (e.g. `0x1817B5E0E/E2E`) fail vtable validation
/// and return `None` here; full stack-constructed `ACTUAL_PLAYER` temporaries (e.g. `0x1816D7735/76F`
/// inside `ACTUAL_PLAYER::get_property`) return `Some(temp_root)` and are safely rejected by
/// `resolve_player_playing_club`'s team/contract/owner checks (`NULL` stack team & contract pointers).
pub fn try_player_root_from_bpd(base: usize, bpd_ptr: usize) -> Option<usize> {
    let root = bpd_ptr.checked_sub(ACTUAL_PLAYER_BPD_OFFSET)?;
    let _ = resolve_person_from_player(base, root)?;
    Some(root)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_club() -> Vec<u8> {
        let mut c = vec![0u8; 0x40];
        c[0..8].copy_from_slice(&(RVA_CLUB_VTABLE as u64).to_le_bytes());
        c
    }

    fn make_team(club: &[u8], is_national: u8) -> Vec<u8> {
        let mut t = vec![0u8; 0x40];
        t[0..8].copy_from_slice(&(RVA_TEAM_VTABLE as u64).to_le_bytes());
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

    #[test]
    fn resolves_playing_club_via_fast_path_and_all_six_contract_types() {
        let base = 0usize;
        let club_a = make_club();
        let club_b = make_club();
        let club_c = make_club();
        let team_a = make_team(&club_a, 0);
        let team_b = make_team(&club_b, 0);
        let team_c = make_team(&club_c, 0);
        let team_nt = make_team(&club_c, 1); // national team must be ignored!

        let mut player = vec![0u8; 0x400];
        player[0..8].copy_from_slice(&(RVA_PLAYER_VTABLE as u64).to_le_bytes());
        player[ACTUAL_PLAYER_PERSON_OFFSET..ACTUAL_PLAYER_PERSON_OFFSET + 8]
            .copy_from_slice(&(RVA_PLAYER_PERSON_VTABLE as u64).to_le_bytes());
        let person_addr = player.as_ptr() as usize + ACTUAL_PLAYER_PERSON_OFFSET;

        let mut full_con = make_contract(RVA_FULL_VTABLE, person_addr, &team_a);
        player[ACTUAL_PLAYER_PERSON_OFFSET + PERSON_PRIMARY_CONTRACT_OFFSET
            ..ACTUAL_PLAYER_PERSON_OFFSET + PERSON_PRIMARY_CONTRACT_OFFSET + 8]
            .copy_from_slice(&(full_con.as_ptr() as u64).to_le_bytes());

        // 1. Owned by Club A, no +0x130 yet -> FULL_CONTRACT resolves Club A
        assert_eq!(
            resolve_player_playing_club(base, player.as_ptr() as usize),
            Some(club_a.as_ptr() as usize)
        );
        assert_eq!(
            try_player_root_from_bpd(base, player.as_ptr() as usize + ACTUAL_PLAYER_BPD_OFFSET),
            Some(player.as_ptr() as usize)
        );

        // 2. Fast path `*(player + 0x130)` pointing to Club C wins immediately
        player[ACTUAL_PLAYER_PLAYING_TEAM_OFFSET..ACTUAL_PLAYER_PLAYING_TEAM_OFFSET + 8]
            .copy_from_slice(&(team_c.as_ptr() as u64).to_le_bytes());
        assert_eq!(
            resolve_player_playing_club(base, player.as_ptr() as usize),
            Some(club_c.as_ptr() as usize)
        );

        // 3. If `*(player + 0x130)` points to a national team (flag +0x2F = 1), skip it and fall back!
        player[ACTUAL_PLAYER_PLAYING_TEAM_OFFSET..ACTUAL_PLAYER_PLAYING_TEAM_OFFSET + 8]
            .copy_from_slice(&(team_nt.as_ptr() as u64).to_le_bytes());
        assert_eq!(
            resolve_player_playing_club(base, player.as_ptr() as usize),
            Some(club_a.as_ptr() as usize)
        );

        // 4. Attach LOAN / TRIAL / YOUTH_TRIAL at `*(PERSON + 0xB0)[0]` -> overrides parent FULL_CONTRACT
        let mut extra_slots = [0u64; 4];
        let extra_ptr = extra_slots.as_mut_ptr();
        player[ACTUAL_PLAYER_PERSON_OFFSET + PERSON_EXTRA_CONTRACTS_OFFSET
            ..ACTUAL_PLAYER_PERSON_OFFSET + PERSON_EXTRA_CONTRACTS_OFFSET + 8]
            .copy_from_slice(&(extra_ptr as u64).to_le_bytes());

        for temp_vt in [RVA_LOAN_VTABLE, RVA_TRIAL_VTABLE, RVA_YOUTH_TRIAL_VTABLE] {
            let temp_con = make_contract(temp_vt, person_addr, &team_b);
            unsafe { std::ptr::write_volatile(extra_ptr, temp_con.as_ptr() as u64) };
            assert_eq!(
                resolve_player_playing_club(base, player.as_ptr() as usize),
                Some(club_b.as_ptr() as usize)
            );
        }

        // 5. Clear temporary slot & test BASIC_CONTRACT at +0xA8
        unsafe { std::ptr::write_volatile(extra_ptr, 0u64) };
        let basic_con = make_contract(RVA_BASIC_VTABLE, person_addr, &team_b);
        player[ACTUAL_PLAYER_PERSON_OFFSET + PERSON_PRIMARY_CONTRACT_OFFSET
            ..ACTUAL_PLAYER_PERSON_OFFSET + PERSON_PRIMARY_CONTRACT_OFFSET + 8]
            .copy_from_slice(&(basic_con.as_ptr() as u64).to_le_bytes());
        assert_eq!(
            resolve_player_playing_club(base, player.as_ptr() as usize),
            Some(club_b.as_ptr() as usize)
        );
        // Verify human-manager contract helper also accepts BASIC_CONTRACT and rejects national teams
        assert_eq!(
            resolve_club_from_contract(
                base,
                basic_con.as_ptr() as usize,
                person_addr,
                &[RVA_FULL_VTABLE, RVA_BASIC_VTABLE]
            ),
            Some(club_b.as_ptr() as usize)
        );
        let nt_con = make_contract(RVA_FULL_VTABLE, person_addr, &team_nt);
        assert_eq!(
            resolve_club_from_contract(
                base,
                nt_con.as_ptr() as usize,
                person_addr,
                &[RVA_FULL_VTABLE, RVA_BASIC_VTABLE]
            ),
            None
        );

        // 6. Clear +0xA8 & test B_CLUB_CONTRACT at `*(PERSON + 0xB0)[1]` and `[3]`
        player[ACTUAL_PLAYER_PERSON_OFFSET + PERSON_PRIMARY_CONTRACT_OFFSET
            ..ACTUAL_PLAYER_PERSON_OFFSET + PERSON_PRIMARY_CONTRACT_OFFSET + 8]
            .copy_from_slice(&0u64.to_le_bytes());
        let b_con = make_contract(RVA_B_CLUB_VTABLE, person_addr, &team_c);
        unsafe { std::ptr::write_volatile(extra_ptr.add(3), b_con.as_ptr() as u64) };
        assert_eq!(
            resolve_player_playing_club(base, player.as_ptr() as usize),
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
            resolve_player_playing_club(base, player.as_ptr() as usize),
            None
        );
        let _ = std::hint::black_box(&extra_slots);
    }
}
