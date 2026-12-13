//! Isolated formal verification crate for [`fm27_foot_ca_core`].
//!
//! Houses three complementary verification suites under `tests/`:
//! - `proptest_math_and_config`: hardcoded golden reference oracles (`F-05` mutation killers),
//!   stateless and metamorphic property tests covering config strictness, familiarity/versatility/
//!   dVar90 math, F2-CliffSafe foot transforms, and non-foot attribute masking.
//! - `stateful_models`: `proptest-state-machine` shrinking models for the `+0x1B8`
//!   `TempModFootGuard` lifecycle and `HotFootCaConfig` file watcher protocol.
//! - `loom_concurrency`: `loom` C11 weak-memory permutation checks for `B1` publish-before-patch,
//!   `HotFootCaConfig` lock-free writer/reader publication (`A2`), and the `STARTED`/`RUNTIME`
//!   startup latch (`CE-8`).
