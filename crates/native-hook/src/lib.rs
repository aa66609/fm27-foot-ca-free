//! C ABI entry points for `fm27_foot_ca_hook.dll` (loaded by `FM27FootCaFree.dll` BepInEx 6 plugin).

mod hooks;
mod hot_reload;
mod logger;
mod scope;
mod temp_mod_guard;
mod trampoline;
mod win32;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(windows)]
use std::time::{Duration, Instant};

use hot_reload::HotFootCaConfig;

const MAX_UTF8_PATH_LEN: usize = 32_768;
#[cfg(windows)]
const GAME_PLUGIN_WAIT_TIMEOUT_SECS: u64 = 600;
#[cfg(windows)]
const GAME_PLUGIN_WAIT_NOTICE_SECS: u64 = 60;
#[cfg(windows)]
const GAME_PLUGIN_POLL_MS: u64 = 100;

static STARTED: AtomicBool = AtomicBool::new(false);

fn decode_utf8_path(ptr: *const u8, len: usize) -> Option<PathBuf> {
    if ptr.is_null() || len == 0 || len > MAX_UTF8_PATH_LEN {
        return None;
    }
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
    let s = std::str::from_utf8(bytes).ok()?;
    Some(PathBuf::from(s))
}

/// Starts the native hook worker thread.
///
/// Return codes:
/// - `0`: started cleanly
/// - `1`: invalid UTF-8 paths or invalid initial `foot_ca_free.cfg` syntax
/// - `2`: failed to spawn worker thread
/// - `3`: already running
#[unsafe(no_mangle)]
pub extern "C" fn fm27_foot_ca_start(
    cfg_utf8: *const u8,
    cfg_len: usize,
    log_utf8: *const u8,
    log_len: usize,
) -> i32 {
    if STARTED
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return 3;
    }

    let Some(cfg_path) = decode_utf8_path(cfg_utf8, cfg_len) else {
        STARTED.store(false, Ordering::Release);
        return 1;
    };
    let Some(log_path) = decode_utf8_path(log_utf8, log_len) else {
        STARTED.store(false, Ordering::Release);
        return 1;
    };

    logger::init(&log_path);
    logger::info(&format!(
        "FM27 Foot-Free CA v{} native hook starting...",
        env!("CARGO_PKG_VERSION")
    ));

    let hot_cfg = match HotFootCaConfig::load_initial(cfg_path, None) {
        Ok(c) => c,
        Err(e) => {
            logger::error(&format!("Startup aborted due to config error: {e}"));
            STARTED.store(false, Ordering::Release);
            return 1;
        }
    };

    let spawn_res = std::thread::Builder::new()
        .name("fm27-foot-ca-init".to_string())
        .spawn(move || worker_main(hot_cfg));

    if let Err(e) = spawn_res {
        logger::error(&format!("Failed to spawn init worker thread: {e}"));
        STARTED.store(false, Ordering::Release);
        return 2;
    }

    0
}

#[cfg(windows)]
fn worker_main(hot_cfg: HotFootCaConfig) {
    let started = Instant::now();
    let deadline = started + Duration::from_secs(GAME_PLUGIN_WAIT_TIMEOUT_SECS);
    let slow_notice_at = started + Duration::from_secs(GAME_PLUGIN_WAIT_NOTICE_SECS);
    let mut logged_slow_notice = false;
    let mut base = None;

    while Instant::now() < deadline {
        if let Some(b) = win32::find_module_base("game_plugin.dll") {
            base = Some(b);
            break;
        }
        if !logged_slow_notice && Instant::now() >= slow_notice_at {
            logger::info(&format!(
                "Still waiting for game_plugin.dll after {GAME_PLUGIN_WAIT_NOTICE_SECS}s (normal during cold boot or Xbox Live / Game Pass initialization; timeout {GAME_PLUGIN_WAIT_TIMEOUT_SECS}s)..."
            ));
            logged_slow_notice = true;
        }
        std::thread::sleep(Duration::from_millis(GAME_PLUGIN_POLL_MS));
    }

    let Some(module_base) = base else {
        logger::error(&format!(
            "Timed out waiting {GAME_PLUGIN_WAIT_TIMEOUT_SECS}s for game_plugin.dll to load — hooks not installed."
        ));
        STARTED.store(false, Ordering::Release);
        return;
    };

    if let Err(e) = hooks::install_hooks(module_base, hot_cfg) {
        // Stay fail-closed (`CE-8`): never reset `STARTED` after `install_hooks` runs so no retry
        // can execute against a latched `RUNTIME` `OnceLock`.
        logger::error(&format!(
            "Failed to install hooks (staying fail-closed): {e}"
        ));
    }
}

#[cfg(not(windows))]
fn worker_main(_hot_cfg: HotFootCaConfig) {}

/// Diagnostic counter: total RCA solver hook invocations in scope.
#[unsafe(no_mangle)]
pub extern "C" fn fm27_foot_ca_rca_hits() -> u64 {
    hooks::rca_hits()
}

/// Diagnostic counter: total CA-to-attributes allocator wrapper hook invocations in scope.
#[unsafe(no_mangle)]
pub extern "C" fn fm27_foot_ca_alloc_hits() -> u64 {
    hooks::alloc_hits()
}

/// Active mode ABI code (`0=off, 1=observe, 2=mild, 3=full, 101..=120=custom`).
#[unsafe(no_mangle)]
pub extern "C" fn fm27_foot_ca_active_mode() -> u32 {
    hooks::active_mode_code()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_utf8_path_handles_cjk_and_rejects_null_or_oversized() {
        let s = "D:\\遊戲\\FM27\\foot_ca_free.cfg";
        let p = decode_utf8_path(s.as_ptr(), s.len()).expect("valid CJK path");
        assert_eq!(p, PathBuf::from(s));
        assert!(decode_utf8_path(std::ptr::null(), 10).is_none());
        assert!(decode_utf8_path(s.as_ptr(), 0).is_none());
        assert!(decode_utf8_path(s.as_ptr(), MAX_UTF8_PATH_LEN + 1).is_none());
    }
}
