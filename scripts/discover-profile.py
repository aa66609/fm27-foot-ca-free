#!/usr/bin/env python3
"""Offline patch-day BuildProfile discovery tool for FM27 `game_plugin.dll`.

Discovers all 21 RVAs, PE `(TimeDateStamp, SizeOfImage)` identity, optional whole-file
SHA-256, and both 19-byte hook prologues completely blindly (zero hardcoded RVAs, zero
section-name filtering, zero bytes scanned from RWX Denuvo sections during PE discovery;
pass `--no-sha256` to skip hashing raw disk bytes as well), and emits a ready-to-paste
Rust `BuildProfile` snippet plus a mandatory human-audit checklist.

Zero external dependencies (Python 3 standard library only). Strictly read-only on
all input binaries.

Examples:
    python3 scripts/discover-profile.py "/path/to/game_plugin.dll"
    python3 scripts/discover-profile.py "/path/to/game_plugin.dll" \\
        --verify-against crates/native-hook/src/profiles.rs
    python3 scripts/discover-profile.py "/path/to/game_plugin.dll" --json
"""

from __future__ import annotations

import argparse
import bisect
import dataclasses
import hashlib
import json
import mmap
import re
import struct
import sys
import time
from pathlib import Path
from typing import Any

# PE Section Characteristics flags (PE/COFF specification)
IMAGE_SCN_MEM_EXECUTE = 0x2000_0000
IMAGE_SCN_MEM_READ = 0x4000_0000
IMAGE_SCN_MEM_WRITE = 0x8000_0000

PATCH_LEN = 19

# Expected FM27 27.2.0 RCA solver call-graph invariants (fail-closed audit gate)
EXPECTED_RCA_CALLER_COUNT = 29
EXPECTED_RCA_CALLER_FUNC_COUNT = 9

# 13 MSVC x64 RTTI vtable specifications: (field_name, mangled_type_name, expected_col_offset)
# Note: Virtual-base PERSON subobjects (human, player_person, player_staff_person) have
# COL.cdOffset == 4 (vtordisp) on MSVC x64; NEVER filter out cdOffset != 0 and NEVER derive
# vtables via fragile linker-layout deltas like +0x530 / +0x570.
RTTI_SPECS: tuple[tuple[str, str, int], ...] = (
    ("human_vtable", ".?AVHUMAN_NON_PLAYER@db@@", 0x440),
    ("team_vtable", ".?AVTEAM@db@@", 0x0),
    ("club_vtable", ".?AVCLUB@db@@", 0x0),
    ("player_vtable", ".?AVACTUAL_PLAYER@db@@", 0x0),
    ("player_person_vtable", ".?AVACTUAL_PLAYER@db@@", 0x288),
    ("player_staff_vtable", ".?AVACTUAL_PLAYER_AND_NON_PLAYER@db@@", 0x0),
    ("player_staff_person_vtable", ".?AVACTUAL_PLAYER_AND_NON_PLAYER@db@@", 0x380),
    ("full_vtable", ".?AVFULL_CONTRACT@db@@", 0x0),
    ("basic_vtable", ".?AVBASIC_CONTRACT@db@@", 0x0),
    ("loan_vtable", ".?AVLOAN_CONTRACT@db@@", 0x0),
    ("trial_vtable", ".?AVTRIAL_CONTRACT@db@@", 0x0),
    ("youth_trial_vtable", ".?AVYOUTH_TRIAL_CONTRACT@db@@", 0x0),
    ("b_club_vtable", ".?AVB_CLUB_CONTRACT@db@@", 0x0),
)

# Invariant RCA solver floating-point constants loaded via RIP-relative SSE instructions
# from R-- rodata (FUN_1817b2410): +6.0f32, /20.0f32, *5.0f64, /100.0f64, +0.5f64.
RCA_CORE_F32_CONSTS = (6.0, 20.0)
RCA_CORE_F64_CONSTS = (5.0, 100.0, 0.5)


class DiscoveryError(RuntimeError):
    """Raised when fail-closed discovery or verification invariants are violated."""


@dataclasses.dataclass(frozen=True)
class PeSection:
    index: int
    name: str
    va: int
    vsize: int
    raw_ptr: int
    raw_size: int
    characteristics: int

    @property
    def is_read(self) -> bool:
        return bool(self.characteristics & IMAGE_SCN_MEM_READ)

    @property
    def is_write(self) -> bool:
        return bool(self.characteristics & IMAGE_SCN_MEM_WRITE)

    @property
    def is_exec(self) -> bool:
        return bool(self.characteristics & IMAGE_SCN_MEM_EXECUTE)

    @property
    def is_rwx_excluded(self) -> bool:
        """Any writable + executable section (Denuvo VM / packed region) is strictly off-limits."""
        return self.is_write and self.is_exec

    @property
    def flags(self) -> str:
        return (
            ("R" if self.is_read else "-")
            + ("W" if self.is_write else "-")
            + ("X" if self.is_exec else "-")
        )

    @property
    def virtual_end(self) -> int:
        return self.va + max(self.vsize, self.raw_size)

    def contains_rva(self, rva: int) -> bool:
        return self.va <= rva < self.virtual_end


class PeImage:
    """Strictly read-only PE32+ image reader that refuses all section/RVA reads from W+X (Denuvo) sections.

    Note: `compute_file_sha256()` streams raw bytes of the file on disk solely for build
    fingerprinting (skipped when `--no-sha256` is passed); all PE section discovery reads
    strictly 0 bytes from excluded W+X sections (`rwx_bytes_scanned == 0`).
    """

    def __init__(self, path: Path) -> None:
        self.path = path
        self.file_size = path.stat().st_size
        self._fh = open(path, "rb")
        self._mm = mmap.mmap(self._fh.fileno(), 0, access=mmap.ACCESS_READ)
        self.rwx_bytes_scanned = 0
        self.scanned_bytes_by_role: dict[str, int] = {"R-X": 0, "R--": 0, "RW-": 0, "pdata": 0}

        if len(self._mm) < 0x100 or self._mm[:2] != b"MZ":
            self.close()
            raise DiscoveryError(f"Not a valid PE file (missing MZ header): {path}")

        pe_off = struct.unpack_from("<I", self._mm, 0x3C)[0]
        if pe_off + 24 > len(self._mm) or self._mm[pe_off : pe_off + 4] != b"PE\x00\x00":
            self.close()
            raise DiscoveryError(f"Not a valid PE file (missing PE signature): {path}")

        machine, nsec, timestamp, _, _, opt_size, _ = struct.unpack_from(
            "<HHIIIHH", self._mm, pe_off + 4
        )
        if machine != 0x8664:
            self.close()
            raise DiscoveryError(f"Expected x86-64 PE machine 0x8664, got {machine:#x}")

        opt_off = pe_off + 24
        magic = struct.unpack_from("<H", self._mm, opt_off)[0]
        if magic != 0x020B:
            self.close()
            raise DiscoveryError(f"Expected PE32+ optional magic 0x020B, got {magic:#x}")

        self.pe_timestamp = timestamp
        self.image_base = struct.unpack_from("<Q", self._mm, opt_off + 24)[0]
        self.size_of_image = struct.unpack_from("<I", self._mm, opt_off + 56)[0]
        num_dirs = struct.unpack_from("<I", self._mm, opt_off + 108)[0]
        self.data_dirs = [
            struct.unpack_from("<II", self._mm, opt_off + 112 + i * 8)
            for i in range(min(num_dirs, 16))
        ]
        self.pdata_rva, self.pdata_size = (
            self.data_dirs[3] if len(self.data_dirs) > 3 else (0, 0)
        )

        sec_off = opt_off + opt_size
        self.sections: list[PeSection] = []
        for i in range(nsec):
            raw_name, vsz, va, rsz, rptr, _, _, _, _, ch = struct.unpack_from(
                "<8sIIIIIIHHI", self._mm, sec_off + i * 40
            )
            name = raw_name.split(b"\x00", 1)[0].decode("ascii", "replace")
            self.sections.append(
                PeSection(
                    index=i,
                    name=name,
                    va=va,
                    vsize=vsz,
                    raw_ptr=rptr,
                    raw_size=rsz,
                    characteristics=ch,
                )
            )

        # Classify strictly by PE Characteristics (NEVER by section name!)
        self.code_sections = [
            s for s in self.sections if s.flags == "R-X" and s.raw_size > 0
        ]
        self.rw_sections = [
            s for s in self.sections if s.flags == "RW-"
        ]
        self.ro_sections = [
            s
            for s in self.sections
            if s.flags == "R--" and s.raw_size > 0 and s.va != self.pdata_rva
        ]
        self.rwx_sections = [s for s in self.sections if s.is_rwx_excluded]

        if not self.code_sections:
            self.close()
            raise DiscoveryError("No non-writable R-X code sections found in PE image.")
        if self.pdata_rva == 0 or self.pdata_size == 0:
            self.close()
            raise DiscoveryError("PE Exception Directory (.pdata / DataDirectory[3]) is missing.")

    def close(self) -> None:
        if getattr(self, "_mm", None) is not None:
            self._mm.close()
            self._mm = None  # type: ignore[assignment]
        if getattr(self, "_fh", None) is not None:
            self._fh.close()
            self._fh = None  # type: ignore[assignment]

    def __enter__(self) -> "PeImage":
        return self

    def __exit__(self, exc_type: Any, exc: Any, tb: Any) -> None:
        self.close()

    def sec_for_rva(self, rva: int) -> PeSection | None:
        for s in self.sections:
            if s.contains_rva(rva):
                return s
        return None

    def section_bytes(self, sec: PeSection, role_label: str) -> bytes:
        """Return raw bytes of a non-RWX section; refuses any W+X section unconditionally."""
        if sec.is_rwx_excluded:
            raise DiscoveryError(
                f"REFUSED: attempted to scan excluded W+X section [{sec.index}] {sec.name} ({sec.flags})"
            )
        if sec.raw_size == 0:
            return b""
        end = min(sec.raw_ptr + sec.raw_size, len(self._mm))
        data = self._mm[sec.raw_ptr : end]
        self.scanned_bytes_by_role[role_label] = (
            self.scanned_bytes_by_role.get(role_label, 0) + len(data)
        )
        return data

    def read_rva(self, rva: int, length: int) -> bytes | None:
        """Read `length` bytes at `rva`, strictly refusing any read touching an excluded W+X section."""
        s = self.sec_for_rva(rva)
        if s is None:
            return None
        if s.is_rwx_excluded:
            raise DiscoveryError(
                f"REFUSED: attempted read_rva({rva:#x}, {length}) inside W+X section {s.name} ({s.flags})"
            )
        delta = rva - s.va
        if delta < 0 or delta + length > s.raw_size:
            return None
        off = s.raw_ptr + delta
        if off + length > len(self._mm):
            return None
        return self._mm[off : off + length]

    def in_code_rva(self, rva: int) -> bool:
        return any(s.contains_rva(rva) for s in self.code_sections)

    def in_ro_raw_rva(self, rva: int) -> bool:
        return any(s.va <= rva < s.va + s.raw_size for s in self.ro_sections)

    def in_rwx_rva(self, rva: int) -> bool:
        return any(s.contains_rva(rva) for s in self.rwx_sections)

    def compute_file_sha256(self) -> str:
        """Compute streaming whole-file SHA-256 over raw disk bytes for build identification (pass --no-sha256 to skip)."""
        h = hashlib.sha256()
        with open(self.path, "rb") as fh:
            while True:
                chunk = fh.read(4 * 1024 * 1024)
                if not chunk:
                    break
                h.update(chunk)
        return h.hexdigest()


