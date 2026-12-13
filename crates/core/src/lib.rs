//! Pure-Rust FM27 `27.2.0+2531741` Foot-Free CA functional core:
//! strict configuration & atomic bit-packing, F2-CliffSafe decision math, pure runtime policy,
//! and verified Steam / Xbox Game Pass build profiles. Zero `unsafe`, zero third-party deps.

pub mod math;
pub mod policy;
pub mod profiles;

use std::fmt;

/// Default hot-reloading configuration filename next to the BepInEx plugin DLL.
pub const DEFAULT_CONFIG_FILENAME: &str = "foot_ca_free.cfg";

/// Default UTC runtime log filename next to the BepInEx plugin DLL.
pub const DEFAULT_LOG_FILENAME: &str = "FM27FootCaFree.log";

/// Minimum valid weak-foot cap on FM27's `1..=20` display rating scale.
pub const MIN_WEAK_FOOT_RATING: u8 = 1;

/// Maximum valid weak-foot cap on FM27's `1..=20` display rating scale.
pub const MAX_WEAK_FOOT_RATING: u8 = 20;

/// Scale factor converting `1..=20` display ratings to FM27's internal `1..=100` foot scale.
pub const RAW_FOOT_SCALE: u8 = 5;

/// Maximum native internal foot rating (`20 * 5 == 100`, exact cliff-exemption sentinel `'d'`).
pub const MAX_RAW_FOOT: i8 = 100;

/// Recommended default configuration (`mode full`, `scope global`).
pub const DEFAULT_FULL_CFG: &str = include_str!("../../../presets/foot_ca_free.full.cfg");

/// Mild balanced configuration preset (`mode mild`, `scope global`).
pub const DEFAULT_MILD_CFG: &str = include_str!("../../../presets/foot_ca_free.mild.cfg");

/// Validated weak-foot rating cap on the `1..=20` display scale (`CE-6` fix).
///
/// Invalid values (`0`, `21..=255`) are unrepresentable at compile time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WeakFootCap(u8);

impl WeakFootCap {
    /// Minimum valid weak-foot cap (`1/20`, internal raw `5`).
    pub const MIN: Self = Self(MIN_WEAK_FOOT_RATING);

    /// Maximum valid weak-foot cap (`20/20`, internal raw `100`).
    pub const MAX: Self = Self(MAX_WEAK_FOOT_RATING);

    /// Constructs a validated `WeakFootCap` iff `rating` is in `1..=20`.
    #[inline]
    pub const fn new(rating: u8) -> Option<Self> {
        if rating >= MIN_WEAK_FOOT_RATING && rating <= MAX_WEAK_FOOT_RATING {
            Some(Self(rating))
        } else {
            None
        }
    }

    /// Returns the validated `1..=20` display rating.
    #[inline]
    pub const fn get(self) -> u8 {
        self.0
    }

    /// Returns the internal `5..=100` (`5x`-scaled) FM27 foot value.
    #[inline]
    pub const fn raw_foot(self) -> i8 {
        (self.0 * RAW_FOOT_SCALE) as i8
    }

    /// Clamps any `u8` into the valid `1..=20` range.
    #[inline]
    pub const fn clamped(rating: u8) -> Self {
        if rating < MIN_WEAK_FOOT_RATING {
            Self::MIN
        } else if rating > MAX_WEAK_FOOT_RATING {
            Self::MAX
        } else {
            Self(rating)
        }
    }
}

impl TryFrom<u8> for WeakFootCap {
    type Error = u8;

    #[inline]
    fn try_from(value: u8) -> Result<Self, Self::Error> {
        Self::new(value).ok_or(value)
    }
}

impl fmt::Display for WeakFootCap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Active foot-free calculation mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FootCaMode {
    /// Disabled — passes directly through to vanilla FM27.
    Off,
    /// Dry-run telemetry only — 0 mutations, logs hit counters.
    Observe,
    /// Full foot-free (`f_ref = 1/20`, internal raw `5`). Makes vanilla 1->9 weak-foot training free.
    Full,
    /// Mild two-footed relief (`f_ref = 10/20`, internal raw `50`). Relieves 11..20 two-footed tax only.
    Mild,
    /// Custom weak-foot threshold on `1..=20` display scale (internal raw `cap.raw_foot()`).
    Custom(WeakFootCap),
}

