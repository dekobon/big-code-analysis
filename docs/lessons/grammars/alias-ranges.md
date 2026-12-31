# 21. Hidden-rule alias nodes extend their byte range to the shared delimiter

**Lesson:** Never assume a node's source text matches its visible token
name. Before pinning Halstead operand counts — or any text-keyed metric
— on an interpolation-bearing snippet, dump the AST with byte ranges and
confirm what each visible node actually spans. `node.utf8_text(src)` is
the source of truth; kind names like `identifier` describe the *rule*,
not the bytes. When a count comes out one higher than expected, check
whether the AST is splitting an identifier the way you assumed before
touching production code.

A visible node's `kind()` names the rule it came from; its
`start_byte()` / `end_byte()` describe which bytes the rule consumed.
When a grammar uses a hidden rule to consume a sigil together with an
identifier (`seq('$', $._foo)`, `seq('#{', $._expr, '}')`, alias
inlining), the visible node can span the delimiter. `utf8_text` then
returns `"$name"` for a node of kind `identifier`, making `$name` and
`name` distinct entries in any text-keyed store.

**Kotlin short-form string templates** (#191, `7a8ccac`). The production
`is_child(Interpolation)` guard was correct; the *test's* expected counts
assumed `name` inside `$name` shared an operand bucket with the
parameter `name` outside the string. tree-sitter-kotlin-ng emits a
visible `identifier` whose byte range starts at the `$`, so
`u_operands` is 4, not 3. The same hazard applies to
`template_substitution` wrappers, heredoc body splices, and Perl sigil
variables.
