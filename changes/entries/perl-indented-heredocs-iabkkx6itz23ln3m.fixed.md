Perl now recognizes an indented heredoc after a plain one. LOC counts
the code and comments after the second terminator again, and the
documentation index exposes following POD blocks (#2017).
None of the 1,145 Perl source files checked in the Perl 5.34.0 core
library contained `<<~`, so that sample cannot establish how often
the fix changes metrics in projects that use indented heredocs.
