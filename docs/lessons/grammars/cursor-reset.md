# 12. tree-sitter `Node::children(cursor)` resets the cursor to `self`

**Lesson:** The cursor passed to a tree-sitter iteration method does not
determine its scope — the node the method is called on does. Whenever a
helper takes a `TreeCursor` and calls `node.children(cursor)` on a node
that isn't the cursor's root, the argument is dead weight. Call
iteration methods directly on the node you want to traverse
(`parent.children(&mut parent.walk())`), and use the parameter only when
you genuinely need to share an allocated cursor across siblings.

`Node::children(cursor)` calls `cursor.reset(self)` before iterating, so
the argument's prior position is silently discarded. The compiler
accepts it — `TreeCursor` has no compile-time binding to a node.

**`Node::has_sibling` was structurally identical to `Node::is_child`**
(#127, `7a0d4ac`):

```rust
self.0.parent().is_some_and(|parent| {
    self.0.children(&mut parent.walk())          // parent.walk() ignored
        .any(|child| child.kind_id() == id)
})
```

The single call site, `check_if_arrow_func!`, invoked
`has_sibling(PropertyIdentifier)` to detect `{ foo: x => x }` shorthand
arrow functions; since `PropertyIdentifier` is never a child of
`ArrowFunction`, it returned `false` unconditionally. The bug was masked
because `count_specific_ancestors` caught the common case by a different
traversal — the dead branch only mattered when the ancestor walk exited
early. Write a unit test that distinguishes "iterates self's children"
from "iterates parent's children" with a fixture where the two disagree;
without it the bug is invisible.
