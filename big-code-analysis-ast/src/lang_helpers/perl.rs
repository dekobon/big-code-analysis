//! Perl: distinguishing remaining bareword calls and spaced `-` keys
//! from operators, and reading POD in the data section after `__END__`.

use crate::Perl;
use crate::lang_helpers::doc_comment::pod_comment_region;
use crate::node::{Ancestors, Node};
use crate::work::budget::{NoBudget, WorkBudget, infallible};
use crate::work::bytes as scan;

/// One classified run of rows in a Perl data section, as reported by
/// [`perl_data_section_rows`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PerlDataSectionRows {
    /// A POD block, `first..=last`. `documentation` is false for a block
    /// that is nothing but `=begin comment` / `=for comment` regions.
    Pod {
        /// The block's opening command row.
        first: usize,
        /// Its `=cut` row, or its last non-blank row when no `=cut`
        /// closes it.
        last: usize,
        /// Whether the block documents anything.
        documentation: bool,
    },
    /// A non-blank row outside every POD block: the section's data.
    Data(usize),
}

/// Classifies the rows of a `data_not_for_compiler` node — the text
/// after `__END__` or `__DATA__`, which the grammar holds as one opaque
/// leaf — in one pass over `section`, its bytes. `start_row` is the
/// marker's row, where the node starts; the rest of that row is never
/// reported, since the marker makes the row code and no line there
/// starts with `=`.
///
/// A POD block is read as `Pod::Simple` reads one (`BlackBox.pm`, the
/// parser `perldoc` runs): it opens on a line matching
/// `^=[a-zA-Z][a-zA-Z0-9]*(\s|$)` other than `=cut`, so `=1` opens
/// nothing, and closes on a line matching `^=cut` — its own opening line
/// included, so `=cutting` is a block of one row — or at the end of the
/// file. Blank rows outside a block are reported as nothing.
pub fn perl_data_section_rows(
    section: &[u8],
    start_row: usize,
    mut visit: impl FnMut(PerlDataSectionRows),
) {
    // bca: suppress(halstead) — one line-at-a-time POD state machine:
    // open, close on the opening line itself, extend and data share each
    // row's offsets, and splitting them would scatter Pod::Simple's
    // fall-through across helpers that each re-derive the row.
    // The open block's first row, the byte offset of that row, and its
    // last non-blank row so far.
    let mut block: Option<(usize, usize, usize)> = None;
    let mut lines = section.split(|&byte| byte == b'\n');
    let mut offset = lines.next().map_or(0, |marker_rest| marker_rest.len() + 1);
    for (row, line) in (start_row.saturating_add(1)..).zip(lines) {
        let end = offset + line.len();
        let blank = line.trim_ascii().is_empty();
        // `Pod::Simple` falls through from opening a block to its pod
        // mode, whose `^=cut` test then reads the opening line too.
        let opens = block.is_none() && opens_pod(line);
        if opens {
            block = Some((row, offset, row));
        }
        match block {
            Some((first, start, _)) if line.starts_with(b"=cut") => {
                visit(pod_rows(section, first, start..end, row));
                block = None;
            }
            _ if opens || blank => {}
            Some((first, start, _)) => block = Some((first, start, row)),
            None => visit(PerlDataSectionRows::Data(row)),
        }
        offset = end + 1;
    }
    if let Some((first, start, last)) = block {
        visit(pod_rows(section, first, start..section.len(), last));
    }
}

fn pod_rows(
    section: &[u8],
    first: usize,
    bytes: std::ops::Range<usize>,
    last: usize,
) -> PerlDataSectionRows {
    PerlDataSectionRows::Pod {
        first,
        last,
        documentation: !pod_comment_region(section.get(bytes).unwrap_or_default()),
    }
}

/// [`opens_pod_with_budget`] without a budget.
fn opens_pod(line: &[u8]) -> bool {
    infallible(opens_pod_with_budget(line, &NoBudget))
}

