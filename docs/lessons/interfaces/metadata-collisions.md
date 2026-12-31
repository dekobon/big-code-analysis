# 70. A string-keyed metadata lookup shared across tables resolves collisions to the wrong context

**Lesson:** A string-keyed lookup is only safe while every consumer
agrees on what the string means; the failure mode is silent inheritance,
not an error. When the same label can mean different things in different
tables, move the metadata onto each table's own spec and pass it
positionally. Treat "the lookup returned something" as the weakest
possible assertion in tests.

The lookup returns *a* value for every key, so nothing fails: the second
context inherits the first's metadata, and an "every header carries a
tooltip" coverage test passes throughout, because presence is not
correctness (cf. lesson 22).

**The bus-factor "Files" column inherited the files-analysed tooltip**
(#610, #611, `7a5a8947`, `391decdd`). The HTML report resolved header
tooltips via `header_tooltip(header)`, keyed on the literal string. The
per-language overview's "Files" column (files analysed) and the
bus-factor table's "Files" column (files per directory) collided, so the
bus-factor table displayed the overview's definition. The #610 text-only
pass had to *defer* the item — the string-keyed catalogue could not
represent two meanings for one label at all. #611 resolved it
structurally with a `tooltip` field on the shared `Column` / `VcsColumn`
specs, passed positionally to `write_table_with_tooltips`, which
simultaneously fixed the ambiguity and gave the Markdown legend the same
single source the HTML `title=` attributes use.
