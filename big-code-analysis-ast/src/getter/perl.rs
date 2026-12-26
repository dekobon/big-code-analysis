//! `Getter` implementation for Perl.
#![allow(clippy::wildcard_imports, clippy::enum_glob_use)]

use super::*;
use crate::lang_helpers::perl::{perl_bareword_key_sign, perl_dash_signs_key};

impl Getter for PerlCode {
    // The mapping is the `opens` annotations of `roles/perl.rs`
    // (#1696). The rows read no bytes and no chain, so the byte-less
    // spelling forwards with none.
    impl_byte_less_space_kind!(perl);

    fn get_space_kind_with_code<'a>(
        node: &Node<'a>,
        code: &[u8],
        ancestors: Ancestors<'a, '_>,
    ) -> SpaceKind {
        crate::roles::perl::opens_space(node, code, ancestors)
    }

    keyword_roles!(perl);

    paying_roles!(perl);

    fn get_op_type<'a>(node: &Node<'a>, ancestors: Ancestors<'a, '_>) -> TokenRole {
        use Perl as P;

        match node.kind_id().into() {
            // The key owns the spelling, including any keyword token under it.
            _ if ancestors.parent_has_kind(node, P::KeywordsInHashKey2 as u16) => {
                TokenRole::Unknown
            }
            P::DASH if perl_dash_signs_key(node, ancestors) => TokenRole::Unknown,
            // Regex delimiter punctuation. The bare match form is the
            // only one of Perl's five regex literals that spells its
            // delimiters with an operator token kind: `bca dump` at the
            // pinned grammar shows `/abc/` emitting two `SLASH` under
            // `PatternMatcher`, while `m//`, `qr//`, `s///` and `tr///`
            // use the dedicated `StartDelimiter` / `SeparatorDelimiter`
            // / `EndDelimiter` kinds that no arm here classifies. So
            // `$s =~ /abc/` fabricated two division operators (#1312,
            // the Perl sibling of Elixir #1256). Suppress them exactly
            // when their parent is the literal — the compound-leaf
            // guard of grammar-dispatch §5 — which leaves the bare form
            // contributing what its three synonyms already contribute
            // (#1314 made that "one operand" rather than "nothing";
            // see the pattern-value arm below).
            P::SLASH if ancestors.parent_has_kind(node, P::PatternMatcher as u16) => {
                TokenRole::Unknown
            }
            // The bare form's pattern text is one operand, billed on the
            // `PatternMatcher` wrapper, but the grammar spells four of its
            // characters as anonymous tokens under `regex_pattern_content`:
            // `[`, `]`, `\` and `#`. They are literal regex text, which
            // `m//` and `qr//` emit no node for, so `/[a]/` billed a `[]`
            // operator that `m/[a]/` does not (#1549). `#` is also in no
            // operator arm, because its only other position is a comment's
            // leading `#` under `comments`, and a comment is not code.
            // `$#a` and the `#` delimiters of `qw#…#` / `s#a#b#` are
            // distinct token kinds.
            _ if ancestors.parent_has_kind(node, P::RegexPatternContent as u16) => {
                TokenRole::Unknown
            }
            // The comparison and short-circuit tokens — numeric, string,
            // the bindings and the word forms — sit in this arm for the
            // spellings the `Comparison` / `ShortCircuit` rows' gates
            // leave out, such as a readline's `<FH>` brackets. The rows
            // pay the applied spellings through `get_paying_role`
            // (#1695), so the vocabulary is the union of the two.
            // `xor`, the ternary `?` and defined-or `//` are not here:
            // the `EagerLogical`, `Ternary` and `NullSafe` rows pay
            // them ungated; `//=` is excluded on the last and bills
            // below as an assignment.
            // This arm also bills control flow, punctuation, arithmetic,
            // logical, bitwise and assignment operators. `get_keyword_role`
            // handles declaration keywords (`sub`, `package`, `my`, …).
            // Substitution and transliteration modify a target (#1314).
            // `y///` shares `TransliterationTrOrY` with its synonym `tr///`.
            //
            // Their pattern and replacement nodes are not themselves
            // Halstead operands; interpolation inside them is billed
            // separately. `get_operator_id_as_str` below renders them
            // `s///` and `tr///` rather than as raw kind names.
            // role-bypass: allow(Comparison, ShortCircuit) — the operator classification of the
            // spellings the rows' gates leave out
            P::EQTILDE
            | P::BANGTILDE
            | P::EQEQ
            | P::BANGEQ
            | P::LT
            | P::GT
            | P::LTEQ
            | P::GTEQ
            | P::LTEQGT
            | P::AMPAMP
            | P::PIPEPIPE
            | P::And
            | P::Or
            | P::Eq
            | P::Ne
            | P::Lt
            | P::Gt
            | P::Le
            | P::Ge
            | P::Cmp
            | P::If
            | P::Unless
            | P::Else
            | P::Elsif
            | P::While
            | P::Until
            | P::For
            | P::Foreach
            | P::When
            | P::Continue
            | P::Next
            | P::Last
            | P::Redo
            | P::Goto
            | P::Return
            | P::Use
            | P::No
            | P::Require
            | P::Bless
            | P::Not
            | P::SEMI
            | P::COMMA
            | P::COLON
            | P::COLONCOLON
            | P::LBRACE
            | P::LBRACK
            | P::LPAREN
            | P::DOT
            | P::DOTDOT
            | P::DOTDOTDOT
            | P::FatComma
            | P::DASHGT
            | P::BSLASH
            | P::DOLLAR
            | P::DOLLARHASH
            | P::AT
            | P::PERCENT
            | P::EQ
            | P::PLUS
            | P::DASH
            | P::STAR
            | P::SLASH
            | P::STARSTAR
            | P::BANG
            | P::TILDE
            | P::PIPE
            | P::CARET
            | P::LTLT
            | P::GTGT
            | P::TILDETILDE
            | P::PLUSPLUS
            | P::DASHDASH
            | P::PLUSEQ
            | P::DASHEQ
            | P::STAREQ
            | P::SLASHEQ
            | P::PERCENTEQ
            | P::STARSTAREQ
            | P::AMPEQ
            | P::PIPEEQ
            | P::CARETEQ
            | P::LTLTEQ
            | P::GTGTEQ
            | P::AMPAMPEQ
            | P::PIPEPIPEEQ
            | P::SLASHSLASHEQ
            | P::DOTEQ
            | P::XEQ
            | P::AMPDOTEQ
            | P::PIPEDOTEQ
            | P::CARETDOTEQ
            | P::Isa
            | P::SubstitutionPatternS
            | P::TransliterationTrOrY => TokenRole::Operator,
            // `package_name`, `package_variable` and `typeglob` each
            // spell a whole name — `Data::Dumper`, `$Foo::count`,
            // `*STDOUT` — and are operands in their own right below, so
            // an operand-classified node they *contain* is already
            // billed by the wrapper. Before #1355 the wrapper and its
            // contents both counted: `use strict;` scored N2 2 for one
            // name, `require Data::Dumper;` n2 3 / N2 3 for one, and
            // `our $Foo::count = 3;` n2 5 / N2 6 for two — the
            // vocabulary even growing a bare `::` entry, because a
            // `package_variable` spells its separator as a second,
            // childless `package_name` beside the qualifier.
            //
            // Keyed on the parent alone rather than on a list of child
            // kinds, because the invariant is positional: a wrapper's
            // span contains its children's, so whatever sits directly
            // inside one is already paid for. node-types.json admits ten
            // (wrapper, child) pairings across eight operand kinds, all
            // of them reachable — `package_name` ⊃ `typeglob` is
            // `*Foo::glob`, `package_name` ⊃ `package_variable` the
            // `$Foo::Bar::baz` nesting — and enumerating them here would
            // be a coverage claim to re-derive on every grammar bump for
            // no gain, the trade grammar-dispatch §1 recommends taking.
            // `perl_name_wrappers_bill_the_name_once_1355` witnesses all
            // ten and fails on an eleventh. Naming the three wrappers as
            // *parents* also resolves arbitrary qualifier depth to the
            // outermost, the way PHP handles `$$$x` (#1259).
            //
            // It sits below the operator arm on purpose: the `::` token
            // inside a bareword `package_name` (`Data::Dumper`), and `*`
            // and the opening `{` inside a `typeglob`, are matched there
            // and keep their operator reading. A sigil-qualified name
            // has no such token — its separator is the childless
            // `package_name` above, which the guard drops with the rest
            // of the wrapper — so `$Foo::count` bills no `::` where
            // `Data::Dumper` bills one. That asymmetry is the grammar's:
            // `main` billed that node as a bogus `::` operand and never
            // as an operator, so n1/N1 are unchanged here. The typeglob
            // `*` stays an operator because this getter already bills
            // the `$` sigil on every scalar reference (`my $x` → n1
            // {my, $, =, ;}), so the typeglob sigil follows the sigil
            // convention rather than #1312's delimiter suppression; the
            // cost is that it shares `Perl::STAR` with multiplication,
            // so both fold into one n1 entry, and `*Foo` and `*{Foo}`
            // differ by one `{}` operator. (The closing `}` has never
            // been classified — `get_operator_id_as_str` folds the pair
            // to one `{}` glyph — so the guard changes nothing for it.)
            //
            // Guarded, not deleted, per grammar-dispatch §6: these
            // leaves are ordinary operands everywhere else (`my $x`,
            // `foo()`, the `bar` of `Foo::bar()`, which is a *sibling*
            // of the `package_name` rather than a child).
            //
            // Keeping the wrapper's whole span is the opposite call from
            // PHP's `qualified_name` (#1293) and Groovy's
            // `QualifiedName` (#1263 / #1352), which bill the leaves and
            // drop the wrapper. Three reasons it goes the other way in
            // Perl. `package_variable` and `typeglob` are sigil-bearing
            // *variable references*, the shape #1259 settled by keeping
            // the wrapper — the leaves-only reading detaches the sigil
            // from the variable and glues it to the qualifier, billing
            // `$Foo::Bar::baz` as `$Foo` + `Bar` + `baz`, three operands
            // for one variable. The three kinds nest into each other, so
            // they must be decided together; splitting `package_name`
            // off would need a grandparent-aware guard. And the
            // vocabulary-sharing argument of #1293 / #1352 — that
            // `java.util.List` and `List` name the same class — has no
            // Perl analogue, since a package is always spelled in full.
            //
            // `module_name` is not here, though #1355 expected it to
            // be: it is the quoted `use 'Foo.pm'` form, and it holds
            // nothing but its two quote tokens — not the `identifier`
            // the issue thought it shared. It stays an operand, pinned
            // by `perl_qualified_name_leaves_still_count_elsewhere_1355`.
            _ if matches!(
                ancestors.parent(node).map(|p| p.kind_id().into()),
                Some(P::PackageName | P::PackageVariable | P::Typeglob)
            ) =>
            {
                TokenRole::Unknown
            }
            // Operands: identifiers and literals. Non-interpolating
            // string literals (`'…'`, `q{…}`) are leaf operands; the
            // interpolating kinds (`"…"`, `qq{…}`, `` `…` ``, `qx{…}`)
            // are handled separately below so their inner
            // scalar/array/hash variables are not double-counted.
            //
            // `ListItem` is one element of a `qw(a b c)` list — a leaf
            // the grammar emits under `word_list_qw` and nowhere else,
            // so it cannot double-bill another construct. Until it was
            // listed the whole `qw()` was invisible to Halstead: neither
            // the elements nor the wrapper nor the `qw` keyword had an
            // arm, so `my @a = qw(a b c)` billed `@a` alone while its
            // synonym `("a", "b", "c")` billed four operands. The
            // wrapper is gated below, the Ruby `%w[]` shape of #1353.
            //
            // `__FILE__`, `__LINE__`, `__PACKAGE__` and `__SUB__` are
            // the keyword leaves, each billed once as the constant it
            // names. Their `special_literal` wrapper is not listed
            // (#1644): it is one kind for two things — a wrapper around
            // one of those four, and the `__END__` / `__DATA__` marker
            // together with the `data_not_for_compiler` leaf holding
            // every byte after it — and billing it by text made the
            // constant two operands and the whole data section one. The
            // leaf is the keeper (grammar-dispatch §6): it is the node
            // present in every spelling, since `__SUB__->(1)` emits the
            // bare token under `call_expression_recursive` with no
            // wrapper at all. `__END__`, `__DATA__` and the section
            // after them end the program and bill nothing.
            // role-bypass: allow(StringLit) — the operand classification of the
            // non-interpolating literals and of the `list_item` the row `wraps`, a
            // projection the row does not answer
            P::Identifier
            | P::ScalarVariable3
            | P::ArrayVariable
            | P::HashVariable
            | P::PackageVariable
            | P::SpecialScalarVariable4
            | P::PackageName
            | P::ModuleName
            | P::BarewordImport
            | P::Typeglob
            | P::FileHandle
            | P::ListItem
            | P::DashBareword
            | P::KeywordsInHashKey2
            | P::Integer
            | P::FloatingPoint
            | P::ScientificNotation
            | P::Hexadecimal
            | P::Octal
            | P::True
            | P::False
            | P::StringSingleQuoted
            | P::StringQQuoted
            | P::FILE
            | P::LINE
            | P::SUB
            | P::PACKAGE => TokenRole::Operand,
            // Perl's interpolating string-like literals count as one
            // operand when inert. When they carry an `Interpolation`
            // child the inner scalar / array / hash variables are
            // already walked and classified as operands; counting the
            // wrapping literal too would double-count the inner
            // variables' contribution to `N2` (issue #199, same
            // pattern as #180 for Elixir/Bash, #183 for C#, #184 for
            // PHP, #191 for Kotlin). `HeredocBodyStatement` is the
            // visible body of `<<TAG ... TAG` heredocs (issue #287);
            // it is interpolation-capable, so it joins the same
            // dispatch — inert heredocs are one operand, interpolating
            // heredocs let the inner variables carry the count.
            // The pattern *values* — `/abc/`, `m/abc/`, `qr/abc/` —
            // join the same dispatch (#1314). `m/abc/` is exactly
            // `/abc/` and `qr/abc/` is the same pattern as a value, so
            // all three must score alike; that equality is what
            // `perl_every_pattern_value_spelling_scores_alike` protects
            // and why #1312 declined to promote the bare form on its
            // own. Promoting the three together closes the gap without
            // reintroducing the spelling sensitivity: each contributes
            // one operand, matching Ruby's `Regex` and Elixir's
            // `Sigil`. `s///` and `tr///` are *not* here — they are
            // operations applied to a target and sit in the operator
            // arm above.
            //
            // Sharing the string dispatch is not incidental, which is
            // why the arms are merged rather than duplicated: the bare
            // form keeps interpolated-looking text inside an opaque
            // `regex_pattern_content`; `m/$x/` and `qr/$x/` emit
            // `Interpolation` children whose variables are counted
            // separately. A plain operand arm would score `/$x/` at
            // one operand and `m/$x/` at two —
            // the very divergence the equality above exists to prevent.
            //
            // `WordListQw` holds classified `ListItem` operands rather
            // than interpolation, so the same guard gives it "one
            // operand per element, or one for the empty `qw()`" — the
            // rule #1353 settled for Ruby's `%w[]`. One list serves
            // both groups because no string kind admits a `list_item`
            // and `word_list_qw` admits no `interpolation`.
            // role-bypass: allow(StringLit) — the operand classification of the literals
            // under the row's `wraps` list, a projection the row does not answer
            P::PatternMatcherM | P::RegexPatternQr => {
                // Both forms put the interpolation one level below the pattern.
                node.first_child(|id| id == P::RegexPatternContent as u16)
                    .map_or(TokenRole::Operand, |content| {
                        Self::string_operand_type(&content, crate::roles::perl::string_lit::WRAPS)
                    })
            }
            // role-bypass: allow(StringLit) — the literal's operand depends on interpolation
            P::StringDoubleQuoted
            | P::StringQqQuoted
            | P::BacktickQuoted
            | P::CommandQxQuoted
            | P::HeredocBodyStatement
            | P::PatternMatcher
            | P::WordListQw => {
                Self::string_operand_type(node, crate::roles::perl::string_lit::WRAPS)
            }
            _ => TokenRole::Unknown,
        }
    }

    /// Spells a spaced or comment-separated `- name` key as one operand.
    /// Contiguous dashed keys have their own `dash_bareword` node and
    /// already carry the complete spelling. A comment between a sign
    /// and a plain bareword remains part of its source-slice identity.
    fn get_operand_id<'a>(
        node: &Node<'a>,
        code: &'a [u8],
        ancestors: Ancestors<'a, '_>,
    ) -> &'a [u8] {
        let (start, end) = (node.start_byte(), node.end_byte());
        match node.kind_id().into() {
            Perl::KeywordsInHashKey2 => ancestors
                .parent(node)
                // role-bypass: allow(ShortCircuit) — read the sign of a spaced key
                .filter(|parent| {
                    parent.kind_id() == Perl::UnaryExpression && parent.is_child(Perl::DASH as u16)
                })
                .map_or(&code[start..end], |signed| &code[signed.start_byte()..end]),
            Perl::Identifier => perl_bareword_key_sign(node, ancestors)
                .map_or(&code[start..end], |dash| &code[dash.start_byte()..end]),
            _ => &code[start..end],
        }
    }

    /// Folds paired delimiters to one glyph, and names the two
    /// pattern *operations* after their source spelling.
    ///
    /// Hand-written rather than `get_operator!(Perl)` because
    /// `SubstitutionPatternS` and `TransliterationTrOrY` are named
    /// nodes rather than punctuation tokens (#1314): the macro's
    /// fallback renders a kind's own name, so `bca ops` would list
    /// `substitution_pattern_s` and `transliteration_tr_or_y` among
    /// the operators, which reads as a bug rather than as `s///`.
    /// `tr///` covers `y///` too — one kind, one glyph, because they
    /// are synonyms. `=>` is the named `fat_comma` node for the same
    /// reason.
    #[inline]
    fn get_operator_id_as_str(id: u16) -> &'static str {
        let typ = id.into();
        match typ {
            Perl::LPAREN => "()",
            Perl::LBRACK => "[]",
            Perl::LBRACE => "{}",
            Perl::SubstitutionPatternS => "s///",
            Perl::TransliterationTrOrY => "tr///",
            Perl::FatComma => "=>",
            _ => typ.into(),
        }
    }
}
