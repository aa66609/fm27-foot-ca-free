//! Zero-thread hot-reloading `foot_ca_free.cfg` watcher with lock-free `AtomicU32` + `TLS_64`
//! counter-stride fast path (`A2`, 0 OS threads), FNV-1a content-hash change detection up to
//! 64 KiB (`CE-4`, `F-04`), retryable read failures (`M2`), `ErrorKind`-aware warning deduplication
//! (`F-11`), and `PoisonError` recovery (`CE-11`).

use std::cell::Cell;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, TryLockError};
use std::time::{Instant, SystemTime};

use fm27_foot_ca_core::policy::fnv1a_64;
use fm27_foot_ca_core::{
    DEFAULT_CONFIG_FILENAME, FootCaConfig, FootCaMode, format_parse_errors, pack_config,
    unpack_config,
};

use crate::logger::{self, Logger};

/// Minimum disk poll cadence in milliseconds.
pub const CONFIG_POLL_INTERVAL_MS: u64 = 1_000;

/// Files at or below 64 KiB are content-hashed with `fnv1a_64` to defeat same-second
/// equal-length overwrites (`CE-4`, `F-04`).
pub const MAX_HASHED_CONFIG_BYTES: u64 = 65_536;

/// Per-thread call-stride mask (`64` calls per `Instant::elapsed()` check; zero cross-core writes).
const POLL_STRIDE_MASK: u8 = 63;

thread_local! {
    static POLL_STRIDE: Cell<u8> = const { Cell::new(0) };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileSig {
    mtime: Option<SystemTime>,
    len: u64,
    content_hash: Option<u64>,
}

struct WatcherState {
    path: PathBuf,
    current: FootCaConfig,
    last_sig: Option<FileSig>,
    missing_logged: bool,
    last_io_err_kind: Option<ErrorKind>,
}

/// Zero-thread lock-free hot-reloading configuration handle.
pub struct HotFootCaConfig {
    packed: AtomicU32,
    epoch: Instant,
    next_check_ms: AtomicU64,
    state: Mutex<WatcherState>,
}

impl HotFootCaConfig {
    /// Strict initial load: missing file starts safely in `mode = off`; syntax or I/O error
    /// fails startup cleanly so misconfiguration is never silently ignored.
    pub fn load_initial(path: PathBuf, custom_logger: Option<&Logger>) -> Result<Self, String> {
        let (cfg, sig, missing_logged) = match std::fs::metadata(&path) {
            Ok(meta) => {
                let bytes = std::fs::read(&path)
                    .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
                let text = std::str::from_utf8(&bytes)
                    .map_err(|e| format!("invalid UTF-8 in {}: {e}", path.display()))?;
                let parsed =
                    FootCaConfig::parse_strict(text).map_err(|errs| format_parse_errors(&errs))?;
                let len = bytes.len() as u64;
                let content_hash = (len <= MAX_HASHED_CONFIG_BYTES).then(|| fnv1a_64(&bytes));
                (
                    parsed,
                    Some(FileSig {
                        mtime: meta.modified().ok(),
                        len,
                        content_hash,
                    }),
                    false,
                )
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {
                emit(
                    custom_logger,
                    false,
                    &format!(
                        "{DEFAULT_CONFIG_FILENAME} not found at {} — starting in mode=off",
                        path.display()
                    ),
                );
                (FootCaConfig::default(), None, true)
            }
            Err(e) => return Err(format!("failed to stat {}: {e}", path.display())),
        };

        emit(
            custom_logger,
            false,
            &format!(
                "Loaded {DEFAULT_CONFIG_FILENAME}: mode={} scope={}",
                cfg.mode, cfg.scope
            ),
        );
        Ok(Self {
            packed: AtomicU32::new(pack_config(cfg)),
            epoch: Instant::now(),
            next_check_ms: AtomicU64::new(CONFIG_POLL_INTERVAL_MS),
            state: Mutex::new(WatcherState {
                path,
                current: cfg,
                last_sig: sig,
                missing_logged,
                last_io_err_kind: None,
            }),
        })
    }

    /// Returns active configuration on a lock-free atomic + `TLS_64` counter-stride fast path (`A2`),
    /// amortizing `Instant::elapsed()` (`QPC`) to 1/64 calls (zero OS threads, zero cross-core writes).
    #[inline]
    pub fn current(&self, custom_logger: Option<&Logger>) -> FootCaConfig {
        let step = POLL_STRIDE.with(|c| {
            let cur = c.get();
            c.set(cur.wrapping_add(1));
            cur
        });
        if (step & POLL_STRIDE_MASK) != 0 {
            return unpack_config(self.packed.load(Ordering::Acquire));
        }
        let now_ms = self.epoch.elapsed().as_millis() as u64;
        if now_ms < self.next_check_ms.load(Ordering::Relaxed) {
            return unpack_config(self.packed.load(Ordering::Acquire));
        }
        self.poll_if_due(now_ms, custom_logger)
    }

    /// Lock-free C ABI mode code derived directly from the packed atomic configuration.
    #[inline]
    pub fn active_abi_code(&self) -> u32 {
        unpack_config(self.packed.load(Ordering::Acquire))
            .mode
            .abi_code()
    }

    /// Performs one synchronous disk poll and atomically publishes any valid change (`M2`, `CE-4`, `CE-11`).
    #[cfg_attr(not(all(windows, target_arch = "x86_64")), allow(dead_code))]
    pub fn poll_now(&self, custom_logger: Option<&Logger>) -> FootCaConfig {
        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let now_ms = self.epoch.elapsed().as_millis() as u64;
        self.next_check_ms.store(
            now_ms.saturating_add(CONFIG_POLL_INTERVAL_MS),
            Ordering::Relaxed,
        );
        poll_locked(&mut g, &self.packed, custom_logger);
        g.current
    }

    #[cold]
    fn poll_if_due(&self, now_ms: u64, custom_logger: Option<&Logger>) -> FootCaConfig {
        let mut g = match self.state.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::Poisoned(e)) => e.into_inner(),
            Err(TryLockError::WouldBlock) => {
                return unpack_config(self.packed.load(Ordering::Acquire));
            }
        };
        if now_ms < self.next_check_ms.load(Ordering::Relaxed) {
            return g.current;
        }
        self.next_check_ms.store(
            now_ms.saturating_add(CONFIG_POLL_INTERVAL_MS),
            Ordering::Relaxed,
        );
        poll_locked(&mut g, &self.packed, custom_logger);
        g.current
    }
}