/// `^=[a-zA-Z][a-zA-Z0-9]*(\s|$)`, `=cut` aside: a line that opens a
/// POD block outside one. Perl's `\s` takes a vertical tab, which
/// `is_ascii_whitespace` does not.
pub(crate) fn opens_pod_with_budget<B: WorkBudget>(
    line: &[u8],
    budget: &B,
) -> Result<bool, B::Error> {
    let Some(rest) = line.strip_prefix(b"=") else {
        return Ok(false);
    };
    let word =
        scan::position(rest, |byte| !byte.is_ascii_alphanumeric(), budget)?.unwrap_or(rest.len());
    let (command, after) = rest.split_at(word);
    Ok(command.first().is_some_and(u8::is_ascii_alphabetic)
        && command != b"cut"
        && after.first().copied().is_none_or(scan::regex_space))
}

/// Whether `word`, a Perl `call_expression_with_bareword` whose
/// ancestor chain is `ancestors`, is an auto-quoted hash key rather than
/// a call.
///
/// Some plain bareword keys still parse as calls. Perl quotes a word
/// before `=>` (perlop, "Comma Operator") and alone in a hash subscript
/// (perldata, "Scalar value constructors"). Two shapes reach here:
///
/// - the bareword itself before a `=>`, or under a hash subscript
///   where the parser emits a bareword call;
/// - the operand of a spaced `-` whose `unary_expression` is the key.
///
/// A package-qualified word (`Foo::Bar => 1`) is not quoted by `=>`
/// and stays a call, as does a word with arguments (`name() => 1`),
/// which the grammar wraps in a call of its own.
#[must_use]
pub fn perl_bareword_is_key<'a>(word: &Node<'a>, ancestors: Ancestors<'a, '_>) -> bool {
    if !is_plain_bareword(word) {
        return false;
    }
    match ancestors.iter(word).next() {
        Some((unary, above)) if dash_operator(&unary).is_some() => is_key_position(&unary, above),
        _ => is_key_position(word, ancestors),
    }
}

/// Whether `word`, a Perl `call_expression_with_bareword` whose ancestor
/// chain is `ancestors`, is a call site of its own.
///
/// The grammar nests the callee of every call that takes arguments as a
/// bareword call: `foo(1)`, `foo 1` and `sort { … } @x` each wrap a
/// `call_expression_with_bareword` spelling `foo` or `sort`, so the
/// wrapper is the call and the word inside it is its name. The word is
/// kept for the spellings with no wrapper — `foo;`, `&foo;`, and the
/// `foo(1` that error recovery leaves without one — so the wrapper
/// cannot be dropped instead. Nor is an auto-quoted key a call
/// ([`perl_bareword_is_key`]). ABC's branches and
/// `Checker::is_call_with_code` both ask this, so the two count the same
/// calls.
#[must_use]
pub fn perl_bareword_is_call<'a>(word: &Node<'a>, ancestors: Ancestors<'a, '_>) -> bool {
    !ancestors.parent(word).is_some_and(|parent| {
        matches!(
            parent.kind_id().into(),
            Perl::CallExpressionWithSpacedArgs
                | Perl::CallExpressionWithSub
                | Perl::CallExpressionWithArgsWithBrackets
                | Perl::CallExpressionWithVariable
                | Perl::CallExpressionRecursive
        )
    }) && !perl_bareword_is_key(word, ancestors)
}

/// Whether `dash`, a Perl `-` token whose ancestor chain is
/// `ancestors`, is the sign of an auto-quoted key rather than a unary
/// minus: a spaced keyword key ([`perl_dash_signs_keyword_key`]) or a
/// spaced bareword key ([`perl_bareword_is_key`]). A key's sign is part of
/// the string, so it is no operator.
#[must_use]
pub(crate) fn perl_dash_signs_key<'a>(dash: &Node<'a>, ancestors: Ancestors<'a, '_>) -> bool {
    perl_dash_signs_keyword_key(dash, ancestors)
        || ancestors.iter(dash).next().is_some_and(|(parent, above)| {
            parent.kind_id() == Perl::UnaryExpression as u16
                && next_non_extra(dash, ancestors).is_some_and(|word| is_plain_bareword(&word))
                && is_key_position(&parent, above)
        })
}

