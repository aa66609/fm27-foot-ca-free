//! Verified FM27 `27.2.0+2531741` player identity & `HumanClub` playing-club resolution.
//!
//! All RVAs verified against `game_plugin.dll` (`TS=0x6B132166`, `SizeOfImage=0x17FCC000`)
//! and `fm27-studio/assets/formal_layout_2720.json`:
//! - `CURRENT_HUMAN_PERSON`: `0x58C9E40`
//! - `HUMAN_VTABLE`: `0x4E7BFE8`
//! - `TEAM_VTABLE`: `0x4E9D6B8`
//! - `CLUB_VTABLE`: `0x4E96948`
//! - `PLAYER_VTABLE`: `0x4EE5638` (`PERSON` at `+0x288`, vtable `0x4EE5B68`)
//! - `PLAYER_STAFF_VTABLE`: `0x5141848` (`PERSON` at `+0x380`, vtable `0x5141D78`)
//! - `FULL_VTABLE`: `0x4CB5E48` (`PERSON + 0xA8` -> `FULL_CONTRACT`, `+0x10` -> `TEAM`, `+0x30` -> `CLUB`)
//! - `LOAN_VTABLE`: `0x4F84D08` (`PERSON + 0xB0` -> `*LOAN_CONTRACT`, `+0x08` -> `PERSON`, `+0x10` -> `TEAM`, `+0x30` -> `CLUB`)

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
pub const RVA_LOAN_VTABLE: usize = 0x4F8_4D08;

pub const ACTUAL_PLAYER_BPD_OFFSET: usize = 0x148;
pub const ACTUAL_PLAYER_PERSON_OFFSET: usize = 0x288;
pub const PLAYER_STAFF_PERSON_OFFSET: usize = 0x380;

const PERSON_FULL_CONTRACT_OFFSET: usize = 0xA8; // 168
const PERSON_LOAN_LINK_OFFSET: usize = 0xB0; // 176
const CONTRACT_PERSON_OFFSET: usize = 0x08;
const CONTRACT_TEAM_OFFSET: usize = 0x10;
const TEAM_CLUB_OFFSET: usize = 0x30; // 48