fn poll_locked(g: &mut WatcherState, packed: &AtomicU32, custom_logger: Option<&Logger>) {
    match std::fs::metadata(&g.path) {
        Ok(meta) => {
            g.missing_logged = false;
            poll_existing_file(g, packed, &meta, custom_logger);
        }
        Err(e) if e.kind() == ErrorKind::NotFound => {
            g.last_io_err_kind = None;
            if !g.missing_logged || g.current.mode != FootCaMode::Off {
                g.missing_logged = true;
                g.last_sig = None;
                if g.current.mode != FootCaMode::Off {
                    emit(
                        custom_logger,
                        false,
                        &format!(
                            "{DEFAULT_CONFIG_FILENAME} removed — switching cleanly to mode=off"
                        ),
                    );
                    g.current = FootCaConfig::default();
                    packed.store(pack_config(g.current), Ordering::Release);
                }
            }
        }
        Err(e) => {
            let kind = e.kind();
            if g.last_io_err_kind != Some(kind) {
                g.last_io_err_kind = Some(kind);
                emit(
                    custom_logger,
                    true,
                    &format!(
                        "Transient metadata error on {DEFAULT_CONFIG_FILENAME} (will retry): {e}"
                    ),
                );
            }
        }
    }
}

fn poll_existing_file(
    g: &mut WatcherState,
    packed: &AtomicU32,
    meta: &std::fs::Metadata,
    custom_logger: Option<&Logger>,
) {
    let (mtime, meta_len) = (meta.modified().ok(), meta.len());
    let hash_small = meta_len <= MAX_HASHED_CONFIG_BYTES;
    if !hash_small
        && g.last_sig
            == Some(FileSig {
                mtime,
                len: meta_len,
                content_hash: None,
            })
    {
        g.last_io_err_kind = None;
        return;
    }

    let bytes = match std::fs::read(&g.path) {
        Ok(b) => {
            g.last_io_err_kind = None;
            b
        }
        Err(e) => {
            let kind = e.kind();
            if g.last_io_err_kind != Some(kind) {
                g.last_io_err_kind = Some(kind);
                emit(
                    custom_logger,
                    true,
                    &format!(
                        "Failed to read hot-reloaded {DEFAULT_CONFIG_FILENAME} (will retry): {e}"
                    ),
                );
            }
            return;
        }
    };
    let len = bytes.len() as u64;
    let hash = (len <= MAX_HASHED_CONFIG_BYTES).then(|| fnv1a_64(&bytes));
    let next_sig = FileSig {
        mtime,
        len,
        content_hash: hash,
    };
    if let Some(h) = hash
        && g.last_sig
            .is_some_and(|p| p.content_hash == Some(h) && p.len == len)
    {
        g.last_sig = Some(next_sig);
        return;
    }

    // Commit signature ONLY after read succeeds (`M2`: transient sharing violations retry cleanly).
    g.last_sig = Some(next_sig);
    apply_config_bytes(g, packed, &bytes, custom_logger);
}

