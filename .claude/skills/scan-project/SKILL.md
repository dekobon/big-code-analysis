---
name: scan-project
description: Audit the library, AST, CLI and web crates for defects and metric errors. Report findings without edits.
---

# scan-project

Audit the core library, AST, CLI and web crates, including all language modules. Report only.
Follow the [audit procedure](../../../docs/development/agent-workflow.md#audit). Enumerate actual
modules from the selected revision, including new languages and shared helpers. Group by metric
core, language families, traversal infrastructure, CLI and web. Assign each file once; check boundary
contracts across groups. Record coverage so another reviewer can resume without persistent memory.

Use [general review checks](../review/SKILL.md) and the relevant domain checks below. For authorized
execution, build matching binaries and compare representative parsed inputs, metrics and serialized
results. Verify unexpected results against independent expectations. Reproduce and deduplicate
findings before reporting. Include evidence, proposed fixes and verification for each confirmed cause.
Follow the [tracker procedure](../../../docs/conventions/repository.md#tracker) only if filing was requested.

## Metric checks

### No-op trait implementations (Lesson 1)

31. For every `implement_metric_trait!(X, LangCode)` entry in `src/metrics/`:
    is this a *real* no-op (the language genuinely has no such construct, with
    a comment capturing the reason) or a *placeholder* (the language has the
    construct but no impl was written)? Each placeholder must have a smoke test
    in `mod tests` that pins the current `0` value so the assertion fires when
    the real impl lands. Any entry lacking both a justification comment and a
    smoke test is a finding.

### Aliased kind_id variants (Lesson 2)

32. For every `match node.kind_id()` block in `getter.rs`, `checker.rs`,
    `alterator.rs`, `spaces.rs`, and `src/metrics/*.rs`: are all aliased
    numeric-suffix variants (`Kind2`, `Kind3`, … `Kind17`) of every matched
    rule either explicitly listed or explicitly excluded with a comment? Run:
    ```bash
    rg 'Lang::([A-Za-z]+)\b' big-code-analysis-ast/src/getter.rs big-code-analysis-ast/src/checker.rs \
      big-code-analysis-ast/src/alterator.rs src/spaces.rs src/metrics/
    ```
    then cross-reference against the regenerated `language_<lang>.rs` to
    confirm every suffixed variant is accounted for.

### Sibling module parity (Lesson 3)

33. For each symbol or match arm that was changed or is under review in one
    JS-family module (`mozjs`, `javascript`, `typescript`, `tsx`): is the same
    arm present and correct in all three siblings? Run:
    ```bash
    rg '<symbol_or_match_arm>' \
      big-code-analysis-ast/src/languages/language_{javascript,mozjs,typescript,tsx}.rs \
      src/{getter,checker}.rs
    ```
    Apply the same check to C-family siblings (`c`, `cpp`, `mozcpp`) and to
    any change in a per-metric file (`cognitive.rs`, `cyclomatic.rs`, etc.):
    a defensive guard added to one metric file must be propagated across the
    metric family.

### `_min` sentinel leak (Lesson 3 — extended)

34. For every `_min()` accessor across all metric files (`cognitive_min`,
    `cyclomatic_min`, `nexits_min`, `abc_min`, `nom_min`, `nargs_min`, and any
    others): is the `usize::MAX → 0.0` collapse applied (as in
    `src/metrics/tokens.rs:115-127` and `src/metrics/loc.rs`)? Any accessor
    that returns `usize::MAX as f64` or `f64::MAX` to callers (including JSON
    serialization) when no value was observed is a bug.

### Halstead n1/n2 invariant (Lesson 4)

35. Does `operators.len() == n1` and `operands.len() == n2` hold after every
    finalize pass for every language? Is any `kind_id` classified as BOTH
    operator AND operand in `getter.rs`? If so, it must appear in only one
    arm — a `HalsteadType` that maps to both is a bug.

36. For every language that has multi-keyword kinds (e.g., `PrimitiveType`
    covering `int`/`float`/`double`, `PredefinedType` covering
    `string`/`number`/`boolean`): are these stored by **source text** in the
    Halstead operator map (not by kind_id), so that `n1` correctly counts
    distinct token texts rather than collapsing N keywords to 1? Check that
    `--ops` output agrees with `n1` for a representative fixture.

### Grammar root assumption (Lesson 9)

37. Does every language's `Parser` implementation push a synthetic `Unit` root
    space whenever the grammar's actual root node kind is not the language's
    canonical translation-unit kind? Verify the invariant `blank ≥ 0` holds
    for all files in the test corpus: any `blank < 0` in a snapshot is a sign
    that the root is misidentified.

### `is_else_if` structural model (Lesson 10)

38. Does `is_else_if()` for each language implement the correct structural
    model for that grammar? The four known models are:

    | Model | Languages | Check |
    |-------|-----------|-------|
    | `else_clause` wrapper | C++, Mozjs, JS, TS, TSX, Rust | `parent().kind_id() == ElseClause` |
    | `Else` keyword sibling | Java, C#, Kotlin | `prev_sibling().kind_id() == Else` |
    | Nested `if_statement` | Go | `parent().kind_id() == IfStatement` |
    | Dedicated clause node | Python, Perl, Lua, Bash, Tcl, PHP | `node.kind_id() == ElseClause` |

    Any language that returns a constant (`false` or `true`) unconditionally
    is a finding. Write a test that verifies a non-trivial `else if` chain
    produces a lower cognitive score than the same depth with independent `if`
    blocks.

### Cross-language metric parity (Lesson 11)

39. For each of the following constructs, build a per-language audit table and
    confirm every language counts it consistently:

    | Construct | Expected behaviour |
    |-----------|-------------------|
    | 2-arm switch/match with wildcard/default | Standard CCN +1 for non-wildcard arm only; wildcard/default should NOT increment |
    | `for`-each / enhanced-for / range-based-for | +1 for the loop boundary; any language missing the specific grammar node kind is a finding |
    | Ternary / conditional expression `?:` | +1 for cognitive; confirm every language's dispatch table includes the grammar's ternary node kind |
    | `else if` chain (3 levels deep) | Cognitive: flat +1 per continuation, not +nesting per level |
    | `case…esac` / switch container | Container node itself should NOT increment; only arms increment |

    Any discrepancy not documented in the engineering lessons as a known exception
    is a finding.

### Interpolation guard in Halstead (Lesson 11 — extended)

40. Does every language's `get_op_type()` in `getter.rs` include the
    `is_child(<Lang>::Interpolation as u16)` guard for string-literal nodes
    that contain interpolated sub-expressions? The contract: an interpolated
    string literal contributes *only* its inner expressions as Halstead
    operands — the wrapping literal itself should be `Unknown`. Any language
    whose string classification unconditionally returns `Operand` for its
    string-literal kind is a finding if that string kind can contain
    interpolation.

### Tree-sitter cursor misuse (Lesson 12)

41. In every AST helper that takes a `TreeCursor` argument: does the iteration
    method call the **right** node? Specifically, is there any pattern where
    `self.0.children(cursor)` is called when `parent.children(&mut
    parent.walk())` was intended? The compiler accepts both; only a test that
    distinguishes "iterates self's children" from "iterates parent's children"
    catches this. Flag any helper whose argument is a cursor that is
    immediately reset by the called method (i.e., the cursor argument is dead
    weight).

### Dispatch table coverage (Lesson 19)

42. For each metric × language combination, scan the language module for node
    kinds whose names suggest they should contribute to the metric but that are
    absent from the dispatch table. Use these `rg` patterns as a starting
    point:

    ```bash
    # Loops that might be missing from cyclomatic/cognitive dispatch:
    rg 'For[A-Z]' big-code-analysis-ast/src/languages/
    # Ternary/conditional that might be missing:
    rg 'Conditional|Ternary' big-code-analysis-ast/src/languages/
    # Enhanced/range-based loop variants:
    rg 'Enhanced|Range|For[A-Z]' big-code-analysis-ast/src/languages/
    # Pattern matching / structural match:
    rg 'Match|Case[A-Z]|Pattern' big-code-analysis-ast/src/languages/
    # Nullish / short-circuit operators:
    rg 'Nullish|NullCoal' big-code-analysis-ast/src/languages/
    ```

    For each candidate kind found, confirm it is either:
    - Explicitly matched in the metric's dispatch arm, OR
    - Explicitly excluded with a comment explaining why it should not count.

    Any kind that silently falls through to a non-contributing arm without a
    comment is a finding.

### Hidden-rule alias byte ranges (Lesson 21)

43. In any test that pins Halstead operand counts on a fixture containing
    language interpolation (string templates, `$name` sigils, `#{expr}`,
    heredoc splices): has the test author verified the actual byte range of
    each identifier node by dumping the AST? Any count derived by assuming
    `node.utf8_text(src) == node.kind()` for an interpolated identifier is
    suspect — sigil-prefixed hidden rules make the byte range include the
    delimiter. The fix is to derive expected counts empirically from the actual
    parse, with an explanatory comment.

### Text-keyed dispatch needs `&[u8]` (Lesson 22)

44. For each language that encodes branch type, visibility (`private`/`public`/
    `protected`), or attribute semantics as **bare identifier text** rather
    than a distinct token kind: does the per-language metric impl accept
    `&[u8]` in its compute signature? Any impl that classifies a node as
    contributing to a metric based on its kind alone, when the same kind is
    used for all identifiers in the language, is a finding — the text content
    is required to distinguish the semantic.

### Compensation constants in parity tests (Lesson 23)

45. Do any cross-language or cross-metric parity tests contain a named constant
    (e.g., `PYTHON_ELSE_BUG_OFFSET`, `C_TERNARY_DELTA`) that adds an offset
    to one language's expected value to make the test pass? Such constants
    blind the test to future regressions in the same metric path. If found:
    either fix the underlying bug (and remove the constant), `#[ignore]` the
    test with the tracking issue number, or FIXME-lock the wrong expected value
    per the pattern in Lesson 19.

### Per-metric gating must cover finalize helpers (Lesson 24)

46. For any selective-metric gating mechanism (`MetricsOptions::with_only` or
    equivalent): is the gate applied to **every** finalize helper
    (`compute_minmax`, `compute_sum`, `compute_averages`,
    `compute_halstead_mi_and_wmc`) as well as to `compute_per_node`? Any
    finalize helper that runs unconditionally for unselected metrics will
    propagate a non-zero default (e.g., Cyclomatic's `1.0` McCabe baseline)
    into the headline value. A test that verifies "this metric was skipped"
    must assert `== 0.0` — not `> 0` — on the unselected metric whose default
    is non-zero.

### `spawn_blocking` orphan-task DoS (Lesson 13)

47. In `big-code-analysis-web`: does every `spawn_blocking` (or
    `actix_web::web::block`) call that processes user-controlled input have
    protection against orphan-task pool saturation? `tokio::time::timeout`
    cancels the *await* of the join handle, not the blocking task itself.
    Verify that one of the following holds:
    - An orphan-task counter rejects new requests once the threshold is
      exceeded, OR
    - The input is size-bounded such that worst-case runtime is a small
      multiple of the timeout.
    A semaphore alone is not sufficient.

### Forked enum identity collapse (Lesson 14)

48. In any helper that branches on `LANG::get_name()` output: are tests driven
    **through the enum** (`LANG::Tsx`, `LANG::Javascript`) rather than through
    literal strings (`"tsx"`, `"javascript"`)? Variants whose `get_name()`
    collapses to another variant's name (TSX → `"typescript"`, Mozjs →
    `"javascript"`) have unreachable arms in literal-keyed helpers; literal-
    string tests exercise those dead arms without triggering the real code
    path. Any helper tested only with literal strings that does branching on
    `get_name()` output is suspect.

### Hand-rolled `Serialize` field count (Lesson 28)

49. Does any hand-rolled `Serialize` impl (`impl Serialize for X`) pre-count
    fields for a length-prefixed format (CBOR, MessagePack)? If yes:
    - Is the pre-count tally derived from the same predicate set as the
      conditional body arms?
    - Is there an end-to-end CBOR or MessagePack round-trip test (not just
      JSON)? JSON quietly tolerates a wrong field count; only a
      length-prefixed format catches the tally mismatch at `st.end()`.

### NaN/infinity panics in sort and comparison (Lesson 5)

50. Is any `partial_cmp().unwrap()` on `f64` metric values reachable with NaN
    or infinity input? Sort functions must use `f64::total_cmp` (or an
    equivalent total ordering). Tests that verify NaN-safety must call the sort
    function **directly** with NaN input — wrapper-level end-to-end tests
    almost always have an upstream filter that removes NaN before it reaches
    the sort, causing the test to pass for the wrong reason.
