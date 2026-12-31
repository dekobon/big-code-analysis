# 54. A "no-op regen" must be proven by an actual regen + diff

**Lesson:** Treat any "this regeneration is a no-op / metric-neutral"
claim as a hypothesis to discharge by running the generator at the pinned
version and diffing the **full** output — `grammar.json`,
`node-types.json`, `parser.c`, and every file under `src/tree_sitter/`.
Never assert it from a marker, a baseline, or a previous contributor's
note. When you bump a notification-only marker, run the matching
`generate-grammars/generate-*.sh` in the same change; when you hand-apply
generated output, commit exactly what the tool emits, not the hunks you
anticipated. A gate comparing two *declarations* (marker vs baseline)
gives false confidence unless paired with a test exercising a construct
only the declared version can parse — that test, not the gate, is what
pins the artifact.

**The bundled `tree-sitter-mozjs` parser was stale at JavaScript 0.23.1
for months while every declaration claimed 0.25.0** (#407, `48bc293`;
root cause in #1207 / #400). The marker was bumped without re-running
`generate-mozjs.sh`, and #400 then pinned the `grammar-marker-sync`
baseline at 0.25.0 on the recorded belief that the regen was a no-op — a
belief never verified. The real regen rewrites ~110k lines of `parser.c`
and adds the `using` / `await using` declaration that 0.23.1 lacked;
`grammar.json` is ABI-independent, so this is a true base-grammar
difference. The gate stayed green throughout because it compares the
`Cargo.toml` marker against a baseline string, never against the bundled
`src/parser.c`. The bump turned out metric-neutral for the existing
corpus — luck, not design — and `mozjs_parses_using_declaration` now
pins the capability.

**A subtler half-regen in `tree-sitter-mozcpp`** (#406, `c3c58930`; gap
fixed in #407). That fix advanced `parser.c` and `parser.h` to the 0.26.9
form but left `src/tree_sitter/array.h` at the pre-0.26 layout, so the
crate was stamped as 0.26.9 output while a bare `tree-sitter generate`
would re-diff `array.h` every time. Caught only because a *full* regen on
a sibling grammar surfaced that the grammar-independent runtime header
did not match. Committing the subset you expected to change, in place of
the tool's complete output, is the same stale-artifact bug in a smaller
hat.
