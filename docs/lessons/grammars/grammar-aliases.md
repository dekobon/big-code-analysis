# 2. Tree-sitter aliases one rule across many kind_ids — match every variant

**Lesson:** Follow
[`grammar-dispatch.md` §1](../../development/grammar_dispatch.md) —
after any grammar bump, regenerate the enum *first* (both manifests in
lockstep), then confirm every numeric-suffix variant of every matched
rule is listed or excluded with a comment. Named-node stability is not
evidence the ids held. When a rule has many aliases, prefer one
`node.kind()` string comparison over enumerating seventeen variants.

When one grammar rule appears in several positions, the generator emits
N distinct kind_ids all mapping to the same `node.kind()` string.
`PrimitiveType` and `PrimitiveType2` are different `u16`s. Code matching
only the unsuffixed variant compiles, runs, and returns wrong numbers —
invisible until a snapshot happens to exercise the aliased keyword or a
downstream metric goes inexplicably low.

Seven instances, one bug class: Rust `PrimitiveType2`–`PrimitiveType17`
unmatched in `is_primitive` and Halstead (#40, `274eb74`); 6 of 9 Java
primitive types missing from Halstead operators (#36, `4e55756`);
JS-family `MemberExpression3`/`4` and `Identifier2` (#50, `c744809`); Go
`BlankIdentifier` and aliased `Identifier2`/`3` (#49, `e884abc`); Bash
`HeredocBody2` — where the *implemented* `HeredocBody` was the id that
never surfaces (#44, `e487a25`); C# `InvocationExpression` /
`ParenthesizedExpression` / `PrefixUnaryExpression` / `VariableDeclaration`
across four files (#94, `f042659`); and JS/TS/TSX `String2` plus a TSX
`String3` for JSX attribute strings that the issue description itself
missed (#119, `fbf047d`). C# is notable because it shipped *after* this
lesson was written — the class applies as much to a fresh language as to
a grammar bump. The reach extends past `getter.rs` / `checker.rs` to
`alterator.rs`, `spaces.rs`, and every file under `src/metrics/`.

**Ruby needs the named clause, not the keyword token** (#190,
`c42edf2`). tree-sitter-ruby emits *two* kinds per control-flow
boundary: a keyword token (`Else2`, `Elsif2`, `When2`) and a named
clause (`Else`, `Elsif`, `When`), plus an implicit `Then` clause around
every `if` body even with no `then` in source. Counting both
double-counts; counting only the keyword misses implicit-`then` bodies.
The Ruby `Abc` impl matches the named clause — a template for any
grammar with this paired shape.

**A grammar bump renumbers anonymous tokens while every named node holds
still** (#519, `ada17475`). tree-sitter-groovy v0.2.2 added a `;`
terminator at kind_id 2, pushing `Shebang`, `COMMA`, `If`, `LPAREN`,
`RPAREN`, `Else`, `While`, `For` each up by one. Named nodes (151+),
operator tokens, and the variant *set* were untouched, so the alias
sweep above finds nothing — but the stale enum claimed `Else = 10` while
the live grammar used 10 = `)`. Cognitive's Groovy impl dispatches on
the `else` keyword token, so it fired on every `)` and missed every real
`else`. This was **not** silent — four cognitive tests went red — and
that is the trap: stable named-node ids tempt you to skip regeneration
and blame your own change. The first hint was `bca dump` showing `{;:2}`
where the enum said `Shebang = 2`.

**An un-emitted alias can cancel a misclassification, so a "compliant"
sibling may be two bugs deep** (#1263). Groovy's operand arm listed
`QualifiedType` (221) while the runtime emits the alias `QualifiedType2`
(228), so the container-as-operand bug being fixed for the JS family
never fired there — and the issue's own survey pronounced Groovy
leaves-only "empirically". Probe a sibling-compliance claim with
`bca ops` on the exact construct rather than trusting a survey, and when
the fix is to *remove* a kind, remove its un-fired aliases too instead
of completing the list.

**A bump can add an alias that leaves the old id unreported** (#1896).
tree-sitter-groovy 0.6.0 gave `variable_declarator` and
`assignment_expression` a second alias each. The regenerated enum gained
`VariableDeclarator2` and `AssignmentExpression2`, and the parser reports
only those. Every consumer naming the bare variant still compiled, and
every Groovy field read zero attributes until the ABC walk, the
`final`-binding test and NPA moved to the new ids. Run the variant sweep
against the *new* enum: for each matched rule that gained a suffixed
variant, dump a fixture to see which id the parser reports.