impl FootCaMode {
    /// Returns `true` if the hook should actively apply F2-CliffSafe virtual feet.
    #[inline]
    pub const fn is_mutating(self) -> bool {
        matches!(self, Self::Full | Self::Mild | Self::Custom(_))
    }

    /// Returns internal `5..=100` (`5x`-scaled) weak-foot cap `f_ref`, or `None` when not mutating.
    #[inline]
    pub const fn f_ref_raw(self) -> Option<i8> {
        match self {
            Self::Off | Self::Observe => None,
            Self::Full => Some(MIN_WEAK_FOOT_RATING as i8 * RAW_FOOT_SCALE as i8),
            Self::Mild => Some(10 * RAW_FOOT_SCALE as i8),
            Self::Custom(cap) => Some(cap.raw_foot()),
        }
    }

    /// Canonical directive token (`off`, `observe`, `full`, `mild`, or `custom <1..=20>`).
    pub fn label(self) -> String {
        self.to_string()
    }

    /// Alias for [`Self::label`], preserved for existing callers.
    #[inline]
    pub fn format_value(self) -> String {
        self.label()
    }

    /// Compact integer code for C ABI status export (`0=off, 1=observe, 2=mild, 3=full, 101..=120=custom`).
    #[inline]
    pub const fn abi_code(self) -> u32 {
        match self {
            Self::Off => 0,
            Self::Observe => 1,
            Self::Mild => 2,
            Self::Full => 3,
            Self::Custom(cap) => 100 + cap.get() as u32,
        }
    }
}

impl fmt::Display for FootCaMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Off => f.write_str("off"),
            Self::Observe => f.write_str("observe"),
            Self::Full => f.write_str("full"),
            Self::Mild => f.write_str("mild"),
            Self::Custom(cap) => write!(f, "custom {cap}"),
        }
    }
}

/// Target player scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FootCaScope {
    /// Applies to all players worldwide (human, AI, and newgens).
    Global,
    /// Applies only to players currently playing for the human manager's club (includes loaned-in, excludes loaned-out).
    HumanClub,
}

impl FootCaScope {
    /// Canonical scope token (`global` or `human_club`).
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Global => "global",
            Self::HumanClub => "human_club",
        }
    }
}

impl fmt::Display for FootCaScope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Complete parsed configuration from `foot_ca_free.cfg`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FootCaConfig {
    pub mode: FootCaMode,
    pub scope: FootCaScope,
}

impl Default for FootCaConfig {
    fn default() -> Self {
        Self {
            mode: FootCaMode::Off,
            scope: FootCaScope::Global,
        }
    }
}

/// Packs `(mode, scope)` into a single lock-free `u32` for `AtomicU32` publication (`A2`).
///
/// Bit layout:
/// - `bits 0..=7`: mode tag (`0=Off, 1=Observe, 2=Mild, 3=Full, 4=Custom`)
/// - `bits 8..=15`: `WeakFootCap` rating (`1..=20`, non-zero only when tag == 4)
/// - `bit 16`: scope (`0=Global, 1=HumanClub`)
/// - `bits 17..=31`: reserved (`0`)
///
/// `0u32` always encodes [`FootCaConfig::default()`] (`Off`, `Global`).
#[inline]
pub const fn pack_config(cfg: FootCaConfig) -> u32 {
    let mode_bits: u32 = match cfg.mode {
        FootCaMode::Off => 0,
        FootCaMode::Observe => 1,
        FootCaMode::Mild => 2,
        FootCaMode::Full => 3,
        FootCaMode::Custom(cap) => 4 | ((cap.get() as u32) << 8),
    };
    let scope_bits: u32 = match cfg.scope {
        FootCaScope::Global => 0,
        FootCaScope::HumanClub => 1 << 16,
    };
    mode_bits | scope_bits
}

