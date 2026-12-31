# Language addition: tests

Use this phase with the [language workflow](SKILL.md). Paths in commands start at the repository root.

## Step 5: Add per-language tests

For every metric with a real impl in 4b, add tests under the metric
module's `mod tests` (in `src/metrics/<metric>.rs`; the per-language
`<metric>/<lang>.rs` files hold impls, and the tests stay in the
parent's module). Use the existing per-language test conventions —
`check_metrics::<<LangName>Parser>` with the module's
`check_metrics_only_shim!`, and `#[cfg(feature = "<lang>")]` on every
test (5g).

### 5a: Coverage target — match Rust

Use the current Rust tests to estimate coverage for each implemented metric. Count compiled tests
with the harness in 5e. Source searches count helpers as tests and can miss generated cases.

| Metric | Notes / scope a `<lang>_*` test should cover |
|--------|--------------------------------------------|
| `cognitive` | no-op file, simple function, sequence of same/different booleans, negated booleans, 1-level nesting, 2-level nesting, `break`/`continue`, complex `if let / else if / else`, plus the `else_if_chain` test from 5b. |
| `cyclomatic` | nested-control-flow representative test, then one per construct the language handles unusually (`match` arms, `?`, closures). |
| `nexits` | function with no exit, function with `?` / language equivalent of early-exit, explicit vs implicit (tail-expression) return, mixed forms. |
| `halstead` | one comprehensive `<lang>_operators_and_operands` test pinning every Halstead field via `insta`, then one per classification decision worth isolating (string kinds, primitive types, bracket pairs). |
| `loc` | blank, no-zero-blank, cloc, lloc, dloc, then **at least one `<lang>_no_*_lloc` test for each gating decision** (Rust's `rust_no_*_lloc` set: `field_expression`, `parenthesized_expression`, `array_expression`, `tuple_expression`, `unit_expression`) and one positive-count `<lang>_<construct>_lloc` per construct that *does* count (Rust: `call_function`, `macro_invocation`, `function_in_loop`, `function_in_if`, `function_in_return`, `closure_expression`). Mirror this — every node kind your `compute` excludes from LLOC needs a dedicated test that would fail if the gating is removed. |
| `nargs` | no functions/closures, single function, single closure, multiple functions, nested functions. |
| `nom` | one comprehensive `<lang>_nom` test exercising functions, methods, and closures together. |
| `abc` | one per ABC slot the language fills (assignments, branches, conditions) and one per excluded construct. Skip if `Abc` is left as default. |
| `npa`, `npm`, `wmc` | member-scope tests. Skip unless the language has containers (classes, modules) and a real `Npa` / `Npm` / `Wmc` impl. |
| `mi`, `tokens` | one smoke test each; the trait default is shared across languages. |

**Floor:** for every metric the new language implements for real,
match Rust's count for that metric as the harness reports it today.

**Ceiling:** do not pad with redundant tests. Each test must exercise
a distinct construct or gating decision; copy-pasted near-duplicates
fail the [test audit](../audit-tests/SKILL.md).

### 5b: Suggested per-metric test list

Use these examples for test design. Add further cases when the
grammar has constructs the existing repo has not seen (e.g. Go's
`select`, Erlang's `receive`).

- **`cyclomatic`** — `rust_1_level_nesting` is the floor: a
  nested-control-flow test that exercises an `if` inside a loop. Then
  one test per *novel* construct the grammar exposes — e.g. Go's
  `select`, Ruby's `rescue`, Python's exception handlers — plus, where
  applicable, a "non-branching feature that should NOT count" test
  (Go's `defer`/`go` test is the template) and one per wildcard /
  default-arm decision (the `rust_*_wildcard_*` family). Do not pad
  the count by adding one test per ordinary branching keyword; that
  is what the single nested test already covers.
- **`nexits`** — `<lang>_no_exit` (function with no return), and one
  test per language-specific exit path (e.g. Rust's `?`, Go's
  multi-value return, Python's `yield`/`raise`, Ruby's `next`/`break`
  out of a block if you treat them as exits — document the choice).
- **`halstead`** — one `<lang>_operators_and_operands` test using a
  source snippet that exercises every operator family classified in
  Step 3a–3c (control-flow keywords, declaration keywords, structural
  punctuation, arithmetic, comparison, logical, bitwise, assignment).
  Pin **every** field via `insta::assert_json_snapshot!` — no loose
  inequalities (see 5c). Then one test per row-driven decision worth
  isolating: that a `DeclKeyword` bills, that a `Comparison` payer
  bills once and its owning `binary_expression` not at all, that a
  bracket pair is one operator.
- **`loc`** — `<lang>_blank`, `<lang>_no_zero_blank`, `<lang>_cloc`,
  `<lang>_lloc`, `<lang>_dloc` (or a test pinning `dloc == 0` when the
  language has no documentation convention), plus one
  `<lang>_no_<kind>_lloc` per LLOC-gated node kind from Step 4b-loc.
  Aim for the same count as Rust.
- **`cognitive`** — `<lang>_no_cognitive`, `<lang>_simple_function`,
  `<lang>_sequence_same_booleans`, `<lang>_sequence_different_booleans`,
  `<lang>_not_booleans`, `<lang>_1_level_nesting`,
  `<lang>_2_level_nesting`, `<lang>_break_continue`,
  `<lang>_else_if_chain` (asserts an `if … else if … else if … else`
  chain produces a *lower* score than the same number of `if` blocks
  nested inside one another — this is the test that would have
  caught the #115 `is_else_if` stubs in Java and C# the moment they
  were written; see Step 3b and lesson 10), and one
  language-specific complex-nesting test. Skip if you left Cognitive
  as a default impl in 4b — but flag this loudly in the summary.
- **`nargs`** — `<lang>_no_functions_and_closures`,
  `<lang>_single_function`, `<lang>_single_closure`,
  `<lang>_functions`, `<lang>_nested_functions`, plus extra tests for
  any language-specific argument quirk (Go's grouped same-type
  parameter declaration, Python's `*args`/`**kwargs`, Ruby's block
  parameter `&blk`).
- **`nom`** — one `<lang>_nom` test combining functions, methods,
  closures, and (if applicable) nested definitions — verifying both
  total count and the per-kind breakdown.

### 5c: Use exact-value insta snapshots, never loose inequalities

This is the lesson from commit `ecb6299` (Go Halstead/Loc tests). A
test like `assert!(metric.halstead.length > 0.0)` passes for the
wrong reason — a regression in `Getter::get_op_type` would not flip
it. (The non-zero smoke checks from Step 4b are an additional
defence against the silent-zero failure mode in lesson 1; they are
not a substitute for exact-value pinning here.)

**Snapshot anchoring is gated (`CONTRIBUTING.md` "Snapshot anchors").** Every new
`insta::assert_json_snapshot!(metric.X)` call must carry one of: an
inline expected block, a positive `assert_eq!` anchor on the
headline integer value above it, or a `// expected: <derivation>`
comment. `make snapshot-anchors` (part of `make pre-commit` and
CI's `lint` job) verifies this against
`.snapshot-anchor-baseline.txt` and fails on any per-file increase.
New language tests start at zero — do not introduce unanchored
snapshots; existing bare snapshots are grandfathered under
issue #95 and are not a precedent. The Halstead test must also
assert the lesson-4 invariant (`len(dedupe(ops.operands)) == n2`) on
the same input through `assert_ops_operands` (Step 3c); the Go and
Bash `*_operators_and_operands` tests read the metric store only (Go
through an inline snapshot, Bash through the accessors plus a
snapshot), so they are the snapshot template, not the cross-store
template.

Pin every Halstead and Loc field with `insta::assert_json_snapshot!`:

```rust
insta::assert_json_snapshot!(
    metric.cyclomatic,
    @r###"
    {
      "sum": 2.0,
      "average": 1.0,
      "min": 1.0,
      "max": 1.0
    }"###
);
```

For new snapshots, run `cargo insta test --review` and accept each
one only after manually confirming the values match the expected
counts. Do not blindly accept.

### 5d: Cross-check with the `check_metrics` helper

The standard test scaffold is:

```rust
#[cfg(feature = "<lang>")]
#[test]
fn <lang>_single_function() {
    check_metrics::<<LangName>Parser>(
        "<source code>",
        "foo.<ext>",
        |metric| { /* assertions */ },
    );
}
```

`check_metrics` here is the module-local shim each `mod tests` defines
once with `check_metrics_only_shim!(check_metrics, <Metric>)` (see
`src/test_support.rs`), bound to that module's metric family; the
`#[cfg]` is the per-language gate 5g enforces. The source must be
syntactically valid for the grammar, or tree-sitter will produce an
error tree and the metric counts will be undefined.

### 5e: Coverage gate

Before moving to Step 6, run this comparison against the compiled
test list and verify the new language's per-metric counts are at or
above Rust's:

```bash
NEW_LANG="<lowercase-lang>"
tests=$(mktemp "${TMPDIR:-/tmp}/bca-tests.XXXXXX") || exit 1
cargo test -p big-code-analysis --lib --all-features -- --list \
  > "$tests" || exit 1
rg '^metrics::.*rust_.*: test$' "$tests" -m 1 || exit 1
for m in abc cognitive cyclomatic halstead loc mi nargs nexits nom npa npm tokens wmc; do
  rust_n=$(rg -c "^metrics::$m::[a-z_:]*rust_" "$tests" || echo 0)
  lang_n=$(rg -c "^metrics::$m::[a-z_:]*${NEW_LANG}_" "$tests" || echo 0)
  status="OK"
  [ "$lang_n" -lt "$rust_n" ] && status="UNDER (need $((rust_n - lang_n)) more)"
  printf "%-12s rust=%2d  %s=%2d  %s\n" "$m" "$rust_n" "$NEW_LANG" "$lang_n" "$status"
done
```

If any metric reports `UNDER`, add tests until at parity. The only
acceptable shortfalls are:

1. metrics where the language has no real impl (left as default in
   Step 4b) — but flag this in the summary;
2. `npa` / `npm` / `wmc` for a language with no containers, and the
   one-test `mi` / `tokens` smoke rows, where the trait default is
   shared and a per-language test adds nothing.

### 5f: Cross-language metric parity

Per-language snapshot tests pin each language's metric output
against its own history. They cannot detect that two languages
disagree about the same construct (lesson 11). Rust counted wildcard
`_ =>` while C-family did not count `default:` (#106, `a54b073`);
Bash double-counted `case…esac` container plus arms (#107,
`e668f14`) — both bugs that survived per-language snapshot suites
for years.

The parity suites already exist under `tests/parity/` — one file per
family (`cyclomatic_cross_language_parity.rs`,
`cognitive_cross_language_parity.rs`, `exit_cross_language_parity.rs`,
`nargs_cross_language_parity.rs`, `ops_metrics_space_parity.rs`, and
the rest). Most pick their fixture with a `match lang` over the whole
`LANG` enum. The cyclomatic, cognitive, exit, nargs and
ops-metrics-space suites are exhaustive and stop compiling the moment
Step 2c adds the variant; `abc_halstead_bracket_parity.rs` and
`self_reference_operand_parity.rs` carry a `_ =>` arm and silently
skip a language with no row, so check those two by hand;
`functions_metrics_parity.rs` and `space_span_containment.rs` reuse
the ops-metrics-space fixture and need nothing of their own, and
`ast_export`, `cpp_mozcpp` and `halstead_set_target` test fixed
languages. For every suite that has rows, add the new language's:

- 2-arm conditional with a `default` / `else` / wildcard arm:
  cyclomatic and cognitive must agree (modulo documented
  per-language quirks).
- An `if … else if … else` chain of length 3: cognitive must agree.
- A loop body with one early-exit (`return` / `break`): exit must
  agree.
- A function with three formal parameters: `nargs` must agree.
- `bca ops` and `bca metrics` must open the same space tree
  (`ops_metrics_space_parity.rs`, #1130).

Any *intentional* per-language divergence (e.g. Rust's standard-CCN
wildcard-arm exception) is documented in the parity test's comment
and asserted with an explicit offset to keep the divergence visible.

### 5g: Per-language test gates

Every test that names the new parser — `check_metrics::<<Lang>Parser>`,
`LANG::<Lang>` handed to `analyze`, a fixture table row — must carry
`#[cfg(feature = "<lang>")]` (or be inside an `any(..)` union that
includes it), because `mk_langs!` generates every `*Parser` alias
unconditionally and `Tree::new` panics in a build without the grammar
(#1472). `make check-test-lang-gates` (in `make pre-commit`) derives
the required marker for every test under `src/`,
`big-code-analysis-ast/src/` and `tests/` and fails on one that is
missing or wider than the body needs. Write the markers with the
script directly — the Makefile target forwards no arguments:

```bash
./utils/check-test-lang-gates.py --fix
./utils/check-test-lang-gates.py --show   # the derivation, per item
make check-test-lang-gates                 # the gate as pre-commit runs it
```

Also check for tests lost relative to the base. Confirm `origin/main` is current and is the
intended target, then compare against the merge base. If the target is unavailable, report the
missing comparison. Use the actual target for changes based on another branch.

```bash
base=$(git merge-base origin/main HEAD) || exit 1
make check-test-lang-gates-compare COMPARE_REF="$base"
```

Sweeps that filter on `LANG::is_enabled()` and assert non-vacuity
need `any(<every language>)`; a helper that picks a language from a
string needs a hand-written gate with a
`// test-lang-gates: hand-written(<lang>) — <why>` marker. The rules
are in `docs/development/testing.md`, "Every test that names a language
carries that language's gate".

---

## Step 6: Documentation

### 6a: Add the language to the supported-languages list

Edit `big-code-analysis-book/src/languages.md` and insert the new
language alphabetically:

```markdown
- [x] <LangName>
```

Two more lists name every language with its feature and grammar
crate; add a row to each, alphabetically:

- `big-code-analysis-book/src/library/cargo-features.md` — the
  feature → grammar-crate table;
- the crate-level doc comment in `src/lib.rs` — the bullet list of
  languages and their feature names.

Edits to the book are not blocked on the Japanese translation
(`big-code-analysis-book/po/ja.po`); changed paragraphs fall back to
English until someone runs `make book-po-update`.

### 6b: Record the addition

Give the language its own [entry](../../../changes/README.md). Include documentation support and
any changes to existing metric values. Substitute the language and extension:

```bash
cargo xtask changes new language-name added 'Added support for <LangName> source files (`.<ext>`).' --impact additive
```

### 6c: Skip README counts

Do not hardcode "now supports N languages" anywhere — counts rot.
