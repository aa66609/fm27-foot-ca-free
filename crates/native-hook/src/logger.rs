//! Thread-safe UTF-8 file logger (`FM27FootCaFree.log`) with `PoisonError` recovery (`CE-11`).

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

pub struct Logger {
    path: PathBuf,
    lock: Mutex<()>,
}

static GLOBAL_LOGGER: OnceLock<Logger> = OnceLock::new();

impl Logger {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            lock: Mutex::new(()),
        }
    }

    pub fn write(&self, level: &str, msg: &str) {
        let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(parent) = self.path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(mut f) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
        {
            let ts = utc_timestamp();
            let _ = writeln!(f, "[{ts}] [{level}] {msg}");
        }
    }

    pub fn info(&self, msg: &str) {
        self.write("INFO", msg);
    }

    pub fn warn(&self, msg: &str) {
        self.write("WARN", msg);
    }

    pub fn error(&self, msg: &str) {
        self.write("ERROR", msg);
    }
}

pub fn init(path: &Path) {
    let _ = GLOBAL_LOGGER.set(Logger::new(path.to_path_buf()));
}

pub fn info(msg: &str) {
    if let Some(l) = GLOBAL_LOGGER.get() {
        l.info(msg);
    }
}

pub fn warn(msg: &str) {
    if let Some(l) = GLOBAL_LOGGER.get() {
        l.warn(msg);
    }
}

pub fn error(msg: &str) {
    if let Some(l) = GLOBAL_LOGGER.get() {
        l.error(msg);
    }
}

fn utc_timestamp() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let h = rem / 3600;
    let m = (rem % 3600) / 60;
    let s = rem % 60;
    let (y, mo, d) = civil_from_days(days);
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{m:02}:{s:02}Z")
}

/// Howard Hinnant's civil-from-days algorithm (UTC, zero external deps).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    (y + i64::from(m <= 2), m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_from_days_matches_known_utc_dates_and_leap_years() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(10_957), (2000, 1, 1));
        assert_eq!(civil_from_days(11_016), (2000, 2, 29));
        assert_eq!(civil_from_days(19_782), (2024, 2, 29));
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
    }

    #[test]
    fn logger_recovers_from_poisoned_mutex_ce11() {
        let dir =
            std::env::temp_dir().join(format!("fm27_foot_ca_logger_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let log_path = dir.join("poison.log");
        let log = Logger::new(log_path.clone());

        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _g = log.lock.lock().unwrap();
            panic!("intentional logger poison");
        }));
        assert!(log.lock.is_poisoned());

        log.info("recovered after poison");
        let text = std::fs::read_to_string(&log_path).expect("log written");
        assert!(text.contains("[INFO] recovered after poison"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
