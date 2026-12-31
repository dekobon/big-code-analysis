Upgraded the re-exported `tree_sitter` runtime to [0.27.3](https://crates.io/crates/tree-sitter/0.27.3)
(#1652). Raw `tree_sitter::Node::child_count()` returns `u32`, and raw
node kinds and field names borrow the tree. The `big_code_analysis::Node`
accessors keep their existing signatures. Error recovery can change
syntax trees in C++, Tcl, Ruby, Lua, Rust, Elixir and JavaScript. Logical
line counts changed in C++ and Tcl recovery cases (#2042).
