// Per-language metric and AST modules deliberately consume the macro-
// generated tree-sitter token enums via `use crate::*` and `use Foo::*`
// inside match expressions — explicit imports would list dozens of
// variants per arm and obscure the per-language token sets that are the
// point of these files. Allowed at the module level rather than per
// function so the per-language impl blocks stay readable.
#![allow(clippy::wildcard_imports, clippy::enum_glob_use)]

//! [`Parser<T>`](Parser) and the node [`Filter`]s `count` / `find` accept.

use std::marker::PhantomData;
use std::path::Path;
use std::sync::Arc;

use crate::checker::Checker;
use crate::node::Ancestors;

use crate::alterator::Alterator;
use crate::getter::Getter;

use crate::c_macro;
use crate::documentation::{
    CollectionError, DocumentationContext, DocumentationIndex, DocumentationOptions,
};
use crate::langs::*;
use crate::node::{Node, Tree};
use crate::preproc::{PreprocResults, visible_macros};
use crate::traits::*;

/// Provenance of the held parse, independent of its shape or syntax errors.
/// This direct-AST plumbing is not a stable root-library API.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ParseCompletion {
    /// The parser returned a tree for the supplied input.
    Complete,
    /// The progress callback stopped parsing; metrics see the empty tree they always saw.
    Cancelled,
    /// The caller supplied the tree and is responsible for completeness.
    Adopted,
}

/// Parsed source plus the tree-sitter `Tree` for a given language `T`.
///
/// Construct with [`Parser::new`] and feed the result into the metric,
/// alterator, or AST-dump entry points. The type parameter `T` is one
/// of the language code tags (`RustCode`, `PythonCode`, etc.) declared
/// by the internal `mk_code!` macro.
#[derive(Debug)]
pub struct Parser<T: LanguageInfo + Alterator + Checker + Getter> {
    code: Vec<u8>,
    tree: Tree,
    phantom: PhantomData<T>,
}

/// A single node-matching predicate. The `'a` bound lets a predicate
/// borrow the parser's source buffer, which the `"function"` and
/// `"string"` filters need to answer for a language whose functions or
/// string literals are identified by their text rather than their kind
/// (#1162, #1381).
///
/// The `Ancestors` argument is the chain the caller descended through.
/// Both of those predicates ask about an enclosing construct, and
/// resolving one from the node alone costs [`Node::parent`]'s
/// `O(depth)` *per lookup* — which over a whole walk is the quadratic
/// #1052 and #1122 warn about. The higher-ranked bound ties the chain's
/// tree lifetime to the node's, so a predicate cannot be handed the
/// ancestry of a different tree.
type FilterFn<'a> = dyn for<'t, 'c> Fn(&Node<'t>, Ancestors<'t, 'c>) -> bool + 'a;

/// Collection of node-matching predicates the `find` and `count` walks
/// apply to each node they visit.
pub struct Filter<'a> {
    filters: Vec<Box<FilterFn<'a>>>,
}

impl Filter<'_> {
    /// Returns `true` if *any* of the configured predicates matches
    /// `node`, reached through `ancestors`.
    ///
    /// A walker that maintains an ancestor chain should pass it. The
    /// `"function"` and `"string"` predicates ask about an enclosing
    /// construct, and off [`Ancestors::unknown`] each such lookup is
    /// [`Node::parent`]'s `O(depth)` — which made `count --type string`
    /// quadratic in nesting depth until `find` and `count` threaded a
    /// real chain (#1381).
    #[must_use]
    pub fn any<'t>(&self, node: &Node<'t>, ancestors: Ancestors<'t, '_>) -> bool {
        for f in &self.filters {
            if f(node, ancestors) {
                return true;
            }
        }
        false
    }
}

#[inline]
fn get_fake_code<T: LanguageInfo>(
    code: &[u8],
    path: &Path,
    pr: Option<Arc<PreprocResults>>,
) -> Option<Vec<u8>> {
    if let Some(pr) = pr {
        match T::lang() {
            // The C-family languages share the preprocessor
            // macro-replacement pass: `C` (#721), upstream `Cpp`, and the
            // `Mozcpp` Gecko dialect (#720) all need `#define` expansion.
            LANG::C | LANG::Cpp | LANG::Mozcpp => {
                let macros = visible_macros(path, &pr.files);
                c_macro::replace(code, &macros)
            }
            _ => None,
        }
    } else {
        None
    }
}

