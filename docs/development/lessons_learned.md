# Historical engineering lessons

Existing source comments, issues and published guides cite the numbers and headings below.
Keep them unchanged. Follow each link for the original evidence. For current policy start at
[AGENTS.md](../../AGENTS.md). Search or add records using the [lessons guide](../lessons/README.md).

## 1. Trait implementations are not metric implementations

[Read lesson 1](../lessons/metrics/metric-placeholders.md)

## 2. Tree-sitter aliases one rule across many kind_ids — match every variant

[Read lesson 2](../lessons/grammars/grammar-aliases.md)

## 3. Per-language modules mirror each other — fix the bug in every sibling

[Read lesson 3](../lessons/grammars/sibling-parity.md)

## 4. Halstead `n1`/`n2` and `--ops` come from different stores — keep them in sync

[Read lesson 4](../lessons/metrics/halstead-stores.md)

## 5. Library code must not panic on reachable error paths

[Read lesson 5](../lessons/rust/reachable-panics.md)

## 6. Snapshot tests pin behaviour, not correctness

[Read lesson 6](../lessons/testing/snapshot-oracles.md)

## 7. Test infrastructure deserves the rigor of production code

[Read lesson 7](../lessons/testing/test-infrastructure.md)

## 8. Integration snapshot drift hides in the submodule, not the parent

[Read lesson 8](../lessons/testing/submodule-drift.md)

## 9. The grammar's root may not be `Unit` — push a synthetic wrapper

[Read lesson 9](../lessons/grammars/synthetic-roots.md)

## 10. Same language construct, different AST shape — detection must be grammar-aware

[Read lesson 10](../lessons/grammars/construct-shapes.md)

## 11. The same metric across languages must agree on the same logical construct

[Read lesson 11](../lessons/metrics/metric-parity.md)

## 12. tree-sitter `Node::children(cursor)` resets the cursor to `self`

[Read lesson 12](../lessons/grammars/cursor-reset.md)

## 13. `tokio::task::spawn_blocking` is uncancellable

[Read lesson 13](../lessons/rust/blocking-tasks.md)

## 14. Forked language enums collapse via shared identifiers

[Read lesson 14](../lessons/grammars/forked-enums.md)

## 15. Workspace-excluded crates drift outside every workspace-scoped gate

[Read lesson 15](../lessons/tooling/excluded-crates.md)

## 16. shellcheck's default severity is `style`, not `warning`

[Read lesson 16](../lessons/tooling/shellcheck-severity.md)

## 17. *Merged into lesson 15*

[Read lesson 17](../lessons/tooling/merged-into-15.md)

## 18. `cargo clippy --fix` is one lint at a time

[Read lesson 18](../lessons/tooling/clippy-fix.md)

## 19. Metric dispatch enumerates kinds — missing arms score valid constructs as zero

[Read lesson 19](../lessons/metrics/dispatch-coverage.md)

## 20. `PathBuf::join(absolute)` silently replaces the base

[Read lesson 20](../lessons/rust/absolute-paths.md)

## 21. Hidden-rule alias nodes extend their byte range to the shared delimiter

[Read lesson 21](../lessons/grammars/alias-ranges.md)

## 22. Text-keyed semantic markers force trait signatures to carry source bytes

[Read lesson 22](../lessons/grammars/source-markers.md)

## 23. Compensation constants in parity tests blind the test to its own purpose

[Read lesson 23](../lessons/testing/compensation-constants.md)

## 24. A cross-cutting traversal feature must reach finalize and span-derived metrics

[Read lesson 24](../lessons/metrics/traversal-finalization.md)

## 25. Crate-root `pub use module::*` silently leaks every newly-`pub` sub-module item

[Read lesson 25](../lessons/rust/glob-reexports.md)

## 26. Feature-gating a generic dispatcher forces the return type to widen to `Result`

[Read lesson 26](../lessons/rust/generic-feature-gates.md)

## 27. Share a private walker across deprecation shims to keep them thin

[Read lesson 27](../lessons/rust/deprecated-walkers.md)

## 28. Hand-rolled `Serialize` with conditional fields must pre-count for CBOR

[Read lesson 28](../lessons/rust/serialized-field-count.md)

## 29. Compile-test API doc samples by linking against a scratch crate, not `mdbook test`