/// The `-` that signs the spaced key `identifier` spells, or
/// `None` when `identifier`, a Perl `identifier` whose ancestor chain is
/// `ancestors`, is no such key's word. The key bills as one operand
/// spelled from the `-` to the word's end, so `(- name => 1)` bills
/// `- name` as one operand.
#[must_use]
pub(crate) fn perl_bareword_key_sign<'a>(
    identifier: &Node<'a>,
    ancestors: Ancestors<'a, '_>,
) -> Option<Node<'a>> {
    let mut up = ancestors.iter(identifier);
    let (_, word_ancestors) = up
        .next()
        .filter(|(word, _)| word.kind_id() == Perl::CallExpressionWithBareword as u16)?;
    let (unary, _) = up.next()?;
    let dash = dash_operator(&unary)?;
    // `word` and `dash` are siblings, so they share an ancestry.
    perl_dash_signs_key(&dash, word_ancestors).then_some(dash)
}

/// Whether `dash` signs a spaced or comment-separated keyword key.
/// Contiguous dashed keys are already one `dash_bareword` node.
///
/// The chain supplies the `-`'s parent and the token after the `-`,
/// through the walk's sibling cache where the parent is a wide `ERROR`
/// (#1584). A consumer that holds the parent and no chain asks
/// [`perl_dash_signs_keyword_key_under`]; the two differ only in how
/// they find that token, and feed one `signs_keyword_key`.
#[must_use]
pub fn perl_dash_signs_keyword_key<'a>(dash: &Node<'a>, ancestors: Ancestors<'a, '_>) -> bool {
    ancestors
        .parent(dash)
        .is_some_and(|parent| signs_keyword_key(&parent, || next_non_extra(dash, ancestors)))
}

/// [`perl_dash_signs_keyword_key`] for a consumer holding the `-`'s
/// `parent` and no ancestor chain: ABC's value peel, which descends from
/// a slot through the wrappers it reads and keeps no chain. Both forms
/// hand the parent and the token after the `-` to `signs_keyword_key`,
/// so what the sign *means* is decided once. What each form *reads* is
/// its own: nothing stops this one calling `parent.parent()`, or the
/// chain form climbing, before the core — keeping every read inside
/// the core is a convention, and the parity test below is what holds
/// the two forms to the same answer on each `-` shape it spells. A
/// test that came to need the grandparent belongs in the core, with
/// this form widened to supply it. Before this form, a one-node
/// [`Ancestors::known`] stood in for the ancestry the peel did not
/// have and would have answered "no grandparent" (#1603).
///
/// The token is found with [`Node::children_after`], an `O(index)` seek
/// (#1584), which is bounded here: the only caller hands a
/// `unary_expression` of at most three children, never a wide node. A
/// `-` under a wide `ERROR` reaches the chain form through the walk,
/// whose sibling cache answers it.
#[must_use]
pub fn perl_dash_signs_keyword_key_under<'a>(dash: &Node<'a>, parent: &Node<'a>) -> bool {
    signs_keyword_key(parent, || next_non_extra_under(dash, parent))
}