def fmt_hex_u32(val: int) -> str:
    s = f"{val:08X}"
    return f"0x{s[:4]}_{s[4:]}"


def fmt_hex_rva(val: int) -> str:
    s = f"{val:08X}"
    return f"0x{s[:4]}_{s[4:]}"


def load_pdata(pe: PeImage) -> tuple[list[int], list[tuple[int, int]]]:
    """Parse PE Exception Directory (RUNTIME_FUNCTION entries) strictly outside RWX sections."""
    psec = pe.sec_for_rva(pe.pdata_rva)
    if psec is None or psec.is_rwx_excluded:
        raise DiscoveryError("PE .pdata directory is missing or located inside an excluded W+X section.")
    raw = pe.read_rva(pe.pdata_rva, pe.pdata_size)
    if raw is None:
        raise DiscoveryError(
            f"Unable to read .pdata at RVA {pe.pdata_rva:#x} (size {pe.pdata_size:#x})."
        )
    pe.scanned_bytes_by_role["pdata"] = len(raw)

    starts: list[int] = []
    funcs: list[tuple[int, int]] = []
    for off in range(0, len(raw) - 11, 12):
        begin_rva, end_rva, _unwind = struct.unpack_from("<III", raw, off)
        if begin_rva == 0 and end_rva == 0:
            break
        starts.append(begin_rva)
        funcs.append((begin_rva, end_rva))
    return starts, funcs


def lookup_pdata_func(
    starts: list[int], funcs: list[tuple[int, int]], rva: int
) -> tuple[int, int] | None:
    idx = bisect.bisect_right(starts, rva) - 1
    if idx >= 0 and funcs[idx][0] <= rva < funcs[idx][1]:
        return funcs[idx]
    return None


def discover_rtti_vtables(
    pe: PeImage,
    ro_buffers: list[tuple[PeSection, bytes]] | None = None,
) -> tuple[dict[str, int], dict[str, dict[str, Any]]]:
    """Blindly resolve all 13 MSVC x64 RTTI vtables (zero hardcoded RVAs, zero fixed deltas)."""
    rw_buffers = [(s, pe.section_bytes(s, "RW-")) for s in pe.rw_sections if s.raw_size > 0]
    if ro_buffers is None:
        ro_buffers = [(s, pe.section_bytes(s, "R--")) for s in pe.ro_sections]

    # Step 1: TypeDescriptor scan in RW- sections (mangled name sits at TD + 0x10)
    td_map: dict[str, list[int]] = {}
    unique_names = sorted({nm for _, nm, _ in RTTI_SPECS})
    for nm in unique_names:
        needle = nm.encode("ascii") + b"\x00"
        hits: list[int] = []
        for s, buf in rw_buffers:
            pos = 0
            while (idx := buf.find(needle, pos)) != -1:
                if idx >= 0x10:
                    hits.append(s.va + idx - 0x10)
                pos = idx + 1
        if len(hits) != 1:
            raise DiscoveryError(
                f"RTTI TypeDescriptor uniqueness failed for {nm}: found {len(hits)} hits ({[hex(h) for h in hits]})"
            )
        td_map[nm] = hits

    # Step 2: Self-validating x64 CompleteObjectLocator scan in non-.pdata R-- sections.
    # Crucially allows COL.cdOffset != 0 (e.g. cdOffset == 4 vtordisp on virtual-base PERSON!).
    key_lookup: dict[tuple[int, int], list[str]] = {}
    td_rva_set: set[int] = set()
    for field, nm, expected_off in RTTI_SPECS:
        td_rva = td_map[nm][0]
        td_rva_set.add(td_rva)
        key_lookup.setdefault((td_rva, expected_off), []).append(field)

    col_hits: dict[str, list[tuple[int, int, int]]] = {f: [] for f, _, _ in RTTI_SPECS}
    for s, buf in ro_buffers:
        buf_len = len(buf)
        for td_rva in td_rva_set:
            needle4 = struct.pack("<I", td_rva)
            pos = 0
            while (idx := buf.find(needle4, pos)) != -1:
                # pTypeDescriptor is field #3 (byte offset +12) in 24-byte x64 COL
                if idx >= 12 and (idx & 3) == 0 and idx + 12 <= buf_len:
                    col_rva = s.va + idx - 12
                    sig, offset, cd_offset, p_td, _p_chd, p_self = struct.unpack_from(
                        "<IIIIII", buf, idx - 12
                    )
                    if sig == 1 and p_td == td_rva and p_self == col_rva:
                        for field in key_lookup.get((td_rva, offset), ()):
                            col_hits[field].append((col_rva, offset, cd_offset))
                pos = idx + 1

    for field, nm, expected_off in RTTI_SPECS:
        if len(col_hits[field]) != 1:
            raise DiscoveryError(
                f"RTTI CompleteObjectLocator uniqueness failed for {field} ({nm}, off={expected_off:#x}): "
                f"found {len(col_hits[field])} hits ({col_hits[field]})"
            )

    # Step 3: Vtable meta-pointer scan in non-.pdata R-- sections (8-byte aligned COL VA followed by R-X vt[0])
    col_va_to_field: dict[bytes, str] = {}
    for field, _, _ in RTTI_SPECS:
        col_rva = col_hits[field][0][0]
        col_va_bytes = struct.pack("<Q", pe.image_base + col_rva)
        if col_va_bytes in col_va_to_field:
            raise DiscoveryError(f"Duplicate COL RVA {col_rva:#x} between {col_va_to_field[col_va_bytes]} and {field}")
        col_va_to_field[col_va_bytes] = field

    vt_hits: dict[str, list[int]] = {f: [] for f, _, _ in RTTI_SPECS}
    for s, buf in ro_buffers:
        buf_len = len(buf)
        for col_va_bytes, field in col_va_to_field.items():
            pos = 0
            while (idx := buf.find(col_va_bytes, pos)) != -1:
                if (idx & 7) == 0 and idx + 16 <= buf_len:
                    vt0_va = struct.unpack_from("<Q", buf, idx + 8)[0]
                    vt0_rva = vt0_va - pe.image_base
                    if pe.in_code_rva(vt0_rva):
                        vt_hits[field].append(s.va + idx + 8)
                pos = idx + 1

    vtables: dict[str, int] = {}
    details: dict[str, dict[str, Any]] = {}
    for field, nm, expected_off in RTTI_SPECS:
        if len(vt_hits[field]) != 1:
            raise DiscoveryError(
                f"RTTI vtable uniqueness failed for {field} ({nm}): found {len(vt_hits[field])} hits "
                f"({[hex(x) for x in vt_hits[field]]})"
            )
        vt_rva = vt_hits[field][0]
        if (vt_rva & 7) != 0:
            raise DiscoveryError(f"Unaligned vtable RVA {vt_rva:#x} for {field}")
        col_rva, col_off, cd_off = col_hits[field][0]
        vtables[field] = vt_rva
        details[field] = {
            "rva": vt_rva,
            "mangled_name": nm,
            "td_rva": td_map[nm][0],
            "col_rva": col_rva,
            "col_offset": col_off,
            "col_cd_offset": cd_off,
        }

    if len(set(vtables.values())) != len(RTTI_SPECS):
        raise DiscoveryError("Duplicate vtable RVAs detected among the 13 RTTI targets!")

    return vtables, details