/// Unpacks a `u32` encoded by [`pack_config`].
///
/// Total over all `2^32` inputs: reserved/corrupt mode tags or out-of-range `Custom` payloads
/// fail closed to [`FootCaMode::Off`], and unused bits `17..=31` are ignored.
#[inline]
pub const fn unpack_config(packed: u32) -> FootCaConfig {
    let mode = match packed & 0xFF {
        0 => FootCaMode::Off,
        1 => FootCaMode::Observe,
        2 => FootCaMode::Mild,
        3 => FootCaMode::Full,
        4 => match WeakFootCap::new(((packed >> 8) & 0xFF) as u8) {
            Some(cap) => FootCaMode::Custom(cap),
            None => FootCaMode::Off,
        },
        _ => FootCaMode::Off,
    };
    let scope = if ((packed >> 16) & 1) != 0 {
        FootCaScope::HumanClub
    } else {
        FootCaScope::Global
    };
    FootCaConfig { mode, scope }
}

/// Syntax or range error emitted by [`FootCaConfig::parse_strict`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub line: usize,
    pub message: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

/// Joins one or more [`ParseError`] diagnostics into a semicolon-separated log line.
pub fn format_parse_errors(errors: &[ParseError]) -> String {
    errors
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ")
}

fn parse_mode_directive(line: usize, args: &[&str]) -> Result<FootCaMode, ParseError> {
    let err = |message: String| ParseError { line, message };
    let Some((first, rest)) = args.split_first() else {
        return Err(err(
            "expected `mode off|observe|mild|full|custom <1..20>`".to_string()
        ));
    };

    let token = first.to_ascii_lowercase();
    let simple = match token.as_str() {
        "off" | "disabled" => Some(("off", FootCaMode::Off)),
        "observe" | "dry_run" => Some(("observe", FootCaMode::Observe)),
        "full" | "1" => Some(("full", FootCaMode::Full)),
        "mild" | "10" => Some(("mild", FootCaMode::Mild)),
        _ => None,
    };
    if let Some((canonical, mode)) = simple {
        return if rest.is_empty() {
            Ok(mode)
        } else {
            Err(err(format!(
                "unexpected extra tokens after `mode {canonical}`"
            )))
        };
    }

    if token == "custom" {
        return match rest {
            [raw] => raw
                .parse::<u8>()
                .ok()
                .and_then(WeakFootCap::new)
                .map(FootCaMode::Custom)
                .ok_or_else(|| {
                    err(format!(
                        "invalid custom weak_foot_cap \"{raw}\" (must be integer {MIN_WEAK_FOOT_RATING}..={MAX_WEAK_FOOT_RATING})"
                    ))
                }),
            _ => Err(err("expected `mode custom <1..20>`".to_string())),
        };
    }

    Err(err(format!(
        "unknown mode \"{token}\" (expected off|observe|mild|full|custom <1..20>)"
    )))
}

fn parse_scope_directive(line: usize, args: &[&str]) -> Result<FootCaScope, ParseError> {
    let [raw] = args else {
        return Err(ParseError {
            line,
            message: "expected `scope global|human_club`".to_string(),
        });
    };
    match raw.to_ascii_lowercase().as_str() {
        "global" | "all" => Ok(FootCaScope::Global),
        "human_club" | "human" | "club" => Ok(FootCaScope::HumanClub),
        other => Err(ParseError {
            line,
            message: format!("unknown scope \"{other}\" (expected global or human_club)"),
        }),
    }
}

