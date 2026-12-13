//! Verified FM27 `game_plugin.dll` build profiles (`BuildProfile` + `ScopeProfile`).
//!
//! Each supported distribution (`Steam`, `Xbox Game Pass`) is keyed by its exact PE32+
//! `(TimeDateStamp, SizeOfImage)` identity and carries its own verified RVAs, 19-byte function
//! prologues, RCA passthrough return-address RVAs, and `HumanClub` RTTI/global RVAs.

use crate::trampoline::PATCH_LEN;

/// Verified `game_plugin.dll` RVAs required for `scope = human_club` resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScopeProfile {
    pub current_human_person: usize,
    pub human_vtable: usize,
    pub team_vtable: usize,
    pub club_vtable: usize,
    pub player_vtable: usize,
    pub player_person_vtable: usize,
    pub player_staff_vtable: usize,
    pub player_staff_person_vtable: usize,
    pub full_vtable: usize,
    pub basic_vtable: usize,
    pub loan_vtable: usize,
    pub trial_vtable: usize,
    pub youth_trial_vtable: usize,
    pub b_club_vtable: usize,
}

impl ScopeProfile {
    /// Returns all 14 `scope.rs` RVAs (`current_human_person` + 13 RTTI vtables).
    #[cfg(test)]
    pub const fn all_rvas(&self) -> [usize; 14] {
        [
            self.current_human_person,
            self.human_vtable,
            self.team_vtable,
            self.club_vtable,
            self.player_vtable,
            self.player_person_vtable,
            self.player_staff_vtable,
            self.player_staff_person_vtable,
            self.full_vtable,
            self.basic_vtable,
            self.loan_vtable,
            self.trial_vtable,
            self.youth_trial_vtable,
            self.b_club_vtable,
        ]
    }
}

/// Complete binary fingerprint and verified hook/scope layout for one FM27 `game_plugin.dll` build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuildProfile {
    pub id: &'static str,
    pub display_name: &'static str,
    pub pe_timestamp: u32,
    pub size_of_image: u32,
    pub rva_rca_solver: usize,
    pub rva_alloc_wrapper: usize,
    pub prologue_rca: [u8; PATCH_LEN],
    pub prologue_alloc: [u8; PATCH_LEN],
    /// Exact caller return-address RVAs inside `game_plugin.dll` that MUST receive untouched
    /// vanilla real-foot RCA:
    /// 1. `player_dev_loop` annual `best_pos (+0x270)` recalculation
    /// 2. Position-retraining recommendation ranking
    /// 3. Atomic 3-site severe-injury permanent CA-loss group (`RCA_before` ×2 + `RCA_after` ×1)
    pub rca_passthrough_ret_rvas: [usize; 5],
    pub scope: ScopeProfile,
}

/// Verified FM27 `27.2.0+2531741` Steam (`game_plugin.dll` `TS=0x6B132166`, `SOI=0x17FCC000`).
pub const STEAM_27_2_0: BuildProfile = BuildProfile {
    id: "steam-27.2.0",
    display_name: "FM27 27.2.0 (Steam)",
    pe_timestamp: 0x6B13_2166,
    size_of_image: 0x17FC_C000,
    rva_rca_solver: 0x017B_2410,
    rva_alloc_wrapper: 0x017B_C2D0,
    // 8× push + `sub rsp, 0x468`
    prologue_rca: [
        0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC,
        0x68, 0x04, 0x00, 0x00,
    ],
    // 8× push + `sub rsp, 0x1A8`
    prologue_alloc: [
        0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC,
        0xA8, 0x01, 0x00, 0x00,
    ],
    rca_passthrough_ret_rvas: [
        0x037C_61D7, // player_dev_loop annual best_pos (+0x270) recalc
        0x0177_11F2, // position-retraining recommendation ranking
        0x02F9_3AF5, // severe-injury RCA_before (GK)
        0x02F9_3B4E, // severe-injury RCA_before (outfield loop)
        0x02F9_5435, // severe-injury RCA_after - RCA_before
    ],
    scope: ScopeProfile {
        current_human_person: 0x058C_9E40,
        human_vtable: 0x04E7_BFE8,
        team_vtable: 0x04E9_D6B8,
        club_vtable: 0x04E9_6948,
        player_vtable: 0x04EE_5638,
        player_person_vtable: 0x04EE_5B68,
        player_staff_vtable: 0x0514_1848,
        player_staff_person_vtable: 0x0514_1D78,
        full_vtable: 0x04CB_5E48,
        basic_vtable: 0x04CB_63B8,
        loan_vtable: 0x04F8_4D08,
        trial_vtable: 0x04E5_BDB8,
        youth_trial_vtable: 0x04F6_FD88,
        b_club_vtable: 0x0512_8D58,
    },
};

