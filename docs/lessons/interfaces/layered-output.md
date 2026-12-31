# 109. A resolved view printed at two layers re-layers itself when read back

**Lesson:** When a tool prints its "effective" configuration for a
user to load back, every table in the printout must sit at the *same*
resolution level, and the reader must not re-apply a layer the writer
already applied. Decide which level that is — the fully resolved
numbers, or the declarations — and say which in the output and the
docs. A printout that resolves some layers (the CLI override folded
into the global table) and prints others as declared (a path entry's
raw limits) is not a fixpoint: loading it applies the declared layer
*after* the already-resolved one, and the precedence the user ran with
is reversed by the file that claims to record it.

The failure is invisible in the normal case. Fixtures print and reload
a config with no CLI override and no soft tier, where declared and
resolved coincide, and the round-trip test passes. It shows only when
two layers disagree: a `--threshold` the global table absorbed and a
path entry that still says its original number; a soft-tier band that
belongs to a file's whole match set and so cannot be a per-entry row.
Each gap reads as a different bug, and each fix can introduce the next
unless the level is chosen once.

**`--print-effective-config` reversed `--threshold` on reload**
(#1746, #1738). Global `cyclomatic = 2`, a path entry at `10`,
`--threshold cyclomatic=3`: the run exited 2; the printout showed
`3.0` in the global table and `10.0` in the path row, and loading it
with `--no-config --config` exited 0. Printing path rows at the
resolved limit fixed that shape and created the next: under
`--tier soft` the rows carried a single-entry soft band, so a soft run
reloaded to exit 5, and an overlapping entry that flipped the table's
soft mode printed a band the combined set did not have. The level is
now the hard tier — `--threshold` applied, the tier not — and the book
says that is the whole replay contract; a soft run is reproduced only
when the manifest's soft table is still discovered and no CLI limit
was used, because the view echoes neither.
