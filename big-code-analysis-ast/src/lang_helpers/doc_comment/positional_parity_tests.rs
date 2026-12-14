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

/// Compares both answers at every comment of `source`, whose tree must
/// hold exactly the `recovery` nodes: the scan's own answer in the legacy
/// view, and, at a run's last member, the answer `positional_run` hands
/// the legacy coverage. Returns how many comments it compared.
#[cfg(any(feature = "go", feature = "ruby", feature = "lua"))]
fn compare<T: Checker>(lang: LANG, name: &str, source: &[u8], recovery: &Recovery) -> usize {
    let parser = AnyParser::parse(lang, source.to_vec(), None, None).unwrap();
    assert_eq!(&recovery_nodes(&parser.root_node()), recovery, "{name}");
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

/// The `ERROR` and missing nodes of a tree. A clean tree has none.
#[cfg(any(feature = "go", feature = "ruby", feature = "lua"))]
#[derive(Debug, Default, PartialEq, Eq)]
struct Recovery {
    errors: usize,
    missing: usize,
}

#[cfg(any(feature = "go", feature = "ruby", feature = "lua"))]
fn recovery_nodes(root: &Node<'_>) -> Recovery {
    let mut found = Recovery::default();
    root.act_on_node(&mut |node, _| {
        found.errors += usize::from(node.is_error());
        found.missing += usize::from(node.is_missing());
    });
    found
}

/// Runs the comparison over recovered trees: each fixture with the
/// recovery nodes its tree holds and the number of comments compared, so
/// a grammar that came to parse one cleanly, or to take a comment into an
/// `ERROR`'s token run, fails here rather than comparing something else.
#[cfg(any(feature = "go", feature = "ruby", feature = "lua"))]
fn check_recovered<T: Checker>(lang: LANG, fixtures: &[(&str, &[u8], Recovery, usize)]) {
    for (name, source, recovery, comments) in fixtures {
        assert_eq!(
            compare::<T>(lang, name, source, recovery),
            *comments,
            "{name}"
        );
    }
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
        let compared = compare::<T>(lang, &name, &source, &Recovery::default());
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

/// Recovered Go trees: missing tokens before a run, an `ERROR` on a
/// trailing comment's row, comments inside a struct whose `ERROR`s follow
/// them, and a trailing comment inside an unterminated literal above a run.
#[cfg(feature = "go")]
#[test]
fn documentation_go_positional_prefix_matches_the_old_backward_scan_on_recovered_trees() {
    let errors = |errors| Recovery { errors, missing: 0 };
    check_recovered::<crate::GoCode>(
        LANG::Go,
        &[
            // expected: the missing identifier after `x :=` and `)` of `G(`.
            (
                "missing",
                b"package p\n\n// a\n// b\nfunc F() {\n\tx := \n}\n// c\nfunc G( {}\n",
                Recovery {
                    errors: 0,
                    missing: 2,
                },
                3,
            ),
            // expected: the `@` and the `ERROR` wrapping it, before `// b`.
            (
                "error-on-the-row",
                b"package p\n// a\n@ // b\n// c\nfunc F() {}\n",
                errors(2),
                3,
            ),
            // expected: `func` and `() {` recovered inside the struct.
            (
                "error-after-the-run",
                b"package p\n// a\n// b\ntype S struct {\n\tX int\n// c\n// d\nfunc F() {}\n",
                errors(2),
                4,
            ),
            // expected: `func F` and `{` recovered inside the literal.
            (
                "trailing-in-an-unterminated-literal",
                b"package p\nvar x = []int{1, 2 // c\n// d\n// e\nfunc F() {}\n",
                errors(2),
                3,
            ),
        ],
    );
}

/// Recovered Ruby trees: comments whose parent is the root `ERROR`, an
/// `ERROR` on a trailing comment's row and on the row above a run, a
/// missing token after a trailing comment, and a trailing comment inside
/// an unterminated array above a run.
#[cfg(feature = "ruby")]
#[test]
fn documentation_ruby_positional_prefix_matches_the_old_backward_scan_on_recovered_trees() {
    let errors = |errors| Recovery { errors, missing: 0 };
    check_recovered::<crate::RubyCode>(
        LANG::Ruby,
        &[
            // expected: the root `ERROR`, the `1` of `x = 1` and the missing
            // `)` before `# d`.
            (
                "comments-in-the-root-error",
                b"# a\n# b\ndef f(\n  x = 1\n# c\nend\n# d\nclass C\n  # e\n  def g; end\n",
                Recovery {
                    errors: 2,
                    missing: 1,
                },
                5,
            ),
            // expected: the stray `)`.
            (
                "error-on-the-row",
                b"# a\n) # b\n# c\ndef f; end\n",
                errors(1),
                3,
            ),
            // expected: the missing `)` after `b`.
            (
                "missing-after-a-trailing-comment",
                b"def f(a, # c\n  # d\n  b\nend\n",
                Recovery {
                    errors: 0,
                    missing: 1,
                },
                2,
            ),
            // expected: the `2` before the trailing `# c` and the missing `]`.
            (
                "trailing-in-an-unterminated-array",
                b"x = [1, 2 # c\n# d\n# e\ndef f; end\n",
                Recovery {
                    errors: 1,
                    missing: 1,
                },
                3,
            ),
            // expected: the `2` of the unclosed call and its missing `)`.
            (
                "error-above-the-run",
                b"f(1, 2\n# c\n# d\ndef g; end\n",
                Recovery {
                    errors: 1,
                    missing: 1,
                },
                2,
            ),
        ],
    );
}

/// Recovered Lua trees: a missing `)` before a run, an `ERROR` on a
/// trailing comment's row, comments inside an unterminated table, and an
/// unterminated `if` above a run.
#[cfg(feature = "lua")]
#[test]
fn documentation_lua_positional_prefix_matches_the_old_backward_scan_on_recovered_trees() {
    let errors = |errors| Recovery { errors, missing: 0 };
    check_recovered::<crate::LuaCode>(
        LANG::Lua,
        &[
            // expected: the missing `)` of `function f(`.
            (
                "missing",
                b"-- a\n-- b\nfunction f(\n  local x = 1\nend\n-- c\nx = 1 -- t\n-- d\nfunction g() end\n",
                Recovery { errors: 0, missing: 1 },
                5,
            ),
            // expected: the stray `)`.
            ("error-on-the-row", b"-- a\n) -- b\n-- c\nfunction f() end\n", errors(1), 3),
            // expected: the table's `ERROR`, the trailing `end` and the
            // missing `}` before it.
            (
                "comments-in-an-unterminated-table",
                b"local t = { 1, 2 -- c\n-- d\n-- e\nfunction f() end\n",
                Recovery { errors: 2, missing: 1 },
                3,
            ),
            // expected: the unterminated `if`.
            ("error-above-the-run", b"if x then\n  y = 1\n-- c\n-- d\n", errors(1), 2),
        ],
    );
}
