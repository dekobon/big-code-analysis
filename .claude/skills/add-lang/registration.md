# Language addition: registration

Use this phase with the [language workflow](SKILL.md). Paths in commands start at the repository root.

## Step 0: Setup and validation

### 0a: Ensure clean working tree

```bash
git status --porcelain
```

Start a new addition on a clean checkout because generation and formatting affect shared files.
On resume, verify existing work against the previous handoff and continue from the last confirmed
phase. If unrelated edits could be overwritten or ownership is unclear, stop and report the affected
paths. Preserve all existing changes.

### 0b: Validate name and version pin

- Confirm `<lang-name>` is not already a variant in
  `big-code-analysis-ast/src/langs.rs` (search for `LANG::<lang-name>`).
- Confirm `<grammar-crate>=<version>` parses cleanly and that
  `crates.io/crates/<grammar-crate>` actually publishes
  `<version>` — fetch the crate page or `cargo search` to verify.
- Confirm the crate's `tree-sitter` dependency range is compatible
  with the `tree-sitter` version pinned in the workspace root
  `Cargo.toml`. **Re-read `Cargo.toml` to get the current pin** — do
  not trust any version cached in this skill. Run
  `rg '^tree-sitter ' Cargo.toml` and use whatever it prints. If the
  grammar requires a newer `tree-sitter`, STOP and ask the user —
  bumping the workspace `tree-sitter` is a separate, larger change.

## Step 1: Wire up the `enums` codegen helper

The `enums` crate is excluded from the default workspace and exists
solely to regenerate `big-code-analysis-ast/src/languages/language_<lang>.rs` from a tree-sitter
grammar's node-kind table. Wire it up first so we can produce the enum
file before touching the main crate.

### 1a: Add the grammar crate to `enums/Cargo.toml`

Insert the dep alphabetically among the other `tree-sitter-*` lines:

```toml
tree-sitter-<lang> = "=<version>"
```

### 1b: Register the language in `enums/src/languages.rs`

The `enums` crate's `mk_langs!` is **not** the ten-field tuple macro of
`big-code-analysis-ast/src/langs.rs` (Step 2c). It takes bare variant
identifiers, one per line, and the grammar crate is bound separately
in 1c. The matcher is `( $( $camel:ident ),* )` with no trailing-comma
option (`enums/src/macros.rs`), so the last entry carries **no** comma
and the list currently ends `Groovy // -> …`. Append the variant by
adding a comma to the previous last entry and writing the new one bare,
with a `// -> <crate>` comment only when the backing crate is not the
obvious `tree_sitter_<lang>`:

```rust
    Groovy, // -> dekobon_tree_sitter_groovy
    <LangName> // -> <crate path, if non-obvious>
);
```

A comma after the new last entry fails to compile the `enums` crate.
Then bump `EXPECTED_LANG_VARIANT_COUNT` in `enums/tests/dispatch.rs`
and add a `lang_<lang>_resolves_to_<crate>` test beside the existing
ones — `make enums-check` runs that file and fails on the count.

### 1c: Register the language in `enums/src/macros.rs`

Add a match arm to the `mk_get_language!` macro rule. The project's
current convention is `tree_sitter_<lang>::LANGUAGE.into()` (the
upstream `tree_sitter_<lang>::language()` form is the older API and
should not be used). Most modern grammar crates expose a single
`LANGUAGE` constant. If the crate exports neither — only relevant for
older 0.20-era crates — bump it to a 0.23.x release in the same
change; do not paper over with `cfg`-gated wiring:

```rust
Lang::<LangName> => tree_sitter_<lang>::LANGUAGE.into(),
```

**Variant grammars.** Some crates expose multiple LANGUAGE constants
because they ship more than one dialect. Inspect the grammar crate's
`lib.rs` (or its docs.rs page) before writing the arm. Examples
already in `enums/src/macros.rs`:

```rust
Lang::Typescript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
Lang::Tsx        => tree_sitter_typescript::LANGUAGE_TSX.into(),
```

If the new grammar exposes a single dialect, use `LANGUAGE`. If it
exposes more (e.g. `LANGUAGE_FOO` and `LANGUAGE_BAR`), pick the one
that matches the dialect you are wiring up — and consider whether
**both** dialects deserve separate `Lang::` variants (as Typescript
and Tsx do).