[Read lesson 29](../lessons/testing/documentation-examples.md)

## 30. User-facing comment markers should match the codebase's internal vocabulary

[Read lesson 30](../lessons/interfaces/comment-vocabulary.md)

## 31. Shared structural fixes need a structural assertion in every per-metric test

[Read lesson 31](../lessons/metrics/structural-assertions.md)

## 32. Source-grep regression tests are theater

[Read lesson 32](../lessons/testing/source-grep.md)

## 33. Test-via-revert proves coverage one slot at a time

[Read lesson 33](../lessons/testing/revert-coverage.md)

## 34. Tree-sitter hidden-rule variants exist in the enum but never surface

[Read lesson 34](../lessons/grammars/hidden-variants.md)

## 35. Two predicates classifying the same node must agree

[Read lesson 35](../lessons/grammars/predicate-parity.md)

## 36. `serde_json::to_value` re-sorts JSON object keys via `BTreeMap`

[Read lesson 36](../lessons/interfaces/json-order.md)

## 37. CPython `OSError(errno, msg, filename)` dispatches to the right subclass

[Read lesson 37](../lessons/interfaces/python-errno.md)

## 38. Co-pinned runtime + build-time companion crates must share an exact patch

[Read lesson 38](../lessons/rust/companion-pins.md)

## 39. `#[non_exhaustive]` enum wildcards are required, not tripwires

[Read lesson 39](../lessons/rust/enum-wildcards.md)

## 40. `#[cfg(unix)] { … }` inside a test body silently passes on other targets

[Read lesson 40](../lessons/testing/platform-gates.md)

## 41. Clone-based hash/eq tests don't pin the dedup contract

[Read lesson 41](../lessons/testing/cloned-fixtures.md)

## 42. `unreachable!()` at a PyO3 FFI boundary surfaces as `PanicException`

[Read lesson 42](../lessons/interfaces/ffi-panics.md)

## 43. `to_string_lossy()` on a path field promoted into `Hash` / `PartialEq` keys silently collapses dedup

[Read lesson 43](../lessons/interfaces/lossy-keys.md)

## 44. Rust's `{:?}` Debug format escapes non-printables as `\u{N}`, which Python's parser rejects

[Read lesson 44](../lessons/interfaces/debug-escapes.md)

## 45. XML attribute-value normalization collapses raw TAB / LF / CR

[Read lesson 45](../lessons/interfaces/xml-attributes.md)

## 46. A pasted BOM literal is three Latin-1 codepoints, not U+FEFF

[Read lesson 46](../lessons/interfaces/bom-encoding.md)

## 47. Bound the thread stack to make stack-overflow tests deterministic

[Read lesson 47](../lessons/testing/bounded-stacks.md)

## 48. Hand-written enum lists need a match-based companion to enforce exhaustiveness

[Read lesson 48](../lessons/testing/enum-completeness.md)

## 49. Unused `macro_rules!` captures are documentation lies

[Read lesson 49](../lessons/rust/unused-captures.md)

## 50. Independent dispatch paths counting the same event mask each other's bugs

[Read lesson 50](../lessons/metrics/masking-dispatch.md)

## 51. Hand-rolled match arms drift from their enum list without an integration coverage guard

[Read lesson 51](../lessons/metrics/duplicated-arms.md)

## 52. Pre-order traversal evaluates parents before children

[Read lesson 52](../lessons/grammars/traversal-order.md)

## 53. Positional `node.child(idx)` breaks when the grammar permits an optional preamble slot

[Read lesson 53](../lessons/grammars/optional-children.md)

## 54. A "no-op regen" must be proven by an actual regen + diff

[Read lesson 54](../lessons/testing/regeneration.md)

## 55. A complexity score can be a metric artifact

[Read lesson 55](../lessons/metrics/metric-artifacts.md)

## 56. A similarity hash must exclude the dimension it claims to be insensitive to

[Read lesson 56](../lessons/metrics/similarity-hash.md)

## 57. A structural AST shape is not a semantic identity check

[Read lesson 57](../lessons/grammars/semantic-identity.md)

## 58. A wrapper-node + keyword leaf is one operator, not two

[Read lesson 58](../lessons/metrics/wrapper-operators.md)

## 59. A rule re-implemented in every module is a recurring regression class — give it one home

[Read lesson 59](../lessons/tooling/shared-rules.md)

