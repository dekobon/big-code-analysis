# 14. Forked language enums collapse via shared identifiers

**Lesson:** Whenever a helper branches on the output of a domain enum's
identity method (`get_name()`, `to_str()`), test it **through the enum**,
not through literal strings — a literal test exercises a path production
cannot reach. Before adding a per-variant arm, check whether the identity
method collapses two variants to the same value; if so, the arm is dead.
When the helper feeds a downstream artifact (a CSS rule, a JSON key),
add a test walking every slug the helper can emit and asserting the
artifact exists. And when the enum implements `Display` + `FromStr`, pin
injectivity with one test iterating **every** variant and asserting
`from_str(to_string(v)) == Ok(v)` — a spot-check misses exactly the
variant you forgot.

When two variants are dialects of one language, an identity method
typically collapses them: `LANG::Tsx::get_name()` returned
`"typescript"`. Any helper branching on that canonical name has
unreachable arms, while a unit test driving it with a literal string
happily simulates a path that does not exist.

**`lang-tsx` palette arm dead in the HTML report** (#139, `0a9eca1`).
`language_palette_slug` had explicit arms for `"tsx"` and the stylesheet
shipped `.lang-tsx` rules for light and dark mode.
`language_palette_slug_known_and_fallback` asserted on the helper with
literal inputs and agreed. But production called
`language_palette_slug(lang.get_name())`, and TSX collapses to
TypeScript before reaching the helper. The fix dropped the dead arm,
replaced the `match` with a `LANGUAGE_PALETTE` table an enforcement test
introspects for light+dark rules, and added an end-to-end test through
`LANG::Tsx`.

**The same root, opposite direction** (#265 batch, `182974b`). The first
PyO3 bindings published the lowercased Rust variant name (`"mozjs"`)
while the CLI showed `"javascript"`. Users feeding the CLI's own output
back to the bindings hit `UnsupportedLanguageError("javascript")`. There
production matched a name the enum cannot emit; here the public API
exposed a name the identity method cannot emit.

**The collapse root, finally eliminated** (#540, `57e056d9`). `mk_langs!`
gave both `Tsx` and `Typescript` the string `"typescript"`, so
`FromStr("typescript")` resolved to whichever was declared first —
leaving `LANG::Typescript` impossible to parse or round-trip. The
existing test `aliased_typescript_name_resolves_to_first_declared_variant`
*documented* the collapse as expected, cementing the bug. The 2.0 fix
gave every variant a distinct slug, which also let the Python override
above be deleted, and replaced the per-variant assertions with one
iterating every variant — proving round-trip fidelity and injectivity
together — plus a `no_variant_slug_contains_punctuation` guard.
