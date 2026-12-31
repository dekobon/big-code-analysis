The opt-in Mozilla C++ grammar now discards invalid saved raw-string
delimiters when restoring parser state. This backports
[tree-sitter-cpp#370](https://github.com/tree-sitter/tree-sitter-cpp/pull/370)
to the vendored scanner (#1058, #1202). The default C++ grammar still
uses upstream `tree-sitter-cpp` 0.23.4.