## 60. "Fails on the branch" is not "fails on `main`"

[Read lesson 60](../lessons/testing/baseline-failures.md)

## 61. The label-child node kind is grammar-specific

[Read lesson 61](../lessons/grammars/label-kinds.md)

## 62. Recovering a poisoned `Mutex` needs `clear_poison()`, not just `into_inner()`

[Read lesson 62](../lessons/rust/poisoned-locks.md)

## 63. Opening a FuncSpace for a method-nested node double-counts the ancestor's WMC

[Read lesson 63](../lessons/metrics/nested-methods.md)

## 64. A default/fallback-arm exclusion is per-construct

[Read lesson 64](../lessons/metrics/fallback-exclusions.md)

## 65. Removing a node kind from `is_func` / `is_func_space` zeroes its childless variant

[Read lesson 65](../lessons/metrics/childless-functions.md)

## 66. A control-flow construct with no dedicated grammar kind escapes every kind-based dispatcher

[Read lesson 66](../lessons/metrics/implicit-control-flow.md)

## 67. "Compute it once" is the wrong altitude when the consumers don't share the transform's parameters

[Read lesson 67](../lessons/metrics/shared-consumers.md)

## 68. A branch that looks unreachable may need a non-obvious grammar shape

[Read lesson 68](../lessons/grammars/rare-shapes.md)

## 69. A line-prefix parser must disambiguate structural markers from body content

[Read lesson 69](../lessons/interfaces/line-prefixes.md)

## 70. A string-keyed metadata lookup shared across tables resolves collisions to the wrong context

[Read lesson 70](../lessons/interfaces/metadata-collisions.md)

## 71. Invalid input that collapses into the "not provided" branch fails as success

[Read lesson 71](../lessons/rust/invalid-input.md)

## 72. A breaking change must sweep the encodings of the old contract, not just its name

[Read lesson 72](../lessons/tooling/breaking-contracts.md)

## 73. A filter that silently matches nothing is load-bearing

[Read lesson 73](../lessons/testing/empty-selection.md)

## 74. A language that owns no file extension has no snapshot coverage

[Read lesson 74](../lessons/testing/extensionless-languages.md)

## 75. A metric assertion that passes under the wrong grammar verifies nothing

[Read lesson 75](../lessons/testing/wrong-grammar.md)

## 76. *Merged into lesson 24*

[Read lesson 76](../lessons/metrics/merged-into-24.md)

## 77. Issue references in a `///` doc comment leak into `--help` and the man pages

[Read lesson 77](../lessons/interfaces/help-leaks.md)

## 78. *Merged into lesson 59*

[Read lesson 78](../lessons/tooling/merged-into-59.md)

## 79. Key the derived digest, not the pre-image

[Read lesson 79](../lessons/rust/digest-keys.md)

## 80. An assertion that only runs at release time rots silently

[Read lesson 80](../lessons/testing/release-assertions.md)

## 81. De-recursing a traversal does not de-recurse the type it walks

[Read lesson 81](../lessons/grammars/recursive-types.md)

## 82. When several predicates need an ancestor, propagate the chain, not a flag per predicate

[Read lesson 82](../lessons/grammars/ancestor-chain.md)

## 83. A categorical proxy for a positional property is wrong in both directions

[Read lesson 83](../lessons/metrics/positional-proxies.md)

## 84. A factual claim in prose is untested code

[Read lesson 84](../lessons/testing/prose-claims.md)

## 85. Coverage measures execution, not discrimination

[Read lesson 85](../lessons/testing/coverage-discrimination.md)

## 86. A test helper that normalizes the value under test blinds every caller at once

[Read lesson 86](../lessons/testing/normalized-observations.md)

## 87. An assertion can be correct and still be about the wrong rows

[Read lesson 87](../lessons/testing/wrong-rows.md)

## 88. A text scan that does not lex the language measures noise

[Read lesson 88](../lessons/testing/lexical-scans.md)

## 89. A positive enumeration and a negative filter differ on what neither names

[Read lesson 89](../lessons/testing/filter-gaps.md)

## 90. Re-reading a single-consumption source yields empty, not an error

[Read lesson 90](../lessons/rust/consumed-input.md)

## 91. A gate can filter out its own subject before the check runs

[Read lesson 91](../lessons/testing/self-filtering-gates.md)

