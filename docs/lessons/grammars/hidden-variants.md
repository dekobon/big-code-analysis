# 34. Tree-sitter hidden-rule variants exist in the enum but never surface

**Lesson:** Before listing a "looks like an alias" variant in a
classification predicate, check the grammar's `kind_for_id` mapping (or
grep the `Lang::Variant => "name"` arm in
`src/languages/language_<lang>.rs`). If the name starts with `_` the rule
is hidden: the variant exists in the enum and never appears in a real
AST. Either omit the defensive arm, or — preferred — keep it **and** add
a drift-marker assertion
(`!ast_has_kind_id(&parser, Lang::HiddenVariant as u16)`) whose message
names the hidden rule and demands replacement on drift. A hidden-rule
variant without a drift marker is an invisible promise: it looks like
coverage and protects nothing observable today. The underscore
identifies a hidden rule; it does not establish that a non-underscore
alias is *reachable*. When the name is ordinary, probe every context the
construct appears in before concluding the variant is live — the remedy
is the same drift marker either way.

The parser flattens hidden rules away, so a defensive arm listing one is
dead code today and a correctness promise *if* a future grammar revision
promotes the rule. Without the asserted-absent test, that promotion goes
undetected: the parser starts emitting the variant and the predicate
either silently misses it or silently catches it — either way the
codebase loses visibility into what changed.

**Java/Groovy/Php `is_string` consolidation made the heuristic
explicit** (#301, `7192d56`, `5829560`). Per-variant coverage for the new
`impl_simple_is_string!` macro required exercising every variant in
every invocation, and three would not appear in any constructible
source: `Java::MultilineStringLiteral` (text blocks parse as regular
`StringLiteral`), `Groovy::StringLiteral2` (triple-quoted strings do
the same), and `Php::String3` (the `_string` hidden supertype). Each
maps to a name beginning with `_`, confirming the heuristic. The
remediation keeps the arm and pins the absence.

**An alias with an ordinary name that the grammar never emits** (#1268).
`Bash::TernaryExpression2` maps to `"ternary_expression"` with no leading
underscore, so the heuristic above answers "not hidden". Across all eight
arithmetic contexts the grammar admits — `$(( … ))`, a bare `(( … ))`
statement, a c-style `for ((…))` header, `let`, an array subscript, an
`if (( … ))` condition, a `declare -i` initializer, and a plain
assignment — the parser emits only the unsuffixed kind. The defensive arm
stays and carries the same `ast_has_kind_id` marker; what changed is that
identifying the case took a probe rather than a grep.

**A "defensive" list is where reachable kinds go to hide** (#1699,
PR #1769). The per-language doc tables' `defensive` lists — kinds the
harness requires declared and *unseen* — held JS `using_declaration`,
TS `module` / `computed_property_name` / `variable_declaration`, TSX
`html_comment` and C / Objective-C `preproc_elifdef`, some as kinds the
fixture "leaves to" another language's; `bca dump` spelled every one
(`using x = f()`, `module M {}`, `--> html` on its own line, `#elifdef`
under `#ifdef`). Unseen was true only because no fixture spelled them,
so the row
tests exercised neither their classification nor, for the gated
ones, either side of the gate. Each now has a row, and the lists hold
only aliases unobserved under every context probed.
