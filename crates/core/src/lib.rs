//! Pure-Rust FM27 `27.2.0+2531741` Foot-Free CA configuration & F2-CliffSafe math core.

pub mod math;

use std::fmt;

/// Recommended default configuration (`mode full`, `scope global`).
pub const DEFAULT_FULL_CFG: &str = r#"# FM27 Foot-Free CA v1.0.1 — 徹底免腳版 (Full: 1/20)
# ------------------------------------------------------------------
# 左右腳能力不佔用 CA（固定常駐版：不主動扣減或直接改寫球員存檔 CA，安全可反安裝）
#
# mode 可選項目（修改存檔後 1 秒內自動熱重載，無須重開遊戲）：
#   full       — 徹底免腳版 (1/20)：不管弱腳幾分一律當 1 分算，天生雙足怪省最多 CA，
#                且原版 1->9 弱腳訓練 100% 免費、完全不扣其他屬性。
#   mild       — 溫和減稅版 (10/20)：免除弱腳 > 10 分之雙足稅（並透過 F2-CliffSafe
#                消除原版慣用腳 < 20 的雙倍加權斷崖），屬性增幅溫和自然
#                （註：原版弱腳訓練硬頂為 9 分，此模式下 1->9 練弱腳仍照原版計費）。
#   custom N   — 自訂收費線 N (1..20，同樣套用 F2-CliffSafe 消除慣用腳 < 20 斷崖)。
#   observe    — 純觀測模式（0 位元組修改，僅於 FM27FootCaFree.log 記錄命中計數）。
#   off        — 暫時停用（100% 恢復純原版計算）。
#
# scope 可選項目：
#   global     — 全世界公平生效（玩家球隊 + AI 球隊 + 未來隨機人；推薦常駐預設）。
#   human_club — 僅套用玩家目前執教球隊之現役陣容（含租入、排除外租）；
#                註：月度成長、位置訓練與屬性分配皆正常套用，唯遊戲 UI / 內置核武的
#                RCA 預覽欄位因傳入堆疊副本仍顯示原版 RCA（欲連預覽一起更新請用 global）。
# ------------------------------------------------------------------

mode full
scope global
"#;

/// Mild balanced configuration preset (`mode mild`, `scope global`).
pub const DEFAULT_MILD_CFG: &str = r#"# FM27 Foot-Free CA v1.0.1 — 溫和減稅版 (Mild: 10/20)
# ------------------------------------------------------------------
# 免除弱腳超過 10/20 的雙足 CA 稅（雙足怪約釋放 ~16 CA 屬性空間，並透過
# F2-CliffSafe 消除慣用腳 < 20 的原版雙倍加權斷崖），不主動改寫球員存檔 CA。
# 想改為「徹底免腳版（連原版 1->9 練弱腳也 100% 免費）」，將下方改為 mode full 即可。
#
# scope 可選：global（全世界公平生效）或 human_club（僅玩家球隊；UI/IGE RCA 預覽仍為原版）
# ------------------------------------------------------------------

mode mild
scope global
"#;

/// Active foot-free calculation mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FootCaMode {
    /// Disabled — passes directly through to vanilla FM27.
    Off,
    /// Dry-run telemetry only — 0 mutations, logs hit counters.
    Observe,
    /// Full foot-free (`f_ref = 1/20`, internal raw `5`). Makes vanilla 1->9 weak-foot training free.
    Full,
    /// Mild two-footed relief (`f_ref = 10/20`, internal raw `50`). Relieves 11..20 two-footed tax only.
    Mild,
    /// Custom weak-foot threshold on 1..=20 display scale (internal raw `cap * 5`).
    Custom(u8),
}

impl FootCaMode {
    /// Returns `true` if the hook should actively apply F2-CliffSafe virtual feet.
    #[inline]
    pub const fn is_mutating(self) -> bool {
        matches!(self, Self::Full | Self::Mild | Self::Custom(_))
    }

    /// Returns internal `1..=100` (`5x`-scaled) weak-foot cap `f_ref`, or `None` when not mutating.
    #[inline]
    pub const fn f_ref_raw(self) -> Option<i8> {
        match self {
            Self::Off | Self::Observe => None,
            Self::Full => Some(5),
            Self::Mild => Some(50),
            Self::Custom(cap) => {
                let c = if cap < 1 {
                    1
                } else if cap > 20 {
                    20
                } else {
                    cap
                };
                Some((c * 5) as i8)
            }
        }
    }

