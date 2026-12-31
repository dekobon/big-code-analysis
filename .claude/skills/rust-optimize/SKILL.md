---
name: rust-optimize
description: Modernize scoped Rust code while preserving behavior. Use --dry-run for analysis only.
---

# rust-optimize

Accept `[target] [--dry-run]`. Use the [scope rules](../../../docs/development/agent-workflow.md#scope)
for default tracked changes, `staged`, `branch` or a file/directory. Also accept one exact package
name from a local manifest. Clarify ambiguous targets; never expand a diff to a package.

Use the [Rust improvement procedure](../../../docs/conventions/rust.md). Triage applicable pedantic
Clippy findings and inspect allocation, ownership, repeated searches and fallible conversions. Consider
iterators, standard library methods, narrower visibility, derives, typed state and shared abstractions
only if they clarify intent. Verify availability on the declared minimum compiler. Preserve drop order,
short-circuiting, panic behavior, ordering, error detail and serialized output. Benchmark claims about
speed against the original workload.

Present the scoped plan and trade-offs. Stop for `--dry-run` or review. Apply only approved changes;
leave unrelated warnings and dependencies alone. Report evidence, rejected suggestions and checks.
