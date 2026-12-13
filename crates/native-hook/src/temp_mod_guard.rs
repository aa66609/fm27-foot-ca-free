//! Safe `Vec`-backed RAII guard for FM27's `player + 0x1B8` (`std::vector<u16>*`)
//! temporary attribute modifier table (`A3`, `CE-5`, `CE-7`, `F-01`).
//!
//! Fails closed with ZERO mutations whenever `byte_len` is odd, exceeds [`TEMP_MOD_MAX_BYTES`]
//! (`256`, logging a warn-once), or is not writable (`F-01` fix; 100% `HEAD` parity).

use std::sync::atomic::{AtomicBool, Ordering};

use fm27_foot_ca_core::math::BPD_SIZE;
use fm27_foot_ca_core::policy::{
    TEMP_MOD_MAX_BYTES, TEMP_MOD_MAX_ENTRIES, decode_temp_mod_entry, is_foot_temp_mod_slot,
    strip_non_foot_temp_mods_in_bpd, temp_mod_entry_count,
};

use crate::logger;
use crate::win32::{self, MIN_VALID_USER_ADDR};

/// Offset of `std::vector<u16>*` temporary attribute modifiers inside `ACTUAL_PLAYER`.
pub const ACTUAL_PLAYER_TEMP_MODS_OFFSET: usize = 0x1B8;

static OVERFLOW_WARNED: AtomicBool = AtomicBool::new(false);

/// Safe owned snapshot of `player + 0x1B8` entries captured between dual-shadow trials.
pub struct TempModSnapshot(Vec<u16>);

impl TempModSnapshot {
    #[inline]
    pub fn as_slice(&self) -> &[u16] {
        &self.0
    }
}

/// Safe RAII guard isolating `#39/#40` foot temp modifiers (zero `MaybeUninit` `unsafe`).
pub struct TempModFootGuard {
    data_ptr: *mut u16,
    entry_count: usize,
    saved_foot_entries: Vec<(usize, u16)>,
    full_snapshot: Option<Vec<u16>>,
}

impl TempModFootGuard {
    #[inline]
    unsafe fn read_current_vec(&self) -> Vec<u16> {
        let mut out = Vec::with_capacity(self.entry_count);
        for i in 0..self.entry_count {
            out.push(unsafe { std::ptr::read_unaligned(self.data_ptr.add(i)) });
        }
        out
    }

    /// Acquires the guard for `player_ptr`. Fails closed with ZERO mutations on odd `byte_len`,
    /// `byte_len > TEMP_MOD_MAX_BYTES` (`256`, emitting a warn-once), or unwritable spans (`F-01`).
    pub unsafe fn acquire(player_ptr: *mut u8, snapshot_all: bool) -> Self {
        let mut guard = Self {
            data_ptr: std::ptr::null_mut(),
            entry_count: 0,
            saved_foot_entries: Vec::new(),
            full_snapshot: None,
        };
        let Some((ptr, count)) = resolve_writable_temp_mod_span(player_ptr as usize) else {
            return guard;
        };
        guard.data_ptr = ptr;
        guard.entry_count = count;

        let mut full = snapshot_all.then(|| Vec::with_capacity(count));
        for i in 0..count {
            let raw = unsafe { std::ptr::read_unaligned(ptr.add(i)) };
            if let Some(ref mut snap) = full {
                snap.push(raw);
            }
            let decoded = decode_temp_mod_entry(raw);
            if is_foot_temp_mod_slot(decoded.slot) && decoded.delta != 0 {
                guard.saved_foot_entries.push((i, raw));
                unsafe { std::ptr::write_unaligned(ptr.add(i), u16::from(decoded.slot)) };
            }
        }
        guard.full_snapshot = full;
        guard
    }

    /// Subtracts active non-foot temp modifiers from `bpd` using core policy (`A3`).
    pub unsafe fn strip_current_non_foot_mods(&self, bpd: &mut [u8; BPD_SIZE]) {
        if !self.data_ptr.is_null() && self.entry_count > 0 {
            let snap = unsafe { self.read_current_vec() };
            strip_non_foot_temp_mods_in_bpd(bpd, &snap);
        }
    }

    /// Restores full vector state before dual-shadow trial 2, re-zeroing guarded foot deltas.
    pub unsafe fn restore_for_retry(&self) {
        if self.data_ptr.is_null() {
            return;
        }
        if let Some(ref full) = self.full_snapshot {
            for (i, &val) in full.iter().enumerate() {
                unsafe { std::ptr::write_unaligned(self.data_ptr.add(i), val) };
            }
            for &(idx, orig) in &self.saved_foot_entries {
                unsafe { std::ptr::write_unaligned(self.data_ptr.add(idx), orig & 0xFF) };
            }
        }
    }