def _build_rca_primary_regex() -> re.Pattern[bytes]:
    """Resilient 10-XMM prologue regex: wildcards frame size, XMM save offsets, AND movaps/movapd 0x66 prefix."""
    e = re.escape
    parts = [
        # 8× callee-saved push + sub rsp, imm32 (frame < 0x10000)
        e(b"\x41\x57\x41\x56\x41\x55\x41\x54\x56\x57\x55\x53\x48\x81\xec") + b".." + e(b"\x00\x00"),
        # 10× XMM saves (xmm15..xmm6), wildcarding optional 0x66 (movapd vs movaps) on EVERY save
        b"\x66?" + e(b"\x44\x0f\x29\xbc\x24") + b".." + e(b"\x00\x00"),  # xmm15
        b"\x66?" + e(b"\x44\x0f\x29\xb4\x24") + b".." + e(b"\x00\x00"),  # xmm14
        b"\x66?" + e(b"\x44\x0f\x29\xac\x24") + b".." + e(b"\x00\x00"),  # xmm13
        b"\x66?" + e(b"\x44\x0f\x29\xa4\x24") + b".." + e(b"\x00\x00"),  # xmm12
        b"\x66?" + e(b"\x44\x0f\x29\x9c\x24") + b".." + e(b"\x00\x00"),  # xmm11
        b"\x66?" + e(b"\x44\x0f\x29\x94\x24") + b".." + e(b"\x00\x00"),  # xmm10
        b"\x66?" + e(b"\x44\x0f\x29\x8c\x24") + b".." + e(b"\x00\x00"),  # xmm9
        b"\x66?" + e(b"\x44\x0f\x29\x84\x24") + b".." + e(b"\x00\x00"),  # xmm8
        b"\x66?" + e(b"\x0f\x29\xbc\x24") + b".." + e(b"\x00\x00"),      # xmm7
        b"\x66?" + e(b"\x0f\x29\xb4\x24") + b".." + e(b"\x00\x00"),      # xmm6
    ]
    return re.compile(b"".join(parts), re.DOTALL)


def _function_has_rca_core_fp_consts(pe: PeImage, fn_start: int, fn_end: int) -> bool:
    """Verify candidate function references the 5 invariant RCA domain FP constants in R-- rodata."""
    fbuf = pe.read_rva(fn_start, fn_end - fn_start)
    if not fbuf:
        return False
    f32_seen: set[float] = set()
    f64_seen: set[float] = set()
    limit = len(fbuf) - 6
    for j in range(limit):
        # Match 2-byte SSE opcode `0F <op> <ModRM>` with RIP-relative addressing (mod=00, rm=101)
        if fbuf[j] == 0x0F and (fbuf[j + 2] & 0xC7) == 0x05:
            disp = struct.unpack_from("<i", fbuf, j + 3)[0]
            tgt = fn_start + j + 7 + disp
            if pe.in_ro_raw_rva(tgt):
                raw8 = pe.read_rva(tgt, 8)
                if raw8:
                    f32_seen.add(struct.unpack_from("<f", raw8, 0)[0])
                    f64_seen.add(struct.unpack_from("<d", raw8, 0)[0])
    return all(c in f32_seen for c in RCA_CORE_F32_CONSTS) and all(
        c in f64_seen for c in RCA_CORE_F64_CONSTS
    )


def discover_rca_solver(
    pe: PeImage,
    code_buffers: list[tuple[PeSection, bytes]],
    starts: list[int],
    funcs: list[tuple[int, int]],
) -> tuple[int, dict[str, Any]]:
    """Locate `rva_rca_solver` with resilient 10-XMM wildcard anchor + semantic FP disambiguation."""
    rca_rx = _build_rca_primary_regex()
    raw_cands: list[int] = []
    for s, buf in code_buffers:
        for m in rca_rx.finditer(buf):
            raw_cands.append(s.va + m.start())

    # Narrow 10-XMM candidates to .pdata function entries referencing the 5 RCA domain FP constants
    matched: list[int] = []
    for rva in raw_cands:
        idx = bisect.bisect_left(starts, rva)
        if idx < len(starts) and starts[idx] == rva:
            if _function_has_rca_core_fp_consts(pe, funcs[idx][0], funcs[idx][1]):
                matched.append(rva)

    anchor_mode = "primary_10xmm_optional66_plus_fp_consts"
    if len(matched) == 1:
        return matched[0], {
            "anchor_mode": anchor_mode,
            "prologue_candidates": len(raw_cands),
            "fp_matched_candidates": len(matched),
        }

    # Clean fallback if a future compiler reorders/reduces XMM saves: scan .pdata entries
    # with `sub rsp, imm32` and >= 6 XMM `[rsp+disp32]` saves in first 160B + core FP constants.
    if len(matched) == 0:
        anchor_mode = "fallback_pdata_xmm_plus_fp_consts"
        xmm_save_rx = re.compile(re.escape(b"\x0f\x29") + b"." + re.escape(b"\x24"), re.DOTALL)
        fallback_cands: list[int] = []
        for fn_start, fn_end in funcs:
            if not pe.in_code_rva(fn_start) or (fn_end - fn_start) < 0x400:
                continue
            head = pe.read_rva(fn_start, min(160, fn_end - fn_start))
            if not head or b"\x48\x81\xec" not in head[:32]:
                continue
            if len(xmm_save_rx.findall(head)) >= 6:
                if _function_has_rca_core_fp_consts(pe, fn_start, fn_end):
                    fallback_cands.append(fn_start)
        if len(fallback_cands) == 1:
            return fallback_cands[0], {
                "anchor_mode": anchor_mode,
                "prologue_candidates": len(raw_cands),
                "fp_matched_candidates": 1,
            }
        raise DiscoveryError(
            f"rva_rca_solver discovery failed (primary={len(matched)}, fallback={len(fallback_cands)}): "
            f"fallback hits={[hex(x) for x in fallback_cands[:10]]}"
        )

    raise DiscoveryError(
        f"rva_rca_solver uniqueness failed: matched {len(matched)} candidates ({[hex(x) for x in matched]})"
    )


def find_direct_e8_callers(
    code_buffers: list[tuple[PeSection, bytes]], target_rva: int
) -> list[int]:
    """Return all return-address RVAs (`call_rva + 5`) of direct `E8 rel32` calls to `target_rva`."""
    ret_rvas: list[int] = []
    for s, buf in code_buffers:
        mv = memoryview(buf)
        pos = 0
        # 5-byte `E8 rel32` can start up to index `len(buf) - 5` inclusive; exclusive find end for 1-byte needle is `len(buf) - 4`.
        limit = max(0, len(buf) - 4)
        while (idx := buf.find(b"\xe8", pos, limit)) != -1:
            rel = struct.unpack_from("<i", mv, idx + 1)[0]
            ret_rva = s.va + idx + 5
            if ret_rva + rel == target_rva:
                ret_rvas.append(ret_rva)
            pos = idx + 1
    return sorted(ret_rvas)


def check_indirect_refs(
    pe: PeImage,
    code_buffers: list[tuple[PeSection, bytes]],
    ro_buffers: list[tuple[PeSection, bytes]],
    target_rva: int,
) -> dict[str, int]:
    """Two-Method completeness check: count E9 tail-jumps, LEA [rip+], and R-- 8B pointers to target."""
    e9_count = 0
    lea_count = 0
    for s, buf in code_buffers:
        mv = memoryview(buf)
        # 5-byte `E9 rel32`: valid `idx <= len(buf) - 5` => exclusive find end for 1-byte needle is `len(buf) - 4`.
        pos = 0
        limit5 = max(0, len(buf) - 4)
        while (idx := buf.find(b"\xe9", pos, limit5)) != -1:
            rel = struct.unpack_from("<i", mv, idx + 1)[0]
            if s.va + idx + 5 + rel == target_rva:
                e9_count += 1
            pos = idx + 1
        # 7-byte `48/4C 8D <ModRM(mod=00, rm=101)> disp32`: valid `idx <= len(buf) - 7` => exclusive find end for 2-byte needle is `len(buf) - 5`.
        limit7 = max(0, len(buf) - 5)
        for pfx in (b"\x48\x8d", b"\x4c\x8d"):
            pos = 0
            while (idx := buf.find(pfx, pos, limit7)) != -1:
                if (buf[idx + 2] & 0xC7) == 0x05:
                    disp = struct.unpack_from("<i", mv, idx + 3)[0]
                    if s.va + idx + 7 + disp == target_rva:
                        lea_count += 1
                pos = idx + 1

    va_bytes = struct.pack("<Q", pe.image_base + target_rva)
    ro_qword_count = 0
    for _s, buf in ro_buffers:
        pos = 0
        while (idx := buf.find(va_bytes, pos)) != -1:
            ro_qword_count += 1
            pos = idx + 1

    return {"e9": e9_count, "lea": lea_count, "ro_qword": ro_qword_count}


def _match_severe_injury_3sites(
    pe: PeImage, r0: int, r1: int, r2: int
) -> tuple[bool, str]:
    """Match atomic 3-site severe-injury group sharing a single `[rbp+disp32]` or `[rsp+disp32]` slot."""
    p0 = pe.read_rva(r0, 16)
    p1 = pe.read_rva(r1, 16)
    p2 = pe.read_rva(r2, 48)
    if not (p0 and p1 and p2):
        return False, ""
    if b"\x64\x02\x00\x00" not in p2:
        return False, ""

    # Form A: [rbp+disp32] — mov [rbp+S], eax (89 85 S); cmp ax, [rbp+S] (66 3B 85 S); sub ax, [rbp+S] (66 2B 85 S)
    if (
        p0[:2] == b"\x89\x85"
        and p1[:3] == b"\x66\x3b\x85"
        and p2[:3] == b"\x66\x2b\x85"
        and p0[2:6] == p1[3:7] == p2[3:7]
    ):
        slot = struct.unpack_from("<i", p0, 2)[0]
        return True, f"rbp-frame shared slot [rbp+{slot:#x}]"

    # Form B: [rsp+disp32] — mov [rsp+S], eax (89 84 24 S); cmp ax, [rsp+S] (66 3B 84 24 S); sub ax, [rsp+S] (66 2B 84 24 S)
    if (
        p0[:3] == b"\x89\x84\x24"
        and p1[:4] == b"\x66\x3b\x84\x24"
        and p2[:4] == b"\x66\x2b\x84\x24"
        and p0[3:7] == p1[4:8] == p2[4:8]
    ):
        slot = struct.unpack_from("<i", p0, 3)[0]
        return True, f"rsp-frame shared slot [rsp+{slot:#x}]"

    return False, ""


