//! Byte-level identity helpers shared by the classifiers and the metrics.
//!
//! Some questions a walk asks are not answerable from a node's kind: an
//! Elixir `def` and a `quote` are both `Call` nodes told apart only by
//! their target text, a Tcl `switch` is a plain `command` whose leading
//! word names the builtin, and Python's aliased `block` / `lambda` kinds
//! must be normalised at one site (grammar-dispatch §9 and §10). These
//! helpers read the bytes once so `Checker`, `Getter`, and every metric
//! agree on the answer.
//!
//! They live beside the classifiers rather than in a metric module
//! because the classifiers consult them: a `Checker` impl that imported
//! a helper *from* `metrics::cognitive` would make the parse layer depend
//! on the metric layer, the inversion #1376 exists to remove.

pub mod bash;
// Crate-private: the arm and guard predicates are read by this crate's
// `CaseArm` / `Guard` rows; the one the root's Tcl metrics also need is
// re-exported below rather than by widening the module (#1695).
pub(crate) mod case_arms;
// Crate-private: the doc-comment predicates are read by this crate's
// `Checker` impls and documentation stream; only `DocBinding` and
// `KeptDocs` are re-exported below, because `Checker::DOC_BINDING` names
// them.
pub(crate) mod doc_comment;
// Crate-private: the per-tool doc-marker tests over a comment's bytes,
// split from the binding walk in `doc_comment` (#1649), which re-exports
// them so their callers keep one path.
pub(crate) mod doc_text;
// Crate-private: Doxygen's attachment rule, read by the four C-family
// `Checker` impls only (#1613).
pub(crate) mod doxygen;
pub mod elixir;
pub mod elixir_decisions;
// Crate-private: this dialect's only helper is a kind table the three
// classifiers in this crate share, and nothing outside names it.
pub(crate) mod irules;
pub mod perl;
pub mod python;
// Crate-private: YARD's scope and call-form rules, read by this crate's
// `Checker` impl and the Ruby role rows only (#1699).
pub(crate) mod ruby;
// Crate-private: shdoc's run and target rules and the scan of a Bash source
// by Bash's quoting rules, read by the source documentation view only: the
// collector and the Bash arms of `recognition.rs`. The `dloc` reading of
// Bash does not use it.
pub(crate) mod shdoc;
pub mod tcl;
// Crate-private for the same reason as `irules` above: the braced-word
// slot rule is read by this crate's three classifiers and by nothing
// outside it. The one exception is re-exported below rather than by
// widening the module, which would publish the slot tables too.
pub(crate) mod tcl_family;
// Crate-private: one scan of a script's bytes by Tcl's rules for commands
// and words, read by the documentation collector only.
pub(crate) mod tcl_scan;

/// Re-exported because both dialects' metrics need it and the module
/// holding it is crate-private: iRules' nexits and ABC walkers resolve a
/// leading word themselves rather than through `tcl::tcl_command_name`,
/// so they normalise the `::` qualifier at their own call sites.
pub use tcl_family::strip_global_qualifier;

/// Re-exported because Tcl's cyclomatic and cognitive metrics locate a
/// brace-list `switch`'s arm list themselves — the one is the modified
/// count's container, the other a nesting structure — while the arm
/// predicates beside it stay crate-private (#1695).
pub use case_arms::tcl_switch_arm_list;

/// Re-exported so the root crate's tests can count the sibling scans a
/// metric or `ops` walk runs on an erroring Tcl line: those walks lend
/// the `FoldCache` that memoises the scan, and the count is the only
/// thing that shows they did (#1686).
#[doc(hidden)]
pub use tcl_family::argument_slot_scans;

/// Public because `Checker::DOC_BINDING` names them; the LOC metric reads
/// documentation runs through the documentation streaming events instead.
pub use doc_comment::{DocBinding, KeptDocs};