    /// Captures current vector state after trial 1 so it can be restored if trial 1 wins.
    pub unsafe fn capture_current(&self) -> Option<TempModSnapshot> {
        (!self.data_ptr.is_null() && self.full_snapshot.is_some())
            .then(|| TempModSnapshot(unsafe { self.read_current_vec() }))
    }

    /// Writes a previously captured [`TempModSnapshot`] back into `player + 0x1B8`.
    pub unsafe fn write_all(&self, snapshot: &TempModSnapshot) {
        if self.data_ptr.is_null() {
            return;
        }
        for (i, &v) in snapshot.as_slice().iter().enumerate() {
            unsafe { std::ptr::write_unaligned(self.data_ptr.add(i), v) };
        }
    }
}

impl Drop for TempModFootGuard {
    fn drop(&mut self) {
        if !self.data_ptr.is_null() {
            for &(idx, orig) in &self.saved_foot_entries {
                unsafe { std::ptr::write_unaligned(self.data_ptr.add(idx), orig) };
            }
        }
    }
}

fn resolve_writable_temp_mod_span(player_addr: usize) -> Option<(*mut u16, usize)> {
    let vec_ptr_addr = player_addr.checked_add(ACTUAL_PLAYER_TEMP_MODS_OFFSET)?;
    if !win32::is_range_readable(vec_ptr_addr, std::mem::size_of::<usize>()) {
        return None;
    }
    let vec_hdr = unsafe { std::ptr::read_unaligned(vec_ptr_addr as *const usize) };
    if vec_hdr < MIN_VALID_USER_ADDR || !win32::is_range_readable(vec_hdr, 16) {
        return None;
    }
    let begin = unsafe { std::ptr::read_unaligned(vec_hdr as *const usize) };
    let end = unsafe { std::ptr::read_unaligned(vec_hdr.checked_add(8)? as *const usize) };
    if begin < MIN_VALID_USER_ADDR || end <= begin {
        return None;
    }
    let byte_len = end - begin;
    let count = match temp_mod_entry_count(byte_len) {
        Some(0) => return None,
        Some(n) => n,
        None => {
            if (byte_len & 1) == 0
                && byte_len > TEMP_MOD_MAX_BYTES
                && !OVERFLOW_WARNED.swap(true, Ordering::Relaxed)
            {
                logger::warn(&format!(
                    "player +0x1B8 temp-modifier vector has {} entries (>{TEMP_MOD_MAX_ENTRIES}); failing closed with 0 mutations",
                    byte_len / 2
                ));
            }
            return None;
        }
    };
    win32::is_range_writable(begin, byte_len).then_some((begin as *mut u16, count))
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm27_foot_ca_core::math::{ATTR_IDX_LEFT_FOOT, ATTR_IDX_RIGHT_FOOT, BPD_ATTRS_OFFSET};
    use fm27_foot_ca_core::policy::encode_temp_mod_entry;

    #[test]
    fn temp_mod_foot_guard_isolates_feet_strips_non_foot_and_restores_on_drop() {
        let mut entries: [u16; 4] = [
            encode_temp_mod_entry(16, 10),
            encode_temp_mod_entry(17, -4),
            encode_temp_mod_entry(ATTR_IDX_LEFT_FOOT as u8, 4),
            encode_temp_mod_entry(ATTR_IDX_RIGHT_FOOT as u8, -2),
        ];
        let hdr: [usize; 2] = [
            entries.as_mut_ptr() as usize,
            entries.as_mut_ptr() as usize + std::mem::size_of_val(&entries),
        ];
        let mut player = vec![0u8; 0x300];
        player[ACTUAL_PLAYER_TEMP_MODS_OFFSET..ACTUAL_PLAYER_TEMP_MODS_OFFSET + 8]
            .copy_from_slice(&(hdr.as_ptr() as usize).to_ne_bytes());

        {
            let guard = unsafe { TempModFootGuard::acquire(player.as_mut_ptr(), true) };
            assert_eq!(entries[0], encode_temp_mod_entry(16, 10));
            assert_eq!(entries[2], ATTR_IDX_LEFT_FOOT as u16);
            assert_eq!(entries[3], ATTR_IDX_RIGHT_FOOT as u16);

            let mut probe = [50u8; BPD_SIZE];
            probe[BPD_ATTRS_OFFSET + 16] = 70;
            probe[BPD_ATTRS_OFFSET + 17] = 1;
            probe[BPD_ATTRS_OFFSET + ATTR_IDX_LEFT_FOOT] = 100;
            unsafe { guard.strip_current_non_foot_mods(&mut probe) };
            assert_eq!(probe[BPD_ATTRS_OFFSET + 16], 60);
            assert_eq!(probe[BPD_ATTRS_OFFSET + 17], 5);
            assert_eq!(probe[BPD_ATTRS_OFFSET + ATTR_IDX_LEFT_FOOT], 100);

            entries[0] = encode_temp_mod_entry(16, 1);
            let snap = unsafe { guard.capture_current().expect("snapshot captured") };
            assert_eq!(snap.as_slice()[0], encode_temp_mod_entry(16, 1));
            unsafe { guard.restore_for_retry() };
            assert_eq!(entries[0], encode_temp_mod_entry(16, 10));
            assert_eq!(entries[2], ATTR_IDX_LEFT_FOOT as u16);
            unsafe { guard.write_all(&snap) };
            assert_eq!(entries[0], encode_temp_mod_entry(16, 1));
        }

        assert_eq!(
            entries[2],
            encode_temp_mod_entry(ATTR_IDX_LEFT_FOOT as u8, 4)
        );
        assert_eq!(
            entries[3],
            encode_temp_mod_entry(ATTR_IDX_RIGHT_FOOT as u8, -2)
        );
    }

    #[test]
    fn temp_mod_foot_guard_fails_closed_with_zero_mutations_on_overflow_huge_or_odd_span_f01() {
        let mut entries = vec![encode_temp_mod_entry(20, 3); TEMP_MOD_MAX_ENTRIES + 2];
        entries[5] = encode_temp_mod_entry(ATTR_IDX_LEFT_FOOT as u8, 6);
        entries[TEMP_MOD_MAX_ENTRIES] = encode_temp_mod_entry(ATTR_IDX_RIGHT_FOOT as u8, 9);
        let before = entries.clone();

        let hdr: [usize; 2] = [
            entries.as_mut_ptr() as usize,
            entries.as_mut_ptr() as usize + entries.len() * 2,
        ];
        let mut player = vec![0u8; 0x300];
        player[ACTUAL_PLAYER_TEMP_MODS_OFFSET..ACTUAL_PLAYER_TEMP_MODS_OFFSET + 8]
            .copy_from_slice(&(hdr.as_ptr() as usize).to_ne_bytes());

        {
            let guard = unsafe { TempModFootGuard::acquire(player.as_mut_ptr(), true) };
            assert!(OVERFLOW_WARNED.load(Ordering::Relaxed));
            // F-01: ZERO mutations on byte_len = 260 (> 256)!
            assert_eq!(entries, before);
            assert!(unsafe { guard.capture_current() }.is_none());
        }
        assert_eq!(entries, before);

        // Corrupt huge byte_len (0x100000) MUST fail closed with ZERO mutations (`F-01` DIFF-A3)!
        let huge_hdr: [usize; 2] = [
            entries.as_mut_ptr() as usize,
            entries.as_mut_ptr() as usize + 0x10_0000,
        ];
        player[ACTUAL_PLAYER_TEMP_MODS_OFFSET..ACTUAL_PLAYER_TEMP_MODS_OFFSET + 8]
            .copy_from_slice(&(huge_hdr.as_ptr() as usize).to_ne_bytes());
        {
            let _guard = unsafe { TempModFootGuard::acquire(player.as_mut_ptr(), true) };
            assert_eq!(entries, before);
        }

        // Null/overflow player pointer and odd byte_len fail closed cleanly.
        let _g_null = unsafe { TempModFootGuard::acquire(usize::MAX as *mut u8, true) };
        let odd_hdr: [usize; 2] = [
            entries.as_mut_ptr() as usize,
            entries.as_mut_ptr() as usize + 3,
        ];
        player[ACTUAL_PLAYER_TEMP_MODS_OFFSET..ACTUAL_PLAYER_TEMP_MODS_OFFSET + 8]
            .copy_from_slice(&(odd_hdr.as_ptr() as usize).to_ne_bytes());
        let _g_odd = unsafe { TempModFootGuard::acquire(player.as_mut_ptr(), true) };
        assert_eq!(entries, before);
    }
}
