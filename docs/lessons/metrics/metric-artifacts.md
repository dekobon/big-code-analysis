# 55. A complexity score can be a metric artifact

**Lesson:** `AGENTS.md` carries this as policy under "Responding to bca
metric feedback": attribute the score before sizing the fix, then size
every new helper against **all** gated metrics using the live `bca.toml`,
never an issue's quoted table. The evidence below is why all three
clauses are there.

**Rust's `?` inflates cyclomatic *and* nexits** (#401, `ce36a04`). Each
`?` is a `TryExpression`, counted as a decision point (it desugars to a
match with an early-return `Err` arm — a real CFG edge) *and* counted as
an exit. `dump_tree_helper` measured cyclomatic 32 / nexits 20, but only
~12 of the cyclomatic was real branching — already under the 15 gate. The
other ~20 points were a linear, easy-to-read sequence of fallible
`write!` calls. The split was still worth doing (it killed an
eight-argument signature and made the writers unit-testable), but the
"32 → 4" headline overstates the win. Whether `?` should count toward
cyclomatic at all is a separate metric-design question (#409).

**The proposed split would have failed nexits** (#401). The issue's plan
grouped the write calls into helpers of ~6 `?` each — fine for
cyclomatic, but each carried nexits 6, over the limit of 5 and over the
0.95 headroom band. The fix was a `paint` helper folding set-color plus
write into one fallible call, dropping each writer to ≤3 exits.

**The issue's threshold table was wrong** (#401). It stated the `nargs`
limit was 5; it is 7. The original `nargs = 8` was the real breach, but a
helper sized to a fictional limit of 5 would have been needlessly
fragmented.
