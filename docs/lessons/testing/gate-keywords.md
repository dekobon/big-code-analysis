# 120. A gate declared under the wrong keyword is exact on one axis and blind on the other

**Lesson:** The keyword a role-row gate is declared under
(`roles/mod.rs`, "Owner attributes") is what the byte-less and
chain-less forwards assert against at build time. Until #1874 a gate
that read source bytes but was declared `gated_by` left `TEXT_GATED`
false, so every `const` assert passed and a forward handed it `&[]`,
believing it needed no bytes. The compiler held the chain axis to the
declaration (`no_chain` removes the parameter) and nothing held the
byte axis: a byte-reading gate under the wrong keyword was caught only
by a reader, or by a behavioural backstop (#1863) that saw a gate only
on a fixture whose answer moved without the bytes. #1874 made the
keyword the signature: a `gated_by` fn has no bytes parameter, so the
wrong keyword no longer builds. When a flag records a claim about what
a fn reads, make the claim the fn's parameter list, so the compiler
holds it; a behavioural check sees only the inputs that move the
answer. A parameter list bounds what a fn is *handed*, not what it can
reach: a `no_chain` gate can still climb with `Node::parent`
(`no_chain_rows_answer_alike_under_the_empty_chain` is that axis's
backstop), and a gate of either keyword can read an answer the walk
memoised on the chain's caches.

Handed no bytes, a gate that compares spellings sees every spelling as
the empty string and answers *equal*: a confident wrong `true` that
closes what should be open. A fixture shows it only when two spellings
differ under the real bytes and collapse under `&[]`, and only when the
assertion reads the value the collapse moves, not just the shape.

**A same-arity alternative constructor closed a record's header**
(#1842, PR #1862). `opens_record_header` reads the body's constructor
parameter types to tell the canonical constructor from an alternative,
and was declared `gated_by`. `JavaCode::is_func` forwarded the row with
`&[]`; `is_func_with_code` defaulted to it. Under no bytes `A(long a)`
and component `int a` both spelled `""`, the constructor read as
canonical, the header closed, and `record A(int a) { A(long a) {…} }`
reported the header's `nargs` as 0. A fixture with that exact record
existed and passed: it counted the record's function *spaces*, which
the walk opened through the with-code path, not the header's `nargs`,
which the byte-less path zeroed. A reviewer reading the gate found it.
The #1862 fix made the row `text_gated_by`, had both checkers override
`is_func_with_code`, and had the byte-less `is_func` forward a
known-empty chain so the header answered `false` there by design. The
follow-up (#1863) removed `is_func` and made `is_func_with_code` a
required `Checker` method, so no language can answer the callable test
by forwarding to a spelling that drops the bytes.