/// Verified FM27 `27.2.0+2531741` Xbox PC Game Pass (`game_plugin.dll` `TS=0x6B1323E5`, `SOI=0x17587000`).
pub const XGP_27_2_0: BuildProfile = BuildProfile {
    id: "xgp-27.2.0",
    display_name: "FM27 27.2.0 (Xbox Game Pass)",
    pe_timestamp: 0x6B13_23E5,
    size_of_image: 0x1758_7000,
    rva_rca_solver: 0x0165_A1A0,
    rva_alloc_wrapper: 0x0166_4E90,
    // 8× push + `sub rsp, 0x468` (byte-identical to Steam)
    prologue_rca: [
        0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC,
        0x68, 0x04, 0x00, 0x00,
    ],
    // 8× push + `sub rsp, 0x198` (byte 15 is `0x98`, NOT Steam's `0xA8`!)
    prologue_alloc: [
        0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC,
        0x98, 0x01, 0x00, 0x00,
    ],
    rca_passthrough_ret_rvas: [
        0x0343_E872, // player_dev_loop annual best_pos (+0x270) recalc
        0x0161_F26A, // position-retraining recommendation ranking
        0x02CB_7728, // severe-injury RCA_before (GK)
        0x02CB_778D, // severe-injury RCA_before (outfield loop)
        0x02CB_A139, // severe-injury RCA_after - RCA_before
    ],
    scope: ScopeProfile {
        current_human_person: 0x0544_F1D0,
        human_vtable: 0x04AA_8A98,
        team_vtable: 0x04AC_4A98,
        club_vtable: 0x04AB_FE38,
        player_vtable: 0x04AF_83C8,
        player_person_vtable: 0x04AF_88F8,
        player_staff_vtable: 0x04CF_C938,
        player_staff_person_vtable: 0x04CF_CE68,
        full_vtable: 0x048F_6948,
        basic_vtable: 0x048F_6EB8,
        loan_vtable: 0x04B8_C3C8,
        trial_vtable: 0x04A8_A888,
        youth_trial_vtable: 0x04B7_B028,
        b_club_vtable: 0x04CE_6278,
    },
};

/// All supported `game_plugin.dll` builds, checked strictly by exact `(TimeDateStamp, SizeOfImage)`.
pub const SUPPORTED_BUILDS: &[BuildProfile] = &[STEAM_27_2_0, XGP_27_2_0];

/// Looks up the exact verified [`BuildProfile`] matching `(pe_timestamp, size_of_image)`.
#[cfg_attr(not(all(windows, target_arch = "x86_64")), allow(dead_code))]
pub fn find_build_profile(pe_timestamp: u32, size_of_image: u32) -> Option<&'static BuildProfile> {
    SUPPORTED_BUILDS
        .iter()
        .find(|p| p.pe_timestamp == pe_timestamp && p.size_of_image == size_of_image)
}