def discover_callgraph_targets(
    pe: PeImage,
    code_buffers: list[tuple[PeSection, bytes]],
    starts: list[int],
    funcs: list[tuple[int, int]],
    rca_rva: int,
) -> dict[str, Any]:
    """Classify `rva_alloc_wrapper` and all 5 passthrough sites from the full `rva_rca_solver` caller graph."""
    callers = find_direct_e8_callers(code_buffers, rca_rva)
    by_fn: dict[tuple[int, int] | None, list[int]] = {}
    for ret_rva in callers:
        fn = lookup_pdata_func(starts, funcs, ret_rva - 5)
        by_fn.setdefault(fn, []).append(ret_rva)

    orphan_callers = by_fn.get(None, [])
    if orphan_callers:
        raise DiscoveryError(
            f"Found {len(orphan_callers)} rva_rca_solver caller(s) outside .pdata: "
            f"{[hex(x) for x in orphan_callers]}"
        )

    alloc_cands: list[int] = []
    pos_retrain_cands: list[int] = []
    annual_best_pos_cands: list[int] = []
    injury_group_cands: list[tuple[int, int, int, str]] = []
    fn_roles: dict[tuple[int, int], str] = {}

    cmp16_ax_prefixes = (
        b"\x66\x39",      # cmp r/m16, ax (or ax, r16)
        b"\x66\x3b",      # cmp ax, r/m16
        b"\x66\x41\x39",  # cmp r8w..r15w, ax
        b"\x66\x44\x39",  # cmp ax, r8w..r15w
        b"\x66\x41\x3b",  # cmp ax, r8w..r15w
        b"\x66\x44\x3b",
    )

    for fn, rets in sorted(by_fn.items(), key=lambda kv: kv[0][0] if kv[0] else 0):
        assert fn is not None
        fn_start, fn_end = fn
        rets_sorted = sorted(rets)
        fn_head = pe.read_rva(fn_start, min(fn_end - fn_start, 256)) or b""

        if len(rets_sorted) == 1:
            ret_rva = rets_sorted[0]
            post64 = pe.read_rva(ret_rva, 64) or b""
            # 1) rva_alloc_wrapper: checks ACTUAL_PLAYER +0x270 (best_pos) and +0x150 (GK rating cmp 0x0e)
            has_alloc_frame = (
                fn_head[:15]
                == b"\x41\x57\x41\x56\x41\x55\x41\x54\x56\x57\x55\x53\x48\x81\xec"
                or b"\x48\x81\xec" in fn_head[:24]
            )
            if (
                has_alloc_frame
                and b"\x70\x02\x00\x00" in fn_head
                and b"\x50\x01\x00\x00\x0e" in fn_head
            ):
                alloc_cands.append(fn_start)
                fn_roles[fn] = "rva_alloc_wrapper (HOOK TARGET)"
            # 2) pt_pos_retrain: tests versatility bitmasks 0x11248 and 0x8924 within 64B after call
            elif b"\x48\x12\x01\x00" in post64 and b"\x24\x89\x00\x00" in post64:
                pos_retrain_cands.append(ret_rva)
                fn_roles[fn] = "pt_pos_retrain (PASSTHROUGH #2)"
            else:
                fn_roles[fn] = "1-caller inner/other (e.g. inner allocator core)"
        elif len(rets_sorted) == 3:
            r0, r1, r2 = rets_sorted
            ok_inj, slot_desc = _match_severe_injury_3sites(pe, r0, r1, r2)
            if ok_inj:
                injury_group_cands.append((r0, r1, r2, slot_desc))
                fn_roles[fn] = f"severe-injury ATOMIC 3-site group ({slot_desc}) (PASSTHROUGH #3..#5)"
            else:
                p0 = pe.read_rva(r0, 16) or b""
                if (
                    (r1 - r0) > 0x4000
                    and (r2 - r1) < 0x100
                    and (r0 - fn_start) < 0x1000
                    and any(p0.startswith(pfx) for pfx in cmp16_ax_prefixes)
                ):
                    annual_best_pos_cands.append(r0)
                    fn_roles[fn] = "player_dev_loop (r0=PASSTHROUGH #1 annual best_pos; r1/r2=monthly growth)"
                else:
                    fn_roles[fn] = "unclassified 3-caller function (AUDIT REQUIRED)"
        elif len(rets_sorted) == 14:
            fn_roles[fn] = "14-position unrolled rating loop (intercepted)"
        else:
            fn_roles[fn] = f"{len(rets_sorted)}-caller function (intercepted)"

    # Fail-closed count == 1 enforcement for every single hook / passthrough group
    if len(alloc_cands) != 1:
        raise DiscoveryError(
            f"rva_alloc_wrapper uniqueness failed: found {len(alloc_cands)} ({[hex(x) for x in alloc_cands]})"
        )
    if len(annual_best_pos_cands) != 1:
        raise DiscoveryError(
            f"pt_annual_best_pos uniqueness failed: found {len(annual_best_pos_cands)} "
            f"({[hex(x) for x in annual_best_pos_cands]})"
        )
    if len(pos_retrain_cands) != 1:
        raise DiscoveryError(
            f"pt_pos_retrain uniqueness failed: found {len(pos_retrain_cands)} "
            f"({[hex(x) for x in pos_retrain_cands]})"
        )
    if len(injury_group_cands) != 1:
        raise DiscoveryError(
            f"Atomic 3-site severe-injury group uniqueness failed: found {len(injury_group_cands)} "
            f"(NEVER allow partial 1/3 or 2/3 severe-injury passthrough!)"
        )

    inj0, inj1, inj2, inj_slot_desc = injury_group_cands[0]
    passthroughs = [
        annual_best_pos_cands[0],
        pos_retrain_cands[0],
        inj0,
        inj1,
        inj2,
    ]
    if len(set(passthroughs)) != 5:
        raise DiscoveryError(f"Duplicate RVAs inside 5 passthroughs: {[hex(x) for x in passthroughs]}")

    func_table = []
    for fn, rets in sorted(by_fn.items(), key=lambda kv: kv[0][0] if kv[0] else 0):
        assert fn is not None
        func_table.append(
            {
                "func_start": fn[0],
                "func_end": fn[1],
                "func_size": fn[1] - fn[0],
                "caller_count": len(rets),
                "ret_rvas": sorted(rets),
                "role": fn_roles.get(fn, "unknown"),
            }
        )

    return {
        "total_callers": len(callers),
        "caller_func_count": len(by_fn),
        "expected_callers_ok": len(callers) == EXPECTED_RCA_CALLER_COUNT,
        "expected_funcs_ok": len(by_fn) == EXPECTED_RCA_CALLER_FUNC_COUNT,
        "rva_alloc_wrapper": alloc_cands[0],
        "rca_passthrough_ret_rvas": passthroughs,
        "injury_slot_assumption": inj_slot_desc,
        "caller_functions": func_table,
    }


def _build_chp_regexes() -> tuple[re.Pattern[bytes], re.Pattern[bytes]]:
    """Build two independent, register- & branch-displacement-tolerant `current_human_person` XREF regexes."""
    e = re.escape

    # Pattern A: xor r8d, r8d; call rel32; mov rcx, [rip+disp32]; test rcx, rcx; je rel8|rel32;
    #            mov rax, [rcx]; call qword ptr [rax+0x6A0]; test rax, rax
    rx_a = re.compile(
        e(b"\x45\x31\xc0\xe8")
        + b"...."
        + b"(?P<mov>"
        + e(b"\x48\x8b\x0d")
        + b"....)"
        + e(b"\x48\x85\xc9")
        + b"(?:"
        + e(b"\x74")
        + b".|"
        + e(b"\x0f\x84")
        + b"....)"
        + e(b"\x48\x8b\x01\xff\x90\xa0\x06\x00\x00\x48\x85\xc0"),
        re.DOTALL,
    )

    # Pattern B: mov <reg>, [rip+disp32]; test <reg>, <reg>; je rel8|rel32;
    #            mov rax, [<reg>]; mov rcx, <reg>; call qword ptr [rax+0x6A0]; test rax, rax
    # Generalized across ALL 8 Win64 callee-saved GPRs (rbx, rbp, rsi, rdi, r12..r15) and
    # wildcarded short/near branch displacements (addresses Stage-3 §3.1 overfitting caveat!).
    callee_saved_encodings = (
        (b"\x48\x8b\x1d", b"\x48\x85\xdb", b"\x48\x8b\x03", b"\x48\x89\xd9"),        # rbx
        (b"\x48\x8b\x2d", b"\x48\x85\xed", b"\x48\x8b\x45\x00", b"\x48\x89\xe9"),    # rbp
        (b"\x48\x8b\x35", b"\x48\x85\xf6", b"\x48\x8b\x06", b"\x48\x89\xf1"),        # rsi
        (b"\x48\x8b\x3d", b"\x48\x85\xff", b"\x48\x8b\x07", b"\x48\x89\xf9"),        # rdi
        (b"\x4c\x8b\x25", b"\x4d\x85\xe4", b"\x49\x8b\x04\x24", b"\x4c\x89\xe1"),    # r12
        (b"\x4c\x8b\x2d", b"\x4d\x85\xed", b"\x49\x8b\x45\x00", b"\x4c\x89\xe9"),    # r13
        (b"\x4c\x8b\x35", b"\x4d\x85\xf6", b"\x49\x8b\x06", b"\x4c\x89\xf1"),        # r14
        (b"\x4c\x8b\x3d", b"\x4d\x85\xff", b"\x49\x8b\x07", b"\x4c\x89\xf9"),        # r15
    )
    alts = [
        e(mov_pfx)
        + b"...."
        + e(tst)
        + b"(?:"
        + e(b"\x74")
        + b".|"
        + e(b"\x0f\x84")
        + b"....)"
        + e(deref)
        + e(mov_rcx)
        + e(b"\xff\x90\xa0\x06\x00\x00\x48\x85\xc0")
        for mov_pfx, tst, deref, mov_rcx in callee_saved_encodings
    ]
    rx_b = re.compile(b"(?:" + b"|".join(alts) + b")", re.DOTALL)
    return rx_a, rx_b


