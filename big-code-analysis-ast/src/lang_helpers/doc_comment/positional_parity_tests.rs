//! Parity of the backward scan that decides the released Go, Ruby and Lua
//! DLOC leading-run coverage. `collect_positional_prefix` replaced the
//! function `run_first_member` (at `91087f52`); in the legacy view its
//! `first_eligible` must give the old function's answer for every comment.

#[cfg(any(feature = "go", feature = "ruby", feature = "lua"))]
use super::*;
#[cfg(any(feature = "go", feature = "ruby", feature = "lua"))]
use crate::{AnyParser, LANG, Search};

/// `run_first_member` as it was at `91087f52`, with `run_continues_to`'s
/// helpers unchanged: the first member of the run `comment` ends, `None`
/// when code precedes `comment` on its own row.
#[cfg(any(feature = "go", feature = "ruby", feature = "lua"))]
fn run_first_member<'a, T: Checker>(
    comment: &Node<'a>,
    code: &[u8],
    ancestors: Ancestors<'a, '_>,
) -> Option<Node<'a>> {
    // `row_first` is the earliest comment found on the row being scanned;
    // `first` is the first member of the earliest row known to be clean.
    // Each step moves `row_first` to the sibling just before it, so one
    // iterator walks the whole run.
    let mut before = ancestors.siblings_before(comment);
    let mut first = None;
    let mut row_first = *comment;
    loop {
        match before.next() {
            // Another token on this row: a comment extends the row, and
            // code before it makes every comment on the row a trailing one.
            Some(prev) if prev.end_row() >= row_first.start_row() => {
                if !T::is_comment(&prev) {
                    return first;
                }
                row_first = prev;
            }
            // A comment ending on the row above: this row is clean, and
            // the run continues upward unless that comment ends a run.
            Some(prev)
                if T::is_comment(&prev)
                    && prev.end_row().saturating_add(1) == row_first.start_row()
                    && !T::ends_doc_run(&prev, code) =>
            {
                first = Some(row_first);
                row_first = prev;
            }
            _ => return Some(row_first),
        }
    }
}

/// Compares both answers at every comment of `source`: the scan's own
/// answer in the legacy view, and, at a run's last member, the answer
/// `positional_run` hands the legacy coverage. Returns how many comments
/// it compared.
#[cfg(any(feature = "go", feature = "ruby", feature = "lua"))]
fn compare<T: Checker>(lang: LANG, name: &str, source: &[u8]) -> usize {
    let parser = AnyParser::parse(lang, source.to_vec(), None, None).unwrap();
    assert!(!parser.root_node().has_error(), "{name}");
    let range = |node: Option<Node<'_>>| node.map(|n| n.as_tree_sitter().byte_range());
    let mut compared = 0;
    parser.root_node().act_on_node(&mut |node, ancestors| {
        if !T::is_comment(node) {
            return;
        }
        let old = range(run_first_member::<T>(node, source, ancestors));
        let scanned = infallible(collect_positional_prefix::<PublicRules<T>, _>(
            node,
            source,
            ancestors,
            CandidateView::Legacy,
            &NoBudget,
        ));
        let at = node.as_tree_sitter().byte_range();
        assert_eq!(range(scanned.first_eligible), old, "{name}: comment {at:?}");
        if let Some(run) = positional_run::<T>(node, source, ancestors) {
            assert_eq!(range(run.first_eligible), old, "{name}: last member {at:?}");
        }
        compared += 1;
    });
    compared
}

/// The checked-in fixtures of one extension.
#[cfg(any(feature = "go", feature = "ruby", feature = "lua"))]
fn fixtures(extension: &str) -> Vec<(String, Vec<u8>)> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tests/fixtures/documentation/sources");
    let mut found: Vec<_> = std::fs::read_dir(&root)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().and_then(|e| e.to_str()) == Some(extension))
        .map(|path| {
            let name = path.file_name().unwrap().to_str().unwrap().to_owned();
            let source = std::fs::read(&path).unwrap();
            (name, source)
        })
        .collect();
    found.sort();
    assert!(!found.is_empty(), "no .{extension} fixture");
    found
}