impl FootCaConfig {
    /// Parses `foot_ca_free.cfg` strictly. Empty / comment-only files yield `mode = Off`.
    pub fn parse_strict(text: &str) -> Result<Self, Vec<ParseError>> {
        let cleaned = text.strip_prefix('\u{FEFF}').unwrap_or(text);
        let mut cfg = Self::default();
        let mut errors = Vec::new();
        let mut saw_mode = false;
        let mut saw_scope = false;

        for (idx, raw_line) in cleaned.lines().enumerate() {
            let line = idx + 1;
            let code = raw_line.split('#').next().unwrap_or("").trim();
            if code.is_empty() {
                continue;
            }
            let parts: Vec<&str> = code.split_whitespace().collect();
            match parts[0].to_ascii_lowercase().as_str() {
                "mode" => {
                    if saw_mode {
                        errors.push(ParseError {
                            line,
                            message: "duplicate `mode` directive".to_string(),
                        });
                        continue;
                    }
                    saw_mode = true;
                    match parse_mode_directive(line, &parts[1..]) {
                        Ok(mode) => cfg.mode = mode,
                        Err(e) => errors.push(e),
                    }
                }
                "scope" => {
                    if saw_scope {
                        errors.push(ParseError {
                            line,
                            message: "duplicate `scope` directive".to_string(),
                        });
                        continue;
                    }
                    saw_scope = true;
                    match parse_scope_directive(line, &parts[1..]) {
                        Ok(scope) => cfg.scope = scope,
                        Err(e) => errors.push(e),
                    }
                }
                other => errors.push(ParseError {
                    line,
                    message: format!("unknown directive \"{other}\" (expected `mode` or `scope`)"),
                }),
            }
        }

        if errors.is_empty() {
            Ok(cfg)
        } else {
            Err(errors)
        }
    }

