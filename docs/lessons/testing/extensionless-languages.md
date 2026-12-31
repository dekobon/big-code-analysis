# 74. A language that owns no file extension has no snapshot coverage

**Lesson:** When a `LANG` variant owns no file extension, the snapshot
corpus cannot cover it — add a parity test driving a shared input
through the extension-less variant and its extension-owning sibling and
asserting identical output. And treat any region-based bulk edit across
the `src/languages/` mirror clones as dangerous: scope each edit to a
single `impl` block, because a clone inserted between two siblings makes
a too-wide window silently corrupt its neighbour — in the one impl no
corpus will catch. Owning an extension is necessary, not sufficient: the
corpus test's *path selection* must also admit the file. Check for a
`.<ext>.snap` in the submodule before reasoning from "the corpus has
such files".

The integration corpus only exercises a variant when some file *routes*
to it by extension. An opt-in dialect selected only by name
(`--language mozcpp`, a manifest, the API) is invisible to the entire
submodule suite; its metric impls can regress with every gate green.

**The Mozcpp ABC arms were silently stripped while adding `LANG::C`, and
`make pre-commit` passed green on the broken state** (#721; caught in
review, fixed in `7c502af1`). `MozcppCode` is a deliberate clone of
`CppCode` — the upstream-vs-fork split mirrors #507's JavaScript/Mozjs.
A region-scoped bulk edit (`lines[start:start+220]` from
`impl Abc for CCode`) overran into the **adjacent**
`impl Abc for MozcppCode` — the clone insertion order is `Cpp`, `CCode`,
`Mozcpp`, so the window past CCode landed inside Mozcpp — deleting its
`AssignmentExpression2` / `NewExpression` / `<=>` / `try` / `catch` arms.
The full gate passed on that state, because Mozcpp owns no extension, no
DeepSpeech file routes to it, and no snapshot moved. Only an adversarial
review reasoning "Mozcpp and Cpp must agree on non-Gecko C++" caught it.
The fix added `tests/cpp_mozcpp_parity.rs`, verified by revert.

**Objective-C owns `.m`, fifteen `.m` files are checked out, and no
`.m.snap` exists** (#1356, #1316). All fifteen sit under DeepSpeech's
`tensorflow/`, and `tests/corpus/deepspeech_test.rs` snapshots an
explicit list of `native_client/` paths, so a corpus file is invisible
until someone adds it. Two fixes in one batch reasoned "the corpus
contains `.m` files, so zero churn means the shape is absent" and were
wrong for the same reason: neither the WMC member-scope fix nor the
char-literal operand has corpus coverage, and only their unit tests
hold. `fd '\.m\.snap$'` over the submodule returning 0 is the check that
would have said so.
