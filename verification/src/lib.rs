//! Isolated formal verification crate for [`fm27_foot_ca_core`].
//!
//! Houses three complementary verification suites under `tests/`:
//! - `proptest_math_and_config`: hardcoded golden reference oracles (`F-05` mutation killers for
//!   versatility tax, boundary window, retry threshold, and all 63 verified RVAs across three
//!   Steam/XGP builds), plus stateless
//!   and metamorphic property tests covering `WeakFootCap`/packing (`CE-6`, `A6`), math (`CE-9`,
//!   `M4`), F2-CliffSafe foot transforms (`R2-01`, `CE-10`), non-foot masking, pure policy (`B3`,
//!   `CE-1`, `CE-12`), build profiles, and `fnv1a_64` (`CE-4`).
//! - `stateful_models`: `proptest-state-machine` shrinking models for the fail-closed `+0x1B8`
//!   `TempModFootGuard` lifecycle (`A3`, `CE-7`, `F-01`) and `HotFootCaConfig` file watcher
//!   (`M2`, `CE-4`, `F-04`, `F-11`, `34feedf`).
//! - `loom_concurrency`: `loom` C11 weak-memory permutation checks for `B1` publish-before-patch,
//!   `HotFootCaConfig` lock-free writer/reader publication (`A2`), and the `STARTED`/`RUNTIME`/
//!   `armed` startup latch (`CE-8`).