def discover_current_human_person(
    pe: PeImage, code_buffers: list[tuple[PeSection, bytes]]
) -> tuple[int, dict[str, Any]]:
    """Locate `current_human_person` global RVA via two independent XREF patterns with cross-agreement."""
    rx_a, rx_b = _build_chp_regexes()
    hits_a: list[tuple[int, int]] = []
    hits_b: list[tuple[int, int]] = []

    for s, buf in code_buffers:
        for m in rx_a.finditer(buf):
            mov_off = m.start("mov")
            disp = struct.unpack_from("<i", buf, mov_off + 3)[0]
            insn_rva = s.va + mov_off
            hits_a.append((insn_rva, insn_rva + 7 + disp))
        for m in rx_b.finditer(buf):
            mov_off = m.start()
            disp = struct.unpack_from("<i", buf, mov_off + 3)[0]
            insn_rva = s.va + mov_off
            hits_b.append((insn_rva, insn_rva + 7 + disp))

    if len(hits_a) != 1:
        raise DiscoveryError(
            f"current_human_person pattern A uniqueness failed: {len(hits_a)} hits "
            f"({[(hex(a), hex(t)) for a, t in hits_a]})"
        )
    if len(hits_b) != 1:
        raise DiscoveryError(
            f"current_human_person pattern B uniqueness failed: {len(hits_b)} hits "
            f"({[(hex(a), hex(t)) for a, t in hits_b]})"
        )

    target_a = hits_a[0][1]
    target_b = hits_b[0][1]
    if target_a != target_b:
        raise DiscoveryError(
            f"current_human_person cross-agreement failed: pattern A -> {target_a:#x}, pattern B -> {target_b:#x}"
        )

    sec = pe.sec_for_rva(target_a)
    if sec is None or sec.flags != "RW-":
        raise DiscoveryError(
            f"current_human_person target {target_a:#x} does not reside in an RW- section "
            f"(sec={sec.name if sec else None}, flags={sec.flags if sec else None})"
        )
    in_bss = target_a >= sec.va + sec.raw_size

    return target_a, {
        "rva": target_a,
        "xref_a": hits_a[0][0],
        "xref_b": hits_b[0][0],
        "section": sec.name,
        "section_flags": sec.flags,
        "in_uninitialized_bss": in_bss,
    }


def analyze_prologue_19(prologue: bytes) -> dict[str, Any]:
    """Conservatively decode & verify a 19-byte Win64 prologue for zero RIP-relative / branch hazards."""
    if len(prologue) != PATCH_LEN:
        raise DiscoveryError(f"Expected {PATCH_LEN}-byte prologue, got {len(prologue)} bytes")

    reg64_lo = ("rax", "rcx", "rdx", "rbx", "rsp", "rbp", "rsi", "rdi")
    reg64_hi = ("r8", "r9", "r10", "r11", "r12", "r13", "r14", "r15")

    insns: list[str] = []
    pos = 0
    push_count = 0
    total_sub_rsp = 0
    saw_sub_rsp = False
    safe = True
    warnings: list[str] = []

    while pos < PATCH_LEN:
        b0 = prologue[pos]
        # 1-byte `push r64` (0x50..0x57)
        if 0x50 <= b0 <= 0x57:
            insns.append(f"+{pos:02d}: push {reg64_lo[b0 - 0x50]}")
            push_count += 1
            pos += 1
            continue
        # 2-byte `push r8..r15` (0x41 0x50..0x57)
        if b0 == 0x41 and pos + 2 <= PATCH_LEN and 0x50 <= prologue[pos + 1] <= 0x57:
            insns.append(f"+{pos:02d}: push {reg64_hi[prologue[pos + 1] - 0x50]}")
            push_count += 1
            pos += 2
            continue
        # 7-byte `sub rsp, imm32` (48 81 EC <imm32>, sign-extended on x86-64)
        if prologue[pos : pos + 3] == b"\x48\x81\xec" and pos + 7 <= PATCH_LEN:
            imm = struct.unpack_from("<i", prologue, pos + 3)[0]
            insns.append(f"+{pos:02d}: sub rsp, {imm:#x}")
            saw_sub_rsp = True
            total_sub_rsp += imm
            if imm <= 0:
                safe = False
                warnings.append(
                    f"Non-positive sub rsp imm32 ({imm:#x}) at offset +{pos} — adds to rsp instead of allocating stack frame!"
                )
            pos += 7
            continue
        # 4-byte `sub rsp, imm8` (48 83 EC <imm8>, sign-extended on x86-64!)
        if prologue[pos : pos + 3] == b"\x48\x83\xec" and pos + 4 <= PATCH_LEN:
            imm = int.from_bytes(prologue[pos + 3 : pos + 4], "little", signed=True)
            insns.append(f"+{pos:02d}: sub rsp, {imm:#x}")
            saw_sub_rsp = True
            total_sub_rsp += imm
            if imm <= 0:
                safe = False
                warnings.append(
                    f"Non-positive signed sub rsp imm8 ({imm:#x}) at offset +{pos} — adds to rsp instead of allocating stack frame!"
                )
            pos += 4
            continue
        # 3-byte register-to-register `mov r64, r64` (48/49/4C/4D 89 C0..FF)
        if (
            b0 in (0x48, 0x49, 0x4C, 0x4D)
            and pos + 3 <= PATCH_LEN
            and prologue[pos + 1] == 0x89
            and (prologue[pos + 2] & 0xC0) == 0xC0
        ):
            insns.append(f"+{pos:02d}: mov reg64, reg64 ({prologue[pos:pos+3].hex(' ')})")
            pos += 3
            continue

        # Any other opcode (including potential RIP-relative ModRM, branch, or split boundary)
        safe = False
        warnings.append(
            f"Unrecognized or potentially non-relocatable instruction at offset +{pos} "
            f"(remaining bytes: {prologue[pos:].hex(' ')}) — MANUAL DISASSEMBLY REQUIRED!"
        )
        break

    exact_boundary = pos == PATCH_LEN
    canonical_8push_sub = (
        prologue[:15] == b"\x41\x57\x41\x56\x41\x55\x41\x54\x56\x57\x55\x53\x48\x81\xec"
        and exact_boundary
    )
    frame_size = total_sub_rsp if saw_sub_rsp else None
    stack_aligned_mod16 = (
        saw_sub_rsp and total_sub_rsp > 0 and ((push_count * 8 + 8 + total_sub_rsp) % 16 == 0)
    )
    if not exact_boundary:
        safe = False
        warnings.append("Prologue instructions do NOT land cleanly on byte 19 boundary!")
    if saw_sub_rsp and not stack_aligned_mod16:
        warnings.append(
            f"Win64 stack alignment check unexpected: {push_count} pushes + 8 + {total_sub_rsp:#x} != 0 (mod 16)"
        )
    prologue_audit_ok = safe and exact_boundary and (not saw_sub_rsp or stack_aligned_mod16)

    return {
        "bytes_hex": prologue.hex(" "),
        "bytes": list(prologue),
        "instructions": insns,
        "exact_19b_boundary": exact_boundary,
        "rip_rel_safe_verified": safe and exact_boundary,
        "prologue_audit_ok": prologue_audit_ok,
        "canonical_8push_sub_rsp": canonical_8push_sub,
        "frame_size": frame_size,
        "stack_aligned_mod16": stack_aligned_mod16,
        "warnings": warnings,
    }


def _strip_rust_comments(src: str) -> str:
    """Strip Rust `//` and `/* ... */` comments while preserving string literals (`"..."`, `r#"..."#`)."""
    out: list[str] = []
    i = 0
    n = len(src)
    while i < n:
        ch = src[i]
        # Raw string literal: r"..." or r#"..."# (preceded by non-identifier char)
        if ch == "r" and (i == 0 or not (src[i - 1].isalnum() or src[i - 1] == "_")):
            j = i + 1
            while j < n and src[j] == "#":
                j += 1
            if j < n and src[j] == '"':
                hashes = j - (i + 1)
                end_delim = '"' + ("#" * hashes)
                end_idx = src.find(end_delim, j + 1)
                if end_idx == -1:
                    out.append(src[i:])
                    break
                out.append(src[i : end_idx + len(end_delim)])
                i = end_idx + len(end_delim)
                continue
        # Standard quoted string literal (respecting `\"` and `\\`)
        if ch == '"':
            j = i + 1
            while j < n:
                if src[j] == "\\" and j + 1 < n:
                    j += 2
                    continue
                if src[j] == '"':
                    j += 1
                    break
                j += 1
            out.append(src[i:j])
            i = j
            continue
        # Line comment `// ...`
        if ch == "/" and i + 1 < n and src[i + 1] == "/":
            nl = src.find("\n", i + 2)
            if nl == -1:
                break
            out.append("\n")
            i = nl + 1
            continue
        # Nested block comment `/* ... */`
        if ch == "/" and i + 1 < n and src[i + 1] == "*":
            depth = 1
            j = i + 2
            while j < n and depth > 0:
                if src[j : j + 2] == "/*":
                    depth += 1
                    j += 2
                elif src[j : j + 2] == "*/":
                    depth -= 1
                    j += 2
                else:
                    if src[j] == "\n":
                        out.append("\n")
                    j += 1
            i = j
            continue
        out.append(ch)
        i += 1
    return "".join(out)


