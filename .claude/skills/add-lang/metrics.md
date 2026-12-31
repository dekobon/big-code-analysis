# Language addition: metrics

Use this phase with the [language workflow](SKILL.md). Paths in commands start at the repository root.

## Step 4: Register `<LangName>Code` with all 13 metric traits

`MetricSuite` (`src/metric_suite.rs`) is implemented for
`Parser<T>` only when `T` carries all thirteen metric traits, so
`cargo check` fails until every one lists the new tag. The
minimum-viable wiring is the no-op default for every metric, then
real impls for the metrics that have meaningful semantics for the
language. This mirrors how Go was landed: the parser shipped with all
defaults in commit `6ecc582`, and real impls followed in `e0701e1`.

### 4a: Default-impl all 13 metrics first

Append `<LangName>Code` to each `implement_metric_trait!(...)` macro
invocation in:

| File | Trait | Macro arm |
|------|-------|-----------|
| `src/metrics/abc.rs` | `Abc` | named — silent no-op |
| `src/metrics/cognitive.rs` | `Cognitive` | named — silent no-op |
| `src/metrics/cyclomatic.rs` | `Cyclomatic` | named — silent no-op |
| `src/metrics/nexits.rs` | `Exit` | named — silent no-op |
| `src/metrics/halstead.rs` | `Halstead` | see below |
| `src/metrics/loc.rs` | `Loc` | named — silent no-op |
| `src/metrics/mi.rs` | `[Mi]` | bracketed — trait default |
| `src/metrics/nargs.rs` | `[NArgs]` | bracketed — trait default |
| `src/metrics/nom.rs` | `[Nom]` | bracketed — trait default |
| `src/metrics/npa.rs` | `Npa` | named — silent no-op |
| `src/metrics/npm.rs` | `Npm` | named — silent no-op |
| `src/metrics/tokens.rs` | `[Tokens]` | bracketed — trait default |
| `src/metrics/wmc.rs` | `Wmc` | named — silent no-op |