/// Whether the pinned Kotlin grammar needs a final `\n` to finish parsing `code`.
///
/// tree-sitter-kotlin-ng 1.1.0's external scanner has two loops in its `@`
/// arm (`src/scanner.c:317` and `:334-342`) that never check for the end of
/// input. The first stops at whitespace. The second stops at whitespace
/// outside parentheses and only at `\n` inside them. The scanner reaches the
/// arm only for an `@` that is the first character after whitespace holding a
/// `\n` or `\r` (`:110-176`). After the second loop it skips whitespace and,
/// unless a `/` follows, enters the arm again for a further `@` (`:343-349`).
/// A parse that runs either loop to the end of input never returns, and
/// `ParseCancel` cannot interrupt a scanner.
///
/// The rule works on the tail: the bytes after the last `\n` of `code`, or all
/// of `code` when it holds none. "Whitespace" is the six ASCII bytes C's
/// `iswspace` accepts: space and `\t` to `\r`.
///
/// 1. A tail with no `@` needs nothing.
/// 2. A tail with an `@` and any byte above ASCII needs a `\n`, because C
///    libraries differ on which non-ASCII characters `iswspace` accepts.
/// 3. Otherwise, every `@` that is the first byte other than whitespace at the
///    start of the tail, or after a `\r` in it, starts a run.
/// 4. A run simulates the second loop on bytes. It skips the `@`, sets
///    `saw_paren` at each `(` and clears it at each `)` it moves onto, and
///    exits at whitespace while `saw_paren` is clear. On exit it skips
///    whitespace, and if an `@` follows, runs the loop again from there.
/// 5. `code` needs a `\n` if and only if a run reaches the end of the tail.
///
/// The second loop runs to the end of input whenever the first does, so this
/// covers both. Strings and comments are not lexed, so an `@` inside one that
/// opens its line counts as well. A `\n` stops both loops; trailing whitespace
/// would not (`@A(x y `). [`Parser::new`] appends one; a caller that hands
/// Kotlin bytes to the grammar itself must do the same or skip the input.
/// With included ranges the scanner reads only the included bytes, one range
/// after another, so pass those bytes joined in order: an excluded byte
/// neither ends an annotation nor separates it from the start of its line.
/// Remove this once the pin moves to a release whose scanner stops at the end
/// of input there.
#[must_use]
pub fn kotlin_needs_final_newline(code: &[u8]) -> bool {
    let tail = code
        .iter()
        .rposition(|&byte| byte == b'\n')
        .map_or(code, |at| &code[at + 1..]);
    if !tail.contains(&b'@') {
        return false;
    }
    if !tail.is_ascii() {
        return true;
    }
    // A run that stopped has passed each line-leading `@` before its end either
    // in the state a run from there starts in, or inside parentheses. A run from
    // such an `@` then stops on its own or meets the passing run at the next `(`
    // or `)`, so it stops too. Skipping those keeps the check linear in the tail.
    let mut finished_at = 0;
    for at in line_leading_annotations(tail) {
        if at < finished_at {
            continue;
        }
        let Some(end) = annotation_run_end(tail, at) else {
            return true;
        };
        finished_at = end;
    }
    false
}

/// `iswspace` on an ASCII byte: space and `\t` to `\r`. Unlike
/// [`u8::is_ascii_whitespace`], this includes the vertical tab.
fn is_scanner_space(byte: u8) -> bool {
    matches!(byte, b'\t'..=b'\r' | b' ')
}

/// Offsets of each `@` in `tail` that is the first byte other than
/// whitespace at its start or after a `\r`.
fn line_leading_annotations(tail: &[u8]) -> impl Iterator<Item = usize> + '_ {
    let mut seeking = true;
    tail.iter().enumerate().filter_map(move |(at, &byte)| {
        let leading = seeking && byte == b'@';
        seeking = byte == b'\r' || (seeking && is_scanner_space(byte));
        leading.then_some(at)
    })
}

/// Simulate `scanner.c:334-349` from the `@` at `at`: where the run stops, or
/// `None` when a loop reaches the end of `tail` and the scanner never returns.
fn annotation_run_end(tail: &[u8], mut at: usize) -> Option<usize> {
    loop {
        let mut saw_paren = false;
        loop {
            let byte = *tail.get(at)?;
            if !saw_paren && is_scanner_space(byte) {
                break;
            }
            at += 1;
            match tail.get(at) {
                Some(b'(') => saw_paren = true,
                Some(b')') => saw_paren = false,
                _ => {}
            }
        }
        at += tail[at..]
            .iter()
            .take_while(|&&byte| is_scanner_space(byte))
            .count();
        if tail.get(at) != Some(&b'@') {
            return Some(at);
        }
    }
}

/// Append the `\n` [`kotlin_needs_final_newline`] asks for: the final newline
/// the CLI's `read_file_with_eol` gives every file.
fn end_kotlin_annotation_line<T: LanguageInfo>(code: &mut Vec<u8>) {
    if T::lang() == LANG::Kotlin && kotlin_needs_final_newline(code) {
        code.push(b'\n');
    }
}

