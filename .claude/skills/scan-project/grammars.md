# Grammar and traversal checks

## Aliased kind_id variants (Lesson 2)

32. Check dispatch arms and role tables against all aliased variants of a matched rule.
    Start with:

    ```bash
    rg 'kind_id\(|role_table!' big-code-analysis-ast/src/{getter,checker,roles} \
      big-code-analysis-ast/src/{getter,checker,alterator}.rs src/spaces.rs src/metrics/
    ```

    Cross-reference against the generated `language_<lang>.rs` to
    confirm every suffixed variant is accounted for.

## Sibling module parity (Lesson 3)

33. For each symbol or match arm that was changed or is under review in one
    JS-family module (`mozjs`, `javascript`, `typescript`, `tsx`): is the same
    arm present and correct in all three siblings? Run:
    ```bash
    rg '<symbol_or_match_arm>' \
      big-code-analysis-ast/src/languages/language_{javascript,mozjs,typescript,tsx}.rs \
      big-code-analysis-ast/src/{getter,checker,roles} src/metrics/
    ```
    Apply the same check to C-family siblings (`c`, `cpp`, `mozcpp`) and to
    any change in a per-metric file (`cognitive.rs`, `cyclomatic.rs`, etc.):
    a defensive guard added to one metric file must be propagated across the
    metric family.

## Grammar root assumption (Lesson 9)

37. Does every language's `Parser` implementation push a synthetic `Unit` root
    space whenever the grammar's actual root node kind is not the language's
    canonical translation-unit kind? Verify the invariant `blank ≥ 0` holds
    for all files in the test corpus: any `blank < 0` in a snapshot is a sign
    that the root is misidentified.

## `is_else_if` structural model (Lesson 10)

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

## Tree-sitter cursor misuse (Lesson 12)

41. In every AST helper that takes a `TreeCursor` argument: does the iteration
    method call the **right** node? Specifically, is there any pattern where
    `self.0.children(cursor)` is called when `parent.children(&mut
    parent.walk())` was intended? The compiler accepts both; only a test that
    distinguishes "iterates self's children" from "iterates parent's children"
    catches this. Flag any helper whose argument is a cursor that is
    immediately reset by the called method (i.e., the cursor argument is dead
    weight).

## Hidden-rule alias byte ranges (Lesson 21)

43. In any test that pins Halstead operand counts on a fixture containing
    language interpolation (string templates, `$name` sigils, `#{expr}`,
    heredoc splices): has the test author verified the actual byte range of
    each identifier node by dumping the AST? Any count derived by assuming
    `node.utf8_text(src) == node.kind()` for an interpolated identifier is
    suspect — sigil-prefixed hidden rules make the byte range include the
    delimiter. The fix is to derive expected counts empirically from the actual
    parse, with an explanatory comment.

## Text-keyed dispatch needs `&[u8]` (Lesson 22)

44. For each language that encodes branch type, visibility (`private`/`public`/
    `protected`), or attribute semantics as **bare identifier text** rather
    than a distinct token kind: does the per-language metric impl accept
    `&[u8]` in its compute signature? Any impl that classifies a node as
    contributing to a metric based on its kind alone, when the same kind is
    used for all identifiers in the language, is a finding — the text content
    is required to distinguish the semantic.

## Forked enum identity collapse (Lesson 14)

48. In any helper that branches on `LANG::get_name()` output: are tests driven
    **through the enum** (`LANG::Tsx`, `LANG::Javascript`) rather than through
    literal strings (`"tsx"`, `"javascript"`)? Variants whose `get_name()`
    collapses to another variant's name (TSX → `"typescript"`, Mozjs →
    `"javascript"`) have unreachable arms in literal-keyed helpers; literal-
    string tests exercise those dead arms without triggering the real code
    path. Any helper tested only with literal strings that does branching on
    `get_name()` output is suspect.
