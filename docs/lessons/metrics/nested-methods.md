# 63. Opening a FuncSpace for a method-nested node double-counts the ancestor's WMC

**Lesson:** Whenever you make the space-builder open a FuncSpace for a
node that can be lexically nested inside a method, audit WMC in the same
change. WMC's per-method contribution is a *cumulative subtree sum*, and
a newly-opened child space does not subtract itself from that sum
automatically, so the ancestor class silently double-counts. Fix it once
in the shared merge — track and subtract the nested class/interface
cyclomatic — not per language, and pin a test that a
method-with-nested-class scores the same class WMC as the nested
construct hoisted to top level.

A single path's cumulative accessor over-counts because the tree shape
changed under it (cf. lessons 24 and 50).

**Adding anonymous-class spaces exposed a latent double-count** (#463,
`49ed0b20`). Making Kotlin `object_literal` and Java anonymous-class
bodies open their own `Class` space was correct in isolation, but a
`Function` space's WMC contribution reads `cyclomatic_sum()`, which
still folds in any class nested in the method body — so a method
containing an anonymous class counted it twice. `Wmc::merge` now carries
`nested_class_cyclomatic` and subtracts it
(`own_cyclomatic = other.cyclomatic - other.nested_class_cyclomatic`); a
nested `Class` records only its *own* cyclomatic, never its own nested
total, which would re-double deeper classes. The recording lives in the
shared `class_interface_compute`, so every OO language inherited it.

**Placement is not membership** (#1301). A C++ `friend` defined inline
opens its `Function` space where the grammar puts it — inside the class
— but is a free function, so `npm` excluded it while `wmc` weighted it:
the #1258 divergence surviving in another shape. The single-pass walk
cannot reparent the space and `Wmc::merge` holds no node to ask, so the
membership call is recorded at `open_func_space` via
`Checker::is_non_member_function` (whose doc carries the design
rationale) and consumed as a flag in the shared merge. Objective-C's C
helpers inside `@implementation` / `@interface` / `@protocol` are the
same shape, fixed the same way (#1356) — there the predicate keys on the
node's own kind, because a method is always a `method_definition` and no
parent-kind list can be completed.

**Opening a space re-parents what is counted inside it** (#1828). A
Kotlin `val` parameter property was counted at its own `class_parameter`
visit and landed on the class because nothing between them opened a
space; the day the primary constructor opened one, the same count landed
on the constructor and left the class's own `npa` short by every
parameter property — 0 for a data class with no body properties. Count
a child's contribution where its owner is on the stack — Kotlin's
class-declaration visit; TypeScript scans a constructor's parameter
properties from the class body for the same reason — not where the
child happens to be visited.
