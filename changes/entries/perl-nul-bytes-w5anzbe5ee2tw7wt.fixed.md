Perl comments, POD blocks, `__DATA__`/`__END__` sections, heredocs and
literal text in quote-like operators now retain embedded NUL bytes (#1886).
LOC keeps `=cutting` inside POD. The documentation index withholds the
block because `Pod::Simple` ends it there.
