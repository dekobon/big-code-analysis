# Metric checks

## No-op trait implementations (Lesson 1)

31. For every `implement_metric_trait!(X, LangCode)` entry in `src/metrics/`:
    is this a *real* no-op (the language genuinely has no such construct, with
    a comment capturing the reason) or a *placeholder* (the language has the
    construct but no impl was written)? Each placeholder must have a smoke test
    in `mod tests` that pins the current `0` value so the assertion fires when
    the real impl lands. Any entry lacking both a justification comment and a
    smoke test is a finding.

## `_min` sentinel leak (Lesson 3 — extended)

34. For every `_min()` accessor across all metric files (`cognitive_min`,
    `cyclomatic_min`, `nexits_min`, `abc_min`, `nom_min`, `nargs_min`, and any
    others): is the `usize::MAX → 0.0` collapse applied (as in
    `src/metrics/tokens.rs:115-127` and `src/metrics/loc.rs`)? Any accessor
    that returns `usize::MAX as f64` or `f64::MAX` to callers (including JSON
    serialization) when no value was observed is a bug.

## Halstead n1/n2 invariant (Lesson 4)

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

## Cross-language metric parity (Lesson 11)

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

## Interpolation guard in Halstead (Lesson 11 — extended)

40. Does every language's `get_op_type()` in `getter.rs` include the
    `is_child(<Lang>::Interpolation as u16)` guard for string-literal nodes
    that contain interpolated sub-expressions? The contract: an interpolated
    string literal contributes *only* its inner expressions as Halstead
    operands — the wrapping literal itself should be `Unknown`. Any language
    whose string classification unconditionally returns `Operand` for its
    string-literal kind is a finding if that string kind can contain
    interpolation.

## Dispatch table coverage (Lesson 19)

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

## Compensation constants in parity tests (Lesson 23)

45. Do any cross-language or cross-metric parity tests contain a named constant
    (e.g., `PYTHON_ELSE_BUG_OFFSET`, `C_TERNARY_DELTA`) that adds an offset
    to one language's expected value to make the test pass? Such constants
    blind the test to future regressions in the same metric path. Report the underlying
    discrepancy and recommend a direct assertion that fails without the correction.

## Per-metric gating must cover finalize helpers (Lesson 24)

46. For any selective-metric gating mechanism (`MetricsOptions::with_only` or
    equivalent): is the gate applied to **every** finalize helper
    (`compute_minmax`, `compute_sum`, `compute_averages`,
    `compute_halstead_mi_and_wmc`) as well as to `compute_per_node`? Any
    finalize helper that runs unconditionally for unselected metrics will
    propagate a non-zero default (e.g., Cyclomatic's `1.0` McCabe baseline)
    into the headline value. A test that verifies "this metric was skipped"
    must assert `== 0.0` — not `> 0` — on the unselected metric whose default
    is non-zero.