## 92. An optimization's rationale can encode the waste it optimizes for

[Read lesson 92](../lessons/performance/optimization-cost.md)

## 93. A gate that reads a typed accessor is invisible to the front-ends that read the wire

[Read lesson 93](../lessons/testing/typed-accessors.md)

## 94. A sweep that finds nothing only rules out what its predicate can express

[Read lesson 94](../lessons/testing/sweep-coverage.md)

## 95. Error recovery inserts tokens that `is_missing()` does not flag

[Read lesson 95](../lessons/grammars/recovery-tokens.md)

## 96. A tree-sitter child seek is O(log n) only through a grammar repetition

[Read lesson 96](../lessons/performance/child-seek.md)

## 97. A before/after on a rebuilt corpus measures the corpus

[Read lesson 97](../lessons/testing/corpus-identity.md)

## 98. An emulated tool's specification is its source, not its manual

[Read lesson 98](../lessons/tooling/tool-emulation.md)

## 99. A probe guards only the axis it grows

[Read lesson 99](../lessons/performance/probe-axes.md)

## 100. A float tolerance is measured in the value's own ulps, and a rounded limit is held on the hard limit's side

[Read lesson 100](../lessons/interfaces/float-tolerance.md)

## 101. A cache lent through a context value is dropped by every derivation of that value that does not forward it

[Read lesson 101](../lessons/performance/derived-contexts.md)

## 102. A recovery sweep's cut set is shaped by the drifts it has already found

[Read lesson 102](../lessons/testing/recovery-sweeps.md)

## 103. A chain is the queried node's own, or it is the wrong chain

[Read lesson 103](../lessons/grammars/queried-chain.md)

## 104. A gate that cannot go red is not a gate, and three ways to build one

[Read lesson 104](../lessons/testing/gate-controls.md)

## 105. A dependency declared twice is used once, and `udeps` cannot say which

[Read lesson 105](../lessons/tooling/duplicate-dependencies.md)

## 106. An equivalent rewrite is bit-exact only when it preserves the original's rounding

[Read lesson 106](../lessons/metrics/rounding-order.md)

## 107. An alias resolver gives a unique-keyed collection collisions its keys cannot see

[Read lesson 107](../lessons/rust/alias-collisions.md)

## 108. A two-sided comparison that drops what one side lacks reports absence as agreement, or as a default

[Read lesson 108](../lessons/rust/missing-comparisons.md)

## 109. A resolved view printed at two layers re-layers itself when read back

[Read lesson 109](../lessons/interfaces/layered-output.md)

## 110. A fallback priced at one call frequency is a syscall per node at another

[Read lesson 110](../lessons/performance/fallback-cost.md)

## 111. A tool that walks source items does not see what a macro emits

[Read lesson 111](../lessons/rust/macro-expansion.md)

## 112. A test double can intercept the wrong calls

[Read lesson 112](../lessons/testing/test-doubles.md)

## 113. A fingerprint over a resolved function hashes its inputs, not a sample of its outputs

[Read lesson 113](../lessons/tooling/fingerprint-inputs.md)

## 114. A fallback that rebuilds what you withheld answers as if you had not

[Read lesson 114](../lessons/tooling/fallback-reconstruction.md)

## 115. Sharing the rule left the list at every caller; sharing the list leaves the judgement

[Read lesson 115](../lessons/tooling/shared-lists.md)

## 116. A dead-code census describes the target it was taken on

[Read lesson 116](../lessons/tooling/target-specific-dead-code.md)

## 117. A gap is scanned before the tokens that decide it

[Read lesson 117](../lessons/grammars/token-gaps.md)

## 118. A space's own value is everything the walk folds into it

[Read lesson 118](../lessons/metrics/space-fold.md)

## 119. A named extra passes every "first named child" selector

[Read lesson 119](../lessons/grammars/named-extras.md)

## 120. A gate declared under the wrong keyword is exact on one axis and blind on the other

[Read lesson 120](../lessons/testing/gate-keywords.md)

## 121. A commit on the current tip can revert the tip, and ancestry will not say so

[Read lesson 121](../lessons/tooling/reverted-tips.md)

## 122. An ERROR-free parse is not a correct parse — pin the tree a grammar fork settles

[Read lesson 122](../lessons/grammars/grammar-tree-shape.md)