impl<T: 'static + LanguageInfo + Alterator + Checker + Getter> ParserTrait for Parser<T> {
    type Checker = T;
    type Getter = T;

    fn new(code: Vec<u8>, path: &Path, pr: Option<Arc<PreprocResults>>) -> Self {
        let mut code = get_fake_code::<T>(&code, path, pr).unwrap_or(code);
        end_kotlin_annotation_line::<T>(&mut code);

        let tree = Tree::new::<T>(&code);

        Self {
            code,
            tree,
            phantom: PhantomData,
        }
    }

    #[inline]
    fn root(&self) -> Node<'_> {
        self.tree.get_root()
    }

    #[inline]
    fn code(&self) -> &[u8] {
        &self.code
    }

    fn filters(&self, requested: &[String]) -> Filter<'_> {
        // Borrowed by the `"call"`, `"function"` and `"string"` arms below, which
        // is why `Filter` carries a lifetime.
        let code = self.code();
        let mut res: Vec<Box<FilterFn<'_>>> = Vec::new();
        for f in requested {
            let f = f.as_str();
            match f {
                "all" => res.push(Box::new(|_: &Node, _| -> bool { true })),
                // `is_call_with_code`, not `is_call`: Perl parses a
                // call's name and an auto-quoted hash key as bareword
                // calls, and only the chain tells those from a call of
                // their own (#1580). `is_comment` / `is_error` take
                // `&Node` and nothing else, so no language *can* make
                // them text-dependent.
                "call" => res.push(Box::new(move |node: &Node, ancestors| {
                    T::is_call_with_code(node, code, ancestors)
                })),
                "comment" => res.push(Box::new(|node: &Node, _| T::is_comment(node))),
                "error" => res.push(Box::new(|node: &Node, _| T::is_error(node))),
                // `is_string_with_code`, not `is_string`: a Tcl-family
                // `braced_word` is a string literal in a value position
                // and a `proc` / `when` body everywhere else, and only
                // the bytes of the enclosing command's leading word
                // separate the two (#1381). This arm is the only caller
                // of either spelling in the workspace, so the byte-less
                // one now serves purely as the per-language kind table
                // that each override narrows.
                //
                // This is also the arm that makes the chain load-bearing
                // rather than merely cheaper. `braced_word` is *every*
                // Tcl block and list literal, so the candidate set is
                // dense, and the Tcl override asks about the enclosing
                // command — roughly ten ancestor lookups per candidate.
                // Off an unknown chain each is `Node::parent`'s
                // `O(depth)`, which took `bca find --type string` on 8 KB
                // of nested braces from 5 ms to 823 ms before the chain
                // was threaded here.
                "string" => res.push(Box::new(move |node: &Node, ancestors| {
                    T::is_string_with_code(node, code, ancestors)
                })),
                // The JS family's and Elixir's `is_func_with_code`
                // consult the chain to tell a named function from a
                // closure and a `def` `Call` from any other (#1088,
                // #1162). Both answer the same off an unknown chain —
                // only the cost differs, and `find` / `count` now supply
                // a real one.
                "function" => res.push(Box::new(move |node: &Node, ancestors| {
                    T::is_func_with_code(node, code, ancestors)
                })),
                _ => {
                    if let Ok(n) = f.parse::<u16>() {
                        // A numeric `-t`/`--type` value matches by raw
                        // tree-sitter `kind_id` rather than node-type name.
                        // This is an escape hatch for grammar inspection
                        // (matching a kind that has no stable name, or one
                        // the string path mis-resolves), but `kind_id` is an
                        // index into the grammar's symbol table and is *not*
                        // stable across grammar versions — the same number
                        // names different nodes after a bump, and `-t 0` is
                        // the end/ERROR sentinel. Documented as unstable in
                        // big-code-analysis-book/src/commands/nodes.md; the
                        // string (`kind()`) path below is the supported one.
                        res.push(Box::new(move |node: &Node, _| -> bool {
                            node.kind_id() == n
                        }));
                    } else {
                        // Exact match on `node.kind()` — the CLI documents
                        // `find <NODE>` / `count <NODE_TYPE>` as searching
                        // for a specific node type, not a substring (see
                        // big-code-analysis-book/src/commands/nodes.md and
                        // issue #293).
                        let f = f.to_owned();
                        res.push(Box::new(move |node: &Node, _| -> bool { node.kind() == f }));
                    }
                }
            }
        }
        if res.is_empty() {
            res.push(Box::new(|_: &Node, _| -> bool { true }));
        }

        Filter { filters: res }
    }
}