The two arm shapes differ in meaning (see the comment above
`implement_metric_trait!` in `src/macros/mod.rs`): a *named* arm emits
an empty `compute` body, so the metric reports 0 on every input and
nothing says so; a *bracketed* arm emits `impl Trait for X {}` and the
trait's own default body runs, which is correct for `Mi`, `Tokens`,
`Nom` and `NArgs`. Most invocation sites carry a comment recording
why every listed language is there (#188) — add the new language to
that comment, with its follow-up issue number if the default is a
placeholder rather than a real "this language has no such construct";
where a site has no such comment (`Cognitive`'s today), add one.

**Halstead has no default worth using.** Every language with a
grammar is listed in `impl_halstead_forwarding!` in
`src/metrics/halstead.rs`, which forwards to `compute_halstead::<Self>`
through the `Getter` from 3c; only `Preproc` and `Ccomment` take the
silent arm. Add the new tag to the forwarding list, not to
`implement_metric_trait!`.

Run `cargo check -p big-code-analysis` — it should now succeed.

### 4b: Replace defaults with real impls for the language's primary metrics

**Always** replace the default impl with a real one for these four:

- **Cyclomatic** (`src/metrics/cyclomatic/<lang>.rs`, registered with
  `mod <lang>;` in `cyclomatic.rs`): `+1` per `if`, `for`, `while`,
  `case` (each switch arm), `&&`, `||`, catch/except/rescue, ternary.
  Read the `ShortCircuit` / `Comparison` / `CaseArm` / `Ternary` rows
  from 3a for the tokens they pay (`short_circuit::pays_at_leaf_kind`,
  as the Lua impl does) rather than listing the kinds again — the
  bypass gate reports a restatement. **Default/wildcard arms do NOT
  add a branch** — this is consistent with the existing Java and Cpp
  impls in this repo, and was reaffirmed for Go in commit `e0701e1`.
  Match the language's actual node kinds, not generic names.
- **Exit** (`src/metrics/nexits.rs`): `+1` per `return`/`yield` /
  language-specific exit. A multi-value return counts once.
- **Halstead** (`src/metrics/halstead.rs`): already wired in 4a via
  `impl_halstead_forwarding!`; the language-specific work is entirely
  the `Getter` from 3c, so there is nothing further to write here —
  verify it with the Step 5 Halstead test.
- **Loc** (`src/metrics/loc/<lang>.rs`, registered in `loc.rs`): see
  Step 4b-loc below — this is the largest and most subtle of the four
  primary metrics.

**Branch-construct coverage audit.** A `match node.kind_id()` in a
metric impl is *coverage*, not a *spec*: a grammar can emit a valid
construct under a node kind the arm forgot, and the metric silently
emits zero for it. C/C++ ternaries (#172, `b2ae93f`), C++
range-based `for` (#173, `7eef01a`), and Java enhanced-for (#178,
`96b73d6`) all survived years inside already-implemented Cognitive
impls because the arm list missed the relevant kind. After writing
each branching-metric impl, search the generated enum for every kind
whose name suggests the construct:

```bash
rg 'For[A-Z]|While[A-Z]|If[A-Z]|Switch[A-Z]|Conditional|Ternary|Try[A-Z]|Catch[A-Z]|Match[A-Z]|Case[A-Z]' \
   big-code-analysis-ast/src/languages/language_<lang>.rs
```

Confirm each hit is either explicitly matched, or explicitly excluded
with a comment. When a known-wrong-but-unfixed case is identified
during the audit (e.g. a grammar quirk requiring its own fix issue),
anchor it with a regression test that asserts the *current wrong*
value plus an inline `FIXME(#NNN)` pointing at the tracking issue —
see `4b41187` / `e8b9a4e` for the canonical template. That keeps the
gap visible in CI; the eventual fix flips a literal value rather
than re-deriving it. See lesson 19.

**Non-zero smoke check for every real impl.** Lesson 1
warns that a metric routed through `implement_metric_trait!` silently
emits zero on every input — there is no compile-time signal. For
every metric you replace from default to real impl, add at least one
test that exercises non-trivial control flow and asserts
`metric.X > 0.0` (or a positive `assert_eq!` on the headline value).
This is distinct from the exact-value snapshots in Step 5c and acts
as a structural smoke check: Bash shipped Cognitive / Exit / ABC as
silent zeros (#71, `d2be869`) precisely because no such test existed.

Add real impls for the remaining metrics where the grammar exposes
the necessary nodes:

- **Nom** (`src/metrics/nom.rs`): default trait body usually works if
  `Checker::is_func_with_code` and `Checker::is_closure` are correct.
  Verify with a unit test before assuming.
- **NArgs** (`src/metrics/nargs.rs`): default counts direct children
  of the parameter list. Some grammars group same-typed parameters
  into a single node (Go does this with `parameter_declaration`,
  collapsing `func f(a, b int)` to one node). If so, add a
  language-specific `compute` that walks into each grouped node and
  counts identifier names. Use Go's `compute_go_args` as the
  reference.
- **Cognitive** (`src/metrics/cognitive/<lang>.rs`): substantial
  work; only add if the language has well-defined nesting semantics.
  OK to leave as default for now.
- **Abc** (`src/metrics/abc/<lang>.rs`), **Npa** / **Npm**
  (`src/metrics/npa/<lang>.rs`, `npm/<lang>.rs`), **Mi**, **Wmc**:
  usually fine as defaults for procedural languages; add real impls
  only if the language has classes/methods/attributes with clear
  semantics. Note that `Npa` / `Npm` are only *reported* for a space
  whose `SpaceKind` is a member scope (`MemberScopeExt`,
  `src/metrics/mod.rs`), so a `Container` row with the wrong `opens`
  silently drops the whole block — see `grammar-dispatch.md` §7.

### 4b-loc: Implementing the Loc metric

The Loc metric is more involved than the other primary metrics because
each of its sub-counts has a distinct definition. Implement
`impl Loc for <LangName>Code` in `src/metrics/loc/<lang>.rs` with a
`compute` function that mirrors a sibling language's structure (Java
for curly-brace languages, Python for indent-sensitive ones). Since
#1597 there is a sixth sub-count, **DLOC** (documentation lines), fed
by `Checker::is_doc_comment` and the `add_*_doc_run` helpers in
`loc/shared.rs`; a language with no documentation convention this crate
recognises reports `0` and needs no arm for it.

#### Sub-metric definitions

These definitions follow the Mozilla LoC guide
(<https://mozilla.github.io/rust-code-analysis/developers/loc.html>).
Use this Rust factorial example as the canonical reference for what
each count produces:

```rust
/*
Instruction: Implement factorial function
For extra credits, do not use mutable state or a imperative loop like `for` or `while`.
 */

/// Factorial: n! = n*(n-1)*(n-2)*(n-3)...3*2*1
fn factorial(num: u64) -> u64 {

    // use `product` on `Iterator`
    (1..=num).product()
}
```

Expected counts on the file above:

| Sub-metric | Value | Definition |
|------------|-------|------------|
| **SLOC** | 11 | Every line in the file: code, comments, blanks. A straight line count. |
| **PLOC** | 3 | Physical lines of *instruction* code: brackets, statements, declarations on their own line all count. Comments and blanks are excluded. |
| **LLOC** | 1 | "Logical" lines — count of statements. Statement boundaries are language-specific (e.g. `;` in C-family, newline-or-`;` in Python). The factorial body is one statement (the `(1..=num).product()` expression returned). |
| **CLOC** | 6 | Comment lines, of any kind: `//`, `///`, `/* */`, `#`, `--`, etc. Block comments count every line they span. |
| **BLANK** | 2 | Lines with only whitespace. |

#### Implementation guidance

- **SLOC** — straightforward `end_row - start_row + 1` on the source
  file root span.
- **PLOC** — record every line that contains a non-comment,
  non-whitespace token. The standard approach is to walk the AST and
  insert `node.start_position().row` into a set for non-comment leaf
  nodes; PLOC is the set's cardinality. Look at how Java/Rust do this
  in `src/metrics/loc/java.rs` / `loc/rust.rs` and copy the pattern;
  do not re-invent.
- **CLOC** — for every comment node, count `end_row - start_row + 1`.
  Block comments span multiple lines and must be counted per-line, not
  per-node.
- **BLANK** — `SLOC - (PLOC ∪ CLOC line-set)`. The existing helpers
  in `loc/shared.rs` and `loc/line_set.rs` compute this from the
  line-set unions; do not double-count
  lines that are both code and comment (a `// foo` after a `}` on the
  same line is one PLOC line and one CLOC line, but it is *not* a
  blank).
- **LLOC** — the language-specific piece. List every node kind in the
  grammar that represents a "statement" and count one per occurrence.
  For C-family languages this is roughly `expression_statement`,
  `if_statement`, `for_statement`, `while_statement`,
  `return_statement`, `var_declaration`, `assignment_statement`, etc.
  **Watch the gating quirks** — sibling languages have non-obvious
  exceptions:
  - **Rust** excludes `field_expression`, `parenthesized_expression`,
    `array_expression`, `tuple_expression`, `unit_expression`,
    macro invocations from LLOC (they are sub-expressions, not
    statements). See the `rust_no_*_lloc` tests in `loc.rs`.
  - **Go** excludes simple/short/var/const declarations inside a
    `for_clause` init or post slot so the surrounding `for_statement`
    counts as one logical line.
  - **Python** counts each top-level simple statement and each
    compound-statement header (`if`, `for`, `while`, `def`, `class`,
    etc.) once. Block bodies do not double-count their headers.
  Enumerate every kind that *could* be a statement, decide whether it
  is gated, and add a regression test in Step 5 for each gating
  decision.

Since the shared helpers landed, a per-language `loc/<lang>.rs` is
small: Java's is ~65 lines, Rust's ~100, and the largest (Perl, with
its POD and statement-modifier rules) ~225. A `compute` that runs
long is a sign something belongs in `loc/shared.rs`, not a reason to
extract speculative helpers; flow follows the AST.
