//! Verified FM27 `27.2.0+2531741` (Steam & Xbox Game Pass) player identity & `HumanClub`
//! playing-club resolution (`CE-5` checked arithmetic, zero TLS cache — `F-02` eliminated).
//!
//! Per-build RVAs (`current_human_person` + 13 RTTI vtables) live in
//! [`fm27_foot_ca_core::profiles::ScopeProfile`].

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

#[inline]
const fn is_aligned_user_ptr(addr: usize) -> bool {
    addr >= MIN_VALID_USER_ADDR && (addr & 7) == 0
}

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
    if !is_aligned_user_ptr(team) {
        return None;
    }
    if read_u64_safe(team)? as usize != base.checked_add(profile.team_vtable)? {
        return None;
    }
    if read_u8_safe(team.checked_add(TEAM_IS_NATIONAL_OFFSET)?)? != 0 {
        return None;
    }
    let club = read_u64_safe(team.checked_add(TEAM_CLUB_OFFSET)?)? as usize;
    if !is_aligned_user_ptr(club) {
        return None;
    }
    if read_u64_safe(club)? as usize != base.checked_add(profile.club_vtable)? {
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
    if !is_aligned_user_ptr(con) {
        return None;
    }
    let vt = read_u64_safe(con)? as usize;
    if !allowed_vtable_rvas
        .iter()
        .any(|&rva| base.checked_add(rva) == Some(vt))
    {
        return None;
    }
    if read_u64_safe(con.checked_add(CONTRACT_PERSON_OFFSET)?)? as usize != expected_person {
        return None;
    }
    let team = read_u64_safe(con.checked_add(CONTRACT_TEAM_OFFSET)?)? as usize;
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
    let links = read_u64_safe(person.checked_add(PERSON_EXTRA_CONTRACTS_OFFSET)?)? as usize;
    if !is_aligned_user_ptr(links) {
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
    if !is_aligned_user_ptr(player_root) {
        return None;
    }
    let vt = read_u64_safe(player_root)? as usize;
    let (person_off, expected_person_vt) = if Some(vt) == base.checked_add(profile.player_vtable) {
        (
            ACTUAL_PLAYER_PERSON_OFFSET,
            base.checked_add(profile.player_person_vtable)?,
        )
    } else if Some(vt) == base.checked_add(profile.player_staff_vtable) {
        (
            PLAYER_STAFF_PERSON_OFFSET,
            base.checked_add(profile.player_staff_person_vtable)?,
        )
    } else {
        return None;
    };
    let person = player_root.checked_add(person_off)?;
    let person_vt = read_u64_safe(person)? as usize;
    (person_vt == expected_person_vt).then_some(person)
}

/// Resolves the active human manager's `CLUB*` address (returns `None` on main menu, unemployed,
/// or managing a national team only).
pub fn resolve_human_club(profile: &ScopeProfile, base: usize) -> Option<usize> {
    let human_person = read_u64_safe(base.checked_add(profile.current_human_person)?)? as usize;
    if !is_aligned_user_ptr(human_person) {
        return None;
    }
    if read_u64_safe(human_person)? as usize != base.checked_add(profile.human_vtable)? {
        return None;
    }

    if let Some(con) = read_u64_safe(human_person.checked_add(PERSON_PRIMARY_CONTRACT_OFFSET)?)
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

/// Resolves a player's current playing `CLUB*` matching native `PERSON::vt[0x238]`.
pub fn resolve_player_playing_club(
    profile: &ScopeProfile,
    base: usize,
    player_root: usize,
) -> Option<usize> {
    let person = resolve_person_from_player(profile, base, player_root)?;

    if let Some(playing_team) =
        read_u64_safe(player_root.checked_add(ACTUAL_PLAYER_PLAYING_TEAM_OFFSET)?)
        && let Some(club) = resolve_club_from_team(profile, base, playing_team as usize)
    {
        return Some(club);
    }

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

    if let Some(con) = read_u64_safe(person.checked_add(PERSON_PRIMARY_CONTRACT_OFFSET)?)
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

    for slot in [1usize, 3usize] {
        if let Some(club) =
            resolve_club_from_extra_slot(profile, base, person, slot, &[profile.b_club_vtable])
        {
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
pub fn try_player_root_from_bpd(
    profile: &ScopeProfile,
    base: usize,
    bpd_ptr: usize,
) -> Option<usize> {
    let root = bpd_ptr.checked_sub(ACTUAL_PLAYER_BPD_OFFSET)?;
    let _ = resolve_person_from_player(profile, base, root)?;
    Some(root)
}

/// Returns `true` iff `bpd_ptr` belongs to a valid player currently playing for the human club.
pub fn is_bpd_in_human_club(profile: &ScopeProfile, base: usize, bpd_ptr: usize) -> bool {
    let Some(root) = try_player_root_from_bpd(profile, base, bpd_ptr) else {
        return false;
    };
    is_player_in_human_club(profile, base, root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm27_foot_ca_core::profiles::{STEAM_27_2_0, XGP_27_2_0};
    use std::sync::atomic::{AtomicUsize, Ordering};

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

        let bare_region = vec![0u64; 0x290 / 8];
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

        bss_hp.store(hp_addr, Ordering::SeqCst);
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
        assert!(is_player_in_human_club(
            &profile,
            base,
            player_a.as_ptr() as usize
        ));

        // Corrupt `team_a`'s club pointer -> must not crash and must return false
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