// Whether the `-` whose parent is `parent` signs a spaced keyword key,
// given `next`, the way to the token after it: the one core both
// `perl_dash_signs_keyword_key` and `perl_dash_signs_keyword_key_under`
// reduce to. The semantics live here; the two forms differ in how they
// find `next`, and by convention in nothing else — a read either form
// added before calling in would not be shared, and only the parity
// test would notice, on the shapes it spells.
//
// A sign is a prefix `-` under a `unary_expression`. An infix `-`
// is real subtraction even before an auto-quoted key
// (`(1 - and => 2)`), and is by far the commonest `-`, so it is
// answered first and `next` is never asked for it.
fn signs_keyword_key<'a>(parent: &Node<'a>, next: impl FnOnce() -> Option<Node<'a>>) -> bool {
    parent.kind_id() != Perl::BinaryExpression as u16
        && next().is_some_and(|next| keyword_key_follows_sign(&next))
}

// Whether `next`, the token after a prefix `-`, is or leads an
// auto-quoted keyword key. A comment can separate the sign
// from `keywords_in_hash_key`.
fn keyword_key_follows_sign(next: &Node) -> bool {
    next.kind_id() == Perl::KeywordsInHashKey2 as u16
        || first_non_extra(next)
            .is_some_and(|keyword| keyword.kind_id() == Perl::KeywordsInHashKey2 as u16)
}

// Whether `key`, whose ancestor chain is `ancestors`, is a key where
// Perl auto-quotes one: the whole of a hash subscript, which the grammar
// may wrap in a `binary_expression` with no other child but comments,
// or the last thing before a `=>`. Every auto-quoted key shape asks this
// one question, of the node that spans its whole key.
//
// `=>` quotes the word immediately to its left whatever expression that
// word closes (perlop, "Comma Operator"), so `(1 - name => 2)` subtracts
// the string `"name"`. The grammar nests such a word as the last operand
// of its expression, so the test climbs while the node is its parent's
// last child: the sibling after the first ancestor that has one is the
// token after the word. A key that stopped being the whole of its node
// on the way up is no subscript key (`$h{1 - name}` is not quoted).
//
// The climb can reach the root and is still linear over a walk (#1868).
// It passes a level only from that level's last child, and its askers
// (a plain bareword and the `-` before one) hold
// no other key's asker, so the askers of one key climb through each
// ancestor. Each step reads the sibling after the node through
// `Ancestors::siblings_after`: the walk's record under a wide parent, a
// seek over at most `WIDE_PARENT` children otherwise.
fn is_key_position<'a>(key: &Node<'a>, ancestors: Ancestors<'a, '_>) -> bool {
    let (mut node, mut node_ancestors) = (*key, ancestors);
    let mut whole = true;
    for (parent, above) in ancestors.iter(key) {
        if whole
            && matches!(
                parent.kind_id().into(),
                Perl::HashAccessVariableSimple | Perl::HashAccessVariable
            )
        {
            return true;
        }
        // A stray comma inside an extra `ERROR` still separates a word
        // from `=>`: the word is not the key in `(name, => 1)`.
        if let Some(next) = node_ancestors
            .siblings_after(&node)
            .find(|sibling| sibling.is_error() || !sibling.is_extra())
        {
            return next.kind_id() == Perl::FatComma as u16;
        }
        whole &= parent.kind_id() == Perl::BinaryExpression as u16 && non_extra_count(&parent) == 1;
        (node, node_ancestors) = (parent, above);
    }
    false
}

// Whether `word` is a call of a bare word and nothing else: one
// `identifier`, no package qualifier, no arguments. Only such a word is
// auto-quoted.
fn is_plain_bareword(word: &Node) -> bool {
    if word.kind_id() != Perl::CallExpressionWithBareword as u16 {
        return false;
    }
    // Every call's name is one of these, so the common shape — one
    // child, no comment inside the call — is read off two fields rather
    // than through a cursor over the children.
    match word.child_count() {
        1 => word
            .child(0)
            .is_some_and(|child| child.kind_id() == Perl::Identifier as u16),
        _ => word
            .children()
            .filter(|child| !child.is_extra())
            .map(|child| child.kind_id())
            .eq([Perl::Identifier as u16]),
    }
}