    /// Serializes into canonical `foot_ca_free.cfg` text.
    pub fn serialize(&self) -> String {
        format!("mode {}\nscope {}\n", self.mode, self.scope)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn all_valid_modes() -> Vec<FootCaMode> {
        let mut modes = vec![
            FootCaMode::Off,
            FootCaMode::Observe,
            FootCaMode::Full,
            FootCaMode::Mild,
        ];
        for r in MIN_WEAK_FOOT_RATING..=MAX_WEAK_FOOT_RATING {
            modes.push(FootCaMode::Custom(WeakFootCap::new(r).unwrap()));
        }
        modes
    }

    #[test]
    fn weak_foot_cap_enforces_1_to_20_at_construction() {
        for raw in 0u8..=255 {
            let cap = WeakFootCap::new(raw);
            if (MIN_WEAK_FOOT_RATING..=MAX_WEAK_FOOT_RATING).contains(&raw) {
                let c = cap.expect("valid rating");
                assert_eq!(c.get(), raw);
                assert_eq!(c.raw_foot(), (raw * RAW_FOOT_SCALE) as i8);
                assert_eq!(WeakFootCap::try_from(raw), Ok(c));
                assert_eq!(WeakFootCap::clamped(raw), c);
            } else {
                assert!(cap.is_none(), "invalid rating {raw} must be rejected");
                assert_eq!(WeakFootCap::try_from(raw), Err(raw));
            }
        }
        assert_eq!(WeakFootCap::clamped(0), WeakFootCap::MIN);
        assert_eq!(WeakFootCap::clamped(21), WeakFootCap::MAX);
        assert_eq!(WeakFootCap::clamped(255), WeakFootCap::MAX);
        assert_eq!(WeakFootCap::MIN.raw_foot(), 5);
        assert_eq!(WeakFootCap::MAX.raw_foot(), MAX_RAW_FOOT);
    }

    #[test]
    fn parses_bundled_presets_cleanly() {
        let full = FootCaConfig::parse_strict(DEFAULT_FULL_CFG).expect("DEFAULT_FULL_CFG valid");
        assert_eq!(full.mode, FootCaMode::Full);
        assert_eq!(full.scope, FootCaScope::Global);
        assert_eq!(full.mode.f_ref_raw(), Some(5));

        let mild = FootCaConfig::parse_strict(DEFAULT_MILD_CFG).expect("DEFAULT_MILD_CFG valid");
        assert_eq!(mild.mode, FootCaMode::Mild);
        assert_eq!(mild.scope, FootCaScope::Global);
        assert_eq!(mild.mode.f_ref_raw(), Some(50));

        // Verify distributed on-disk presets/*.cfg parse cleanly and match expected presets (A6)
        let disk_full =
            FootCaConfig::parse_strict(include_str!("../../../presets/foot_ca_free.full.cfg"))
                .expect("presets/foot_ca_free.full.cfg valid");
        assert_eq!(disk_full, full);

        let disk_mild =
            FootCaConfig::parse_strict(include_str!("../../../presets/foot_ca_free.mild.cfg"))
                .expect("presets/foot_ca_free.mild.cfg valid");
        assert_eq!(disk_mild, mild);

        let disk_observe =
            FootCaConfig::parse_strict(include_str!("../../../presets/foot_ca_free.observe.cfg"))
                .expect("presets/foot_ca_free.observe.cfg valid");
        assert_eq!(disk_observe.mode, FootCaMode::Observe);
        assert_eq!(disk_observe.scope, FootCaScope::Global);
    }

    #[test]
    fn full_bijection_over_all_valid_modes_and_scopes_ce6() {
        let modes = all_valid_modes();
        assert_eq!(modes.len(), 24);
        let scopes = [FootCaScope::Global, FootCaScope::HumanClub];

        let mut seen_abi = HashSet::new();
        let mut seen_packed = HashSet::new();
        let mut seen_serialized = HashSet::new();

        for &mode in &modes {
            assert!(
                seen_abi.insert(mode.abi_code()),
                "duplicate abi_code for {mode:?}"
            );
            assert_eq!(mode.label(), mode.format_value());

            match mode {
                FootCaMode::Off => {
                    assert!(!mode.is_mutating());
                    assert_eq!(mode.f_ref_raw(), None);
                    assert_eq!(mode.abi_code(), 0);
                }
                FootCaMode::Observe => {
                    assert!(!mode.is_mutating());
                    assert_eq!(mode.f_ref_raw(), None);
                    assert_eq!(mode.abi_code(), 1);
                }
                FootCaMode::Mild => {
                    assert!(mode.is_mutating());
                    assert_eq!(mode.f_ref_raw(), Some(50));
                    assert_eq!(mode.abi_code(), 2);
                }
                FootCaMode::Full => {
                    assert!(mode.is_mutating());
                    assert_eq!(mode.f_ref_raw(), Some(5));
                    assert_eq!(mode.abi_code(), 3);
                }
                FootCaMode::Custom(cap) => {
                    assert!(mode.is_mutating());
                    assert_eq!(mode.f_ref_raw(), Some(cap.raw_foot()));
                    assert!((101..=120).contains(&mode.abi_code()));
                }
            }

            for &scope in &scopes {
                let cfg = FootCaConfig { mode, scope };
                let ser = cfg.serialize();
                assert!(seen_serialized.insert(ser.clone()));
                assert_eq!(FootCaConfig::parse_strict(&ser), Ok(cfg));

                // Also verify BOM + CRLF + uppercase + inline comments roundtrip identically
                let decorated = format!(
                    "\u{FEFF}# header\r\nMODE {}\t# inline\r\nSCOPE {}\r\n",
                    mode.label().to_ascii_uppercase(),
                    scope.as_str().to_ascii_uppercase()
                );
                assert_eq!(FootCaConfig::parse_strict(&decorated), Ok(cfg));

                let packed = pack_config(cfg);
                assert!(seen_packed.insert(packed));
                assert_eq!(unpack_config(packed), cfg);
            }
        }
        assert_eq!(seen_packed.len(), 48);
        assert_eq!(seen_serialized.len(), 48);
    }

    #[test]
    fn unpack_config_exhaustive_lower_17_bits_and_reserved_fallbacks() {
        assert_eq!(pack_config(FootCaConfig::default()), 0);
        assert_eq!(unpack_config(0), FootCaConfig::default());

        for low in 0u32..(1u32 << 17) {
            let decoded = unpack_config(low);
            // Upper bits 17..=31 MUST NOT affect decoding.
            assert_eq!(unpack_config(low | 0xFFFE_0000), decoded);
            assert_eq!(unpack_config(low | 0xA5A4_0000), decoded);

            let tag = low & 0xFF;
            let raw_cap = ((low >> 8) & 0xFF) as u8;
            match tag {
                0 => assert_eq!(decoded.mode, FootCaMode::Off),
                1 => assert_eq!(decoded.mode, FootCaMode::Observe),
                2 => assert_eq!(decoded.mode, FootCaMode::Mild),
                3 => assert_eq!(decoded.mode, FootCaMode::Full),
                4 => match WeakFootCap::new(raw_cap) {
                    Some(cap) => assert_eq!(decoded.mode, FootCaMode::Custom(cap)),
                    None => assert_eq!(decoded.mode, FootCaMode::Off),
                },
                _ => assert_eq!(decoded.mode, FootCaMode::Off),
            }
        }
    }

    #[test]
    fn parses_aliases_bom_crlf_and_rejects_bad_syntax() {
        let empty = FootCaConfig::parse_strict("   # only comments\n\n").unwrap();
        assert_eq!(empty, FootCaConfig::default());
        assert!(!empty.mode.is_mutating());

        assert_eq!(
            FootCaConfig::parse_strict("mode disabled\nscope all\n").unwrap(),
            FootCaConfig {
                mode: FootCaMode::Off,
                scope: FootCaScope::Global,
            }
        );
        assert_eq!(
            FootCaConfig::parse_strict("mode dry_run\nscope human\n").unwrap(),
            FootCaConfig {
                mode: FootCaMode::Observe,
                scope: FootCaScope::HumanClub,
            }
        );
        assert_eq!(
            FootCaConfig::parse_strict("mode 1\nscope club\n").unwrap(),
            FootCaConfig {
                mode: FootCaMode::Full,
                scope: FootCaScope::HumanClub,
            }
        );
        assert_eq!(
            FootCaConfig::parse_strict("mode 10\n").unwrap().mode,
            FootCaMode::Mild
        );
        assert_eq!(
            FootCaConfig::parse_strict("\u{FEFF}# c\nmode custom 5\nscope human_club # sq\n")
                .unwrap(),
            FootCaConfig {
                mode: FootCaMode::Custom(WeakFootCap::new(5).unwrap()),
                scope: FootCaScope::HumanClub,
            }
        );

        let bad = "mode turbo\nscope mars\nunknown_key 1\n";
        let errs = FootCaConfig::parse_strict(bad).expect_err("must reject invalid directives");
        assert_eq!(errs.len(), 3);
        assert_eq!(errs[0].line, 1);
        assert_eq!(errs[1].line, 2);
        assert_eq!(errs[2].line, 3);
        let joined = format_parse_errors(&errs);
        assert!(joined.contains("line 1:"));
        assert!(joined.contains("; line 2:"));
        assert!(joined.contains("; line 3:"));
    }

    #[test]
    fn rejects_out_of_range_custom_extra_tokens_bare_cr_double_bom_and_duplicates() {
        assert!(FootCaConfig::parse_strict("mode\n").is_err());
        assert!(FootCaConfig::parse_strict("mode off extra\n").is_err());
        assert!(FootCaConfig::parse_strict("mode observe extra\n").is_err());
        assert!(FootCaConfig::parse_strict("mode full extra\n").is_err());
        assert!(FootCaConfig::parse_strict("mode mild extra\n").is_err());
        assert!(FootCaConfig::parse_strict("mode custom\n").is_err());
        assert!(FootCaConfig::parse_strict("mode custom 0\n").is_err());
        assert!(FootCaConfig::parse_strict("mode custom 21\n").is_err());
        assert!(FootCaConfig::parse_strict("mode custom 5 extra\n").is_err());
        assert!(FootCaConfig::parse_strict("mode full\rscope global").is_err());
        assert!(FootCaConfig::parse_strict("\u{FEFF}\u{FEFF}mode full\n").is_err());
        assert!(FootCaConfig::parse_strict("scope\n").is_err());
        assert!(FootCaConfig::parse_strict("scope global extra\n").is_err());
        assert!(FootCaConfig::parse_strict("mode full\nmode mild\n").is_err());
        assert!(FootCaConfig::parse_strict("scope global\nscope human_club\n").is_err());
    }
}