impl<T: 'static + LanguageInfo + Alterator + Checker + Getter> Parser<T> {
    /// Builds a [`Parser`] from a pre-parsed [`tree_sitter::Tree`]
    /// and the matching source bytes.
    ///
    /// Use this when the caller already drives `tree-sitter` for
    /// other purposes (e.g. an editor doing incremental reparsing)
    /// and wants the metric walker to reuse the parse instead of
    /// running its own. The standard byte-based entry point
    /// remains [`ParserTrait::new`].
    ///
    /// The supplied `tree` must have been produced from `code` with
    /// the tree-sitter language matching `T` — typically obtained
    /// via [`crate::LANG::tree_sitter_language`]. A mismatch is
    /// not `unsafe`, but metric values will be nonsensical because
    /// the tree's `kind_id` values will not correspond to the per-
    /// language enum the metric `compute` functions match on.
    /// Documentation consumers additionally require a complete parse; adoption
    /// records caller-supplied provenance rather than verifying completeness.
    #[must_use]
    pub fn from_tree(tree: tree_sitter::Tree, code: Vec<u8>) -> Self {
        Self {
            code,
            tree: Tree::from_ts_tree(tree),
            phantom: PhantomData,
        }
    }

    /// Borrow the underlying [`tree_sitter::Tree`] for callers that
    /// want to drive their own traversal alongside the metric walker.
    ///
    /// `Parser` is `pub` in this crate but carries no stability
    /// promise (see the crate root); the stable spelling of this
    /// accessor is `big_code_analysis::Ast::as_tree_sitter`.
    #[must_use]
    pub fn ts_tree(&self) -> &tree_sitter::Tree {
        self.tree.as_ts_tree()
    }

    /// The outcome retained when this tree was parsed or adopted.
    /// An active cancellation flag does not change an earlier outcome.
    #[must_use]
    pub fn parse_completion(&self) -> ParseCompletion {
        self.tree.completion()
    }

    /// Collect a borrowed immutable documentation index from this parse.
    /// Adopted trees retain the matching-source and complete-parse preconditions.
    ///
    /// # Errors
    /// Rejects retained parse cancellation and every raw collection failure.
    pub fn documentation(
        &self,
        context: &DocumentationContext,
        options: &DocumentationOptions,
    ) -> Result<DocumentationIndex<'_>, CollectionError> {
        if self.parse_completion() == ParseCompletion::Cancelled {
            return Err(CollectionError::Cancelled);
        }
        crate::documentation::collect(T::lang(), self.ts_tree(), &self.code, context, options)
    }
}

#[cfg(test)]
mod tests {
    use crate::count::count;
    use crate::langs::PythonParser;
    use crate::traits::ParserTrait;
    use std::path::PathBuf;

    #[cfg(any(feature = "c", feature = "cpp", feature = "mozcpp", feature = "python"))]
    fn parse_python(source: &str) -> PythonParser {
        PythonParser::new(source.as_bytes().to_vec(), &PathBuf::from("t.py"), None)
    }

    #[cfg(any(feature = "c", feature = "cpp", feature = "mozcpp", feature = "python"))]
    fn count_kind(source: &str, filter: &str) -> usize {
        count(&parse_python(source), &[filter.to_string()]).0
    }

    /// Each source and whether `kotlin_needs_final_newline` pads it, worked
    /// by hand from `scanner.c:110-176` and `:315-351`: `true` where the
    /// `@` loop, run from an `@` that opens a line, reaches the end of input.
    const KOTLIN_FINAL_NEWLINE_ROWS: [(&str, bool); 28] = [
        ("class C", false),
        ("class C\n@Ann\n", false),
        ("@file:JvmName(\"A\")\nclass C", false),
        // The annotation-name loop, which stops only at whitespace.
        ("class C\n@Ann", true),
        ("class C\n  @Ann", true),
        ("class C\r@Ann", true),
        ("class C\n\x0b@Ann", true),
        ("class C\n\x0c@Ann", true),
        ("class C\r\n@Ann", true),
        // The getter/setter loop, which after `(` stops only at `\n`.
        ("class C\n@A(x y", true),
        ("class C\n@A(x)", true),
        ("class C\n@A(x\r", true),
        // After whitespace, a further `@` enters the loop again.
        ("class C\n@A @B", true),
        ("class C\n@A\t@B", true),
        ("val p = 1\n@A(x y", true),
        ("@Ann", true),
        ("class C\n@Ann ", false),
        ("class C\n@Ann\t", false),
        ("class C\n@Ann\r", false),
        ("class C\n@A(x) ", false),
        ("class C\n@A @B ", false),
        ("class C\n@A x@B", false),
        // An `@` that does not open its line never reaches the loop.
        ("fun f() = 1 // @see g", false),
        ("val e = \"a@b\"", false),
        ("class C\n/*x*/@Ann", false),
        // Non-ASCII beside an `@` pads: `iswspace` differs between C libraries.
        ("class C\n@Ann\u{a0}", true),
        ("class C\n\"é\" @Ann ", true),
        // A valid string literal whose `@` opens no annotation pads too.
        ("val s = \"é@x\"", true),
    ];