def parse_profiles_rs(profiles_path: Path) -> list[dict[str, Any]]:
    """Parse all `pub const <NAME>: BuildProfile = BuildProfile { ... };` entries from `profiles.rs`."""
    src = profiles_path.read_text(encoding="utf-8")
    src_no_comments = _strip_rust_comments(src)

    # Resolve file-local byte-array constants (e.g. `const PROLOGUE_RCA_27_2_0: [u8; ...] = [...];`)
    byte_array_consts: dict[str, list[int]] = {}
    const_arr_re = re.compile(
        r"\bconst\s+(?P<name>[A-Z0-9_]+)\s*:\s*\[u8\s*;[^\]]+\]\s*=\s*\[(?P<vals>.*?)\]\s*;",
        re.DOTALL,
    )
    for cm in const_arr_re.finditer(src_no_comments):
        byte_array_consts[cm.group("name")] = [
            int(x.replace("_", ""), 16) for x in re.findall(r"0x[0-9A-Fa-f_]+", cm.group("vals"))
        ]

    pattern = re.compile(
        r"pub\s+const\s+(?P<const_name>[A-Z0-9_]+)\s*:\s*BuildProfile\s*=\s*BuildProfile\s*\{(?P<body>.*?)\n\};",
        re.DOTALL,
    )
    parsed: list[dict[str, Any]] = []
    for m in pattern.finditer(src_no_comments):
        const_name = m.group("const_name")
        body = m.group("body")

        def get_str(field: str) -> str:
            sm = re.search(rf'\b{field}\s*:\s*"([^"]*)"', body)
            return sm.group(1) if sm else ""

        def get_hex(field: str) -> int | None:
            hm = re.search(rf"\b{field}\s*:\s*(0x[0-9A-Fa-f_]+)", body)
            return int(hm.group(1).replace("_", ""), 16) if hm else None

        def get_hex_array(field: str) -> list[int]:
            am = re.search(rf"\b{field}\s*:\s*\[(.*?)\]", body, re.DOTALL)
            if am:
                return [
                    int(x.replace("_", ""), 16)
                    for x in re.findall(r"0x[0-9A-Fa-f_]+", am.group(1))
                ]
            im = re.search(rf"\b{field}\s*:\s*([A-Z0-9_]+)\s*,", body)
            if im and im.group(1) in byte_array_consts:
                return list(byte_array_consts[im.group(1)])
            return []

        scope_m = re.search(r"\bscope\s*:\s*ScopeProfile\s*\{(.*?)\}", body, re.DOTALL)
        scope_vals: dict[str, int] = {}
        if scope_m:
            for k, v in re.findall(r"(\w+)\s*:\s*(0x[0-9A-Fa-f_]+)", scope_m.group(1)):
                scope_vals[k] = int(v.replace("_", ""), 16)

        parsed.append(
            {
                "const_name": const_name,
                "id": get_str("id"),
                "display_name": get_str("display_name"),
                "pe_timestamp": get_hex("pe_timestamp"),
                "size_of_image": get_hex("size_of_image"),
                "rva_rca_solver": get_hex("rva_rca_solver"),
                "rva_alloc_wrapper": get_hex("rva_alloc_wrapper"),
                "prologue_rca": get_hex_array("prologue_rca"),
                "prologue_alloc": get_hex_array("prologue_alloc"),
                "rca_passthrough_ret_rvas": get_hex_array("rca_passthrough_ret_rvas"),
                "scope": scope_vals,
            }
        )
    return parsed


def verify_against_profiles_rs(
    report: dict[str, Any], profiles_path: Path
) -> dict[str, Any]:
    """Verify discovered PE identity, all 21 RVAs, and both 19B prologues against `profiles.rs`."""
    entries = parse_profiles_rs(profiles_path)
    ts = report["pe"]["pe_timestamp"]
    soi = report["pe"]["size_of_image"]

    matched_entry = next(
        (e for e in entries if e["pe_timestamp"] == ts and e["size_of_image"] == soi),
        None,
    )
    if matched_entry is None:
        return {
            "ok": False,
            "matched_const": None,
            "error": (
                f"No BuildProfile in {profiles_path} matched PE (TS={ts:#x}, SOI={soi:#x}). "
                f"Available: {[(e['const_name'], hex(e['pe_timestamp'] or 0), hex(e['size_of_image'] or 0)) for e in entries]}"
            ),
            "pe_matches": 0,
            "rva_matches": 0,
            "prologue_matches": 0,
            "mismatches": ["PE identity not present in profiles.rs"],
        }

    mismatches: list[str] = []
    pe_matches = 0
    if matched_entry["pe_timestamp"] == ts:
        pe_matches += 1
    else:
        mismatches.append(f"pe_timestamp: got {ts:#x}, expected {matched_entry['pe_timestamp']:#x}")
    if matched_entry["size_of_image"] == soi:
        pe_matches += 1
    else:
        mismatches.append(f"size_of_image: got {soi:#x}, expected {matched_entry['size_of_image']:#x}")

    rva_matches = 0
    disc = report["profile"]

    for key in ("rva_rca_solver", "rva_alloc_wrapper"):
        if disc[key] == matched_entry[key]:
            rva_matches += 1
        else:
            mismatches.append(f"{key}: got {disc[key]:#x}, expected {matched_entry[key]:#x}")

    disc_pts = disc["rca_passthrough_ret_rvas"]
    exp_pts = matched_entry["rca_passthrough_ret_rvas"]
    for idx in range(5):
        got_v = disc_pts[idx]
        exp_v = exp_pts[idx] if idx < len(exp_pts) else None
        if got_v == exp_v:
            rva_matches += 1
        else:
            mismatches.append(
                f"rca_passthrough_ret_rvas[{idx}]: got {got_v:#x}, expected {hex(exp_v) if exp_v is not None else None}"
            )

    scope_keys = ("current_human_person",) + tuple(f for f, _, _ in RTTI_SPECS)
    for sk in scope_keys:
        got_v = disc["scope"][sk]
        exp_v = matched_entry["scope"].get(sk)
        if got_v == exp_v:
            rva_matches += 1
        else:
            mismatches.append(
                f"scope.{sk}: got {got_v:#x}, expected {hex(exp_v) if exp_v is not None else None}"
            )

    prologue_matches = 0
    for pk in ("prologue_rca", "prologue_alloc"):
        got_p = disc[pk]
        exp_p = matched_entry[pk]
        if got_p == exp_p:
            prologue_matches += 1
        else:
            mismatches.append(f"{pk}: got {bytes(got_p).hex(' ')}, expected {bytes(exp_p).hex(' ')}")

    ok = pe_matches == 2 and rva_matches == 21 and prologue_matches == 2 and not mismatches
    return {
        "ok": ok,
        "matched_const": matched_entry["const_name"],
        "matched_id": matched_entry["id"],
        "matched_display_name": matched_entry["display_name"],
        "pe_matches": pe_matches,
        "rva_matches": rva_matches,
        "prologue_matches": prologue_matches,
        "mismatches": mismatches,
    }


def render_rust_snippet(
    report: dict[str, Any], const_name: str, profile_id: str, display_name: str
) -> str:
    """Format a ready-to-paste Rust `BuildProfile` constant matching `profiles.rs` conventions."""
    p = report["profile"]
    pe = report["pe"]
    rca_frame = report["prologues"]["rca"]["frame_size"]
    alloc_frame = report["prologues"]["alloc"]["frame_size"]

    def fmt_byte_array(arr: list[int]) -> str:
        line1 = ", ".join(f"0x{b:02X}" for b in arr[:15]) + ","
        line2 = ", ".join(f"0x{b:02X}" for b in arr[15:]) + ","
        return f"        {line1}\n        {line2}"

    pts = p["rca_passthrough_ret_rvas"]
    sc = p["scope"]
    rca_comment = (
        f"8× push + `sub rsp, {rca_frame:#x}`" if rca_frame is not None else "AUDIT PROLOGUE!"
    )
    alloc_comment = (
        f"8× push + `sub rsp, {alloc_frame:#x}`" if alloc_frame is not None else "AUDIT PROLOGUE!"
    )

    return "\n".join(
        [
            f"/// Candidate FM27 profile (`game_plugin.dll` `TS={pe['pe_timestamp']:#x}`, `SOI={pe['size_of_image']:#x}`).",
            f"/// SHA-256: `{pe['sha256'] or 'skipped'}`",
            f"pub const {const_name}: BuildProfile = BuildProfile {{",
            f'    id: "{profile_id}",',
            f'    display_name: "{display_name}",',
            f"    pe_timestamp: {fmt_hex_u32(pe['pe_timestamp'])},",
            f"    size_of_image: {fmt_hex_u32(pe['size_of_image'])},",
            f"    rva_rca_solver: {fmt_hex_rva(p['rva_rca_solver'])},",
            f"    rva_alloc_wrapper: {fmt_hex_rva(p['rva_alloc_wrapper'])},",
            f"    // {rca_comment}",
            "    prologue_rca: [",
            fmt_byte_array(p["prologue_rca"]),
            "    ],",
            f"    // {alloc_comment}",
            "    prologue_alloc: [",
            fmt_byte_array(p["prologue_alloc"]),
            "    ],",
            "    rca_passthrough_ret_rvas: [",
            f"        {fmt_hex_rva(pts[0])}, // player_dev_loop annual best_pos (+0x270) recalc",
            f"        {fmt_hex_rva(pts[1])}, // position-retraining recommendation ranking",
            f"        {fmt_hex_rva(pts[2])}, // severe-injury RCA_before (GK)",
            f"        {fmt_hex_rva(pts[3])}, // severe-injury RCA_before (outfield loop)",
            f"        {fmt_hex_rva(pts[4])}, // severe-injury RCA_after - RCA_before",
            "    ],",
            "    scope: ScopeProfile {",
            f"        current_human_person: {fmt_hex_rva(sc['current_human_person'])},",
            f"        human_vtable: {fmt_hex_rva(sc['human_vtable'])},",
            f"        team_vtable: {fmt_hex_rva(sc['team_vtable'])},",
            f"        club_vtable: {fmt_hex_rva(sc['club_vtable'])},",
            f"        player_vtable: {fmt_hex_rva(sc['player_vtable'])},",
            f"        player_person_vtable: {fmt_hex_rva(sc['player_person_vtable'])},",
            f"        player_staff_vtable: {fmt_hex_rva(sc['player_staff_vtable'])},",
            f"        player_staff_person_vtable: {fmt_hex_rva(sc['player_staff_person_vtable'])},",
            f"        full_vtable: {fmt_hex_rva(sc['full_vtable'])},",
            f"        basic_vtable: {fmt_hex_rva(sc['basic_vtable'])},",
            f"        loan_vtable: {fmt_hex_rva(sc['loan_vtable'])},",
            f"        trial_vtable: {fmt_hex_rva(sc['trial_vtable'])},",
            f"        youth_trial_vtable: {fmt_hex_rva(sc['youth_trial_vtable'])},",
            f"        b_club_vtable: {fmt_hex_rva(sc['b_club_vtable'])},",
            "    },",
            "};",
        ]
    )


