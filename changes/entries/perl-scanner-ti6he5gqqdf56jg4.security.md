Fixed Perl scanner crashes on long heredoc words, deeply nested quote
delimiters and non-ASCII input after a scalar sigil (#2003, #2016,
Perl portion of #1289). Parsing heredocs no longer leaks scanner queues
(#1233). These fixes also apply to `bca-web`.