fn apply_config_bytes(
    g: &mut WatcherState,
    packed: &AtomicU32,
    bytes: &[u8],
    custom_logger: Option<&Logger>,
) {
    let text = match std::str::from_utf8(bytes) {
        Ok(s) => s,
        Err(e) => {
            emit(
                custom_logger,
                true,
                &format!(
                    "Ignored non-UTF-8 hot-reload of {DEFAULT_CONFIG_FILENAME} ({e}); keeping mode={} scope={}",
                    g.current.mode, g.current.scope
                ),
            );
            return;
        }
    };
    match FootCaConfig::parse_strict(text) {
        Ok(next) if next != g.current => {
            emit(
                custom_logger,
                false,
                &format!(
                    "Hot-reloaded {DEFAULT_CONFIG_FILENAME}: mode={} scope={}",
                    next.mode, next.scope
                ),
            );
            g.current = next;
            packed.store(pack_config(next), Ordering::Release);
        }
        Ok(_) => {}
        Err(errs) => emit(
            custom_logger,
            true,
            &format!(
                "Ignored invalid hot-reload of {DEFAULT_CONFIG_FILENAME} ({}); keeping mode={} scope={}",
                format_parse_errors(&errs),
                g.current.mode,
                g.current.scope
            ),
        ),
    }
}