def discover_profile(dll_path: Path, compute_sha256: bool = True) -> dict[str, Any]:
    """Run full blind discovery on `game_plugin.dll` with strict RWX exclusion & fail-closed checks."""
    t_start = time.perf_counter()

    with PeImage(dll_path) as pe:
        starts, funcs = load_pdata(pe)
        ro_buffers = [(s, pe.section_bytes(s, "R--")) for s in pe.ro_sections]
        vtables, rtti_details = discover_rtti_vtables(pe, ro_buffers=ro_buffers)

        code_buffers = [(s, pe.section_bytes(s, "R-X")) for s in pe.code_sections]

        rca_rva, rca_meta = discover_rca_solver(pe, code_buffers, starts, funcs)
        cg = discover_callgraph_targets(pe, code_buffers, starts, funcs, rca_rva)
        chp_rva, chp_meta = discover_current_human_person(pe, code_buffers)

        # Completeness checks (E9 / LEA / RO qword) on both hook targets
        rca_indirect = check_indirect_refs(pe, code_buffers, ro_buffers, rca_rva)
        alloc_indirect = check_indirect_refs(pe, code_buffers, ro_buffers, cg["rva_alloc_wrapper"])

        # Extract & statically verify both 19-byte prologues
        prol_rca_raw = pe.read_rva(rca_rva, PATCH_LEN)
        prol_alloc_raw = pe.read_rva(cg["rva_alloc_wrapper"], PATCH_LEN)
        if prol_rca_raw is None or prol_alloc_raw is None:
            raise DiscoveryError("Failed to read 19-byte hook prologues from code section.")
        prol_rca_info = analyze_prologue_19(prol_rca_raw)
        prol_alloc_info = analyze_prologue_19(prol_alloc_raw)

        # Assemble all 21 RVAs & verify zero overlap with excluded RWX Denuvo sections
        scope = {"current_human_person": chp_rva, **vtables}
        all_21_rvas = (
            [rca_rva, cg["rva_alloc_wrapper"]]
            + cg["rca_passthrough_ret_rvas"]
            + [chp_rva]
            + [vtables[f] for f, _, _ in RTTI_SPECS]
        )
        rwx_overlaps = [r for r in all_21_rvas if pe.in_rwx_rva(r)]
        if rwx_overlaps:
            raise DiscoveryError(
                f"SAFETY VIOLATION: {len(rwx_overlaps)} discovered RVA(s) overlap excluded W+X section(s): "
                f"{[hex(r) for r in rwx_overlaps]}"
            )
        if len(set(all_21_rvas)) != 21:
            raise DiscoveryError(
                f"Expected 21 distinct RVAs, found {len(set(all_21_rvas))} unique values!"
            )

        t_scan_ms = round((time.perf_counter() - t_start) * 1000.0, 2)
        sha256_hex = pe.compute_file_sha256() if compute_sha256 else None
        t_total_ms = round((time.perf_counter() - t_start) * 1000.0, 2)

        audit_warnings: list[str] = []
        if not cg["expected_callers_ok"] or not cg["expected_funcs_ok"]:
            audit_warnings.append(
                f"CALL-GRAPH DRIFT: found {cg['total_callers']} callers across {cg['caller_func_count']} "
                f"functions (27.2.0 baseline: {EXPECTED_RCA_CALLER_COUNT} callers / "
                f"{EXPECTED_RCA_CALLER_FUNC_COUNT} functions). Audit EVERY new caller before shipping!"
            )
        if any(v != 0 for v in rca_indirect.values()):
            audit_warnings.append(f"Non-zero indirect/tail refs to rva_rca_solver: {rca_indirect}")
        if any(v != 0 for v in alloc_indirect.values()):
            audit_warnings.append(f"Non-zero indirect/tail refs to rva_alloc_wrapper: {alloc_indirect}")
        if not prol_rca_info["rip_rel_safe_verified"]:
            audit_warnings.append("prologue_rca FAILED static RIP-relative / 19B boundary check!")
        audit_warnings.extend(f"prologue_rca: {w}" for w in prol_rca_info["warnings"])
        if not prol_alloc_info["rip_rel_safe_verified"]:
            audit_warnings.append("prologue_alloc FAILED static RIP-relative / 19B boundary check!")
        audit_warnings.extend(f"prologue_alloc: {w}" for w in prol_alloc_info["warnings"])

        return {
            "pe": {
                "path": str(dll_path),
                "file_size": pe.file_size,
                "pe_timestamp": pe.pe_timestamp,
                "size_of_image": pe.size_of_image,
                "image_base": pe.image_base,
                "sha256": sha256_hex,
                "section_count": len(pe.sections),
                "pdata_rva": pe.pdata_rva,
                "pdata_func_count": len(funcs),
                "rwx_excluded_sections": [
                    {
                        "index": s.index,
                        "name": s.name,
                        "flags": s.flags,
                        "va": s.va,
                        "vsize": s.vsize,
                        "raw_size": s.raw_size,
                    }
                    for s in pe.rwx_sections
                ],
                "rwx_bytes_scanned": pe.rwx_bytes_scanned,
                "rwx_rva_overlaps": len(rwx_overlaps),
                "scanned_bytes_by_role": dict(pe.scanned_bytes_by_role),
            },
            "profile": {
                "rva_rca_solver": rca_rva,
                "rva_alloc_wrapper": cg["rva_alloc_wrapper"],
                "prologue_rca": prol_rca_info["bytes"],
                "prologue_alloc": prol_alloc_info["bytes"],
                "rca_passthrough_ret_rvas": cg["rca_passthrough_ret_rvas"],
                "scope": scope,
            },
            "diagnostics": {
                "scan_ms": t_scan_ms,
                "total_ms": t_total_ms,
                "rca_anchor": rca_meta,
                "rca_indirect_refs": rca_indirect,
                "alloc_indirect_refs": alloc_indirect,
                "call_graph": {
                    "total_callers": cg["total_callers"],
                    "caller_func_count": cg["caller_func_count"],
                    "expected_callers_ok": cg["expected_callers_ok"],
                    "expected_funcs_ok": cg["expected_funcs_ok"],
                    "injury_slot_assumption": cg["injury_slot_assumption"],
                    "caller_functions": cg["caller_functions"],
                },
                "current_human_person": chp_meta,
                "rtti": rtti_details,
            },
            "prologues": {
                "rca": prol_rca_info,
                "alloc": prol_alloc_info,
            },
            "audit_warnings": audit_warnings,
        }


