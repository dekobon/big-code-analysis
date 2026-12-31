# 111. A tool that walks source items does not see what a macro emits

**Lesson:** When a coverage, mutation or metric tool walks `fn` items
in source, anything a `macro_rules!` invocation produces is a token
tree it never visits — the membership lists inside a `role_table!`,
*and* every gate function the macro expands to, *and* a dispatcher
whose body is the macro's. A claim that such code is "covered" must
be made by the tool's own listing (`cargo mutants --list -f <file>`,
`bca check --no-suppress -p <file>`) and not by reading the file; the
tool reads a different file. Say in the doc what the listing showed
and give the command, so the next widening of the selection checks
the same way.

Two tools in one batch, two directions. A `--list` that returns zero
for a file full of gates reads as "nothing to mutate here", and a
self-scan that reports no offender in a 500-line dispatcher reads as
"within limits" — each is the tool declining to look, and neither
says so.

**cargo-mutants listed zero mutants in `roles/control_flow.rs`**
(#1728). The doc for the widened selection said the per-language
`roles/*.rs` contributed its gate functions, naming
`else_if_*_gate!` expansions among them; the thirteen invocations
produce nothing, nor do the gates the `js_family` / `c_family` /
`tcl_family` fragments expand to (the plain `fn`s written beside those
fragments do list). Only a gate written directly in a language module is
mutated, and the doc now says so with the command that proves it.

**bca attributed the Cpp and Mozcpp dispatchers to no function**
(#1747). `cpp_family_abc!` and `cpp_family_cognitive!` bodies carried
`bca: suppress` markers that went inert the day the bodies were folded
into macros (#1695), a week before #1747 deleted them; deleting them
changed nothing, because the self-scan never scored a function there
to gate. The `bca.toml` entry that replaced the markers says every
function in the glob stays gated and, further down, names this gap.
