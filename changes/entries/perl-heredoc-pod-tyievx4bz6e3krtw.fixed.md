Perl heredocs keep POD-like text inside the string when blanks follow
the opener statement or the apparent terminator. Only spaces and tabs
may indent a `<<~` terminator. A preceding blank line no longer hides
following documentation.
