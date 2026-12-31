# 46. A pasted BOM literal is three Latin-1 codepoints, not U+FEFF

**Lesson:** Any non-ASCII source literal that exists to match a runtime
value should be written with `\u{...}` escapes, not rendered glyphs. The
compiler accepts both; only runtime comparison reveals the divergence.
The mojibake-vs-canonical class recurs whenever you copy-paste BOM,
zero-width, right-to-left, or Asian-range text from an editor that
mis-decodes the input. Defensive accept-both is safer than
canonical-only when the source of truth is well understood.

`"ï»¿"` is three codepoints (U+00EF U+00BB U+00BF) — the UTF-8 BOM's
three bytes reinterpreted as Latin-1 chars. The canonical BOM any UTF-8
decoder produces is one codepoint, U+FEFF. Their `chars()` iterators are
disjoint and `==` returns `false`.

**`sanitize_identifier`'s BOM check matched only the mojibake form**
(#345, `fed31a4`). `enums/src/common.rs` had `if name == "ï»¿"`, intended
to map a BOM token to a stable `"BOM"` identifier. tree-sitter exposes
node kinds as valid UTF-8, so a grammar surfacing a BOM token returns
U+FEFF and the branch misses. The fall-through landed in the generic
character loop, where U+FEFF hits the `_ => continue` catch-all, produced
an empty identifier, and triggered the `Anon{i}` fallback — generating an
`Anon<N>` variant instead of the `BOM` identifier the code claimed to
emit. Reachable but latent. The fix matches both forms explicitly with
`\u{FEFF}` / `\u{00EF}\u{00BB}\u{00BF}`.