    /// Canonical directive token.
    pub fn format_value(self) -> String {
        match self {
            Self::Off => "off".to_string(),
            Self::Observe => "observe".to_string(),
            Self::Full => "full".to_string(),
            Self::Mild => "mild".to_string(),
            Self::Custom(c) => format!("custom {c}"),
        }
    }

    /// Compact integer code for C ABI status export (`0=off, 1=observe, 2=mild, 3=full, 100+N=custom`).
    #[inline]
    pub const fn abi_code(self) -> u32 {
        match self {
            Self::Off => 0,
            Self::Observe => 1,
            Self::Mild => 2,
            Self::Full => 3,
            Self::Custom(c) => 100 + c as u32,
        }
    }
}

/// Target player scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FootCaScope {
    /// Applies to all players worldwide (human, AI, and newgens).
    Global,
    /// Applies only to players currently playing for the human manager's club (includes loaned-in, excludes loaned-out).
    HumanClub,
}

impl FootCaScope {
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Global => "global",
            Self::HumanClub => "human_club",
        }
    }
}

/// Complete parsed configuration from `foot_ca_free.cfg`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

impl FootCaConfig {
    /// Parses `foot_ca_free.cfg` strictly. Empty / comment-only files yield `mode = Off`.
    pub fn parse_strict(text: &str) -> Result<Self, Vec<ParseError>> {
        let cleaned = text.strip_prefix('\u{FEFF}').unwrap_or(text);
        let mut cfg = Self::default();
        let mut errors = Vec::new();
        let mut saw_mode = false;
        let mut saw_scope = false;

        for (idx, raw_line) in cleaned.lines().enumerate() {
            let line_no = idx + 1;
            let code = raw_line.split('#').next().unwrap_or("").trim();
            if code.is_empty() {
                continue;
            }
            let parts: Vec<&str> = code.split_whitespace().collect();
            match parts[0].to_ascii_lowercase().as_str() {
                "mode" => {
                    if saw_mode {
                        errors.push(ParseError {
                            line: line_no,
                            message: "duplicate `mode` directive".to_string(),
                        });
                        continue;
                    }
                    saw_mode = true;
                    if parts.len() < 2 {
                        errors.push(ParseError {
                            line: line_no,
                            message: "expected `mode off|observe|mild|full|custom <1..20>`"
                                .to_string(),
                        });
                        continue;
                    }
                    match parts[1].to_ascii_lowercase().as_str() {
                        "off" | "disabled" => {
                            if parts.len() != 2 {
                                errors.push(ParseError {
                                    line: line_no,
                                    message: "unexpected extra tokens after `mode off`".to_string(),
                                });
                            } else {
                                cfg.mode = FootCaMode::Off;
                            }
                        }
                        "observe" | "dry_run" => {
                            if parts.len() != 2 {
                                errors.push(ParseError {
                                    line: line_no,
                                    message: "unexpected extra tokens after `mode observe`"
                                        .to_string(),
                                });
                            } else {
                                cfg.mode = FootCaMode::Observe;
                            }
                        }
                        "full" | "1" => {
                            if parts.len() != 2 {
                                errors.push(ParseError {
                                    line: line_no,
                                    message: "unexpected extra tokens after `mode full`"
                                        .to_string(),
                                });
                            } else {
                                cfg.mode = FootCaMode::Full;
                            }
                        }
                        "mild" | "10" => {
                            if parts.len() != 2 {
                                errors.push(ParseError {
                                    line: line_no,
                                    message: "unexpected extra tokens after `mode mild`"
                                        .to_string(),
                                });
                            } else {
                                cfg.mode = FootCaMode::Mild;
                            }
                        }
                        "custom" => {
                            if parts.len() != 3 {
                                errors.push(ParseError {
                                    line: line_no,
                                    message: "expected `mode custom <1..20>`".to_string(),
                                });
                            } else {
                                match parts[2].parse::<u8>() {
                                    Ok(v) if (1..=20).contains(&v) => {
                                        cfg.mode = match v {
                                            1 => FootCaMode::Full,
                                            10 => FootCaMode::Mild,
                                            other => FootCaMode::Custom(other),
                                        };
                                    }
                                    _ => errors.push(ParseError {
                                        line: line_no,
                                        message: format!(
                                            "invalid custom weak_foot_cap \"{}\" (must be integer 1..=20)",
                                            parts[2]
                                        ),
                                    }),
                                }
                            }
                        }
                        other => errors.push(ParseError {
                            line: line_no,
                            message: format!(
                                "unknown mode \"{other}\" (expected off|observe|mild|full|custom <1..20>)"
                            ),
                        }),
                    }
                }
                "scope" => {
                    if saw_scope {
                        errors.push(ParseError {
                            line: line_no,
                            message: "duplicate `scope` directive".to_string(),
                        });
                        continue;
                    }
                    saw_scope = true;
                    if parts.len() != 2 {
                        errors.push(ParseError {
                            line: line_no,
                            message: "expected `scope global|human_club`".to_string(),
                        });
                        continue;
                    }
                    match parts[1].to_ascii_lowercase().as_str() {
                        "global" | "all" => cfg.scope = FootCaScope::Global,
                        "human_club" | "human" | "club" => cfg.scope = FootCaScope::HumanClub,
                        other => errors.push(ParseError {
                            line: line_no,
                            message: format!(
                                "unknown scope \"{other}\" (expected global or human_club)"
                            ),
                        }),
                    }
                }
                other => errors.push(ParseError {
                    line: line_no,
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
        format!(
            "mode {}\nscope {}\n",
            self.mode.format_value(),
            self.scope.as_str()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let disk_full = FootCaConfig::parse_strict(include_str!(
            "../../../presets/foot_ca_free.full.cfg"
        ))
        .expect("presets/foot_ca_free.full.cfg valid");
        assert_eq!(disk_full, full);

        let disk_mild = FootCaConfig::parse_strict(include_str!(
            "../../../presets/foot_ca_free.mild.cfg"
        ))
        .expect("presets/foot_ca_free.mild.cfg valid");
        assert_eq!(disk_mild, mild);

        let disk_observe = FootCaConfig::parse_strict(include_str!(
            "../../../presets/foot_ca_free.observe.cfg"
        ))
        .expect("presets/foot_ca_free.observe.cfg valid");
        assert_eq!(disk_observe.mode, FootCaMode::Observe);
        assert_eq!(disk_observe.scope, FootCaScope::Global);
    }

    #[test]
    fn parses_bom_custom_human_club_and_roundtrips() {
        let text = "\u{FEFF}# comment\nmode custom 5\nscope human_club # only my squad\n";
        let cfg = FootCaConfig::parse_strict(text).expect("valid custom config");
        assert_eq!(cfg.mode, FootCaMode::Custom(5));
        assert_eq!(cfg.mode.f_ref_raw(), Some(25));
        assert_eq!(cfg.scope, FootCaScope::HumanClub);
        let ser = cfg.serialize();
        assert_eq!(FootCaConfig::parse_strict(&ser).unwrap(), cfg);
    }

    #[test]
    fn empty_file_defaults_to_off_and_rejects_bad_syntax() {
        let empty = FootCaConfig::parse_strict("   # only comments\n\n").unwrap();
        assert_eq!(empty.mode, FootCaMode::Off);
        assert!(!empty.mode.is_mutating());

        let bad = "mode turbo\nscope mars\nunknown_key 1\n";
        let errs = FootCaConfig::parse_strict(bad).expect_err("must reject invalid directives");
        assert_eq!(errs.len(), 3);
        assert_eq!(errs[0].line, 1);
        assert_eq!(errs[1].line, 2);
        assert_eq!(errs[2].line, 3);
    }

    #[test]
    fn rejects_out_of_range_custom_and_duplicate_keys() {
        assert!(FootCaConfig::parse_strict("mode custom 0\n").is_err());
        assert!(FootCaConfig::parse_strict("mode custom 21\n").is_err());
        assert!(FootCaConfig::parse_strict("mode full\nmode mild\n").is_err());
        assert!(FootCaConfig::parse_strict("scope global\nscope human_club\n").is_err());
    }
}
