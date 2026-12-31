The `perl` feature now uses [`dekobon-tree-sitter-perl` 2.0.2](https://crates.io/crates/dekobon-tree-sitter-perl/2.0.2).
Perl syntax trees and numeric node IDs change. Comparisons bind before
logical operators and ternaries, and the grammar recognizes `and`,
`not` and dash-prefixed hash keys (#1570, #1571). Repeated `-and =>`
and `-not =>` pairs no longer take quadratic time to parse (#1940).
Halstead now counts wildcard globs and trailing-dot floats as whole
operands and recognizes `x=` as an operator. Interpolated subscripts
can contribute additional operands and calls.
Declarations such as `method m { 1 }` and `func foo($x) { 1 }` retain
their function spaces at end of file. `method(1)` remains a call.
The grammar can read `func map { ... } @list` as a declaration and
[lose a following subroutine](https://github.com/dekobon/tree-sitter-perl/issues/37)
after `method m($x)`. A space before the signature avoids that ambiguity.
The grammar's NUL fix excludes
U+10FFFF in comments, backticks, bare regexes and escaped subscript strings.