def print_human_report(
    report: dict[str, Any],
    rust_snippet: str,
    verify_res: dict[str, Any] | None,
) -> None:
    pe = report["pe"]
    diag = report["diagnostics"]
    cg = diag["call_graph"]
    prol_rca = report["prologues"]["rca"]
    prol_alloc = report["prologues"]["alloc"]

    print("=" * 84)
    print("FM27 FOOT-FREE CA — OFFLINE BLIND PROFILE DISCOVERY REPORT")
    print("=" * 84)
    print(f"Binary          : {pe['path']}")
    print(f"File Size       : {pe['file_size']:,} bytes ({pe['file_size'] / (1024 * 1024):.2f} MiB)")
    print(f"PE Identity     : TimeDateStamp={pe['pe_timestamp']:#010x}  SizeOfImage={pe['size_of_image']:#010x}")
    print(f"ImageBase       : {pe['image_base']:#x}  |  .pdata funcs: {pe['pdata_func_count']:,}")
    if pe["sha256"]:
        print(f"SHA-256 (file)  : {pe['sha256']}  (whole-file disk digest; pass --no-sha256 to skip)")
    print(f"Scan Timing     : {diag['scan_ms']:.1f} ms (total incl. SHA-256: {diag['total_ms']:.1f} ms)")
    print(
        f"Denuvo Isolation: {len(pe['rwx_excluded_sections'])} W+X section(s) skipped during PE scan, "
        f"rwx_bytes_scanned={pe['rwx_bytes_scanned']}, rwx_rva_overlaps={pe['rwx_rva_overlaps']}/21"
    )
    for rs in pe["rwx_excluded_sections"]:
        print(
            f"  [EXCLUDED W+X] sec[{rs['index']:2d}] {rs['name']:8s} flags={rs['flags']} "
            f"va={rs['va']:#x} raw={rs['raw_size'] / (1024 * 1024):.2f} MiB (0 bytes scanned)"
        )

    print("\n--- 1. MSVC x64 RTTI Vtables (13/13 unique, zero fixed deltas) ---")
    for field, _, _ in RTTI_SPECS:
        d = diag["rtti"][field]
        vtordisp_note = " [virtual-base vtordisp]" if d["col_cd_offset"] != 0 else ""
        print(
            f"  {field:28s} = {fmt_hex_rva(d['rva'])}  "
            f"(COL.off={d['col_offset']:#05x}, cdOff={d['col_cd_offset']:#x}{vtordisp_note})  {d['mangled_name']}"
        )

    print("\n--- 2. Hooks, current_human_person & 29-Caller / 9-Function Graph ---")
    chp = diag["current_human_person"]
    print(
        f"  rva_rca_solver               = {fmt_hex_rva(report['profile']['rva_rca_solver'])}  "
        f"[{diag['rca_anchor']['anchor_mode']}; cands={diag['rca_anchor']['prologue_candidates']} -> 1]"
    )
    print(
        f"  rva_alloc_wrapper            = {fmt_hex_rva(report['profile']['rva_alloc_wrapper'])}  "
        f"[indirect refs: rca={diag['rca_indirect_refs']}, alloc={diag['alloc_indirect_refs']}]"
    )
    print(
        f"  current_human_person         = {fmt_hex_rva(chp['rva'])}  "
        f"[XREF-A={chp['xref_a']:#x}, XREF-B={chp['xref_b']:#x}, sec={chp['section']} ({chp['section_flags']}), "
        f"bss={chp['in_uninitialized_bss']}]"
    )
    print(
        f"  RCA caller graph             = {cg['total_callers']} direct E8 callers across "
        f"{cg['caller_func_count']} .pdata functions "
        f"(expected {EXPECTED_RCA_CALLER_COUNT}/{EXPECTED_RCA_CALLER_FUNC_COUNT}: "
        f"{'OK' if cg['expected_callers_ok'] and cg['expected_funcs_ok'] else 'DRIFT!'})"
    )
    for idx, fn in enumerate(cg["caller_functions"], start=1):
        rets_preview = ", ".join(f"{r:#x}" for r in fn["ret_rvas"][:4])
        if len(fn["ret_rvas"]) > 4:
            rets_preview += f", ... (+{len(fn['ret_rvas']) - 4} more)"
        print(
            f"    [{idx}] {fn['func_start']:#010x}..{fn['func_end']:#010x} "
            f"({fn['func_size']:6d} B, {fn['caller_count']:2d} calls) -> {fn['role']}"
        )
        print(f"        ret RVAs: {rets_preview}")

    print("\n--- 3. Static 19-Byte Prologue Verification (PreparedTrampoline RIP-rel Safety) ---")
    for lbl, pinfo in (("prologue_rca", prol_rca), ("prologue_alloc", prol_alloc)):
        status = "PASS" if pinfo["prologue_audit_ok"] else "AUDIT REQUIRED!"
        print(
            f"  {lbl:15s}: [{status}] canonical={pinfo['canonical_8push_sub_rsp']} "
            f"frame={hex(pinfo['frame_size']) if pinfo['frame_size'] is not None else 'N/A'} "
            f"aligned_mod16={pinfo['stack_aligned_mod16']}"
        )
        print(f"    bytes: {pinfo['bytes_hex']}")
        print(f"    insns: {' ; '.join(pinfo['instructions'])}")
        for w in pinfo["warnings"]:
            print(f"    WARNING: {w}")

    if verify_res is not None:
        print("\n--- 4. Verification Against profiles.rs ---")
        if verify_res["ok"]:
            print(
                f"  [PASS] 100% EXACT MATCH vs `{verify_res['matched_const']}` (`{verify_res['matched_id']}`): "
                f"PE identity {verify_res['pe_matches']}/2 | "
                f"RVAs {verify_res['rva_matches']}/21 | "
                f"19B prologues {verify_res['prologue_matches']}/2"
            )
        else:
            print(f"  [FAIL] Verification FAILED against profiles.rs!")
            if verify_res.get("error"):
                print(f"    Error: {verify_res['error']}")
            for mm in verify_res.get("mismatches", []):
                print(f"    MISMATCH: {mm}")

    print("\n--- 5. Ready-to-Paste Rust `BuildProfile` Snippet ---")
    print(rust_snippet)

    print("\n" + "!" * 84)
    print("!!! MANDATORY HUMAN-AUDIT CHECKLIST BEFORE COMMITTING A NEW BUILD PROFILE !!!")
    print("!" * 84)
    print("  [ ] 1. PROLOGUES (19B PreparedTrampoline — NO INSTRUCTION RELOCATION):")
    print("         Disassemble both `rva_rca_solver` and `rva_alloc_wrapper` at [0..19) and")
    print("         confirm ZERO RIP-relative operands, ZERO relative branches/calls, and an")
    print("         EXACT instruction boundary at byte +19 (Win64 frame aligned mod 16).")
    print("  [ ] 2. ALL 5 PASSTHROUGH SITES & ATOMIC 3-SITE SEVERE-INJURY GROUP:")
    print(f"         Structural assumption matched: `{cg['injury_slot_assumption']}`.")
    print("         Confirm all 3 severe-injury sites (GK before, outfield before, after) sit")
    print("         in the same function and share RCA_before -> (RCA_after - RCA_before),")
    print("         confirm `pt_annual_best_pos` (NOT monthly growth sites r1/r2), and confirm")
    print("         `pt_pos_retrain` versatility bitmask ranking. NEVER ship 2/3 injury sites!")
    print("  [ ] 3. CALL-GRAPH COMPLETENESS (NO UN-AUDITED 30th CALLER):")
    print(
        f"         Verify all {cg['total_callers']} callers across {cg['caller_func_count']} functions "
        f"(and E9={diag['rca_indirect_refs']['e9']}, LEA={diag['rca_indirect_refs']['lea']}, "
        f"RO_qword={diag['rca_indirect_refs']['ro_qword']}) — if a new patch added a 30th caller,"
    )
    print("         audit whether it needs passthrough before enabling the new profile.")
    print("  [ ] 4. STRUCT & RTTI OFFSET PARITY:")
    print("         Confirm `COL.offset` values (HUMAN=0x440, ACTUAL_PLAYER=0x288,")
    print("         ACTUAL_PLAYER_AND_NON_PLAYER=0x380) still match `scope.rs` constants.")
    if report["audit_warnings"]:
        print("\n  *** ACTIVE AUDIT WARNINGS ***")
        for w in report["audit_warnings"]:
            print(f"    * {w}")
    print("!" * 84)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Offline blind BuildProfile discovery tool for FM27 game_plugin.dll (zero hardcoded RVAs)."
    )
    parser.add_argument("dll_path", type=Path, help="Path to FM27 game_plugin.dll (read-only)")
    parser.add_argument(
        "--verify-against",
        type=Path,
        default=None,
        help="Optional path to profiles.rs to verify 21/21 RVAs + 2/2 PE identity + 2/2 prologues",
    )
    parser.add_argument(
        "--json",
        action="store_true",
        help="Emit machine-readable JSON report to stdout instead of formatted text",
    )
    parser.add_argument(
        "--no-sha256",
        action="store_true",
        help="Skip full-file SHA-256 digest computation for faster iteration",
    )
    parser.add_argument(
        "--allow-audit-warnings",
        action="store_true",
        help="Return exit code 0 even if fail-closed audit warnings (e.g. caller-count drift or non-canonical prologue) are emitted",
    )
    parser.add_argument(
        "--const-name",
        default="CANDIDATE_27_X_X",
        help="Rust constant name for generated BuildProfile snippet",
    )
    parser.add_argument(
        "--profile-id",
        default="candidate-27.x.x",
        help="Profile `id` string for generated BuildProfile snippet",
    )
    parser.add_argument(
        "--display-name",
        default="FM27 27.x.x (Candidate — AUDIT BEFORE SHIPPING)",
        help="Profile `display_name` string for generated BuildProfile snippet",
    )
    args = parser.parse_args(argv)

    if not args.dll_path.is_file():
        print(f"ERROR: game_plugin.dll not found: {args.dll_path}", file=sys.stderr)
        return 2

    try:
        report = discover_profile(args.dll_path, compute_sha256=not args.no_sha256)
    except DiscoveryError as exc:
        print(f"DISCOVERY FAILED (fail-closed): {exc}", file=sys.stderr)
        return 1

    verify_res: dict[str, Any] | None = None
    if args.verify_against is not None:
        if not args.verify_against.is_file():
            print(f"ERROR: --verify-against file not found: {args.verify_against}", file=sys.stderr)
            return 2
        verify_res = verify_against_profiles_rs(report, args.verify_against)
        report["verification"] = verify_res

    const_name = args.const_name
    profile_id = args.profile_id
    display_name = args.display_name
    if verify_res and verify_res.get("matched_const"):
        if args.const_name == "CANDIDATE_27_X_X":
            const_name = verify_res["matched_const"]
        if args.profile_id == "candidate-27.x.x":
            profile_id = verify_res["matched_id"]
        if args.display_name == "FM27 27.x.x (Candidate — AUDIT BEFORE SHIPPING)":
            display_name = verify_res.get("matched_display_name") or display_name

    rust_snippet = render_rust_snippet(report, const_name, profile_id, display_name)
    report["rust_snippet"] = rust_snippet

    if args.json:
        print(json.dumps(report, indent=2))
    else:
        print_human_report(report, rust_snippet, verify_res)

    if verify_res is not None and not verify_res["ok"]:
        return 1
    if report["audit_warnings"] and not args.allow_audit_warnings:
        return 3
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
