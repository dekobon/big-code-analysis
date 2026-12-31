Bumped the `tree-sitter-php` grammar pin to `=0.25.3`. Constructs the
old grammar parsed as `ERROR` now parse: `final` on a promoted
constructor parameter in any position relative to its visibility and
`readonly` modifiers, a trailing comma in a group `use`
(`use Foo\{Bar, Baz,};`) and in `exit(...)`, and identifiers with
characters above U+FFFF. A misparsed promoted parameter had inflated
`nargs` for its constructor. The regenerated `Php` enum is unchanged.
