# FM27 Foot-Free CA (`v1.2.1`)

**English** · [繁體中文](docs/README.zh-TW.md) · [简体中文](docs/README.zh-CN.md) · [한국어](docs/README.ko.md) · [日本語](docs/README.ja.md)

The same DLL includes four verified build profiles and fully supports **Football Manager 27 `27.2.1+2536568` and `27.2.0+2531741` on both Steam and Xbox PC Game Pass**.

FM27 Foot-Free CA is an open-source BepInEx 6 native plugin that removes (or lowers) the Current Ability (CA) attribute budget eaten up by left/right foot ratings. It leaves one-footed stars untouched, never reduces or directly rewrites saved CA, and ships with two built-in presets (**Full 1/20** and **Mild 10/20**) that hot-reload in ~1 second without restarting the game.

![FM27 Foot-Free CA — Zero Weak-Foot CA Tax](assets/docs/banner-hero.png)

---

## Why vanilla FM27 penalizes two-footed players

In vanilla FM27's Recommended Current Ability (RCA) calculation and attribute allocator, weak-foot ability takes a heavy bite out of a player's CA budget:

- A **20/20 two-footed striker** pays roughly **34–39 CA** just for their weak foot, leaving noticeably lower technical, mental, and physical attributes than a one-footed striker on the exact same CA.
- Training a wonderkid's weak foot (`1 → 9`, the vanilla training cap) quietly drains other attributes over time to pay for the extra foot rating.
- Players whose stronger foot is `< 20` (internal raw `< 100`) also hit a vanilla double-weighting cliff inside the native RCA solver.

**FM27 Foot-Free CA** hooks the native RCA solver and attribute allocator (`0x17B2850` and `0x17BC710` on Steam `27.2.1`; see the PE table below for other builds) using the **`F2-CliffSafe`** algorithm: weak-foot CA tax is removed cleanly on a stack shadow copy, real foot ratings and positional familiarity are never overwritten, and attributes naturally rebalance on each player's next monthly development tick.

---

## Choose your mode (hot-reloads within ~1s via `foot_ca_free.cfg`)

Edit `foot_ca_free.cfg` at any time — changes hot-reload within ~1 second while FM27 is running (invalid syntax is ignored while keeping the last valid setup active; deleting the file switches cleanly to `mode off`).

| Mode (`foot_ca_free.cfg`) | Billing Threshold | CA Freed (20/20 Striker) | Is Vanilla `1→9` Weak-Foot Training Free? | Best For |
|---|---|---:|---|---|
| **`mode full`** *(Full Foot-Free)* | `1/20` | **~34–39 CA** | **Yes — 100% free** (zero drain on other attributes) | Zero CA cost for footedness; wonderkid weak-foot training completely free |
| **`mode mild`** *(Mild Relief)* | `10/20` | **~16 CA** | No *(vanilla training caps at `9/20`)* | Removing the extra tax on naturally two-footed players (plus fixing the strong-foot `< 20` cliff) while keeping attributes grounded |
| **`mode custom N`** | `N/20` (`1..20`) | Scales with `N` | Free above `N` (`N→9` when `N < 9`) | Custom weak-foot threshold (still `F2-CliffSafe` protected) |
| **`mode observe`** | Dry-run only | `0` | — | First-launch verification (0 mutations; logs hook hit counts only) |
| **`mode off`** | Disabled | `0` | — | Temporarily returning to vanilla FM27 without uninstalling |

### Scope (`scope` directive)

- **`scope global`** *(default)*: Applies worldwide across your club, AI clubs, and future newgens — covering all 29 native RCA call sites (applying Foot-Free CA to growth, allocation, and UI/In-Game Editor previews while passing the 5 protected `best_pos`, retraining, and severe-injury sites through to vanilla).
- **`scope human_club`**: Applies only to active squad players currently playing for your managed club (recognizes all 6 club contract types — full, basic/amateur, loaned-in, trial, youth trial, and B-team — plus player-staff; excludes loaned-out players and national teams). Monthly growth, position training, and attribute allocation all apply normally; only UI / In-Game Editor RCA preview queries (`ACTUAL_PLAYER::get_property`) fall back to vanilla RCA because they pass a stack copy without club contract pointers (use `scope global` if you want UI previews to match too).

