# 81. De-recursing a traversal does not de-recurse the type it walks

**Lesson:** After de-recursing the walks over a recursive type, audit the
**type**: the projection that rebuilds it, every derived `Serialize`, and
the `Drop` glue — and record that `Clone`, `PartialEq`, and `Debug`
recurse for the same reason whether or not a current path reaches them.
Audit every helper that re-walks a subtree too: a predicate that unwraps
nested wrappers is a walk no traversal audit lists.
Exercise each stage separately on a bounded stack (lesson 47 covers how
to bound it), because a fixture that clears one stage by 10x may clear
the next by 0.5x. Where the recursion is inside a generated `Serialize`,
**bound the depth and return an error** rather than assuming the
walk-side fix reached it: the overflow is a `SIGABRT`, not a catchable
panic, so no `catch_unwind` / `spawn_blocking` layer above it will help —
the process dies, taking every in-flight request with it.

The three recursions survive a traversal audit because they are
generated, not written: there is no `fn walk(...)` to grep for.

**#700 / #709 de-recursed every walk and left the types recursive**
(#1056, `93547880`). The three small-stack regression tests those issues
left behind all passed, because all three exercise the *dump* walk and
build their fixtures by hand. Meanwhile `bca metrics -O json` on 1,000
nested functions — 11 KB of source — aborted the process, and the `/ast`
endpoint aborted on 80 KB of nested parentheses. Measured abort depths on
a default 2 MiB thread, release / debug: `wire::FuncSpace::from` at ~900
/ ~380, derived `Serialize` at 3,072 / 384 for TOML, derived `Drop`
between 32,768 and 65,536 / 8,192 and 16,384. Nesting depth is
caller-controlled in every supported language, and ~380,000 nested `fn`s
fit inside `bca-web`'s 4 MiB body cap.

**The stage that overflows first is rarely the one the symptom
implicates** (#1056). The issue was filed against `Serialize`, and its
own bisection supported that — `bca check`, which builds and drops the
identical tree without serializing, survived where `bca metrics -O json`
aborted. But the delegating `Serialize` first materialises the entire
wire projection, and *that* conversion was the overflow: ~2.3 KB per
frame in release against the JSON serializer's ~170 bytes. The same issue
wrote `Drop` off after a 10,000-level chain survived; a cheap frame is
not an iterative one, and it aborts at 16,000 in a debug build.

**Widening what reaches a recursive helper is a new depth exposure**
(#1885). The minimal fix for C++ `T (S::*pd);` sent every method's
parameter list through the recursive declarator classifier, and a
6,000-level tower the base answered at depth one aborted. A work-list
classifier was half the fix: with `int` for `T` the tower is a
`field_declaration`, whose names `npa` counted by a recursion the test
never reached (#1829). Before routing a new shape into such a helper,
run its tower on both builds through every consumer it can reach.

**`Serialize` is the one that cannot be fixed, only bounded** (#1056).
`serde` offers no iterative escape — `serialize_field` must run the
child's `Serialize` to completion before returning, so there is nowhere
to put a work stack. `serde_json`'s `Deserializer` solves this on the way
*in* with a 128-level recursion limit; `Serialize` has no equivalent, so
the crate supplies `wire::MAX_SPACE_SERIALIZE_DEPTH` and
`MAX_AST_SERIALIZE_DEPTH` and fails with an ordinary serializer error.
`Drop` *can* be fixed outright, by hoisting descendants into one flat
work list — at the cost of an `impl Drop`, which forbids moving fields
out by value (`E0509`) and is therefore a source-level SemVer break.
Landing it under a minor bump needed an explicit exception in
`STABILITY.md`.

**A predicate that unwraps nested wrappers is a walk too** (#1597,
PR #1609). Every traversal had been de-recursed under #700/#709, but the
documentation predicates `loc.dloc` added re-walk subtrees of their own:
`ruby_documented_statement` peeled one `if` / `unless` modifier per
call, and Python's `binds_name` one tuple level per call. A doc comment
above `X = 1 if a if a …` — valid Ruby, 20,000 modifiers in a release
build — or above a 10,000-deep nested tuple target aborted the process,
and `bca-web` with it, where `main` exited 0. Both now loop, and each
has a 512 KiB-stack regression test that overflows when the recursion
is put back.
