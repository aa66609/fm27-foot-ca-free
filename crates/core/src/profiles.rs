//! Verified FM27 `game_plugin.dll` build profiles (`BuildProfile` + `ScopeProfile`).
//!
//! Pure, platform-independent data & fail-closed PE `(TimeDateStamp, SizeOfImage)` matching:
//! each supported build (`Steam`, `Xbox Game Pass`) carries all 21 verified RVAs,
//! exact 19-byte function prologues, 5 RCA passthrough return-address RVAs, and 14 `HumanClub`
//! global/RTTI vtable RVAs.

/// Length in bytes of the RIP-independent x86-64 prologue replaced by `PreparedTrampoline`.
pub const TRAMPOLINE_PROLOGUE_LEN: usize = 19;

/// Verified RCA solver prologue (`8× push` + `sub rsp, 0x468`), byte-identical across
/// Steam 27.2.0/27.2.1 and Xbox Game Pass 27.2.0/27.2.1.
const PROLOGUE_RCA_27_2_0: [u8; TRAMPOLINE_PROLOGUE_LEN] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0x68,
    0x04, 0x00, 0x00,
];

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
    pub prologue_rca: [u8; TRAMPOLINE_PROLOGUE_LEN],
    pub prologue_alloc: [u8; TRAMPOLINE_PROLOGUE_LEN],
    /// Exact caller return-address RVAs inside `game_plugin.dll` that MUST receive untouched
    /// vanilla real-foot RCA:
    /// 1. `player_dev_loop` annual `best_pos (+0x270)` recalculation
    /// 2. Position-retraining recommendation ranking
    /// 3. Atomic 3-site severe-injury permanent CA-loss group (`RCA_before` ×2 + `RCA_after` ×1)
    pub rca_passthrough_ret_rvas: [usize; 5],
    pub scope: ScopeProfile,
}

impl BuildProfile {
    /// Returns all 21 RVAs in this build profile (`2 hooks + 5 passthroughs + 14 scope`).
    pub const fn all_rvas(&self) -> [usize; 21] {
        let s = self.scope.all_rvas();
        let p = self.rca_passthrough_ret_rvas;
        [
            self.rva_rca_solver,
            self.rva_alloc_wrapper,
            p[0],
            p[1],
            p[2],
            p[3],
            p[4],
            s[0],
            s[1],
            s[2],
            s[3],
            s[4],
            s[5],
            s[6],
            s[7],
            s[8],
            s[9],
            s[10],
            s[11],
            s[12],
            s[13],
        ]
    }
}

