# Documentation characterization fixtures

These fixtures let contributors check documentation recognition and metric preservation before
changing an adapter. They assume the distinction between source attachment and documentation line
counting in the [extraction contract](../../../docs/development/documentation_extraction.md#recognition).

`sources/` contains raw inputs. Read them as bytes: several omit the final newline or contain CRLF.
The directory's [Git attributes](https://git-scm.com/docs/gitattributes) disable newline conversion.
AST test-support provides the same raw reader to AST recognition tests and root metric tests.

## Requirements and observations

- `inventory.json` records the contract's primary owner, fragment ranges, profile and nonempty text
  for every source dialect. `selected_owner_kind` names the required declaration's syntax kind;
  `owner_kinds` separately records every observed node sharing its range. Helper grammars require
  `NoDeclarationModel`, with null owner and selected kind.
- `forms.json` records additional source requirements and qualifications. The
  [complete form inventory](../../../docs/development/documentation_extraction_cases.md#ownership)
  remains authoritative for later adapter work. Text and attachment requirements are independently
  specified; they are not generated from runtime capabilities.
- `loc.json` anchors integer LOC values, physical documentation rows and ordered nested spaces.
  Rows are zero-based. An absent `excluded` entry means the `included` expectation applies in both
  pruning modes. Optional `ploc_rows` and `cloc_rows` arrays belong to that anchor, independent of
  the filename. These expectations preserve existing behavior, including named limitations.
- `reference/` holds selected whole-metric wire records from the maintained
  [`verbatim-oracle`](../../../big-code-analysis-bench/src/bin/verbatim_oracle.rs).
  `selection.json` fixes the exact language/input keys. `reference/manifest.json` records input
  hashes, binary hashes, grammar pins and views. `provenance.json` records revisions, the relationship
  between the D01 baseline and semantic base, and reference evidence.

Extraction is available through the direct-AST collector and the public root `Ast::documentation`;
adapter support remains partial. `assert_primary_extraction` is the shared assertion for
adapter implementations. It rejects unsupported or empty results and wrong selected kinds for source languages.
For example, Python's primary projection is:

```json
[{"fragments":[[13,20]],"owner":[0,29],"owner_kind":"function_definition","text":"audit"}]
```

The module root shares that range but is the wrong owner. Adapter tests exercise extraction
where implemented; an inventory row alone does not claim conformance. Lua first-file and
Python chained assignment controls add raw requirements and recognition tests without extending
`selection.json`. Their source associations remain requirements for future adapters.

- Rust outer docs and comments inside pruned attribute runs disappear with the item. Plain prefixes
  and inner docs survive, as described by the [LOC pruning contract][recognition]. The
  attribute-value reach case preserves the [#1786 limitation][rust-reach].
- Java's empty block has a [source requirement][text] distinct from the older block billed by LOC
  DLOC (documentation lines of code).
- Mixed Perl POD bills comment-only subregions inside a documentation token, although the
  [source profile][profiles] excludes them from prose.
- Tcl/iRules CRLF continuation cases preserve [#1802][tcl-crlf]. The [ownership requirements][profiles]
  remain independent of those LOC row counts.

[recognition]: ../../../docs/development/documentation_extraction.md#recognition
[text]: ../../../docs/development/documentation_extraction.md#text
[profiles]: ../../../docs/development/documentation_extraction.md#profiles
[rust-reach]: https://github.com/dekobon/big-code-analysis/issues/1786
[tcl-crlf]: https://github.com/dekobon/big-code-analysis/issues/1802

## Replay

Run from the repository root. The checked records use repository-relative input names passed to the
oracle before parsing. No observed text, numeric value, row order or output path is rewritten.
Binary and fixture-root paths in the capture manifest are provenance, not metric values.

```bash
cargo test -p big-code-analysis-ast --all-features --lib documentation_
cargo test -p big-code-analysis --all-features --lib documentation_
python3 -B -m unittest -q utils/drift-oracle-test.py utils/drift-compare-test.py
cargo build -p big-code-analysis-cli -p big-code-analysis-bench --bin bca --bin verbatim-oracle
out=$(mktemp -d "${TMPDIR:-/tmp}/bca-documentation-replay.XXXXXX")
views=(
  verbatim_metrics_mi_charges_docs_false
  verbatim_metrics_mi_charges_docs_true
  verbatim_metrics_exclude_tests_mi_charges_docs_false
  verbatim_metrics_exclude_tests_mi_charges_docs_true
  verbatim_metrics_only_mi_mi_charges_docs_false
  verbatim_metrics_only_mi_mi_charges_docs_true
  verbatim_metrics_only_mi_exclude_tests_mi_charges_docs_false
  verbatim_metrics_only_mi_exclude_tests_mi_charges_docs_true
  verbatim_metrics_only_mi_exclude_tests_no_count_try_mi_charges_docs_false
  verbatim_metrics_only_mi_exclude_tests_no_count_try_mi_charges_docs_true
)
args=()
for view in "${views[@]}"; do args+=(--view "$view"); done
python3 -B utils/drift-oracle.py --bca target/debug/bca \
  --verbatim target/debug/verbatim-oracle --out "$out" \
  --root documentation=tests/fixtures/documentation/sources \
  --selection tests/fixtures/documentation/selection.json \
  --relative-paths --jobs 2 "${args[@]}"
python3 -B utils/drift-compare.py tests/fixtures/documentation/reference "$out"
```

The selected capture exercises both [maintainability index][mi] (MI) documentation modes, pruning,
and the combined pruning/try-count choice. MI depends on LOC, cyclomatic and Halstead metrics. An MI-only
request therefore computes and serializes those dependencies too; this is its dependency closure.
The root test checks whole serialized space trees as well as integer and row anchors. No external
documentation generator runs in CI.

[mi]: https://learn.microsoft.com/en-us/visualstudio/code-quality/code-metrics-maintainability-index-range-and-meaning

See [metric selection](../../../big-code-analysis-book/src/library/selecting-metrics.md) for the
library's dependency rules.

AST fixture readers require a repository checkout at runtime. The test-support feature still
compiles without external fixtures. When unpublished grammar versions block package verification,
run `python3 -B utils/documentation-package-check.py` for an isolated all-features build and rustdoc
check. It copies only the AST crate, its local grammar sources and the lock file, under a
generated one-member workspace manifest; it does not verify registry resolution or the
normalized package manifest. `--baseline REV` substitutes the helper from that
revision to demonstrate the old compile-time dependency on the omitted fixture.

To extend the fixtures, specify source outcomes from the contract or a versioned reference first.
Add raw source and independent LOC anchors, select the input explicitly, then review its capture.
Use `utils/perturb.py` with the tracked characterization manifests to verify decision-bearing guards
on a clean checkpoint. Each mutation must fail its expected tests. Other tests can catch the same
mutation, and these focused sweeps do not establish that a guard is unique across dependent crates.

## Earlier file names

Provenance records and the frozen benchmark result records
(`big-code-analysis-bench/perturbations/documentation-results-*.json`) mention perturbation
manifests and provenance files by the names they had when the record was made. Those names
recorded the stage of work that added the file. The tables give the current name for each.

Perturbation manifests under `utils/`: each row replaces that part of the file name between
`documentation-` and `-perturb.json`. A `-loc` sibling that has no row of its own takes the same
replacement. For example, `documentation-go-unit2-loc-perturb.json` is now
`documentation-go-member-owners-loc-perturb.json`.

| Earlier component | Current component |
| --- | --- |
| `bash-unit1` | `bash-shdoc` |
| `c-family-unit1` | `c-family-attachment` |
| `c-family-unit2` | `c-family-gathering-and-wrappers` |
| `csharp-unit1` | `csharp-comment-attachment` |
| `csharp-unit2` | `csharp-field-slots` |
| `elixir-unit1` | `elixir-attributes` |
| `go-unit1` | `go-comment-runs` |
| `go-unit2` | `go-member-owners` |
| `groovy-unit1` | `groovy-comment-attachment` |
| `groovy-unit2` | `groovy-field-slots` |
| `irules-unit1` | `irules-handler-and-procedure-docs` |
| `java-unit1` | `java-fields-and-packages` |
| `java-unit2-facade` | `java-package-filename-facade` |
| `java-unit2-loc` | `java-package-loc` |
| `js-unit1` | `js-comment-attachment` |
| `js-unit2` | `js-binding-owners` |
| `kotlin-unit1` | `kotlin-comment-attachment` |
| `kotlin-unit2` | `kotlin-property-slots` |
| `lua-unit1` | `lua-comment-runs` |
| `lua-unit2` | `lua-tagged-owner-projections` |
| `perl-unit1` | `perl-pod` |
| `php-unit1` | `php-comment-attachment` |
| `php-unit2` | `php-property-and-constant-slots` |
| `python-unit1` | `python-docstrings` |
| `ruby-unit1` | `ruby-comment-runs` |
| `ruby-unit2` | `ruby-visibility-and-attributes` |
| `tcl-unit1` | `tcl-procedure-docs` |
| `ts-unit1` | `ts-comment-attachment` |
| `ts-unit2` | `ts-owner-projections` |
| `facade-unit1` | `facade-collection` |
| `facade-unit2` | `facade-options-and-errors` |
| `facade-unit2-root` | `facade-options-and-errors-root` |
| `variants-unit1` | `dialect-dispatch-and-fixtures` |

Other perturbation manifests:

| Earlier file | Current file |
| --- | --- |
| `utils/documentation-audit-perturb.json` | `utils/documentation-cancellation-and-output-perturb.json` |
| `utils/documentation-remediation-perturb.json` | `utils/documentation-attachment-and-work-perturb.json` |
| `utils/documentation-review-adapters-perturb.json` | `utils/documentation-source-conventions-perturb.json` |
| `utils/documentation-rust-audit-perturb.json` | `utils/documentation-rust-literal-work-and-identity-perturb.json` |
| `utils/documentation-rust-remediation-perturb.json` | `utils/documentation-rust-composition-and-cleanup-perturb.json` |
| `big-code-analysis-bench/perturbations/documentation-audit.json` | `big-code-analysis-bench/perturbations/documentation-evidence-and-timing.json` |
| `big-code-analysis-bench/perturbations/documentation-remediation.json` | `big-code-analysis-bench/perturbations/documentation-execution-and-validation.json` |

Provenance files in this directory:

| Earlier file | Current file |
| --- | --- |
| `bash-unit1-provenance.json` | `bash-shdoc-provenance.json` |
| `elixir-unit1-provenance.json` | `elixir-attributes-provenance.json` |
| `go-unit2-provenance.json` | `go-member-owners-provenance.json` |
| `groovy-unit2-provenance.json` | `groovy-field-slots-provenance.json` |
| `irules-unit1-provenance.json` | `irules-handler-and-procedure-docs-provenance.json` |
| `java-unit1-provenance.json` | `java-fields-and-packages-provenance.json` |
| `js-unit2-provenance.json` | `js-binding-owners-provenance.json` |
| `kotlin-unit2-provenance.json` | `kotlin-property-slots-provenance.json` |
| `lua-unit2-provenance.json` | `lua-tagged-owner-projections-provenance.json` |
| `perl-unit1-provenance.json` | `perl-pod-provenance.json` |
| `php-unit2-provenance.json` | `php-property-and-constant-slots-provenance.json` |
| `python-unit1-provenance.json` | `python-docstrings-provenance.json` |
| `ruby-unit2-provenance.json` | `ruby-visibility-and-attributes-provenance.json` |
| `rust-unit1-provenance.json` | `rust-literal-attributes-provenance.json` |
| `tcl-unit1-provenance.json` | `tcl-procedure-docs-provenance.json` |
| `ts-unit2-provenance.json` | `ts-owner-projections-provenance.json` |
| `provenance/c-family-unit2.json` | `provenance/c-family-gathering-and-wrappers.json` |
