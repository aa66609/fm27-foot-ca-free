//! Hot-reloading `foot_ca_free.cfg` watcher with lock-free atomic fast path (`A2`)
//! and retryable `(mtime, len)` tracking (`M2`).

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::{Instant, SystemTime};

use fm27_foot_ca_core::{FootCaConfig, FootCaMode, FootCaScope};

use crate::logger::{self, Logger};

const POLL_INTERVAL_MS: u64 = 1_000;

type FileSig = (Option<SystemTime>, u64);

#[inline]
fn pack_config(cfg: FootCaConfig) -> u32 {
    let mode_bits: u32 = match cfg.mode {
        FootCaMode::Off => 0,
        FootCaMode::Observe => 1,
        FootCaMode::Mild => 2,
        FootCaMode::Full => 3,
        FootCaMode::Custom(v) => 4 | ((v as u32) << 8),
    };
    let scope_bits: u32 = match cfg.scope {
        FootCaScope::Global => 0,
        FootCaScope::HumanClub => 1 << 16,
    };
    mode_bits | scope_bits
}

#[inline]
fn unpack_config(bits: u32) -> FootCaConfig {
    let mode = match bits & 0xFF {
        0 => FootCaMode::Off,
        1 => FootCaMode::Observe,
        2 => FootCaMode::Mild,
        3 => FootCaMode::Full,
        4 => {
            let v = ((bits >> 8) & 0xFF) as u8;
            FootCaMode::Custom(v.clamp(1, 20))
        }
        _ => FootCaMode::Off,
    };
    let scope = if ((bits >> 16) & 1) != 0 {
        FootCaScope::HumanClub
    } else {
        FootCaScope::Global
    };
    FootCaConfig { mode, scope }
}

struct Inner {
    path: PathBuf,
    current: FootCaConfig,
    last_sig: Option<FileSig>,
    missing_logged: bool,
}

pub struct HotFootCaConfig {
    cached_cfg: AtomicU32,
    epoch: Instant,
    next_check_ms: AtomicU64,
    inner: Mutex<Inner>,
}

impl HotFootCaConfig {
    /// Initial strict load: missing file yields `Off` safely; syntax error fails startup
    /// (preventing silent misconfiguration).
    pub fn load_initial(path: PathBuf, custom_logger: Option<&Logger>) -> Result<Self, String> {
        let (cfg, sig, missing_logged) = match std::fs::metadata(&path) {
            Ok(meta) => {
                let text = std::fs::read_to_string(&path)
                    .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
                let parsed = FootCaConfig::parse_strict(&text).map_err(|errs| {
                    errs.iter()
                        .map(|e| e.to_string())
                        .collect::<Vec<_>>()
                        .join("; ")
                })?;
                (parsed, Some((meta.modified().ok(), meta.len())), false)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                emit_info(
                    custom_logger,
                    &format!(
                        "foot_ca_free.cfg not found at {} — starting in mode=off",
                        path.display()
                    ),
                );
                (FootCaConfig::default(), None, true)
            }
            Err(e) => {
                return Err(format!("failed to stat {}: {e}", path.display()));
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
            cached_cfg: AtomicU32::new(pack_config(cfg)),
            epoch: Instant::now(),
            next_check_ms: AtomicU64::new(POLL_INTERVAL_MS),
            inner: Mutex::new(Inner {
                path,
                current: cfg,
                last_sig: sig,
                missing_logged,
            }),
        })
    }