/// Verified FM27 `27.2.0+2531741` Steam (`game_plugin.dll` `TS=0x6B132166`, `SOI=0x17FCC000`).
pub const STEAM_27_2_0: BuildProfile = BuildProfile {
    id: "steam-27.2.0",
    display_name: "FM27 27.2.0 (Steam)",
    pe_timestamp: 0x6B13_2166,
    size_of_image: 0x17FC_C000,
    rva_rca_solver: 0x017B_2410,
    rva_alloc_wrapper: 0x017B_C2D0,
    prologue_rca: PROLOGUE_RCA_27_2_0,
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
    prologue_rca: PROLOGUE_RCA_27_2_0,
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

/// Verified FM27 `27.2.1+2536568` Steam (`game_plugin.dll` `TS=0x6B1BD38E`, `SOI=0x188FF000`).
pub const STEAM_27_2_1: BuildProfile = BuildProfile {
    id: "steam-27.2.1",
    display_name: "FM27 27.2.1 (Steam)",
    pe_timestamp: 0x6B1B_D38E,
    size_of_image: 0x188F_F000,
    rva_rca_solver: 0x017B_2850,
    rva_alloc_wrapper: 0x017B_C710,
    prologue_rca: PROLOGUE_RCA_27_2_0,
    // 8× push + `sub rsp, 0x1A8`
    prologue_alloc: [
        0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC,
        0xA8, 0x01, 0x00, 0x00,
    ],
    rca_passthrough_ret_rvas: [
        0x037C_6547, // player_dev_loop annual best_pos (+0x270) recalc
        0x0177_1632, // position-retraining recommendation ranking
        0x02F9_3E65, // severe-injury RCA_before (GK)
        0x02F9_3EBE, // severe-injury RCA_before (outfield loop)
        0x02F9_57A5, // severe-injury RCA_after - RCA_before
    ],
    scope: ScopeProfile {
        current_human_person: 0x058C_AE40,
        human_vtable: 0x04E7_CFE8,
        team_vtable: 0x04E9_E6B8,
        club_vtable: 0x04E9_7948,
        player_vtable: 0x04EE_6638,
        player_person_vtable: 0x04EE_6B68,
        player_staff_vtable: 0x0514_2848,
        player_staff_person_vtable: 0x0514_2D78,
        full_vtable: 0x04CB_6E48,
        basic_vtable: 0x04CB_73B8,
        loan_vtable: 0x04F8_5D08,
        trial_vtable: 0x04E5_CDB8,
        youth_trial_vtable: 0x04F7_0D88,
        b_club_vtable: 0x0512_9D58,
    },
};

/// Verified FM27 `27.2.1+2536568` Xbox PC Game Pass (`game_plugin.dll` `TS=0x6B1BD113`, `SOI=0x178F4000`).
pub const XGP_27_2_1: BuildProfile = BuildProfile {
    id: "xgp-27.2.1",
    display_name: "FM27 27.2.1 (Xbox Game Pass)",
    pe_timestamp: 0x6B1B_D113,
    size_of_image: 0x178F_4000,
    rva_rca_solver: 0x0165_B3E0,
    rva_alloc_wrapper: 0x0166_60D0,
    prologue_rca: PROLOGUE_RCA_27_2_0,
    // 8× push + `sub rsp, 0x198`
    prologue_alloc: [
        0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC,
        0x98, 0x01, 0x00, 0x00,
    ],
    rca_passthrough_ret_rvas: [
        0x0343_FA12, // player_dev_loop annual best_pos (+0x270) recalc
        0x0162_04AA, // position-retraining recommendation ranking
        0x02CB_88C8, // severe-injury RCA_before (GK)
        0x02CB_892D, // severe-injury RCA_before (outfield loop)
        0x02CB_B2D9, // severe-injury RCA_after - RCA_before
    ],
    scope: ScopeProfile {
        current_human_person: 0x0544_F1D0,
        human_vtable: 0x04AA_8AD8,
        team_vtable: 0x04AC_4AD8,
        club_vtable: 0x04AB_FE78,
        player_vtable: 0x04AF_8408,
        player_person_vtable: 0x04AF_8938,
        player_staff_vtable: 0x04CF_C978,
        player_staff_person_vtable: 0x04CF_CEA8,
        full_vtable: 0x048F_6948,
        basic_vtable: 0x048F_6EB8,
        loan_vtable: 0x04B8_C408,
        trial_vtable: 0x04A8_A8C8,
        youth_trial_vtable: 0x04B7_B068,
        b_club_vtable: 0x04CE_62B8,
    },
};

/// All supported `game_plugin.dll` builds, matched fail-closed by exact `(TimeDateStamp, SizeOfImage)`.
pub const PROFILES: &[BuildProfile] = &[STEAM_27_2_0, XGP_27_2_0, STEAM_27_2_1, XGP_27_2_1];

/// Backwards-compatible alias for [`PROFILES`].
pub const SUPPORTED_BUILDS: &[BuildProfile] = PROFILES;

/// Looks up the exact verified [`BuildProfile`] matching `(pe_timestamp, size_of_image)`.
#[inline]
pub fn select_profile(pe_timestamp: u32, size_of_image: u32) -> Option<&'static BuildProfile> {
    PROFILES
        .iter()
        .find(|p| p.pe_timestamp == pe_timestamp && p.size_of_image == size_of_image)
}

/// Alias for [`select_profile`], preserved for existing callers.
#[inline]
pub fn find_build_profile(pe_timestamp: u32, size_of_image: u32) -> Option<&'static BuildProfile> {
    select_profile(pe_timestamp, size_of_image)
}

/// Returns `true` iff `caller_ret_addr` belongs to one of `profile`'s 5 verified `game_plugin.dll`
/// return sites requiring untouched vanilla real-foot RCA (`best_pos`, retraining, severe injury).
#[inline]
pub fn should_passthrough_rca_caller(
    profile: &BuildProfile,
    module_base: usize,
    caller_ret_addr: usize,
) -> bool {
    let Some(rva) = caller_ret_addr.checked_sub(module_base) else {
        return false;
    };
    profile.rca_passthrough_ret_rvas.contains(&rva)
}