// The `-` of `node` when it is a unary minus — the `unary_expression` a
// `-bareword` key whose letter is no file-test letter parses as — and
// `None` for any other node, a subtraction's `binary_expression`
// included.
fn dash_operator<'a>(node: &Node<'a>) -> Option<Node<'a>> {
    if node.kind_id() != Perl::UnaryExpression as u16 {
        return None;
    }
    node.child_by_field_name("operator")
        .filter(|op| op.kind_id() == Perl::DASH as u16)
}

fn non_extra_count(node: &Node) -> usize {
    node.children().filter(|child| !child.is_extra()).count()
}

// The sibling after `node`, whose ancestor chain is `ancestors`,
// comments aside. Every key of a wide `(-a => 1, -b => 2, …)` list or
// a flat `ERROR` asks, so it is found without a scan from the parent's
// start (#1584).
fn next_non_extra<'a>(node: &Node<'a>, ancestors: Ancestors<'a, '_>) -> Option<Node<'a>> {
    ancestors
        .siblings_after(node)
        .find(|sibling| !sibling.is_extra())
}

// `next_non_extra` for a caller holding `node`'s `parent` and no chain:
// the same filter over `Node::children_after`, which is what the chain
// form runs when it has no sibling cache to ask.
fn next_non_extra_under<'a>(node: &Node<'a>, parent: &Node<'a>) -> Option<Node<'a>> {
    parent
        .children_after(node)
        .find(|sibling| !sibling.is_extra())
}

fn first_non_extra<'a>(node: &Node<'a>) -> Option<Node<'a>> {
    node.children().find(|child| !child.is_extra())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::for_each_node_with_chain_tolerating_errors;

    // The two spellings of the sign test answer alike for every `-` in
    // the tree: the chain form, which the getter and the metrics walk
    // ask with the walk's chain, and the parent form the ABC peel asks
    // with the node in hand. Both reduce to `signs_keyword_key`, so the
    // sibling derivation is what differs by design; this pins that the
    // answers agree on each `-` shape spelled here. The hash-subscript
    // forms still recover as unary operators; only fat-comma spaced
    // keys have a `keywords_in_hash_key` child. The fixture also
    // includes infix subtraction and unary negation.
    #[cfg(feature = "perl")]
    #[test]
    fn parent_form_of_the_sign_test_agrees_with_the_chain_form() {
        let source = b"my %h; my $r;\n\
                       f($h{- not}, $r->{- and});\n\
                       f(- not => 1, - and => 2, 1 - and => 3, $x - not => 4);\n\
                       f(-$x, -e $f);\n\
                       f(- # c\n not => 1, not => 2);\n";
        let mut dashes = Vec::new();
        for_each_node_with_chain_tolerating_errors::<crate::langs::PerlCode>(
            source,
            |node, chain| {
                if node.kind_id() != Perl::DASH as u16 {
                    return;
                }
                let parent = chain.last().expect("a `-` token is never the root");
                // `for_walk_chain_only`, not `known`: the walk's chain
                // discipline is asserted at every `-`, so a desync fails
                // here rather than as a wrong answer below. Such a chain
                // lends an empty sibling record, and the key test asks
                // for the token after the `-`: that holds because every
                // parent in this fixture is narrow (#1601).
                let walk = Ancestors::for_walk_chain_only(chain, node);
                let with_chain = perl_dash_signs_keyword_key(node, walk);
                let with_parent = perl_dash_signs_keyword_key_under(node, parent);
                assert_eq!(
                    with_chain,
                    with_parent,
                    "`-` at byte {} under a {}",
                    node.start_byte(),
                    parent.kind()
                );
                dashes.push(with_chain);
            },
        );
        assert_eq!(
            dashes,
            [false, false, true, true, false, false, false, true],
            "the fixture's `-` tokens: spaced fat-comma keys, including \
             a comment-separated key, sign; subscripts, infix and negation do not"
        );
    }
}