/// Runs the comparison over the fixtures and the inline sources, and asserts
/// that every source and the language as a whole compared some comment.
#[cfg(any(feature = "go", feature = "ruby", feature = "lua"))]
fn check<T: Checker>(lang: LANG, extension: &str, inline: &[(&str, &[u8])]) {
    let mut total = 0;
    let named = fixtures(extension)
        .into_iter()
        .chain(inline.iter().map(|(n, s)| ((*n).to_owned(), s.to_vec())));
    for (name, source) in named {
        let compared = compare::<T>(lang, &name, &source);
        assert!(compared > 0, "{name}: no comment compared");
        total += compared;
    }
    assert!(total > 0);
}

#[cfg(feature = "go")]
#[test]
fn documentation_go_positional_prefix_matches_the_old_backward_scan() {
    // The `loc/go-comment-run` probe's shape (`go_comment_run(8)`), and the
    // transitions of the scan: same-row comments, a trailing comment, a
    // trailing comment above a run, a blank row, a block comment between
    // runs, and code on the row above.
    let probe = format!("package p\n\n{}func f() {{}}\n", "// d\n".repeat(8));
    check::<crate::GoCode>(
        LANG::Go,
        "go",
        &[
            ("loc/go-comment-run", probe.as_bytes()),
            (
                "rows",
                b"package p\n/* a */ /* b */\n// c\nvar x = 1 // t\n// d\n\n// e\n/* f\n*/\n// g\nfunc F() {}\nvar y = 2\n// h\nfunc G() {}\n",
            ),
            (
                "trailing-above-run",
                b"package p\nvar x = 1 /* t */ // u\n// a\n// b\nfunc F() {}\n",
            ),
        ],
    );
}

#[cfg(feature = "ruby")]
#[test]
fn documentation_ruby_positional_prefix_matches_the_old_backward_scan() {
    // The `loc/ruby-nested-doc-constants` probe's shape
    // (`ruby_nested_doc_constants(4)`): a comment directly under code at
    // every level. Ruby has no `ends_doc_run`, so the transitions are the
    // same-row, trailing, blank-row and code-above cases.
    let probe = format!(
        "{}{}",
        "if true\nx = 0\n# Doc.\nMAX = 1\n".repeat(4),
        "end\n".repeat(4)
    );
    check::<crate::RubyCode>(
        LANG::Ruby,
        "rb",
        &[
            ("loc/ruby-nested-doc-constants", probe.as_bytes()),
            (
                "rows",
                b"# frozen_string_literal: true\n# a\nx = 1 # t\n# b\n\n# c\n=begin\nd\n=end\n# e\ndef f; end\ny = 2\n# g\ndef g; end\n",
            ),
            ("trailing-above-run", b"x = 1 # t\n# a\n# b\ndef f; end\n"),
        ],
    );
}

#[cfg(feature = "lua")]
#[test]
fn documentation_lua_positional_prefix_matches_the_old_backward_scan() {
    // The `loc/lua-tagless-blocks` probe's shape (`lua_tagless_blocks(4)`),
    // and the transitions of the scan, including a long comment, which ends
    // its run (`ends_doc_run`), directly above and below line comments.
    let probe = format!(
        "--- M.\n\nlocal M = {{}}\n{}",
        "print(0)\n--- Note.\n\nprint(1)\n--- F.\nfunction f() end\n".repeat(4)
    );
    check::<crate::LuaCode>(
        LANG::Lua,
        "lua",
        &[
            ("loc/lua-tagless-blocks", probe.as_bytes()),
            (
                "rows",
                b"--[[ a ]] -- b\n-- c\nx = 1 -- t\n-- d\n\n-- e\n--[[ f\n]]\n-- g\n--[==[ h ]==]\nfunction f() end\ny = 2\n--- i\nfunction g() end\n",
            ),
            ("trailing-above-run", b"x = 1 -- t\n-- a\n-- b\nfunction f() end\n"),
        ],
    );
}