---

## How it works under the hood

```mermaid
flowchart LR
    A["game_plugin.dll (Steam 27.2.1 / 27.2.0 & XGP 27.2.1 / 27.2.0)"] --> B["Multi-Build PE (TS, SOI) + Per-Build 19B Prologue Gate"]
    B --> C["RCA Solver Hook (0x17B2850 / 0x17B2410 / 0x165B3E0 / 0x165A1A0)"]
    B --> D["Allocator Hook (0x17BC710 / 0x17BC2D0 / 0x16660D0 / 0x1664E90)"]

    C --> E{"Caller Return-Address Filter"}
    E -->|"best_pos / Retraining / Severe Injury (5 sites)"| F["Pass Through Vanilla Real-Foot RCA"]
    E -->|"Growth / Allocation / UI Previews"| G["Stack Shadow Copy + F2-CliffSafe"]

    D --> H["Pre-Resolve best_pos on Real Feet"]
    H --> I["Lock param_3=1 + Guard +0x1B8 Foot Temp Mods"]
    I --> J["Copy Back Non-Foot Slots Only (15-38, 41-68)"]

    K["foot_ca_free.cfg (~1s Hot-Reload)"] -.-> C
    K -.-> D
```

---

## Installation

1. Make sure **BepInEx 6 (Unity IL2CPP x64)** is installed in your FM27 root directory (where `fm.exe` lives):
   - **Steam**: `<SteamLibrary>\steamapps\common\Football Manager 27\`
   - **Xbox PC Game Pass (XGP / Microsoft Store)**: typically `<Drive>:\XboxGames\Football Manager 27\Content\` (where `fm.exe` lives — legacy locked `WindowsApps` installs cannot be modded).
2. Download the release package you want from [Releases](https://github.com/aa66609/fm27-foot-ca-free/releases):
   - **All-in-One Bundle** *(contains both presets)*: `FM27FootCaFree-v1.2.1-all-in-one-win64.zip` — open either `1_Full_1of20` or `2_Mild_10of20` and copy its `BepInEx` folder into your FM27 root directory.
   - **Direct Extract — Full (`1/20`)**: `FM27FootCaFree-v1.2.1-full-1of20-win64.zip` — extract directly into your FM27 root directory.
   - **Direct Extract — Mild (`10/20`)**: `FM27FootCaFree-v1.2.1-mild-10of20-win64.zip` — extract directly into your FM27 root directory.
   *(Both editions contain the exact same DLLs and all preset templates in `presets\`; only the default `foot_ca_free.cfg` differs.)*
3. Confirm the final directory layout looks like this:
   ```text
   <FM27_GAME_DIR>\BepInEx\plugins\FM27FootCaFree\
   ├── FM27FootCaFree.dll        # BepInEx 6 (.NET 6 IL2CPP) loader
   ├── fm27_foot_ca_hook.dll     # x64 native Rust hook
   ├── foot_ca_free.cfg          # Hot-reloading config (~1s)
   └── presets\                  # full / mild / observe templates
   ```
4. Launch FM27 and load your save. Existing two-footed players will rebalance and gain attributes naturally on each player's next monthly update day (within 1–28 in-game days) with no manual save edits needed.
   *(Edge-case note: for young or lower-division two-footed players with `CA <= 99`, vanilla's `max_RCA + 1` cap can hold positive CA growth back by 1 point during the single initial rebalancing month while attributes catch up; subsequent months proceed normally, and players with `CA >= 100` are unaffected.)*

---

## Verifying installation via `FM27FootCaFree.log`

After launching FM27 and advancing a day or opening a player profile, check `<FM27_GAME_DIR>\BepInEx\plugins\FM27FootCaFree\FM27FootCaFree.log`. Here’s a real example from a successful **FM27 27.2.0 (Steam)** run:

```text
[2026-12-12T02:03:35Z] [INFO] FM27 Foot-Free CA v1.1.0 native hook starting...
[2026-12-12T02:03:35Z] [INFO] Loaded foot_ca_free.cfg: mode=full scope=global
[2026-12-12T02:04:18Z] [INFO] Installed FM27 27.2.0 (Steam) Foot-Free CA v1.1.0 hooks on game_plugin.dll @ 0x7ff8c5650000: 0x17b2410 + 0x17bc2d0 (mode=full, scope=global)
[2026-12-12T02:05:14Z] [INFO] Active [0x17bc2d0]: alloc_hits=1 mode=full scope=global pos=0 ca=28 real_feet=(50,100) virt_feet=(5,100)
[2026-12-12T02:05:46Z] [INFO] Active [0x17b2410]: rca_hits=1 mode=full scope=global last_rca=77
```

> **Steam `27.2.1`**: Expect `FM27 27.2.1 (Steam)` with `0x17b2850 + 0x17bc710` on the install line, then `Active [0x17bc710]` / `Active [0x17b2850]`.
>
> **Xbox PC Game Pass `27.2.1`**: Expect `FM27 27.2.1 (Xbox Game Pass)` with `0x165b3e0 + 0x16660d0` on the install line, then `Active [0x16660d0]` / `Active [0x165b3e0]`.
>
> **Xbox PC Game Pass `27.2.0`**: Expect `FM27 27.2.0 (Xbox Game Pass)` with `0x165a1a0 + 0x1664e90` (and `Active [0x1664e90]` / `Active [0x165a1a0]`). First-time launches on XGP (e.g., Xbox Live / Gaming Services sign-in or cold boot) can take longer before `game_plugin.dll` finishes loading; the hook worker waits up to **600s** (logging an informational notice after 60s) before timing out.

| What you see | What it means & what to do |
|---|---|
| `Installed ... hooks` + `Active` (allocator / RCA):<br>Steam `27.2.1`: `0x17bc710` / `0x17b2850`<br>Steam `27.2.0`: `0x17bc2d0` / `0x17b2410`<br>XGP `27.2.1`: `0x16660d0` / `0x165b3e0`<br>XGP `27.2.0`: `0x1664e90` / `0x165a1a0` | Plugin is active and running normally. |
| `mode=off` or `mode=observe` | Check `foot_ca_free.cfg` and set `mode full` or `mode mild` (takes effect within ~1 second). |
| `Startup aborted due to config error` | Syntax error in `foot_ca_free.cfg` — copy a clean template from `presets\` and restart FM27. |
| `unsupported game_plugin.dll build` or `prologue mismatch` | FM27 updated and shifted native code; hooks stayed safely disabled to prevent a crash. Check Releases for an updated build. |
| No `FM27FootCaFree.log` created at all | BepInEx 6 (IL2CPP x64) did not load the plugin — check `<FM27_GAME_DIR>\BepInEx\LogOutput.log`. |

---

## Important: Why FMRTE / external editors show higher Recommended CA (not a bug!)

> [!IMPORTANT]
> **If you check players in an external editor such as FMRTE, seeing `Recommended CA` jump *above* `CA` (e.g. `+20–35 CA`) is NOT a bug — it is direct proof that Foot-Free CA is working!**

External editors like **FMRTE** read raw attributes and real foot ratings from memory and compute `Recommended CA` with **their own built-in vanilla formula** — they do **not** call FM27's hooked native RCA solver (Steam `27.2.1`: `0x17B2850`; Steam `27.2.0`: `0x17B2410`; XGP `27.2.1`: `0x165B3E0`; XGP `27.2.0`: `0x165A1A0`). Only FM27's built-in **In-Game Editor (IGE)** (with `scope global`) reads the hooked in-game RCA:

| Inspection Tool | Before a player's monthly rebalance (Day 1) | After attributes rebalance (Foot-Free CA active!) |
|---|---|---|
| **Built-in In-Game Editor (IGE, `scope global`)**<br>*(uses hooked in-game RCA)* | **Recommended CA `<` CA** *(shows freed weak-foot budget waiting to grow)* | **Recommended CA `≈` CA** *(freed budget has turned into attributes)* |
| **External Editors (FMRTE, etc.)**<br>*(uses external vanilla formula, unhooked)* | **Recommended CA `≈` CA** *(attributes have not rebalanced yet)* | **Recommended CA `>` CA by `+20–35` (expected — NOT a bug!)** |

- **Concrete example (`mode full`)**: Take an `18/20` two-footed attacking midfielder at `CA 165`. Once the allocator hook runs, the plugin frees roughly `+28 CA` of attribute budget while keeping saved `CA = 165` and real feet `18/20` untouched — so his actual technical/mental/physical attributes grow to match a vanilla `~193 CA` player. When FMRTE evaluates those newly boosted attributes *and* adds the vanilla `18/20` weak-foot tax back on top, FMRTE displays **`Recommended CA ≈ 193`** (`+28` higher than `CA 165`). Switching to `mode off` on a fresh load restores vanilla attributes (`Recommended CA ≈ 165`).
- **Why only some two-footed players jump on Day 1**: On a newly created save, only players initialized/rebalanced during database setup pass through the allocator immediately; other already-balanced two-footed players still show `Recommended CA ≈ CA` in FMRTE until you advance **~1 in-game month (1–28 days)** so each player hits their monthly attribute update day.

---

## Safety & mod compatibility

- **Zero harm to one-footed stars, best positions, transfer values, or severe injuries**: `F2-CliffSafe` preserves vanilla one-footed discounts while fixing the `< 20` strong-foot double-weighting cliff. A Win64 SEH-annotated caller return-address filter passes untouched vanilla real-foot RCA to 5 return RVAs per build. In order: annual `best_pos` recalculation, position-retraining recommendations, and three sites for permanent CA loss after severe injury:
  - Steam `27.2.1`: `0x37C6547`, `0x1771632`, `0x2F93E65` / `0x2F93EBE` / `0x2F957A5`
  - Steam `27.2.0`: `0x37C61D7`, `0x17711F2`, `0x2F93AF5` / `0x2F93B4E` / `0x2F95435`
  - XGP `27.2.1`: `0x343FA12`, `0x16204AA`, `0x2CB88C8` / `0x2CB892D` / `0x2CBB2D9`
  - XGP `27.2.0`: `0x343E872`, `0x161F26A`, `0x2CB7728` / `0x2CB778D` / `0x2CBA139`
- **Zero foot drift**: The allocator hook (Steam `27.2.1`: `0x17BC710`; Steam `27.2.0`: `0x17BC2D0`; XGP `27.2.1`: `0x16660D0`; XGP `27.2.0`: `0x1664E90`) pre-resolves `best_pos` (`+0x270`) on real feet, locks native foot adjustments (`param_3 = 1`, `step/20 == 0`), guards temporary foot modifiers at `player + 0x1B8`, runs on a stack shadow copy, and writes back **only** the 52 non-foot attribute slots (`15–38` and `41–68`) — never touching real left/right foot ratings (`39–40`) or positional familiarity (`0–14`).
- **Save-file safe & cleanly removable**: Never modifies `.fm` save structure. Remove the plugin folder at any time and your save loads normally; extra attribute points settle back to vanilla equilibrium on the next monthly update.
- **Coexists cleanly with other FM27 mods**:
  - **[FM27 Engine Tuner](https://github.com/aa66609/fm27-engine-tuner)**: Never writes out-of-range attributes or reduces saved CA, so it never trips Engine Tuner's safety latch or star-tier thresholds.
  - **Live editors (`fm27-studio`, etc.)**: To avoid hook overlap, the plugin hooks only the RCA solver and allocator wrapper, leaving the inner allocator core untouched:
    - Steam `27.2.1`: `0x17B2850` + `0x17BC710` (not `0x17B6480`)
    - Steam `27.2.0`: `0x17B2410` + `0x17BC2D0` (not `0x17B6040`)
    - XGP `27.2.1`: `0x165B3E0` + `0x16660D0` (not `0x165EEC0`)
    - XGP `27.2.0`: `0x165A1A0` + `0x1664E90` (not `0x165DC80`)
  - **UI skins (`Jonukas Skin Enhanced`, etc.)**: Zero plugin dependencies and zero hotkey conflicts.
- **Strict multi-build version gate**: Only installs hooks when `game_plugin.dll` matches a verified `(TimeDateStamp, SizeOfImage)` build profile **and** both exact per-build 19-byte function prologues. If a future game patch or unrecognized build shifts native code, hooks stay safely disabled instead of crashing:

| Platform & Game Build | PE `TimeDateStamp` | PE `SizeOfImage` | Native Hooks (RCA + Allocator) | Verified Build Profile |
|---|---|---|---|---|
| **Steam (`27.2.1+2536568`)** | `0x6B1BD38E` | `0x188FF000` | `0x17B2850` + `0x17BC710` | Per-build 19B prologues, 5 passthrough sites, 14 `scope.rs` RVAs |
| **Xbox PC Game Pass (`27.2.1+2536568`)** | `0x6B1BD113` | `0x178F4000` | `0x165B3E0` + `0x16660D0` | Per-build 19B prologues, 5 verified XGP passthrough sites, 14 verified XGP `scope.rs` RVAs |
| **Steam (`27.2.0+2531741`)** | `0x6B132166` | `0x17FCC000` | `0x17B2410` + `0x17BC2D0` | Per-build 19B prologues, 5 passthrough sites, 14 `scope.rs` RVAs |
| **Xbox PC Game Pass (`27.2.0+2531741`)** | `0x6B1323E5` | `0x17587000` | `0x165A1A0` + `0x1664E90` | Per-build 19B prologues, 5 verified XGP passthrough sites, 14 verified XGP `scope.rs` RVAs |

---

## Repository structure

```text
fm27-foot-ca-free/
├── Cargo.toml                         # 2-member Rust workspace
├── LICENSE                            # MIT License
├── README.md                          # English README (default)
├── docs/
│   ├── README.zh-TW.md                # Traditional Chinese
│   ├── README.zh-CN.md                # Simplified Chinese
│   ├── README.ko.md                   # Korean
│   └── README.ja.md                   # Japanese
├── crates/
│   ├── core/                          # fm27-foot-ca-core: config parser, F2-CliffSafe math & Steam/XGP profiles (src/profiles.rs)
│   └── native-hook/                   # fm27-foot-ca-hook (cdylib -> fm27_foot_ca_hook.dll)
├── plugin/                            # .NET 6 C# BepInEx 6 (IL2CPP) loader (-> FM27FootCaFree.dll)
├── presets/                           # Built-in full / mild / observe config templates
├── assets/docs/                       # Documentation banners & FMScout cover art
├── scripts/build-release.ps1          # Release builder, 3-ZIP packager & SHA-256 generator
└── .github/workflows/release.yml      # GitHub Actions CI & release workflow
```

## Building from source

Requires Windows x64 with Rust 1.88+ (`x86_64-pc-windows-msvc`, Edition 2024) and either `.NET 6+ SDK` or Visual Studio Roslyn `csc.exe` + FM27 BepInEx 6 references:

```powershell
cargo test --workspace
powershell -ExecutionPolicy Bypass -File .\scripts\build-release.ps1
```

Outputs are written to `dist/`:
- `dist/FM27FootCaFree-v1.2.1-full-1of20-win64.zip`
- `dist/FM27FootCaFree-v1.2.1-mild-10of20-win64.zip`
- `dist/FM27FootCaFree-v1.2.1-all-in-one-win64.zip`
- `dist/SHA256SUMS.txt`

## License & disclaimer

MIT License ([LICENSE](LICENSE)), `Copyright (c) 2026 FM27 Foot-Free CA Contributors`.

> This is an independent, unofficial fan project and is not affiliated with, endorsed by, sponsored by, or approved by Sports Interactive Limited or SEGA. *Football Manager* is a trademark of Sports Interactive Limited / SEGA. This repository contains original source code only and includes no proprietary game binaries, game code, or game data.