/// Formats all supported builds for diagnostic / unsupported-build error logs.
pub fn format_supported_builds() -> String {
    PROFILES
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
    use std::collections::{HashMap, HashSet};

    #[test]
    fn select_profile_matches_steam_and_xgp_and_rejects_cross_pairs_and_mismatches() {
        let expected = [STEAM_27_2_0, XGP_27_2_0, STEAM_27_2_1, XGP_27_2_1];
        assert_eq!(PROFILES, &expected);

        let steam = select_profile(0x6B13_2166, 0x17FC_C000).expect("steam profile");
        assert_eq!(steam.id, "steam-27.2.0");
        assert_eq!(steam.display_name, "FM27 27.2.0 (Steam)");
        assert_eq!(*steam, STEAM_27_2_0);

        let xgp = select_profile(0x6B13_23E5, 0x1758_7000).expect("xgp profile");
        assert_eq!(xgp.id, "xgp-27.2.0");
        assert_eq!(xgp.display_name, "FM27 27.2.0 (Xbox Game Pass)");
        assert_eq!(*xgp, XGP_27_2_0);

        let steam_2721 = select_profile(0x6B1B_D38E, 0x188F_F000).expect("steam 27.2.1 profile");
        assert_eq!(steam_2721.id, "steam-27.2.1");
        assert_eq!(steam_2721.display_name, "FM27 27.2.1 (Steam)");
        assert_eq!(*steam_2721, STEAM_27_2_1);

        let xgp_2721 = select_profile(0x6B1B_D113, 0x178F_4000).expect("xgp 27.2.1 profile");
        assert_eq!(xgp_2721.id, "xgp-27.2.1");
        assert_eq!(xgp_2721.display_name, "FM27 27.2.1 (Xbox Game Pass)");
        assert_eq!(*xgp_2721, XGP_27_2_1);

        assert!(select_profile(0, 0).is_none());
        for p in PROFILES {
            assert_eq!(find_build_profile(p.pe_timestamp, p.size_of_image), Some(p));
            assert!(select_profile(p.pe_timestamp + 1, p.size_of_image).is_none());
            assert!(select_profile(p.pe_timestamp, p.size_of_image + 0x1000).is_none());
            for q in PROFILES {
                if p != q {
                    assert!(select_profile(p.pe_timestamp, q.size_of_image).is_none());
                }
            }
        }
    }

    #[test]
    fn profiles_have_aligned_in_bounds_rvas_with_only_three_shared_xgp_sites() {
        let mut seen_pe = HashSet::new();
        let mut seen_ids = HashSet::new();
        let mut hook_rvas = HashSet::new();
        let mut passthrough_rvas = HashSet::new();
        let mut global_rvas = HashMap::new();
        let mut shared_rvas = HashSet::new();

        for p in PROFILES {
            assert!(seen_pe.insert((p.pe_timestamp, p.size_of_image)));
            assert!(seen_ids.insert(p.id));
            assert!(!p.display_name.is_empty());

            let soi = p.size_of_image as usize;
            for rva in [p.rva_rca_solver, p.rva_alloc_wrapper] {
                assert_eq!(rva & 15, 0);
                assert!(hook_rvas.insert(rva));
            }
            for rva in p.rca_passthrough_ret_rvas {
                assert!(passthrough_rvas.insert(rva));
            }

            let mut per_profile = HashSet::new();
            for &rva in &p.all_rvas() {
                assert!(
                    rva > 0 && rva + TRAMPOLINE_PROLOGUE_LEN <= soi,
                    "out-of-bounds RVA {rva:#x} in {}",
                    p.id
                );
                assert!(
                    per_profile.insert(rva),
                    "duplicate RVA {rva:#x} in {}",
                    p.id
                );
                if let Some(first) = global_rvas.insert(rva, p.id) {
                    assert_eq!((first, p.id), ("xgp-27.2.0", "xgp-27.2.1"));
                    assert!(shared_rvas.insert(rva));
                }
            }
            assert_eq!(per_profile.len(), 21);

            for (idx, &rva) in p.scope.all_rvas().iter().enumerate() {
                assert_eq!(
                    rva & 7,
                    0,
                    "unaligned scope RVA[{idx}] {rva:#x} in {}",
                    p.id
                );
            }
        }
        assert_eq!(PROFILES.len(), 4);
        assert_eq!(hook_rvas.len(), 8);
        assert_eq!(passthrough_rvas.len(), 20);
        assert!(hook_rvas.is_disjoint(&passthrough_rvas));

        // Only these two contract vtables and the human-person global stayed put on XGP.
        let unchanged = [0x048F_6948, 0x048F_6EB8, 0x0544_F1D0];
        for s in [XGP_27_2_0.scope, XGP_27_2_1.scope] {
            let sites = [s.full_vtable, s.basic_vtable, s.current_human_person];
            assert_eq!(sites, unchanged);
        }
        assert_eq!(shared_rvas, HashSet::from(unchanged));
        assert_eq!(global_rvas.len(), 81);
    }

    #[test]
    fn prologue_invariants_capture_xgp_alloc_0x98_vs_steam_0xa8_diff() {
        const COMMON_PREFIX: [u8; 15] = [
            0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81,
            0xEC,
        ];
        for p in PROFILES {
            assert_eq!(p.prologue_rca.len(), TRAMPOLINE_PROLOGUE_LEN);
            assert_eq!(p.prologue_alloc.len(), TRAMPOLINE_PROLOGUE_LEN);
            assert_eq!(&p.prologue_rca[..15], &COMMON_PREFIX);
            assert_eq!(&p.prologue_alloc[..15], &COMMON_PREFIX);
            let rca_frame = u32::from_le_bytes(p.prologue_rca[15..19].try_into().unwrap());
            let alloc_frame = u32::from_le_bytes(p.prologue_alloc[15..19].try_into().unwrap());
            // Both frames preserve Win64 16-byte stack alignment after 8 pushes + return addr (8 % 16 == 8).
            assert_eq!(rca_frame % 16, 8, "unaligned RCA frame in {}", p.id);
            assert_eq!(alloc_frame % 16, 8, "unaligned alloc frame in {}", p.id);
        }

        assert_eq!(STEAM_27_2_1.prologue_rca, STEAM_27_2_0.prologue_rca);
        assert_eq!(STEAM_27_2_1.prologue_alloc, STEAM_27_2_0.prologue_alloc);
        assert_eq!(STEAM_27_2_1.prologue_alloc[15], 0xA8);
        assert_eq!(&STEAM_27_2_1.prologue_alloc[16..19], &[0x01, 0x00, 0x00]);
        assert_eq!(STEAM_27_2_0.prologue_rca, XGP_27_2_0.prologue_rca);
        assert_eq!(STEAM_27_2_0.prologue_alloc[15], 0xA8);
        assert_eq!(XGP_27_2_0.prologue_alloc[15], 0x98);
        assert_eq!(XGP_27_2_1.prologue_rca, XGP_27_2_0.prologue_rca);
        assert_eq!(XGP_27_2_1.prologue_alloc, XGP_27_2_0.prologue_alloc);
        assert_eq!(XGP_27_2_1.prologue_alloc[15], 0x98);
        assert_ne!(STEAM_27_2_0.prologue_alloc, XGP_27_2_0.prologue_alloc);
        assert_eq!(&STEAM_27_2_0.prologue_alloc[16..19], &[0x01, 0x00, 0x00]);
        assert_eq!(&XGP_27_2_0.prologue_alloc[16..19], &[0x01, 0x00, 0x00]);
    }

    #[test]
    fn passthrough_filter_matches_exact_five_sites_per_profile_and_never_underflows() {
        let base = 0x1_8000_0000usize;
        for p in PROFILES {
            for &rva in &p.rca_passthrough_ret_rvas {
                for q in PROFILES {
                    assert_eq!(should_passthrough_rca_caller(q, base, base + rva), p == q);
                }
            }

            // Underflow & boundary caller addresses MUST safely return false.
            for ret in [0usize, 1, base - 16, base - 1, base, usize::MAX] {
                assert!(!should_passthrough_rca_caller(p, base, ret));
            }
        }

        // UI/IGE RCA preview & monthly growth cap MUST NOT be passed through in any build.
        for rva in [0x16D_773A, 0x37D_1BFC, 0x37D_1C36] {
            assert!(!should_passthrough_rca_caller(
                &STEAM_27_2_0,
                base,
                base + rva
            ));
        }
        for rva in [0x158_AAC6, 0x344_A54B, 0x344_A591] {
            assert!(!should_passthrough_rca_caller(
                &XGP_27_2_0,
                base,
                base + rva
            ));
        }
        for rva in [0x016D_7B7A, 0x016D_7BB4, 0x037D_1F6C, 0x037D_1FA6] {
            assert!(!should_passthrough_rca_caller(
                &STEAM_27_2_1,
                base,
                base + rva
            ));
        }
        for rva in [0x0158_BD06, 0x0158_BD38, 0x0344_B6EB, 0x0344_B731] {
            assert!(!should_passthrough_rca_caller(
                &XGP_27_2_1,
                base,
                base + rva
            ));
        }
    }

    #[test]
    fn sanity_check_27_2_x_only_mi_vtable_deltas_not_runtime_derivation_rules() {
        // `+0x530` and `+0x570` are build-specific linker-layout sanity checks only
        // (`.?AVCONTRACT@db@@` sits inside the `+0x570` gap!). NEVER derive vtables
        // via fixed deltas in runtime code.
        for p in PROFILES {
            let s = &p.scope;
            assert_eq!(
                s.player_person_vtable.checked_sub(s.player_vtable),
                Some(0x530)
            );
            assert_eq!(
                s.player_staff_person_vtable
                    .checked_sub(s.player_staff_vtable),
                Some(0x530)
            );
            assert_eq!(s.basic_vtable.checked_sub(s.full_vtable), Some(0x570));
        }
    }

    #[test]
    fn format_supported_builds_lists_all_profiles_cleanly() {
        let formatted = format_supported_builds();
        for p in PROFILES {
            assert!(formatted.contains(p.display_name));
            assert!(formatted.contains(p.id));
            assert!(formatted.contains(&format!("TS={:#x}", p.pe_timestamp)));
            assert!(formatted.contains(&format!("SOI={:#x}", p.size_of_image)));
        }
    }
}