#[inline]
fn read_u64_safe(addr: usize) -> Option<u64> {
    if !win32::is_range_readable(addr, 8) {
        return None;
    }
    Some(unsafe { std::ptr::read_unaligned(addr as *const u64) })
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

/// Resolves the active human manager's `CLUB*` address (returns `None` on main menu or unemployed).
pub fn resolve_human_club(base: usize) -> Option<usize> {
    let human_person = read_u64_safe(base + RVA_CURRENT_HUMAN_PERSON)? as usize;
    if human_person < 0x10000 || (human_person & 7) != 0 {
        return None;
    }
    if read_u64_safe(human_person)? as usize != base + RVA_HUMAN_VTABLE {
        return None;
    }
    let con = read_u64_safe(human_person + PERSON_FULL_CONTRACT_OFFSET)? as usize;
    if read_u64_safe(con)? as usize != base + RVA_FULL_VTABLE {
        return None;
    }
    if read_u64_safe(con + CONTRACT_PERSON_OFFSET)? as usize != human_person {
        return None;
    }
    let team = read_u64_safe(con + CONTRACT_TEAM_OFFSET)? as usize;
    if read_u64_safe(team)? as usize != base + RVA_TEAM_VTABLE {
        return None;
    }
    let club = read_u64_safe(team + TEAM_CLUB_OFFSET)? as usize;
    if read_u64_safe(club)? as usize != base + RVA_CLUB_VTABLE {
        return None;
    }
    Some(club)
}

/// Resolves a player's **current playing `CLUB*`** (per `R2-10`):
/// - If actively loaned out (`LOAN_CONTRACT` valid), returns the **borrowing** club (so loaned-out
///   players are excluded from parent club and loaned-in players are included in borrowing club!).
/// - Otherwise falls back to `FULL_CONTRACT`'s club.
pub fn resolve_player_playing_club(base: usize, player_root: usize) -> Option<usize> {
    let person = resolve_person_from_player(base, player_root)?;

    // 1. Check active LOAN_CONTRACT first (current playing club takes precedence over parent club!)
    if let Some(links) = read_u64_safe(person + PERSON_LOAN_LINK_OFFSET)
        && links >= 0x10000
        && let Some(loan) = read_u64_safe(links as usize)
        && loan >= 0x10000
    {
        let loan = loan as usize;
        if read_u64_safe(loan) == Some((base + RVA_LOAN_VTABLE) as u64)
            && read_u64_safe(loan + CONTRACT_PERSON_OFFSET) == Some(person as u64)
            && let Some(loan_team) = read_u64_safe(loan + CONTRACT_TEAM_OFFSET)
            && read_u64_safe(loan_team as usize) == Some((base + RVA_TEAM_VTABLE) as u64)
            && let Some(loan_club) = read_u64_safe(loan_team as usize + TEAM_CLUB_OFFSET)
            && read_u64_safe(loan_club as usize) == Some((base + RVA_CLUB_VTABLE) as u64)
        {
            return Some(loan_club as usize);
        }
    }

    // 2. Fallback to FULL_CONTRACT
    let con = read_u64_safe(person + PERSON_FULL_CONTRACT_OFFSET)? as usize;
    if read_u64_safe(con)? as usize != base + RVA_FULL_VTABLE {
        return None;
    }
    if read_u64_safe(con + CONTRACT_PERSON_OFFSET)? as usize != person {
        return None;
    }
    let team = read_u64_safe(con + CONTRACT_TEAM_OFFSET)? as usize;
    if read_u64_safe(team)? as usize != base + RVA_TEAM_VTABLE {
        return None;
    }
    let club = read_u64_safe(team + TEAM_CLUB_OFFSET)? as usize;
    if read_u64_safe(club)? as usize != base + RVA_CLUB_VTABLE {
        return None;
    }
    Some(club)
}

/// Returns `true` iff `player_root` is currently playing for the active human manager's club.
pub fn is_player_in_human_club(base: usize, player_root: usize) -> bool {
    let Some(human_club) = resolve_human_club(base) else {
        return false;
    };
    resolve_player_playing_club(base, player_root) == Some(human_club)
}

/// Attempts to recover `ACTUAL_PLAYER*` from `bpd_ptr` (`param_1` of `FUN_1817b2410`).
/// Fails safely (returns `None`) on stack copies (e.g. `0x1816D7735/76F` UI getter).
pub fn try_player_root_from_bpd(base: usize, bpd_ptr: usize) -> Option<usize> {
    let root = bpd_ptr.checked_sub(ACTUAL_PLAYER_BPD_OFFSET)?;
    let _ = resolve_person_from_player(base, root)?;
    Some(root)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_playing_club_with_loan_precedence_over_parent_club() {
        // Synthetic zero-base objects where vtables are placed at base + RVA_*
        let base = 0usize;

        let mut club_a = vec![0u8; 0x40];
        club_a[0..8].copy_from_slice(&(RVA_CLUB_VTABLE as u64).to_le_bytes());
        let mut club_b = vec![0u8; 0x40];
        club_b[0..8].copy_from_slice(&(RVA_CLUB_VTABLE as u64).to_le_bytes());

        let mut team_a = vec![0u8; 0x40];
        team_a[0..8].copy_from_slice(&(RVA_TEAM_VTABLE as u64).to_le_bytes());
        team_a[TEAM_CLUB_OFFSET..TEAM_CLUB_OFFSET + 8]
            .copy_from_slice(&(club_a.as_ptr() as u64).to_le_bytes());

        let mut team_b = vec![0u8; 0x40];
        team_b[0..8].copy_from_slice(&(RVA_TEAM_VTABLE as u64).to_le_bytes());
        team_b[TEAM_CLUB_OFFSET..TEAM_CLUB_OFFSET + 8]
            .copy_from_slice(&(club_b.as_ptr() as u64).to_le_bytes());

        let mut player = vec![0u8; 0x400];
        player[0..8].copy_from_slice(&(RVA_PLAYER_VTABLE as u64).to_le_bytes());
        player[ACTUAL_PLAYER_PERSON_OFFSET..ACTUAL_PLAYER_PERSON_OFFSET + 8]
            .copy_from_slice(&(RVA_PLAYER_PERSON_VTABLE as u64).to_le_bytes());
        let person_addr = player.as_ptr() as usize + ACTUAL_PLAYER_PERSON_OFFSET;

        let mut full_con = vec![0u8; 0x30];
        full_con[0..8].copy_from_slice(&(RVA_FULL_VTABLE as u64).to_le_bytes());
        full_con[CONTRACT_PERSON_OFFSET..CONTRACT_PERSON_OFFSET + 8]
            .copy_from_slice(&(person_addr as u64).to_le_bytes());
        full_con[CONTRACT_TEAM_OFFSET..CONTRACT_TEAM_OFFSET + 8]
            .copy_from_slice(&(team_a.as_ptr() as u64).to_le_bytes());

        player[ACTUAL_PLAYER_PERSON_OFFSET + PERSON_FULL_CONTRACT_OFFSET
            ..ACTUAL_PLAYER_PERSON_OFFSET + PERSON_FULL_CONTRACT_OFFSET + 8]
            .copy_from_slice(&(full_con.as_ptr() as u64).to_le_bytes());

        // Owned by Club A, no loan -> playing club is Club A
        assert_eq!(
            resolve_player_playing_club(base, player.as_ptr() as usize),
            Some(club_a.as_ptr() as usize)
        );
        // Recovery from bpd (+0x148) succeeds
        assert_eq!(
            try_player_root_from_bpd(base, player.as_ptr() as usize + ACTUAL_PLAYER_BPD_OFFSET),
            Some(player.as_ptr() as usize)
        );

        // Now attach LOAN_CONTRACT to Club B -> playing club flips to Club B!
        let mut loan_con = vec![0u8; 0x30];
        loan_con[0..8].copy_from_slice(&(RVA_LOAN_VTABLE as u64).to_le_bytes());
        loan_con[CONTRACT_PERSON_OFFSET..CONTRACT_PERSON_OFFSET + 8]
            .copy_from_slice(&(person_addr as u64).to_le_bytes());
        loan_con[CONTRACT_TEAM_OFFSET..CONTRACT_TEAM_OFFSET + 8]
            .copy_from_slice(&(team_b.as_ptr() as u64).to_le_bytes());
        let loan_ptr_holder: u64 = loan_con.as_ptr() as u64;
        player[ACTUAL_PLAYER_PERSON_OFFSET + PERSON_LOAN_LINK_OFFSET
            ..ACTUAL_PLAYER_PERSON_OFFSET + PERSON_LOAN_LINK_OFFSET + 8]
            .copy_from_slice(&((&loan_ptr_holder as *const u64) as u64).to_le_bytes());

        assert_eq!(
            resolve_player_playing_club(base, player.as_ptr() as usize),
            Some(club_b.as_ptr() as usize)
        );

        // Detach loan & corrupt FULL_CONTRACT owner pointer -> must be rejected cleanly (A4)
        player[ACTUAL_PLAYER_PERSON_OFFSET + PERSON_LOAN_LINK_OFFSET
            ..ACTUAL_PLAYER_PERSON_OFFSET + PERSON_LOAN_LINK_OFFSET + 8]
            .copy_from_slice(&0u64.to_le_bytes());
        full_con[CONTRACT_PERSON_OFFSET..CONTRACT_PERSON_OFFSET + 8]
            .copy_from_slice(&0xDEAD_BEEFu64.to_le_bytes());
        assert_eq!(
            resolve_player_playing_club(base, player.as_ptr() as usize),
            None
        );
    }
}
