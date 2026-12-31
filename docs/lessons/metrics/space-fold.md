# 118. A space's own value is everything the walk folds into it

**Lesson:** Before a gate, a threshold or a report admits a new space
kind, measure that kind's *own* value on inputs that hold none of the
construct the admission is for. An "own" accessor sums whatever the
walk bills to the innermost open space — `own_args()` is
`function_args() + closure_args()`, so it holds the parameters of every
lambda the language leaves spaceless inside that space — and a
container's own value can therefore be non-zero with no constructor
written. Decide where a new count lands on the measured population,
not on what the number is named. If the construct warrants a space of
its own, the gate, the report and the suppression binding select
Function rows and follow; the metrics that count, attribute or divide
still need auditing one by one.

The number is plausible either way, which is what hides it. A class
that reads `nargs 6` from three two-parameter comparator fields and no
constructor is not a finding any per-function test asks about — the function tests
read function rows — and a plan that says "a container's own count can
only be its constructor's" reads as reasoning rather than as the
assumption it is. Nothing in the per-space tests contradicts it until
one is written against the kind being admitted.

**The container route for primary constructors** (#1828). A Kotlin or
C# primary constructor opened no space, so its parameters counted
nowhere. The first design billed them to the class and widened the
`nargs` gate to containers, on the premise above. Measured before
implementation: a Kotlin class with one six-parameter field lambda and
a Java class with three two-parameter comparator fields both read
`nargs.value 6` with no constructor at all, so a gate at `nargs=5` would
have flagged that constructor-free class, and any class whose folded
lambda parameters sum past the limit. The averages were wrong the same
way — `function_args_average` divides by `nom`'s callables, which the
constructor was not. The constructor became a `Function` space: the
gate, the report and the Python binding followed unchanged, while
`nargs`, `npm` and `npa` each needed their own change (lesson 63).
