# Language addition: AST

Use this phase with the [language workflow](SKILL.md). Paths in commands start at the repository root.

## Step 3: Implement core AST plumbing

For each impl below, **read the analogous impl for a similar language
first** (Java and Kotlin are usually the closest match for
imperative-with-classes; Rust for everything else) and mirror its
structure. Use available symbol navigation or repository search.

**No panics on reachable paths.** Follow the [Rust conventions](../../../docs/conventions/rust.md).
[Lesson 5](../../../docs/lessons/rust/reachable-panics.md) extends the same discipline to
`unreachable!()`: every `match node.kind_id() { ... }` in
`checker/<lang>.rs`, `getter/<lang>.rs`, and the per-language metric
impls must terminate in an `Unknown` / `_` arm — never
`unreachable!()`. The next grammar bump WILL add an aliased kind_id
(Step 3.5 / lesson 2) that flips an `unreachable!()` arm reachable in
production.

**Per-language files, not appended blocks.** Since #1376 each trait
lives in a dispatcher module with one file per language:
`big-code-analysis-ast/src/checker/<lang>.rs`,
`big-code-analysis-ast/src/getter/<lang>.rs`,
`big-code-analysis-ast/src/roles/<lang>.rs`, and under `src/metrics/`
the `abc/`, `cognitive/`, `cyclomatic/`, `loc/`, `npa/` and `npm/`
directories. Create the new file and register it with a `mod <lang>;`
line in the parent (`checker.rs`, `getter.rs`, `roles/mod.rs`,
`metrics/<metric>.rs`); the remaining traits (`Alterator`, `Exit`,
`Halstead`, `Mi`, `NArgs`, `Nom`, `Tokens`, `Wmc`) still take an impl
block in the single file.