**Dialect identity-collapse trap.** If you do split a grammar into
two `Lang::` variants, `LANG::get_name()` typically collapses the
dialect to the canonical name (`Lang::Tsx::get_name() == "typescript"`).
Any downstream helper that branches on `get_name()` — the HTML
report's `language_palette_slug` is the canonical example
(issue #139, `0a9eca1`) — has dead arms for the collapsed variant
that no string-keyed unit test will exercise. After Step 1, search for
`get_name()` call sites and either (a) drive their per-language
`match`es through the enum itself, not literal strings, or (b)
confirm the collapsed canonical name is what the helper sees and
delete the dead arm. See [lesson 14](../../../docs/lessons/grammars/forked-enums.md).

### 1d: Verify the empty-kind fallback is present

`enums/src/common.rs` must include the `Anon{i}` fallback for empty
kind names:

```rust
let mut name = camel_case(&sanitize_identifier(kind));
if name.is_empty() {
    name = format!("Anon{i}");
}
```

This was added during Go support because `tree-sitter-go` emits an
empty kind name at one position. If it is missing, add it.

### 1e: Generate `language_<lang>.rs`

From the repo root, mirroring `recreate-grammars.sh`:

```bash
cargo run --manifest-path ./enums/Cargo.toml -- \
    -l rust -o ./big-code-analysis-ast/src/languages
cargo fmt --all
```

(The `--manifest-path` form avoids `cd`, which keeps the workflow
worktree-safe; `-l rust` and the default `-f language_$` are what the
project uses. `cargo fmt` is mandatory because generated files are not
formatted to project conventions, and skipping it leaves them as a
spurious diff during validation.)

**Heads up: this regenerates EVERY language file**, not just the new
one. The `enums` binary iterates `Lang::into_enum_iter()` and writes
one file per registered variant. After running, inspect the diff:

```bash
git status -- big-code-analysis-ast/src/languages/
git diff big-code-analysis-ast/src/languages/
```

The new `language_<lang>.rs` should appear as a new file. Existing
`language_*.rs` files should normally show no diff (or only
formatting-equivalent diffs). If a sibling language file changes
substantively, it means the codegen output drifted — investigate
before continuing; do not commit unintended changes to other
languages. The drift is almost always rooted in
`enums/templates/rust.rs` (e.g. attribute conventions in the template
no longer matching what the workspace clippy gate expects); fix the
template and re-run codegen. See the `enums/templates/rust.rs` example in
[lesson 15](../../../docs/lessons/tooling/excluded-crates.md).

Confirm the new file exists at `big-code-analysis-ast/src/languages/language_<lang>.rs` and
that it carries the `// Code generated; DO NOT EDIT.` marker (after the
file-level `#![allow(...)]` lines, around line 8).

If the project also depends on C-macro tables for the new language
(only relevant for C/C++ family preprocessor work), also run:

```bash
cargo run --manifest-path ./enums/Cargo.toml -- \
    -l c_macros -o ./big-code-analysis-ast/src/c_langs_macros
```

Most languages do not need this step.

---

## Step 2: Wire the grammar into the main crate

### 2a: Wire the grammar into two manifests

Since #1376 the grammar crates are dependencies of
`big-code-analysis-ast`, not of the root crate, so a language needs
three edits across two manifests (plus the `enums/Cargo.toml` pin from
1a, which is workspace-excluded and cannot inherit — four edits, of
which the root pin, the `enums` pin and the `mk_langs!` version field
carry the version literal). Missing any of them leaves `LANG::<New>` returning
`LanguageDisabled` in every build, or leaves an unused dependency that
`cargo +nightly udeps` fails on.

1. Root `Cargo.toml`, `[workspace.dependencies]` — the version pin,
   inserted alphabetically among the other `tree-sitter-*` entries
   (same pinned-version line as 1a):

   ```toml
   tree-sitter-<lang> = "=<version>"
   ```

2. `big-code-analysis-ast/Cargo.toml` — the optional dependency and the
   feature that enables it, plus an entry in `all-languages`:

   ```toml
   [dependencies]
   tree-sitter-<lang> = { workspace = true, optional = true }

   [features]
   all-languages = [..., "<lang>", ...]
   <lang> = ["dep:tree-sitter-<lang>"]
   ```

3. Root `Cargo.toml`, `[features]` — the forwarding feature and the
   matching `all-languages` entry, so the root's feature set stays a
   superset of the sub-crate's:

   ```toml
   all-languages = [..., "<lang>", ...]
   <lang> = ["big-code-analysis-ast/<lang>"]
   ```

The feature name is the lowercase language name and must equal the
first field of the Step 2c tuple: `mk_lang!` / `mk_action!` gate every
grammar reference on `#[cfg(feature = "<that string>")]`, and
`utils/check-test-lang-gates.py` derives per-test `cfg` markers from
the same string (Step 5g).

### 2b: Export the generated module from `big-code-analysis-ast/src/languages/mod.rs`

```rust
pub mod language_<lang>;
pub use language_<lang>::*;
```

Insert alphabetically.

### 2c: Add the language definition to `big-code-analysis-ast/src/langs.rs`

Append a `mk_langs!` tuple. The live macro takes **ten** fields, in
the order the comment block at the top of the invocation numbers them
— re-read that block rather than trusting this copy:

```rust
(
    "<lowercase-lang>",            // 1) Cargo feature (Step 2a)
    <LangName>,                    // 2) LANG variant
    "The `<LangName>` language",   // 3) description (rustdoc on the variant)
    "<lowercase-lang>",            // 4) display name
    <LangName>Code,                // 5) per-language tag struct
    <LangName>Parser,              // 6) parser alias
    tree_sitter_<lang>,            // 7) grammar crate (fed to `get_language!`)
    [<ext1>, <ext2>, ...],         // 8) file extensions, no dots
    ["<emacs-mode>"],              // 9) emacs modes
    "<version>"                    // 10) pinned grammar version, no `=`
),
```

Field 10 is the `X.Y.Z` from `<grammar-crate>=<version>`, without the
`=`. `grammar_version_matches_cargo_toml_pin` (a test in the same
file) reads the root `Cargo.toml` and fails on any disagreement — and
its `dep_key` match is exhaustive over `LANG`, so add an arm mapping
the new variant to its `[workspace.dependencies]` key, or the crate
does not compile. The emacs mode is conventionally the lowercase
language name (e.g. `"rust"`, `"go"`, `"ruby"`). Use the file
extensions parsed in Step 0 (without dots).

Field 7 is resolved by `get_language!` in
`big-code-analysis-ast/src/macros/mod.rs`, whose default arm is
`$name::LANGUAGE.into()`. A crate exposing several dialect constants
(`tree_sitter_typescript::LANGUAGE_TSX`, `tree_sitter_php::LANGUAGE_PHP`)
needs a dedicated arm there, mirroring the one you wrote in 1c.

Three hand-maintained lists in the same crate must gain the language
too:

- `with_any_parser!` in `big-code-analysis-ast/src/macros/mod.rs` —
  one `AnyParser::<LangName>($p) => $body,` arm; a non-exhaustive-match
  compile error says so;
- the `tables` list in `python_reader_agrees_with_the_compiled_tables`
  (`big-code-analysis-ast/src/roles/mod.rs`) — its first assertion
  holds the list to the `LANG` enum, so the test fails until Step 3a's
  table is registered there;
- `roundtrip_tests!` in
  `big-code-analysis-ast/src/language_enum_roundtrip.rs` — the
  generated-table drift guard. Nothing fails when this one is
  forgotten; the new enum simply goes unguarded, so add it now.

Outside the AST crate, `language_display_name` in
`big-code-analysis-cli/src/markdown_report.rs` is a wildcard-free
`match LANG` and needs a display arm, and the crate docs in `src/lib.rs`
list every language with its feature name. The `tests/parity/*.rs`
suites each `match lang` over the whole enum to pick a fixture; the
ones without a wildcard arm stop compiling until the new language has
a row (Step 5f).

### 2d: Compile-check

```bash
cargo check -p big-code-analysis
```

Expect missing-impl errors for `Checker`/`Getter`/`Alterator` and the
metric traits — those are the next steps. `Profile::resolve` in
`big-code-analysis-ast/src/documentation/options.rs` is an exhaustive
`match LANG` too: it fails until Step 3e gives the language a profile
or `None`.
