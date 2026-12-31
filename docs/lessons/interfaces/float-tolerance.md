# 100. A float tolerance is measured in the value's own ulps, and a rounded limit is held on the hard limit's side

**Lesson:** Measure a float tolerance as a bit distance
(`a.to_bits().abs_diff(b.to_bits())`) or against the magnitude of the
*operands* the value came from — never as `(a − b) / f64::EPSILON`,
which is the spacing at 1.0 and reads eight ulps of `0.855` as four.
Then, whatever a snap or rounding produces, clamp the result to the
limit it is derived from, on that limit's own side: a soft floor never
below the hard floor, a soft ceiling never above the hard ceiling. A
tolerance is a bet that no genuine remainder is smaller than it, and
some input always loses the bet; the clamp is what makes the invariant
true regardless.

The failure is doubly quiet. An assertion written with `EPSILON`
passes on the code it was added to reject, because the error it
measures is a fraction of the real one. And a tolerance widened to fix
that — scaled to the operands, so cancellation (`−1 + 0.855`) stops
reading as a remainder — now absorbs a genuine remainder on a limit far
smaller than its unit, and rounds the floor the wrong way. Three
reviewers converged on the seam: a tiny floor snapped down a tick and a
seven-figure ceiling rounded to nearest at ratio 1 landed above its
hard value, each tripping the gate's looser-than-hard guard on a valid
configuration, against the `ratio == 1` identity the stability contract
promises; and an exact cancellation (`−0.855 + 0.855`) left `4.4e-16`,
which set its own sig-fig grid and survived — above the floor, so no
guard fired, but a `mi.visual_studio` floor meant to be `0` now sat
inside the domain and its "cannot fire" advisory never printed.

**The soft-tier floor snap, twice** (#1621). The additive `mi.*` floor
`limit + (unit − ratio·unit)` resolved `0` to `0.855001` because the
float residue of `(1 − ratio)·unit` exceeded the four-ulp snap; the fix
formed the step with one rounding, and its test pinned "within 4 ulps"
with `EPSILON` — which accepted the old residue too. The second fix
scaled the snap to the operands and measured ulps by bit distance, and
a review found the three crossings above the next day. The final form
snaps a residue within the operand tolerance of zero to zero, rounds,
and clamps to the hard limit in the tier's direction; its tests hold
nineteen floor/ratio pairs, four of them exact cancellations, the two
tiny floors that snapped below their hard value, and the two ceilings
that could not fit a six-figure grid.