**Synthetic `Unit` root.** Tree-sitter can return a non-`Unit` root
(an `ERROR` node, or an inner `struct` / `function` / `namespace`
promoted to root) on partially-parseable input. `src/spaces/compute.rs`
pushes a synthetic `Unit` whenever the parser's root kind is not the
language's canonical `Unit` kind, anchored to the full input range.
Confirm this fallback covers the new language — write a regression
test that parses a deliberately malformed fixture and asserts
`blank ≥ 0` and `kind == Unit` at the file level. See
[lesson 9](../../../docs/lessons/grammars/synthetic-roots.md) (issue #80, `dc09eb3`).

### 3a: Role table in `big-code-analysis-ast/src/roles/<lang>.rs`

Since #1691 the kind lists the classifiers and metric dispatchers read
are **declared once per language** in a `role_table!`, and the
`Checker` / `Getter` impls of 3b–3c forward to the rows rather than
restating them. Write the table first; the impls then have something
to read. The module doc of `big-code-analysis-ast/src/roles/mod.rs` is
the reference for the row grammar and the fixed role set — read it in
full before writing a row, then read two sibling tables
(`roles/lua.rs` is the smallest kind-only one, `roles/java.rs` a
class-bearing one).

Every role in the set gets exactly one of: declared rows
(`owns [..]`, optionally `pays [..]` / `project` / `wraps` /
`excludes`), `absent "why"`, or `pending Rnn`. Register the file with a
`pub mod <lang>;` line in `roles/mod.rs` and add it to the `tables`
list of `python_reader_agrees_with_the_compiled_tables` in the same
file (Step 2c).

**Three gates read the table, and a new language starts with zero
grandfathered debt.** All three run in `make pre-commit`, each through
the single reader `utils/role_tables.py`, and each keeps a baseline
that `--update` can only shrink (`--bootstrap` refuses a file that
exists or is tracked at `HEAD`). Read the module docstring at the top
of each `utils/check-role-*.py` before the first run:

- `make role-census` (`.role-census-baseline.txt`): every
  (language, role) cell is rows, `absent`, or `pending`. A `pending`
  cell not already in the baseline fails — so for a new language write
  **no** `pending` rows. Where a sibling table says `pending R07` /
  `pending R09` for a role (`Branch`, `Loop`, `ElseIf`, `Exit`, the
  `Comment` / `Doc*` family), the new language must declare the real
  rows or an honest `absent`; the census matrix (`--matrix`) shows how
  the siblings filled the cells that are already declared.
- `make role-coverage` (`.role-coverage-baseline.txt`): every runtime
  kind id in `language_<lang>.rs` — named and anonymous, visible and
  hidden, every numbered alias — is claimed by some row (`owns`,
  `pays`, `wraps`), excluded by a row's `excludes [Kind "why"]`, or
  baselined. A language with no baseline section fails with a message
  telling you to add a `[<Lang> <crate> <version>]` section listing
  every residue entry. `--report` prints only per-language *counts*
  and the `excluded …` lines, not the entries, and the per-entry
  errors fire only once a section exists — so get the entries from a
  scratch bootstrap, which writes every language's residue in baseline
  format, and copy the new language's block across:

  ```bash
  scratch_dir=$(mktemp -d "${TMPDIR:-/tmp}/bca-role-coverage.XXXXXX") || exit 1
  python3 utils/check-role-coverage.py --bootstrap \
    --baseline "$scratch_dir/baseline.txt" || exit 1
  # copy the `[<Lang> <crate> <version>]` section and its entries from
  # the scratch file into .role-coverage-baseline.txt, then:
  make role-coverage
  ```

  (`--bootstrap` refuses any path that already exists — the tracked
  real file, and equally a file `mktemp` has just created — so the
  scratch path must be a name inside a fresh directory, not a file.)
  That copied block is the one deliberate way to record
  residue; trim it to the kinds no role can honestly claim or exclude
  before committing, and expect a reviewer to ask about each entry.
- `make role-bypass` (`.role-bypass-baseline.txt`): inside the
  consumer boundary — `checker/`, `getter/`, `macros/kind_sets.rs`,
  `c_langs_macros/` and the `abc` / `cyclomatic` / `cognitive` /
  `nexits` / `npm` / `npa` metric modules — a kind a row claims must
  not be restated as classification (`matches!`, a match arm,
  `kind_id() == Lang::Kind`, `kind() == "…"`). Read the row instead
  (`crate::roles::<lang>::<role>::owns` / `lists_kind` /
  `pays_at_leaf_kind`). A site that is not membership — naming,
  traversal, a doc-attachment rule — takes
  `// role-bypass: allow(<Role>) — <reason>` on the line above, naming
  the role whose row claims the kind.

**Corpus observation.** `make role-coverage` runs with
`--require-observations`, so `.role-coverage-observed.txt` must be
current, and it is stale the moment `mk_langs!` has a language the
file has no section for. Run `make role-coverage-observe` (builds
`bca --release` with `--locked` and reads the tracked files of the
corpus submodules under `tests/repositories/` from their git index)
after Step 2 compiles; it records the new
language as `not-sampled` when no corpus file carries one of its
extensions — reported in every run, never a failure, and the only
cure is a corpus with files in that language. The record also pins
the grammar version it observed under, so re-run `--observe` after
any version change. The observer refuses a corpus submodule with local
changes; the Makefile target is a bare `--observe`, so to override run
`python3 utils/check-role-coverage.py --observe --allow-dirty` directly.
Even then it samples only what a corpus's index lists (#1836): stage a
new `control_flow/<lang>/` fixture in the output submodule first, or
the language is recorded `not-sampled`.

### 3b: `Checker` impl in `big-code-analysis-ast/src/checker/<lang>.rs`

Create the file, add `mod <lang>;` to `checker.rs`, and write
`impl Checker for <LangName>Code`. Required methods:

- `is_comment` — match the grammar's comment node kind id.
- `is_useful_comment` — usually `false`.
- `is_doc_comment` and the doc-run family (`is_doc_target`,
  `is_doc_run_opener`, `ends_doc_run`, `is_doc_run_directive`,
  `holds_doc_comment_in_body`) — what the language's own
  documentation tool reads (#1597). They feed `dloc`; the defaults
  answer `false`, which is right for a language with no doc
  convention. Where one exists, `lang_helpers/doc_text.rs` has the
  shared opener tests.
- `is_func_space_with_code`, `is_func_with_code`, `is_closure` —
  forward to the table: `crate::roles::<lang>::opens_space` (emitted
  once per table as the fold over every `opens K` annotation on the
  `FuncOpener` and `Container` rows) for the space predicate,
  `func_opener::is_callable` for `is_func_with_code`, `closure::owns`
  for `is_closure` (#1696). The two `_with_code` predicates are
  required: the trait gives them no default (#1863). Copy the Lua or
  Go shape, including `impl_byte_less_func_space!`, which emits the
  byte-less `is_func_space` with its build-time pin. That one is
  required too, so the build fails without the macro.
- `is_call`, `is_call_with_code`, `is_string`,
  `is_string_with_code` — one `impl_row_predicates!(<lang>, call, …)`
  and one `impl_row_predicates!(<lang>, string_lit, …)` line each
  (#1698). The two `_with_code` predicates are required (#1863), so
  both lines are needed even where a row is `absent`.
- `is_non_arg` — punctuation kinds inside argument lists
  (`LPAREN`, `COMMA`, `RPAREN`, etc.). Not a role; written by kind.
- `is_else_if` — `#[inline]`. **Do not blind-copy the Go
  form.** Before writing the predicate, parse a representative
  `if x { … } else if y { … } else { … }` snippet with the new
  grammar (the `tree-sitter` CLI, or a quick test fixture) and look
  at the AST shape. Since #1697 the strategy is the `ElseIf` row's
  gate in `roles/<lang>.rs` and the Checker is `impl_else_if_from_row!
  (<lang>)`; [lesson 10](../../../docs/lessons/grammars/construct-shapes.md) and
  `docs/development/grammar_dispatch.md` §4 catalogue the strategies.
  **Re-derive the membership rather than trusting this table** — it
  moves with every language:

  ```bash
  rg -n 'ElseIf \{' big-code-analysis-ast/src/roles/*.rs
  rg -o 'else_if_(parent_clause|prev_sibling)_gate!\(\s*(\w+)' -r '$1 $2' \
     big-code-analysis-ast/src/roles/ --no-filename | sort
  ```

  | Grammar model | Row form | Languages (at writing) |
  | --- | --- | --- |
  | `else_clause` wrapper around the nested `if` | `ElseIf { owns [IfStatement(gated_by continues_else_clause)] pays [] }` with `else_if_parent_clause_gate!` | C, C++, Mozcpp, Objc, Rust, JS, Mozjs, TS, TSX; PHP's two-word form by its own gate |
  | bare `else` token, nested `if` as next sibling | same owner, `else_if_prev_sibling_gate!` | C#, Groovy, Java, Kotlin |
  | dedicated `elseif` / `elsif` / `elif` clause node | `ElseIf { owns [ElifClause(pays_itself)] pays [] }` | Bash, iRules, Lua, Perl, Ruby, Tcl; PHP's one-word form |
  | nested `if` whose parent is the outer `if` | hand-written gate on the row | Go |
  | sole statement of the `else:` block | hand-written gate; Checker is `Branch ∧ ElseIf` | Python |
  | no `else if` chain in the language | `ElseIf { absent "why" }`; Checker keeps the trait default | Elixir |

  Pick the strategy whose model matches the grammar; an
  always-`false` Checker with no `absent` row is a bug, not a
  deferral. Issue #115
  (`013bff9`) caught exactly this in Java and C# after-the-fact —
  both languages had shipped the stub, and lesson 10 was written in
  response. Step 5 requires an `<lang>_else_if_chain` cognitive test
  that asserts the chain produces a *lower* score than the same
  number of `if` blocks nested inside one another — that test would
  have caught both #115 stubs the moment they were written.

- `is_primitive` — usually `false` unless the grammar emits a
  primitive-type kind (most don't); where it does, the `Primitive`
  row is the source of truth.

### 3c: `Getter` impl in `big-code-analysis-ast/src/getter/<lang>.rs`

Create the file, add `mod <lang>;` to `getter.rs`, and write
`impl Getter for <LangName>Code`. Required methods:

- `get_space_kind_with_code` — **required** by the trait (no default,
  #1863); forward to `crate::roles::<lang>::opens_space`, the fold
  over every `opens K` annotation on the `FuncOpener` and `Container`
  rows (#1696). `impl_byte_less_space_kind!(<lang>);` emits the
  byte-less `get_space_kind` with its build-time pin, as the Lua and
  Go impls do; it is required too. `is_func_space` and
  `get_space_kind` must read the same predicate or the space tree
  disagrees with itself (`grammar-dispatch.md` §7).
- `keyword_roles!(<lang>);` — emits `get_keyword_role`, which is
  **required** by the trait (no default), from the `Modifier`,
  `DeclKeyword` and `Primitive` rows. Pass `primitive: Operand` if the
  language bills a primitive type as an operand (PHP does).
- `paying_roles!(<lang>);` — emits `get_paying_role` from the seven
  paying-construct rows (`Comparison`, `ShortCircuit`, `EagerLogical`,
  `Ternary`, `CaseArm`, `Guard`, `NullSafe`).
- `get_op_type` — Halstead operator/operand classification of
  **everything the rows do not already bill**. This is still the
  largest piece of language-specific work. Read the grammar's
  `node-types.json` (in the grammar crate's published source) or run
  `bca dump` against a representative file to see what kinds appear.
  Bucket every remaining kind into `TokenRole::Operator`,
  `TokenRole::Operand`, or `TokenRole::Unknown`. Cover at minimum:
  - **Operators**: control-flow keywords, structural punctuation —
    only the *opening* delimiter of a pair (`{`, `[`, `(`; the
    `get_operator!` fold spells the pair as one operator, #695),
    `,`, `;`, `:`, `.`, `...` — and the arithmetic / logical / bitwise
    / assignment operators the rows do not own. Do **not** list a
    keyword a `Modifier` / `DeclKeyword` / `Primitive` row owns, or a
    token a paying row pays: `make role-bypass` reports it.
  - **Operands**: identifiers (plain, field, package, type, label,
    etc.), literals (int, float, string, char/rune, bool, nil, etc.).
- `get_operator!(<LangName>);` — final macro line.

**Naming-collision gotcha** (from Go): if the language enum's name
collides with a variant, alias it. Go's `Go::Go` (the `go` keyword)
clashed with `use Go::*` in pattern position; the fix was
`use Go as G;`. Detect the collision proactively after Step 1e:

```bash
rg "^\s*<LangName>\s*=" big-code-analysis-ast/src/languages/language_<lang>.rs
```

If the search returns a hit, alias the import at the top of the
metric file with `use <LangName> as <ShortAlias>;`.

**No kind_id classified as both operator and operand.** Each
`get_op_type` arm must route a given kind_id to exactly one of
`TokenRole::Operator`, `TokenRole::Operand`, or
`TokenRole::Unknown`. A copy-paste that lands the same kind in
two arms produces `n1` / `n2` counts that disagree with the `bca ops`
output (TypeScript `String2` shipped this exact bug in `2248bcc`).
After classifying, the Halstead unit test added in Step 5 must
assert the load-bearing invariant from lesson 4: the metric store and
the `bca ops` store are independent, so run both on the same input
and check `len(dedupe(ops.operands)) == n2`. The test module in
`src/metrics/halstead.rs` has the helpers — `ops_of::<T>(source,
file)` returns the ops store, and `assert_ops_operands::<T>(source,
file, n2, vec![..])` pins both the deduplicated count and the operand
vocabulary (the Groovy and Perl rows show the call).

### 3d: `Alterator` impl in `big-code-analysis-ast/src/alterator.rs`

String literals render in `bca dump` as one verbatim leaf, so the dump
agrees with `find string` (#699). Add an `impl Alterator for
<LangName>Code` block that reads the `StringLit` row from 3a and
flattens what it lists, adding by kind only the non-string literals
the language also wants flattened (Go's `rune_literal`). Use the Go
impl as the template:

```rust
impl Alterator for <LangName>Code {
    fn alterate(
        node: &Node,
        code: &[u8],
        span: bool,
        field_name: Option<&'static str>,
        children: Vec<AstNode>,
    ) -> AstNode {
        let kind = node.kind_id();
        if crate::roles::<lang>::string_lit::lists_kind(kind)
            || matches!(kind.into(), <LangName>::RuneLiteral)
        {
            Self::flatten_verbatim(node, code, span, field_name)
        } else {
            Self::get_default(node, code, span, field_name, children)
        }
    }
}
```

Only `Preproc` and `Ccomment` — whose dump is not a user surface —
carry a bare `impl Alterator for XCode {}`; every extension-owning
grammar flattens its `StringLit` row.

### 3e: Documentation adapter (`Ast::documentation`)

The doc-run family of 3b feeds `dloc`. Source documentation extraction
(`Ast::documentation`) is a second consumer with its own adapter. Read
the "Implementation architecture" section of
`docs/development/documentation_extraction.md` first: it names the
layers, the two rule sets (`CheckerRules` for `dloc`,
`SourceProfileRules` for the index), the work budget and the collector
this step touches.

**Decide the convention first.** Either the language has a
documentation tool whose attachment rules the adapter follows (a
named convention, such as Groovydoc or shdoc), or it has none. With
none, the language resolves to no profile, as the helper grammars do:
collection reports `Capability::NoDeclarationModel` and nothing below
applies except the profile line, the tests that pin the helper outcome
and the book row. With a convention, write down which version of the
tool and which forms the adapter covers; everything else is a
pending assessment, never a silent absence.

The smallest existing adapter is Groovy's (`git show 4bb96330
e67e1cba`): it reuses the Java-family binding through `DOC_BINDING`,
adds no file under `documentation/collector/`, and touches only the
places below that a comment-before-declaration convention needs. A
convention with its own selection or text rules adds a collector file,
as Bash does (`git show 13745aba`: `documentation/collector/shdoc.rs`
and `lang_helpers/shdoc.rs`).

Where each piece goes:

- **`Profile`** (`big-code-analysis-ast/src/documentation/options.rs`):
  a variant, its `name()` (ASCII lowercase words joined by `-`, with a
  `bca-` prefix only for a convention BCA defines itself; the string
  is shape-stable, `STABILITY.md`), and its arm in `Profile::resolve`
  (`None` for no convention). The other exhaustive profile tables
  follow: `fuzz/src/documentation/header.rs` (`LANGUAGES`,
  `PROFILES` with a new selector, `expected_profile`),
  `fuzz/generate_documentation_seeds.py`, and the profile list in
  `each_language_accepts_only_its_own_convention_and_a_disabled_one_is_refused`
  (`documentation/collector/tests.rs`).
- **Checker source hooks** (`checker/<lang>.rs`): the defaults read the
  LOC hooks of 3b. Override only where the convention differs from
  the `dloc` reading: `is_source_doc_comment`, `source_doc_binding` /
  `DOC_BINDING`, `source_doc_binds_forward`, `is_source_doc_target`,
  `SOURCE_LOCAL_DOCS`, `SOURCE_POSITIONAL` and `source_doc_run_opener`
  (`checker.rs` documents each). A rule that needs a budget or that
  must not move `dloc` goes in a `SourceProfileRules` arm in
  `big-code-analysis-ast/src/recognition.rs` instead.
- **Collector hooks and forms** (`big-code-analysis-ast/src/documentation/`):
  owner projection in `collector/projections.rs` (`is_wrapper`,
  `transparent_doc_context` and `fields_needed` in `collector.rs` where
  the grammar wraps declarations); the forms that stay pending in
  `forms.rs` (`assess`, `owner_pending`, `slot_candidate`); the comment
  cleanup in `text/comments.rs` when the marker or margin rule differs
  from the existing ones. An adapter with its own selection, text or
  state gets `collector/<lang>.rs`, registered in `collector.rs`.
- **Kind strings** (`utils/check-doc-kinds.py`): every new file under
  `documentation/` must be listed, in `LANGUAGE_FILES` with the `LANG`
  variants it serves or in `SHARED_FILES`; an unlisted file fails the
  gate. A kind compared through a helper parameter needs a
  `KIND_PARAMETERS` row.
- **Budgeted twins**: a `*_with_budget` function that restates a role
  row by hand needs a parity test in
  `big-code-analysis-ast/src/roles/doc_tests/budget_twins.rs`
  (`roles/mod.rs`, "What the mechanism cannot see").
- **Provenance record**:
  `tests/fixtures/documentation/<lang>-<behavior>-provenance.json`, with
  the same `<behavior>` as the adapter's perturbation manifest, holding
  the scope, the base commit, the grammar pin, the production and LOC
  oracles, the mutation manifests, the reference tool and the
  `pending` list; follow `groovy-field-slots-provenance.json` or
  `bash-shdoc-provenance.json`.
- **Fixtures and inventory**: the primary roster row of the contract
  (`docs/development/documentation_extraction.md`, "Worked acceptance
  cases", with a Status entry), its fixture in
  `tests/fixtures/documentation/sources/`, the `inventory.json` row,
  `primary` and `requirement` in
  `big-code-analysis-ast/src/test_support/documentation.rs`, and the
  `match` in `every_language_variant_meets_its_documentation_policy_through_the_root_ast`
  (`tests/api/documentation_variants.rs`); run
  `python3 fuzz/generate_documentation_seeds.py` for the fuzz seed.
- **Tests**: `documentation/collector/<lang>_tests.rs` (owners,
  detachment, text and maps, pending forms, excluded ranges, cost and
  cancellation), a `<lang>_production_positive` row in
  `documentation/collector/tests.rs`, a LOC guard in
  `src/metrics/loc/documentation_tests.rs` showing that `dloc` did not
  move, and perturbation manifests named
  `utils/documentation-<language-or-component>-<behavior>[-loc|-facade|-root]-perturb.json`,
  where `<behavior>` names what the mutations attack (for example
  `documentation-groovy-field-slots-perturb.json` and its
  `documentation-groovy-field-slots-loc-perturb.json` sibling), whose
  cases name the tests that catch them.
- **Scaling probe**: a source-registry entry under
  `big-code-analysis-bench/src/documentation/` for each scan the
  adapter adds over siblings or bytes (`docs/development/benchmarking.md`,
  "Source-documentation measurements").
- **Book and changelog**: the row in
  `big-code-analysis-book/src/languages.md` ("Documentation profiles")
  and the unreleased "Source documentation extraction" entry of
  `CHANGELOG.md`.

Gates that then run: `make check-layering` (no lower layer names
`documentation`), `make check-doc-kinds`, `make role-bypass`, the
anchor test `every_perturbation_manifest_anchor_matches_uniquely`,
each new manifest with `python3 utils/perturb.py <manifest>` (every
case `caught`), `make fuzz-seeds-check`, and `make bench-source` for
the new probes. `make pre-commit` runs all of these except two: the
perturbation sweeps (`python3 utils/perturb.py <manifest>`) and
`make bench-source`. Run those two by hand.

### 3f: Compile-check again

```bash
cargo check -p big-code-analysis
```

Now the only remaining errors should be missing metric impls.

---

## Step 3.5: Aliased-variant audit (MANDATORY)

Tree-sitter grammars regularly emit several `kind_id` values that all
map to the same `node.kind()` string — `PrimitiveType` /
`PrimitiveType2` / … / `PrimitiveType17` in Rust;
`InvocationExpression` / `InvocationExpression2` / `InvocationExpression3`
in C#; `Identifier` / `Identifier2` / `Identifier3` in Go;
`HeredocBody` / `HeredocBody2` in Bash; `String` / `String2` /
`String3` in JS-family grammars. The generator assigns each
appearance a distinct `u16`; a `match` arm that lists only the
unsuffixed variant silently drops the rest. **This bug class shipped
inside the C# language-support PR itself** (issue #94, fix
`f042659`) and has been re-discovered in nearly every language ever
added. The fix is mechanical, but only if done before the snapshots
freeze the wrong values.

For the new language, enumerate every alias-group base — the
rule-name root for which both an unsuffixed variant and one or more
numbered siblings exist in the generated enum:

```bash
LANG_FILE="big-code-analysis-ast/src/languages/language_<lang>.rs"
comm -12 \
  <(rg -o '^\s+([A-Z][A-Za-z]*)\d+\s*=' -r '$1' "$LANG_FILE" | sort -u) \
  <(rg -o '^\s+([A-Z][A-Za-z]*)\s*=' -r '$1' "$LANG_FILE" | sort -u)
```

The naive `rg '^\s+[A-Z][A-Za-z]*\d+\s*=' …` also surfaces
lexer-token variants like `RawStringLiteralToken1` that are *not*
part of an alias group; the `comm` form drops them by requiring an
unsuffixed sibling in the same file. The result is the set of base
names whose every numbered variant is a potential aliasing risk.

For each printed base, confirm that EVERY numbered variant in its
group holds one of the following in EVERY file that does a `match`
on the underlying rule (`big-code-analysis-ast/src/roles/<lang>.rs`,
`big-code-analysis-ast/src/checker/<lang>.rs`,
`big-code-analysis-ast/src/getter/<lang>.rs`,
`big-code-analysis-ast/src/alterator.rs`, `src/metrics/**/<lang>.rs`,
`src/spaces/compute.rs`):

1. The variant is explicitly listed in the relevant arm or row
   (typically alongside its unsuffixed sibling:
   `Identifier | Identifier2 | Identifier3 => …`, or all three in one
   `owns [..]` list).
2. The variant is explicitly excluded with a one-line comment
   explaining why (e.g. "`HeredocBody` id 153 never surfaces in
   real parse trees per upstream") — in a role table that is
   `excludes [Kind "why"]`, which the coverage gate reads.
3. The match has been rewritten to compare on `node.kind()` (the
   string), which sidesteps the entire numeric-variant problem.

Option 3 is the most forward-compatible choice (the *next* grammar
bump will add a new aliased ID that option 1 misses) and is
preferred unless the per-call hot path is provably
allocation-sensitive — see lesson 2. For a kind a role owns, the
row **is** the list: `make role-coverage` fails on any id — alias or
not — that no row claims or excludes, which turns most of this audit
into a gate (Step 3a), but only for kinds the roles cover.

**Coverage targets for this audit:**

- `roles/<lang>.rs` — every `owns` / `pays` / `wraps` list: a row
  naming `Identifier` and not `Identifier2` claims half the
  construct.
- `checker/<lang>.rs` — every hand-written `is_*` predicate that
  touches an aliasable kind: identifiers, member/field expressions,
  primitive types.
- `getter/<lang>.rs` — `get_op_type` (Halstead classification) and
  any helper that branches on aliasable kinds.
- `alterator.rs` — any kind flattened beside the `StringLit` row.
  (Issue #119 was *only* in `alterator.rs` for JS/TS/TSX —
  `checker.rs` and `getter.rs` were already correct.)
- `metrics/{cognitive,cyclomatic,abc,npa,npm,loc}/<lang>.rs` —
  anywhere a per-language impl matches on a kind that the grammar
  aliases.

Re-run this audit after every grammar version bump in the same
crate's lifetime — lesson 2 explicitly warns the next aliased
variant appears on the next bump.