    /// Returns active configuration on a lock-free atomic fast path (`A2`), checking `(mtime, len)`
    /// at most once per second without blocking sibling game threads if disk I/O is in flight.
    ///
    /// Transient `read_to_string` errors (e.g. Windows `ERROR_SHARING_VIOLATION` while an editor
    /// saves the file) do NOT advance `last_sig`, so the next 1-second poll retries cleanly (`M2`).
    pub fn current(&self, custom_logger: Option<&Logger>) -> FootCaConfig {
        let now_ms = self.epoch.elapsed().as_millis() as u64;
        if now_ms < self.next_check_ms.load(Ordering::Relaxed) {
            return unpack_config(self.cached_cfg.load(Ordering::Acquire));
        }

        let Ok(mut g) = self.inner.try_lock() else {
            return unpack_config(self.cached_cfg.load(Ordering::Acquire));
        };

        // Re-check after winning try_lock in case another thread just refreshed.
        if now_ms < self.next_check_ms.load(Ordering::Relaxed) {
            return g.current;
        }
        self.next_check_ms
            .store(now_ms.saturating_add(POLL_INTERVAL_MS), Ordering::Relaxed);

        match std::fs::metadata(&g.path) {
            Ok(meta) => {
                g.missing_logged = false;
                let sig: FileSig = (meta.modified().ok(), meta.len());
                if g.last_sig == Some(sig) {
                    return g.current;
                }
                match std::fs::read_to_string(&g.path) {
                    Ok(text) => {
                        // Commit signature ONLY after read succeeds (retries transient SHARING_VIOLATION).
                        g.last_sig = Some(sig);
                        match FootCaConfig::parse_strict(&text) {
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
                                    self.cached_cfg
                                        .store(pack_config(next), Ordering::Release);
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
                        }
                    }
                    Err(e) => {
                        emit_warn(
                            custom_logger,
                            &format!("Failed to read hot-reloaded foot_ca_free.cfg (will retry): {e}"),
                        );
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if !g.missing_logged || g.current.mode != FootCaMode::Off {
                    g.missing_logged = true;
                    g.last_sig = None;
                    if g.current.mode != FootCaMode::Off {
                        emit_info(
                            custom_logger,
                            "foot_ca_free.cfg removed — switching cleanly to mode=off",
                        );
                        g.current = FootCaConfig::default();
                        self.cached_cfg
                            .store(pack_config(g.current), Ordering::Release);
                    }
                }
            }
            Err(e) => {
                emit_warn(
                    custom_logger,
                    &format!("Transient metadata error on foot_ca_free.cfg (will retry): {e}"),
                );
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
    use std::time::Duration;

    #[test]
    fn pack_unpack_roundtrips_all_modes_and_scopes() {
        let modes = [
            FootCaMode::Off,
            FootCaMode::Observe,
            FootCaMode::Mild,
            FootCaMode::Full,
            FootCaMode::Custom(1),
            FootCaMode::Custom(7),
            FootCaMode::Custom(20),
        ];
        let scopes = [FootCaScope::Global, FootCaScope::HumanClub];
        for m in modes {
            for s in scopes {
                let cfg = FootCaConfig { mode: m, scope: s };
                assert_eq!(unpack_config(pack_config(cfg)), cfg);
            }
        }
    }

    #[test]
    fn hot_reload_switches_modes_retries_read_failure_and_disables_on_delete() {
        let dir = std::env::temp_dir().join(format!(
            "fm27_foot_ca_hot_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        let cfg_path = dir.join("foot_ca_free.cfg");
        let log = Logger::new(dir.join("test.log"));

        std::fs::write(&cfg_path, "mode full\nscope global\n").unwrap();
        let hot = HotFootCaConfig::load_initial(cfg_path.clone(), Some(&log)).unwrap();
        assert_eq!(hot.current(Some(&log)).mode, FootCaMode::Full);

        // Force poll interval expiry + update to mode mild + human_club
        std::thread::sleep(Duration::from_millis(1100));
        std::fs::write(&cfg_path, "mode mild\nscope human_club\n").unwrap();
        let updated = hot.current(Some(&log));
        assert_eq!(updated.mode, FootCaMode::Mild);
        assert_eq!(updated.scope, FootCaScope::HumanClub);

        // Simulate transient read failure (e.g. Windows SHARING_VIOLATION) by holding exclusive lock
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            std::thread::sleep(Duration::from_millis(1100));
            std::fs::write(&cfg_path, "mode custom 6\nscope global\n").unwrap();
            {
                // share_mode(0) blocks read_to_string while fs::metadata still succeeds!
                let _locked = std::fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .share_mode(0)
                    .open(&cfg_path)
                    .unwrap();
                let still_old = hot.current(Some(&log));
                assert_eq!(still_old.mode, FootCaMode::Mild);
            }
            // Lock released WITHOUT modifying file again — next poll MUST retry and pick up custom 6!
            std::thread::sleep(Duration::from_millis(1100));
            let recovered = hot.current(Some(&log));
            assert_eq!(recovered.mode, FootCaMode::Custom(6));
            assert_eq!(recovered.scope, FootCaScope::Global);
        }

        // Invalid syntax preserves last known good config!
        std::thread::sleep(Duration::from_millis(1100));
        std::fs::write(&cfg_path, "mode bogus_invalid\n").unwrap();
        let preserved = hot.current(Some(&log));
        let expected_mode = if cfg!(windows) {
            FootCaMode::Custom(6)
        } else {
            FootCaMode::Mild
        };
        assert_eq!(preserved.mode, expected_mode);

        // Deleting file switches cleanly to Off
        std::thread::sleep(Duration::from_millis(1100));
        let _ = std::fs::remove_file(&cfg_path);
        let off = hot.current(Some(&log));
        assert_eq!(off.mode, FootCaMode::Off);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