    #[test]
    fn kotlin_final_newline_rule_decides_each_table_row() {
        for (source, padded) in KOTLIN_FINAL_NEWLINE_ROWS {
            assert_eq!(
                super::kotlin_needs_final_newline(source.as_bytes()),
                padded,
                "{source:?}"
            );
        }
    }

    /// A label, a source, the byte ranges of it a parse includes (none: all
    /// of it), and whether `kotlin_needs_final_newline` pads it.
    type KotlinEdgeRow = (&'static str, &'static [u8], &'static [(usize, usize)], bool);

    /// Inputs at the edges of the rule: a byte-order mark, a NUL, a block
    /// comment that holds a `\n`, and a parse with included ranges, whose
    /// decision is taken on the included bytes joined in order. The
    /// process-isolated child parses each one as the rule decides.
    const KOTLIN_FINAL_NEWLINE_EDGE_ROWS: [KotlinEdgeRow; 13] = [
        // A mark in the tail pads without simulation (rule 2); one on an
        // earlier row is not read, and the tail is simulated.
        ("mark, then an annotation", b"\xef\xbb\xbf@Ann", &[], true),
        (
            "mark, then an annotation line",
            b"\xef\xbb\xbfclass C\n@Ann",
            &[],
            true,
        ),
        (
            "mark opening the annotation line",
            b"class C\n\xef\xbb\xbf@Ann",
            &[],
            true,
        ),
        // A NUL is not whitespace: it neither ends an annotation nor lets
        // an `@` after it lead its line.
        ("NUL inside the name", b"class C\n@A\x00nn", &[], true),
        ("NUL ending the name", b"class C\n@Ann\x00", &[], true),
        ("NUL inside parentheses", b"class C\n@A(x\x00y", &[], true),
        (
            "NUL before the annotation",
            b"class C\n\x00@Ann",
            &[],
            false,
        ),
        // The rule reads from the last `\n`, here inside the comment.
        (
            "after a comment's last row",
            b"class C\n/* a\n*/ @Ann",
            &[],
            false,
        ),
        (
            "getter after a comment's last row",
            b"class C\n/* a\n*/ @A(x y",
            &[],
            false,
        ),
        (
            "on the row after a comment",
            b"class C\n/* a\n*/\n@Ann",
            &[],
            true,
        ),
        // Included bytes that end in an annotation the scanner cannot finish:
        // the ranges stop before the `\n` that follows it, an excluded byte
        // stands between the annotation and the start of its line, or one
        // stands inside the name.
        (
            "ranges end in the annotation",
            b"class C\n@Ann\nfun f() {}",
            &[(0, 12)],
            true,
        ),
        (
            "excluded byte before the annotation",
            b"class C\nX@Ann",
            &[(0, 8), (9, 13)],
            true,
        ),
        (
            "excluded byte inside the name",
            b"class C\n@An n",
            &[(0, 11), (12, 13)],
            true,
        ),
    ];

    /// The bytes `start..end` of `source` as an included range, with the
    /// row and column of each end.
    #[cfg(all(feature = "c", feature = "cpp", feature = "kotlin", feature = "mozcpp"))]
    fn included_range(source: &[u8], (start, end): (usize, usize)) -> tree_sitter::Range {
        let point = |at: usize| {
            let mut point = tree_sitter::Point::new(0, 0);
            for &byte in &source[..at] {
                if byte == b'\n' {
                    point.row += 1;
                    point.column = 0;
                } else {
                    point.column += 1;
                }
            }
            point
        };
        tree_sitter::Range {
            start_byte: start,
            end_byte: end,
            start_point: point(start),
            end_point: point(end),
        }
    }

    /// The bytes a parse of `source` reads: those of `included` in order, or
    /// all of `source` when no range is given.
    fn included_bytes(source: &[u8], included: &[(usize, usize)]) -> Vec<u8> {
        if included.is_empty() {
            return source.to_vec();
        }
        included
            .iter()
            .flat_map(|&(start, end)| &source[start..end])
            .copied()
            .collect()
    }

    #[test]
    fn kotlin_final_newline_rule_decides_each_edge_row() {
        for (label, source, included, padded) in KOTLIN_FINAL_NEWLINE_EDGE_ROWS {
            assert_eq!(
                super::kotlin_needs_final_newline(&included_bytes(source, included)),
                padded,
                "{label}: {}",
                source.escape_ascii()
            );
        }
        // Read whole, the buffer of the excluded-byte row has no `@` that
        // leads its line: the decision needs the joined included bytes.
        assert!(!super::kotlin_needs_final_newline(b"class C\nX@Ann"));
    }

    /// `kotlin_needs_final_newline` skips the line-leading `@`s a stopped run
    /// has passed. expected: the same answer as a run from every one of them,
    /// on every tail of up to eight bytes over the bytes the loop treats
    /// differently.
    #[test]
    fn kotlin_final_newline_rule_runs_from_every_line_leading_annotation() {
        const ALPHABET: [u8; 6] = *b"@A() \r";
        let by_definition = |tail: &[u8]| {
            tail.iter().enumerate().any(|(at, &byte)| {
                // The bytes between the last `\r` before `at` and `at`.
                let line = tail[..at].rsplit(|&b| b == b'\r').next();
                byte == b'@'
                    && line.is_some_and(|line| line.iter().all(|&b| super::is_scanner_space(b)))
                    && super::annotation_run_end(tail, at).is_none()
            })
        };
        let mut tails = 0;
        for len in 0..=8 {
            for index in 0..ALPHABET.len().pow(len) {
                let mut rest = index;
                let tail: Vec<u8> = (0..len)
                    .map(|_| {
                        let byte = ALPHABET[rest % ALPHABET.len()];
                        rest /= ALPHABET.len();
                        byte
                    })
                    .collect();
                assert_eq!(
                    super::kotlin_needs_final_newline(&tail),
                    by_definition(&tail),
                    "{:?}",
                    tail.escape_ascii().to_string()
                );
                tails += 1;
            }
        }
        // expected: 6^0 + 6^1 + ... + 6^8 = (6^9 - 1) / 5 tails.
        assert_eq!(tails, 2_015_539);
    }

    /// Set by the parent half of the Kotlin scanner sweep for its child.
    #[cfg(all(feature = "c", feature = "cpp", feature = "kotlin", feature = "mozcpp"))]
    const KOTLIN_SWEEP_CHILD: &str = "BCA_KOTLIN_SCANNER_SWEEP_CHILD";
    /// What the child prints once every input has been parsed.
    // test-lang-gates: hand-written(kotlin) — the parent starts the Kotlin
    //     child by name
    #[cfg(all(feature = "c", feature = "cpp", feature = "kotlin", feature = "mozcpp"))]
    const KOTLIN_SWEEP_SENTINEL: &str = "kotlin-scanner-sweep: every input finished parsing";

    /// No input `kotlin_needs_final_newline` leaves unpadded spins the pinned
    /// scanner forever. A hung parse cannot be stopped inside the process, so
    /// the parse runs in a child process: this test binary again, filtered to
    /// the `#[ignore]`d child below. The child names each input on its own
    /// line before parsing it; the parent kills it and fails, naming the last
    /// line, when no line arrives within `NEXT_LINE` or the sweep overruns
    /// `WHOLE_SWEEP`. The parent asserts the exit status, the sentinel and
    /// libtest's own `1 passed`, so a misspelled child name cannot pass.
    // test-lang-gates: hand-written(kotlin) — the parent starts the Kotlin
    //     child by name
    #[cfg(all(feature = "c", feature = "cpp", feature = "kotlin", feature = "mozcpp"))]
    #[test]
    fn kotlin_source_ending_in_an_annotation_line_left_unpadded_finishes_parsing() {
        use std::io::{BufRead, Read};
        use std::process::{Command, Stdio};
        use std::sync::mpsc::RecvTimeoutError;
        use std::time::{Duration, Instant};
        // How long the child may take over one parse of a few bytes.
        const NEXT_LINE: Duration = Duration::from_secs(10);
        // How long the child may take over the whole sweep.
        const WHOLE_SWEEP: Duration = Duration::from_secs(300);
        // `module_path!()` carries the crate name; libtest's names do not.
        let child_name = format!(
            "{}::kotlin_source_ending_in_an_annotation_line_sweep_child",
            module_path!()
                .strip_prefix(concat!(env!("CARGO_CRATE_NAME"), "::"))
                .expect("the test module is nested under the crate root")
        );
        let mut child = Command::new(std::env::current_exe().expect("test binary"))
            .args([
                "--exact",
                &child_name,
                "--include-ignored",
                "--nocapture",
                "--format",
                "pretty",
            ])
            .env(KOTLIN_SWEEP_CHILD, "1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn the child half");
        let stdout = child.stdout.take().expect("piped stdout");
        let mut stderr = child.stderr.take().expect("piped stderr");
        let (sender, lines) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut reader = std::io::BufReader::new(stdout);
            let mut line = Vec::new();
            while reader
                .read_until(b'\n', &mut line)
                .is_ok_and(|read| read > 0)
            {
                let text = String::from_utf8_lossy(&line).trim_end().to_owned();
                if sender.send(text).is_err() {
                    return;
                }
                line.clear();
            }
        });
        let errors = std::thread::spawn(move || {
            let mut text = String::new();
            let _ = stderr.read_to_string(&mut text);
            text
        });
        let deadline = Instant::now() + WHOLE_SWEEP;
        let (mut last, mut sentinel, mut one_passed) = (String::new(), false, false);
        loop {
            let wait = NEXT_LINE.min(deadline.saturating_duration_since(Instant::now()));
            match lines.recv_timeout(wait) {
                Ok(line) => {
                    sentinel |= line.contains(KOTLIN_SWEEP_SENTINEL);
                    one_passed |= line.contains("test result: ok. 1 passed");
                    last = line;
                }
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    let limit = if Instant::now() >= deadline {
                        format!("did not finish within {WHOLE_SWEEP:?}")
                    } else {
                        format!("printed nothing for {NEXT_LINE:?}")
                    };
                    panic!("the child {limit} and was killed; last line: {last:?}");
                }
            }
        }
        let status = child.wait().expect("wait for the child");
        let errors = errors.join().expect("the stderr reader returns");
        assert!(
            status.success(),
            "the child half must pass; last line: {last:?}; stderr:\n{errors}"
        );
        assert!(
            sentinel,
            "the child must reach its sentinel; last line: {last:?}"
        );
        assert!(
            one_passed,
            "exactly one test must run in the child, or the filter missed it; last line: {last:?}"
        );
    }

    /// The child half of
    /// `kotlin_source_ending_in_an_annotation_line_left_unpadded_finishes_parsing`;
    /// see there. Parses with a raw `tree_sitter::Parser`, because
    /// `KotlinParser::new` would pad the input itself.
    #[cfg(all(feature = "c", feature = "cpp", feature = "kotlin", feature = "mozcpp"))]
    #[test]
    #[ignore = "child half of \
                kotlin_source_ending_in_an_annotation_line_left_unpadded_finishes_parsing; \
                run by its parent"]
    fn kotlin_source_ending_in_an_annotation_line_sweep_child() {
        use std::io::Write;
        const ALPHABET: [u8; 8] = *b"@A() \r\t/";
        const PREFIXES: [&[u8]; 3] = [b"class C\n", b"val p = 1\n", b"class C {\n  val p = 1\n"];
        assert!(
            std::env::var_os(KOTLIN_SWEEP_CHILD).is_some(),
            "this is the child half of \
             `kotlin_source_ending_in_an_annotation_line_left_unpadded_finishes_parsing`; \
             run that test instead of including ignored tests here"
        );
        let mut parser = tree_sitter::Parser::new();
        parser
            .set_language(
                &crate::LANG::Kotlin
                    .tree_sitter_language()
                    .expect("kotlin feature enabled"),
            )
            .expect("the Kotlin grammar loads");
        let mut out = std::io::stdout().lock();
        let (mut unpadded, mut padded) = (0, 0);
        for prefix in PREFIXES {
            for len in 0..=5 {
                for index in 0..ALPHABET.len().pow(len) {
                    let mut input = prefix.to_vec();
                    let mut rest = index;
                    for _ in 0..len {
                        input.push(ALPHABET[rest % ALPHABET.len()]);
                        rest /= ALPHABET.len();
                    }
                    let pad = super::kotlin_needs_final_newline(&input);
                    let label = if pad { "padded" } else { "unpadded" };
                    writeln!(out, "{label}: {}", input.escape_ascii()).expect("write stdout");
                    out.flush().expect("flush stdout");
                    if pad {
                        input.push(b'\n');
                        padded += 1;
                    } else {
                        unpadded += 1;
                    }
                    assert!(
                        parser.parse(&input, None).is_some(),
                        "{label}: {}",
                        input.escape_ascii()
                    );
                }
            }
        }
        // expected: 3 prefixes, each with 8^0 + 8^1 + ... + 8^5 = 37_449 tails.
        assert_eq!(unpadded + padded, 3 * 37_449);
        assert!(
            unpadded > 0 && padded > 0,
            "{unpadded} unpadded, {padded} padded"
        );
        // Each edge row as the rule decides it: a padded row gains a `\n`,
        // and a row parsed with included ranges a range over that `\n`, so
        // the scanner reads it after the included bytes.
        for (label, source, included, _) in KOTLIN_FINAL_NEWLINE_EDGE_ROWS {
            let mut input = source.to_vec();
            let mut ranges = Vec::new();
            for &range in included {
                ranges.push(included_range(&input, range));
            }
            let pad = super::kotlin_needs_final_newline(&included_bytes(source, included));
            let decision = if pad { "padded" } else { "unpadded" };
            writeln!(out, "{decision} edge row: {label}").expect("write stdout");
            out.flush().expect("flush stdout");
            if pad {
                input.push(b'\n');
                if !included.is_empty() {
                    ranges.push(included_range(&input, (source.len(), input.len())));
                }
            }
            parser
                .set_included_ranges(&ranges)
                .expect("ordered, disjoint ranges");
            assert!(parser.parse(&input, None).is_some(), "{label}");
        }
        writeln!(out, "{KOTLIN_SWEEP_SENTINEL}").expect("write stdout");
        out.flush().expect("flush stdout");
    }

    /// Every table row is padded exactly when the rule says, so both scanner
    /// loops see a `\n` and stop; other input is parsed as given. Each parse
    /// runs on its own thread, so a regression fails here instead of
    /// hanging the suite.
    #[cfg(all(feature = "c", feature = "cpp", feature = "kotlin", feature = "mozcpp"))]
    #[test]
    fn kotlin_source_ending_in_an_annotation_line_is_parsed_with_a_final_newline() {
        use crate::langs::KotlinParser;
        // How long a parse of a few bytes may take before it counts as hung.
        const HUNG_AFTER: std::time::Duration = std::time::Duration::from_secs(10);
        for (source, padded) in KOTLIN_FINAL_NEWLINE_ROWS {
            let (sender, receiver) = std::sync::mpsc::channel();
            let input = source.as_bytes().to_vec();
            std::thread::spawn(move || {
                let parser = KotlinParser::new(input, &PathBuf::from("t.kt"), None);
                let _ = sender.send((parser.code().to_vec(), parser.root().end_byte()));
            });
            let (code, root_end) = receiver
                .recv_timeout(HUNG_AFTER)
                .unwrap_or_else(|_| panic!("{source:?}: the parse did not return"));
            let mut expected = source.as_bytes().to_vec();
            if padded {
                expected.push(b'\n');
            }
            assert_eq!(code, expected, "{source:?}");
            assert!(
                root_end <= code.len(),
                "{source:?}: the tree outruns the source"
            );
        }
    }

    // Regression for #293: a named filter that is not a hardcoded
    // keyword (`all`/`call`/`comment`/`error`/`string`/`function`) and
    // not a numeric `kind_id` must match `node.kind()` exactly, not via
    // substring containment.

    #[cfg(all(feature = "c", feature = "cpp", feature = "mozcpp", feature = "python"))]
    #[test]
    fn get_filters_exact_match_hits_named_kind() {
        // Python's `if`/`elif`/`else` clauses each appear as their own
        // `if_statement` / `elif_clause` / `else_clause` nodes. Filter
        // `if_statement` should match exactly one node here.
        let src = "if x:\n    pass\nelif y:\n    pass\nelse:\n    pass\n";
        assert_eq!(count_kind(src, "if_statement"), 1);
    }

    #[cfg(all(feature = "c", feature = "cpp", feature = "mozcpp", feature = "python"))]
    #[test]
    fn get_filters_no_substring_match() {
        // Filter `expression` must not match `expression_statement`,
        // `binary_expression`, etc. Under the old substring behaviour
        // every expression-bearing node would count; under exact-match
        // there is no node literally named `expression` in this source.
        let src = "x = 1 + 2\ny = foo(3)\n";
        assert_eq!(
            count_kind(src, "expression"),
            0,
            "exact match must not collapse all *_expression kinds"
        );
        // Sanity: `assignment` is a real node kind in tree-sitter-python
        // and matches exactly twice (one per statement).
        assert_eq!(count_kind(src, "assignment"), 2);
    }

    #[cfg(all(feature = "c", feature = "cpp", feature = "mozcpp", feature = "python"))]
    #[test]
    fn get_filters_unknown_kind_returns_empty() {
        // A filter that names no real node kind matches nothing — the
        // previous substring behaviour would still return 0 here, but
        // pinning it guards against a future regression that re-enables
        // fuzzy matching.
        let src = "x = 1\n";
        assert_eq!(count_kind(src, "definitely_not_a_python_kind"), 0);
    }

    #[cfg(all(feature = "c", feature = "cpp", feature = "mozcpp", feature = "python"))]
    #[test]
    fn get_filters_empty_request_matches_every_node() {
        // Requesting nothing means "match everything": `filters` falls
        // back to a match-all predicate when no arm pushed one, because
        // a `Filter` holding no predicates would make `Filter::any`
        // return `false` for every node and `bca find` / `bca count`
        // silently report zero on a bare invocation.
        //
        // Asserting against `"all"` rather than a hand-counted total is
        // what makes this able to fail: the two paths push the identical
        // closure, so dropping the fallback sends the empty request to 0
        // while `"all"` stays put. A `> 0` assertion could not tell the
        // two apart from a source that simply had nodes.
        let src = "if x:\n    pass\nelse:\n    y = foo(1 + 2)\n";
        let parser = parse_python(src);
        let everything = count(&parser, &["all".to_string()]).0;
        let unfiltered = count(&parser, &[]).0;

        assert!(
            everything > 1,
            "fixture must hold several nodes or this asserts nothing; got {everything}"
        );
        assert_eq!(
            unfiltered, everything,
            "an empty filter request must match what `all` matches"
        );
    }
}
