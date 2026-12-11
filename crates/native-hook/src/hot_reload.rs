//! Hot-reloading `foot_ca_free.cfg` watcher (checks file `mtime` every ~1 second on demand).

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use fm27_foot_ca_core::FootCaConfig;

use crate::logger::{self, Logger};

const POLL_INTERVAL: Duration = Duration::from_secs(1);

struct Inner {
    path: PathBuf,
    current: FootCaConfig,
    last_mtime: Option<SystemTime>,
    last_check: Instant,
    missing_logged: bool,
}

pub struct HotFootCaConfig {
    inner: Mutex<Inner>,
}

impl HotFootCaConfig {
    /// Initial strict load: missing or empty file yields `Off` safely; syntax error fails startup
    /// (preventing silent misconfiguration).
    pub fn load_initial(path: PathBuf, custom_logger: Option<&Logger>) -> Result<Self, String> {
        let (cfg, mtime, missing_logged) = match std::fs::metadata(&path) {
            Ok(meta) => {
                let text = std::fs::read_to_string(&path)
                    .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
                let parsed = FootCaConfig::parse_strict(&text).map_err(|errs| {
                    errs.iter()
                        .map(|e| e.to_string())
                        .collect::<Vec<_>>()
                        .join("; ")
                })?;
                (parsed, meta.modified().ok(), false)
            }
            Err(_) => {
                emit_info(
                    custom_logger,
                    &format!(
                        "foot_ca_free.cfg not found at {} — starting in mode=off",
                        path.display()
                    ),
                );
                (FootCaConfig::default(), None, true)
            }
        };

        emit_info(
            custom_logger,
            &format!(
                "Loaded foot_ca_free.cfg: mode={} scope={}",
                cfg.mode.format_value(),
                cfg.scope.as_str()
            ),
        );

        Ok(Self {
            inner: Mutex::new(Inner {
                path,
                current: cfg,
                last_mtime: mtime,
                last_check: Instant::now(),
                missing_logged,
            }),
        })
    }

    /// Returns active configuration, hot-reloading at most once per second if `mtime` changed.
    /// Invalid edits during runtime preserve the last known good config and emit a warning.
    pub fn current(&self, custom_logger: Option<&Logger>) -> FootCaConfig {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if g.last_check.elapsed() < POLL_INTERVAL {
            return g.current;
        }
        g.last_check = Instant::now();

        match std::fs::metadata(&g.path) {
            Ok(meta) => {
                g.missing_logged = false;
                let mtime = meta.modified().ok();
                if mtime == g.last_mtime {
                    return g.current;
                }
                g.last_mtime = mtime;
                match std::fs::read_to_string(&g.path) {
                    Ok(text) => match FootCaConfig::parse_strict(&text) {
                        Ok(next) => {
                            if next != g.current {
                                emit_info(
                                    custom_logger,
                                    &format!(
                                        "Hot-reloaded foot_ca_free.cfg: mode={} scope={}",
                                        next.mode.format_value(),
                                        next.scope.as_str()
                                    ),
                                );
                                g.current = next;
                            }
                        }
                        Err(errs) => {
                            let joined = errs
                                .iter()
                                .map(|e| e.to_string())
                                .collect::<Vec<_>>()
                                .join("; ");
                            emit_warn(
                                custom_logger,
                                &format!(
                                    "Ignored invalid hot-reload of foot_ca_free.cfg ({joined}); keeping mode={} scope={}",
                                    g.current.mode.format_value(),
                                    g.current.scope.as_str()
                                ),
                            );
                        }
                    },
                    Err(e) => {
                        emit_warn(
                            custom_logger,
                            &format!("Failed to read hot-reloaded foot_ca_free.cfg: {e}"),
                        );
                    }
                }
            }
            Err(_) => {
                if !g.missing_logged || g.current.mode != fm27_foot_ca_core::FootCaMode::Off {
                    g.missing_logged = true;
                    g.last_mtime = None;
                    if g.current.mode != fm27_foot_ca_core::FootCaMode::Off {
                        emit_info(
                            custom_logger,
                            "foot_ca_free.cfg removed — switching cleanly to mode=off",
                        );
                        g.current = FootCaConfig::default();
                    }
                }
            }
        }
        g.current
    }
}

fn emit_info(custom_logger: Option<&Logger>, msg: &str) {
    if let Some(l) = custom_logger {
        l.info(msg);
    } else {
        logger::info(msg);
    }
}

fn emit_warn(custom_logger: Option<&Logger>, msg: &str) {
    if let Some(l) = custom_logger {
        l.warn(msg);
    } else {
        logger::warn(msg);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm27_foot_ca_core::{FootCaMode, FootCaScope};

    #[test]
    fn hot_reload_switches_modes_preserves_on_invalid_and_disables_on_delete() {
        let dir = std::env::temp_dir().join(format!(
            "fm27_foot_ca_hot_test_{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let cfg_path = dir.join("foot_ca_free.cfg");
        let log = Logger::new(dir.join("test.log"));

        std::fs::write(&cfg_path, "mode full\nscope global\n").unwrap();
        let hot = HotFootCaConfig::load_initial(cfg_path.clone(), Some(&log)).unwrap();
        assert_eq!(hot.current(Some(&log)).mode, FootCaMode::Full);

        // Force poll interval expiry + touch mtime with mode mild + human_club
        std::thread::sleep(Duration::from_millis(1100));
        std::fs::write(&cfg_path, "mode mild\nscope human_club\n").unwrap();
        let updated = hot.current(Some(&log));
        assert_eq!(updated.mode, FootCaMode::Mild);
        assert_eq!(updated.scope, FootCaScope::HumanClub);

        // Invalid syntax preserves last known good config!
        std::thread::sleep(Duration::from_millis(1100));
        std::fs::write(&cfg_path, "mode bogus_invalid\n").unwrap();
        let preserved = hot.current(Some(&log));
        assert_eq!(preserved.mode, FootCaMode::Mild);
        assert_eq!(preserved.scope, FootCaScope::HumanClub);

        // Deleting file switches cleanly to Off
        std::thread::sleep(Duration::from_millis(1100));
        let _ = std::fs::remove_file(&cfg_path);
        let off = hot.current(Some(&log));
        assert_eq!(off.mode, FootCaMode::Off);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
