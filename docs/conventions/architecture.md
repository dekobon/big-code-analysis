# Changing architecture

Before changing a dependency or moving a responsibility, locate its [current owner](../architecture.md).
Name the failure or maintenance cost the change addresses. Apply these rules to new code and
to each boundary you migrate.

## Ownership and interfaces

- Keep runtime dependencies directed from adapters to analysis to syntax. Keep contributor tools
  outside the runtime graph. Prefer a private module. Justify a new crate or trait with an actual
  dependency restriction, independent consumer or measured cost.
- Give each policy one owner. Share decisions across consumers. Keep request decoding, defaults,
  diagnostics and presentation at the edge. Keep filesystem and process operations out of new
  computation paths. Accept source data directly where possible.
- Construct complete operations at the command or request boundary. Use enum payloads for required
  state, private fields for invariants and distinct types for interchangeable identifiers.
- Preserve typed errors and their sources until presentation. Distinguish skips, incomplete runs
  and successful results. Assign each resource an owner and a shutdown path, including partial
  startup, cancellation and failure. Join workers before consuming results that require completion.
  Drain bounded channels while producers can still run.

## Evidence for a change

1. Enumerate callers, re-exports and features. Check the [stability contract](../../STABILITY.md),
   including lifetimes, thread safety, wire representations and failure behavior. Review new
   public interfaces before migrating consumers.
2. Establish independent expectations before replacing behavior. Separate corrections from
   structural changes. For hot paths, compare [measurements](../development/benchmarking.md)
   on the same workload. Preserve borrowing and traversal costs.
3. Update the ownership map with the implementation. Document each exception, the reason it is
   needed and what would allow its removal. Record significant alternatives in `docs/decisions/`.
4. Add an executable boundary check where practical, with an allowed and a forbidden example.
   Follow the [validation guide](../development/validation.md). Obtain independent review of
   significant changes against the combined candidate. Resolve findings before dependent work.
