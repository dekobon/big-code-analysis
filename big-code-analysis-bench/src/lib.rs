//! Benchmark harness for the `big-code-analysis` metric walk (#1068).
//!
//! The crate contains these benchmark and validation modules:
//!
//! - [`shapes`] generates the synthetic scaling inputs — nesting on
//!   one axis, sibling count on the other — and pairs each with the
//!   metric selection that exercises one hot path.
//! - [`scaling`] measures those inputs and fits an empirical complexity
//!   exponent, so a regression is caught as a *class* change rather
//!   than as a wall-clock budget overrun.
//! - [`corpus`] resolves a deterministic slice of the checked-out
//!   corpus submodules and reports what it actually contains.
//! - [`vcs`] grows a ranked population instead of a tree, for the one
//!   hot path that is not a walk: the change-history percentile pass
//!   (#1267). It fits the same exponent and joins the same gate.
//! - [`documentation`] shares source fixtures and untimed validation between
//!   Criterion and the class-specific raw-batch source gate.
//! - [`verbatim`] is not a benchmark at all: the `verbatim-oracle`
//!   binary behind `utils/drift-oracle.py` (#1744), housed here because
//!   this is the one dev-only crate that depends on the root with every
//!   grammar and never ships.
//!
//! The targets are `benches/scaling.rs` (the combined class gate),
//! `benches/metric_walk.rs` (Criterion over the corpus slice, per metric), and
//! `benches/documentation.rs` (Criterion over the source registry). [`cli`] holds
//! `benches/scaling.rs`'s argument handling, which lives here rather than in the
//! bench target so it is covered by tests that actually run.
//!
//! See `docs/development/benchmarking.md` for invocation and for the
//! measurement traps this harness exists to prevent.

// Production-only `unwrap()` ban. See `[workspace.lints.clippy]` in the
// root `Cargo.toml` for why this is a per-root attribute and not a
// Cargo lint (#1227).
#![cfg_attr(not(test), warn(clippy::unwrap_used))]

pub mod cli;
pub mod corpus;
pub mod documentation;
pub mod scaling;
pub mod shapes;
pub mod vcs;
pub mod verbatim;