/// Formats all supported builds for diagnostic / unsupported-build error logs.
#[cfg_attr(not(all(windows, target_arch = "x86_64")), allow(dead_code))]
pub fn format_supported_builds() -> String {
    SUPPORTED_BUILDS
        .iter()
        .map(|p| {
            format!(
                "{} [{} TS={:#x} SOI={:#x}]",
                p.display_name, p.id, p.pe_timestamp, p.size_of_image
            )
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn find_build_profile_matches_steam_and_xgp_and_rejects_mismatches() {
        let steam = find_build_profile(0x6B13_2166, 0x17FC_C000).expect("steam profile");
        assert_eq!(steam.id, "steam-27.2.0");
        assert_eq!(steam.display_name, "FM27 27.2.0 (Steam)");
        assert_eq!(*steam, STEAM_27_2_0);

        let xgp = find_build_profile(0x6B13_23E5, 0x1758_7000).expect("xgp profile");
        assert_eq!(xgp.id, "xgp-27.2.0");
        assert_eq!(xgp.display_name, "FM27 27.2.0 (Xbox Game Pass)");
        assert_eq!(*xgp, XGP_27_2_0);

        // Cross-paired (TS, SOI) MUST be rejected!
        assert!(find_build_profile(STEAM_27_2_0.pe_timestamp, XGP_27_2_0.size_of_image).is_none());
        assert!(find_build_profile(XGP_27_2_0.pe_timestamp, STEAM_27_2_0.size_of_image).is_none());

        // Unknown / perturbed builds MUST be rejected!
        assert!(find_build_profile(0, 0).is_none());
        assert!(
            find_build_profile(STEAM_27_2_0.pe_timestamp + 1, STEAM_27_2_0.size_of_image).is_none()
        );
        assert!(
            find_build_profile(XGP_27_2_0.pe_timestamp, XGP_27_2_0.size_of_image + 0x1000)
                .is_none()
        );
    }

    #[test]
    fn supported_builds_have_unique_identities_and_valid_non_zero_rvas() {
        let mut seen_pe = HashSet::new();
        let mut seen_ids = HashSet::new();

        for p in SUPPORTED_BUILDS {
            assert!(
                seen_pe.insert((p.pe_timestamp, p.size_of_image)),
                "duplicate PE identity for {}",
                p.id
            );
            assert!(seen_ids.insert(p.id), "duplicate profile id {}", p.id);
            assert!(!p.display_name.is_empty());

            let soi = p.size_of_image as usize;
            assert!(p.rva_rca_solver > 0 && p.rva_rca_solver < soi);
            assert!(p.rva_alloc_wrapper > 0 && p.rva_alloc_wrapper < soi);
            assert_ne!(p.rva_rca_solver, p.rva_alloc_wrapper);

            let mut pt_set = HashSet::new();
            for &ret_rva in &p.rca_passthrough_ret_rvas {
                assert!(ret_rva > 0 && ret_rva < soi, "invalid ret_rva {ret_rva:#x}");
                assert!(
                    pt_set.insert(ret_rva),
                    "duplicate passthrough RVA {ret_rva:#x} in {}",
                    p.id
                );
            }

            let scope_rvas = p.scope.all_rvas();
            let mut scope_set = HashSet::new();
            for (idx, &rva) in scope_rvas.iter().enumerate() {
                assert!(
                    rva > 0 && rva < soi,
                    "invalid scope RVA[{idx}] {rva:#x} in {}",
                    p.id
                );
                assert!(
                    scope_set.insert(rva),
                    "duplicate scope RVA {rva:#x} in {}",
                    p.id
                );
                if idx > 0 {
                    // All 13 RTTI vtables are 8-byte aligned pointers in rodata.
                    assert_eq!(
                        rva & 7,
                        0,
                        "unaligned vtable RVA[{idx}] {rva:#x} in {}",
                        p.id
                    );
                }
            }
        }
    }

    #[test]
    fn prologue_invariants_capture_xgp_alloc_0x98_vs_steam_0xa8_diff() {
        const COMMON_PREFIX: [u8; 15] = [
            0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81,
            0xEC,
        ];
        for p in SUPPORTED_BUILDS {
            assert_eq!(p.prologue_rca.len(), PATCH_LEN);
            assert_eq!(p.prologue_alloc.len(), PATCH_LEN);
            assert_eq!(&p.prologue_rca[..15], &COMMON_PREFIX);
            assert_eq!(&p.prologue_alloc[..15], &COMMON_PREFIX);
            let rca_frame = u32::from_le_bytes(p.prologue_rca[15..19].try_into().unwrap());
            let alloc_frame = u32::from_le_bytes(p.prologue_alloc[15..19].try_into().unwrap());
            // Both frames preserve Win64 16-byte stack alignment after 8 pushes + return addr (8 % 16 == 8).
            assert_eq!(rca_frame % 16, 8, "unaligned RCA frame in {}", p.id);
            assert_eq!(alloc_frame % 16, 8, "unaligned alloc frame in {}", p.id);
        }

        assert_eq!(STEAM_27_2_0.prologue_rca, XGP_27_2_0.prologue_rca);
        assert_eq!(STEAM_27_2_0.prologue_alloc[15], 0xA8);
        assert_eq!(XGP_27_2_0.prologue_alloc[15], 0x98);
        assert_ne!(STEAM_27_2_0.prologue_alloc, XGP_27_2_0.prologue_alloc);
        assert_eq!(&STEAM_27_2_0.prologue_alloc[16..19], &[0x01, 0x00, 0x00]);
        assert_eq!(&XGP_27_2_0.prologue_alloc[16..19], &[0x01, 0x00, 0x00]);
    }

    #[test]
    fn paired_multiple_inheritance_vtable_deltas_hold_for_every_profile() {
        for p in SUPPORTED_BUILDS {
            let s = &p.scope;
            assert_eq!(
                s.player_person_vtable.checked_sub(s.player_vtable),
                Some(0x530),
                "ACTUAL_PLAYER MI delta mismatch for {}",
                p.id
            );
            assert_eq!(
                s.player_staff_person_vtable
                    .checked_sub(s.player_staff_vtable),
                Some(0x530),
                "PLAYER_STAFF MI delta mismatch for {}",
                p.id
            );
            assert_eq!(
                s.basic_vtable.checked_sub(s.full_vtable),
                Some(0x570),
                "BASIC/FULL contract vtable delta mismatch for {}",
                p.id
            );
        }
    }

    #[test]
    fn format_supported_builds_lists_all_profiles_cleanly() {
        let formatted = format_supported_builds();
        for p in SUPPORTED_BUILDS {
            assert!(formatted.contains(p.display_name));
            assert!(formatted.contains(p.id));
            assert!(formatted.contains(&format!("TS={:#x}", p.pe_timestamp)));
            assert!(formatted.contains(&format!("SOI={:#x}", p.size_of_image)));
        }
    }
}