fn emit(custom_logger: Option<&Logger>, warn: bool, msg: &str) {
    match (custom_logger, warn) {
        (Some(l), false) => l.info(msg),
        (Some(l), true) => l.warn(msg),
        (None, false) => logger::info(msg),
        (None, true) => logger::warn(msg),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm27_foot_ca_core::{FootCaScope, WeakFootCap};

    fn make_temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "fm27_foot_ca_hot_test_{tag}_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn hot_reload_switches_modes_catches_ce4_f04_overwrites_retries_m2_and_deletes() {
        let dir = make_temp_dir("ce4_m2_f04");
        let cfg_path = dir.join(DEFAULT_CONFIG_FILENAME);
        let log = Logger::new(dir.join("test.log"));

        let full_23 = "mode full\nscope global\n";
        let mild_23 = "mode mild\nscope global\n";
        assert_eq!(full_23.len(), 23);
        assert_eq!(mild_23.len(), 23);

        std::fs::write(&cfg_path, full_23).unwrap();
        let hot = HotFootCaConfig::load_initial(cfg_path.clone(), Some(&log)).unwrap();
        assert_eq!(hot.current(Some(&log)).mode, FootCaMode::Full);
        assert_eq!(hot.active_abi_code(), 3);

        // CE-4: same-second equal-length 23B overwrite MUST reload!
        std::fs::write(&cfg_path, mild_23).unwrap();
        let updated = hot.poll_now(Some(&log));
        assert_eq!(updated.mode, FootCaMode::Mild);
        assert_eq!(updated.scope, FootCaScope::Global);
        assert_eq!(hot.active_abi_code(), 2);

        // F-04: >4096 B (5 KiB) same-second equal-length overwrite MUST ALSO reload!
        let pad = format!("# {}\n", "x".repeat(5_000));
        let large_full = format!("{pad}{full_23}");
        let large_mild = format!("{pad}{mild_23}");
        assert_eq!(large_full.len(), large_mild.len());
        assert!(large_full.len() > 4_096 && (large_full.len() as u64) <= MAX_HASHED_CONFIG_BYTES);

        std::fs::write(&cfg_path, &large_full).unwrap();
        assert_eq!(hot.poll_now(Some(&log)).mode, FootCaMode::Full);
        std::fs::write(&cfg_path, &large_mild).unwrap();
        assert_eq!(hot.poll_now(Some(&log)).mode, FootCaMode::Mild);

        std::fs::write(&cfg_path, "mode custom 6\nscope human_club\n").unwrap();
        let scoped = hot.poll_now(Some(&log));
        assert_eq!(
            scoped.mode,
            FootCaMode::Custom(WeakFootCap::new(6).unwrap())
        );
        assert_eq!(scoped.scope, FootCaScope::HumanClub);
        assert_eq!(hot.active_abi_code(), 106);

        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            std::fs::write(&cfg_path, "mode custom 9\nscope global\n").unwrap();
            {
                let _locked = std::fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .share_mode(0)
                    .open(&cfg_path)
                    .unwrap();
                assert_eq!(
                    hot.poll_now(Some(&log)).mode,
                    FootCaMode::Custom(WeakFootCap::new(6).unwrap())
                );
            }
            let recovered = hot.poll_now(Some(&log));
            assert_eq!(
                recovered.mode,
                FootCaMode::Custom(WeakFootCap::new(9).unwrap())
            );
            assert_eq!(recovered.scope, FootCaScope::Global);
            assert_eq!(hot.active_abi_code(), 109);
        }

        std::fs::write(&cfg_path, "mode bogus_invalid\n").unwrap();
        let expected_cap = if cfg!(windows) { 9 } else { 6 };
        assert_eq!(
            hot.poll_now(Some(&log)).mode,
            FootCaMode::Custom(WeakFootCap::new(expected_cap).unwrap())
        );

        let _ = std::fs::remove_file(&cfg_path);
        assert_eq!(hot.poll_now(Some(&log)).mode, FootCaMode::Off);
        assert_eq!(hot.active_abi_code(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hot_reload_recovers_cleanly_from_poisoned_mutex_ce11() {
        let dir = make_temp_dir("ce11");
        let cfg_path = dir.join(DEFAULT_CONFIG_FILENAME);
        let log = Logger::new(dir.join("test.log"));
        std::fs::write(&cfg_path, "mode full\nscope global\n").unwrap();
        let hot = HotFootCaConfig::load_initial(cfg_path.clone(), Some(&log)).unwrap();

        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = hot.state.lock().unwrap();
            panic!("intentional poison");
        }));
        assert!(hot.state.is_poisoned());

        std::fs::write(&cfg_path, "mode observe\nscope human_club\n").unwrap();
        let recovered = hot.poll_now(Some(&log));
        assert_eq!(recovered.mode, FootCaMode::Observe);
        assert_eq!(recovered.scope, FootCaScope::HumanClub);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hot_reload_deduplicates_same_err_kind_but_never_swallows_distinct_error_f11() {
        let dir = make_temp_dir("f11");
        let cfg_path = dir.join(DEFAULT_CONFIG_FILENAME);
        let log_path = dir.join("dedup.log");
        let log = Logger::new(log_path.clone());

        std::fs::write(&cfg_path, "mode full\nscope global\n").unwrap();
        let hot = HotFootCaConfig::load_initial(cfg_path.clone(), Some(&log)).unwrap();

        // Replace config file with a directory so `std::fs::read` fails cleanly.
        std::fs::remove_file(&cfg_path).unwrap();
        std::fs::create_dir(&cfg_path).unwrap();

        for _ in 0..4 {
            assert_eq!(hot.poll_now(Some(&log)).mode, FootCaMode::Full);
        }
        let warn_first = std::fs::read_to_string(&log_path)
            .unwrap()
            .lines()
            .filter(|l| l.contains("[WARN]"))
            .count();
        assert_eq!(warn_first, 1);

        // F-11: Simulate a different sequential ErrorKind without recovering first -> MUST emit a fresh WARN!
        {
            let mut g = hot.state.lock().unwrap();
            g.last_io_err_kind = Some(ErrorKind::Interrupted);
        }
        assert_eq!(hot.poll_now(Some(&log)).mode, FootCaMode::Full);
        let warn_distinct = std::fs::read_to_string(&log_path)
            .unwrap()
            .lines()
            .filter(|l| l.contains("[WARN]"))
            .count();
        assert_eq!(warn_distinct, 2);

        // Recover with a valid file -> reloads and clears `last_io_err_kind`.
        std::fs::remove_dir(&cfg_path).unwrap();
        std::fs::write(&cfg_path, "mode mild\nscope global\n").unwrap();
        assert_eq!(hot.poll_now(Some(&log)).mode, FootCaMode::Mild);

        // Subsequent I/O error emits one fresh WARN and deduplicates repeats.
        std::fs::remove_file(&cfg_path).unwrap();
        std::fs::create_dir(&cfg_path).unwrap();
        for _ in 0..3 {
            assert_eq!(hot.poll_now(Some(&log)).mode, FootCaMode::Mild);
        }
        let warn_after_recovery = std::fs::read_to_string(&log_path)
            .unwrap()
            .lines()
            .filter(|l| l.contains("[WARN]"))
            .count();
        assert_eq!(warn_after_recovery, 3);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tls_64_stride_reloads_within_64_calls_after_poll_interval_expires() {
        let dir = make_temp_dir("tls64");
        let cfg_path = dir.join(DEFAULT_CONFIG_FILENAME);
        let log = Logger::new(dir.join("stride.log"));

        std::fs::write(&cfg_path, "mode full\nscope global\n").unwrap();
        let hot = HotFootCaConfig::load_initial(cfg_path.clone(), Some(&log)).unwrap();
        assert_eq!(hot.current(Some(&log)).mode, FootCaMode::Full);

        // Expire poll interval and update config on disk; within 64 calls `current()` MUST reload!
        std::fs::write(&cfg_path, "mode mild\nscope human_club\n").unwrap();
        hot.next_check_ms.store(0, Ordering::Relaxed);
        let mut reloaded = false;
        for _ in 0..64 {
            let c = hot.current(Some(&log));
            if c.mode == FootCaMode::Mild && c.scope == FootCaScope::HumanClub {
                reloaded = true;
                break;
            }
        }
        assert!(reloaded, "TLS_64 stride must poll within 64 calls");
        assert_eq!(hot.active_abi_code(), 2);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
