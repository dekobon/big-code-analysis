---
name: audit-naming
description: Report misleading or inconsistent Rust names within one crate or directory.
---

# audit-naming

Accept one crate (default `big-code-analysis`) or directory inside the checkout. Resolve and validate
it once. Follow the [audit procedure](../../../docs/development/agent-workflow.md#audit). Compare
symbols with their definitions, usage, public documentation and sibling modules. Consider naming lints
when execution is authorized. Group by root cause. Give current name, evidence, proposed replacement,
callers and compatibility impact. Report only; no renames or automatic issue filing.

## Universal Checks

| ID | Check |
|----|-------|
| U1 | Name reveals intent without requiring a comment |
| U2 | Name does not mislead about behavior/type/purpose |
| U3 | No noise words for meaningless distinctions (`Data` vs `Info`) |
| U4 | Same concept uses same word everywhere (no `fetch`/`get`/`retrieve` mix) |
| U5 | Different concepts use different words |
| U6 | Name length proportional to scope |
| U7 | Boolean names are positive (no double negation like `not_disabled`) |
| U8 | No unexplained abbreviations (domain-standard ones like `ast`, `loc`, `mi` are fine) |
| U9 | Naming patterns applied consistently across similar entities |
| U10 | No linguistic antipatterns (name/behavior mismatch) |

## Rust-Specific Checks

| ID | Check |
|----|-------|
| R1 | Conversion prefixes match semantics: `as_` (free borrow), `to_` (expensive copy), `into_` (consuming), `from_` (constructor) |
| R2 | Getters omit `get_` prefix (Rust API Guidelines C-GETTER) |
| R3 | `into_*` consumes self; `as_*` borrows (signature matches prefix) |
| R4 | Iterator methods follow `iter`/`iter_mut`/`into_iter` convention |
| R5 | Word order follows stdlib patterns (`ParseError` not `ErrorParse`) |
| R6 | `is_*`/`has_*` methods return `bool` |
| R7 | Struct/enum field names match their types semantically (no `count: String`) |
| R8 | Plural names hold collections; singular names hold single values |

## Project-Specific Checks (big-code-analysis)

| ID | Check |
|----|-------|
| P1 | Cross-language naming parity: when `language_rust.rs`, `language_python.rs`, etc. expose the same concept, the names match (no `is_func` in one and `is_function` in another) |
| P2 | Metric names follow the canonical metric vocabulary (`abc`, `cognitive`, `cyclomatic`, `halstead`, `loc`, `mi`, `nargs`, `nexits`, `nom`, `npa`, `npm`, `tokens`, `wmc`) — abbreviations are standard, expanded forms or alternates (e.g. `exit` for `nexits`) are inconsistent |
| P3 | Tree-sitter node-type strings used as identifiers match the upstream grammar's exact spelling (deviations are bugs, not style) |
