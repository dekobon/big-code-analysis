//! Regression tests for Perl scanner crashes and heredoc state.

use std::process::Command;

use big_code_analysis::{Ast, LANG, MetricsOptions, Source, tree_sitter};

#[cfg(feature = "perl")]
const CHILD: &str = "BCA_PERL_SCANNER_CHILD";

#[cfg(feature = "perl")]
fn parse(code: &str) -> Ast {
    Ast::parse(Source::new(LANG::Perl, code.as_bytes())).expect("Perl is enabled")
}

#[cfg(feature = "perl")]
fn scanner_subprocess(name: &str, code: impl FnOnce() -> String) {
    if std::env::var(CHILD).as_deref() == Ok(name) {
        let source = code();
        let ast = parse(&source);
        assert_eq!(ast.as_tree_sitter().root_node().end_byte(), source.len());
        println!("scanner-case-complete");
    } else {
        let output = Command::new(std::env::current_exe().expect("test executable"))
            .args(["--exact", &format!("perl_scanner::{name}"), "--nocapture"])
            .env(CHILD, name)
            .output()
            .expect("run scanner test child");
        assert!(
            output.status.success()
                && String::from_utf8_lossy(&output.stdout).contains("scanner-case-complete"),
            "child failed: {:?}\nstdout: {}\nstderr: {}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[cfg(feature = "perl")]
#[test]
fn long_heredoc_terminator() {
    // Issue #2003: the terminator and a body word each overflowed a scanner buffer.
    scanner_subprocess("long_heredoc_terminator", || {
        let word = "A".repeat(1100);
        format!("<<{word};\n{word}\n")
    });
}

#[cfg(feature = "perl")]
#[test]
fn long_heredoc_body_word() {
    scanner_subprocess("long_heredoc_body_word", || {
        format!("<<END;\n{}\nEND\n", "A".repeat(1100))
    });
}

#[cfg(feature = "perl")]
#[test]
fn deeply_nested_quote_delimiters() {
    // Issue #2016: an unfinished quote recursed once per opening brace.
    scanner_subprocess("deeply_nested_quote_delimiters", || {
        format!("qq{{{}", "{".repeat(100_000))
    });
}

#[cfg(feature = "perl")]
#[test]
fn special_scalar_unicode() {
    // Issue #1289: U+390C3 after a special scalar sigil crashed the scanner.
    scanner_subprocess("special_scalar_unicode", || "$\u{390c3}".to_owned());
}

#[cfg(feature = "perl")]
#[test]
fn mixed_heredocs_leave_following_code_and_comment_visible() {
    // Issue #2017: a plain heredoc left the following indented one open.
    let code = "<<A;\nA\n<<~B;\n B\n# comment\n1;\n";
    let ast = parse(code);
    let root = ast.as_tree_sitter().root_node();
    assert!(!root.has_error(), "{}", root.to_sexp());
    for (text, kind) in [("# comment", "comments"), ("1", "integer")] {
        let start = code.rfind(text).expect("fixture contains token");
        let node = root
            .descendant_for_byte_range(start, start + text.len())
            .expect("token is in tree");
        assert_eq!(node.kind(), kind, "{}", root.to_sexp());
    }
    let metrics = ast.metrics(MetricsOptions::default()).expect("metrics");
    let loc = &metrics.metrics.loc;
    assert_eq!(
        (loc.sloc(), loc.ploc(), loc.lloc(), loc.cloc(), loc.blank()),
        (6, 5, 3, 1, 0)
    );
}

#[cfg(feature = "perl")]
#[test]
fn each_heredoc_uses_its_own_indentation_flag() {
    // The grammar includes the indentation in the terminator's byte range.
    for (prefix, ends) in [
        ("<<~A;\nA\n<<~B;\n B\n", &["A", " B"][..]),
        ("<<~A;\n A\n<<B;\n B\nB\n", &[" A", "B"][..]),
        ("<<A;\nA\n<<~B;\n B\n<<C;\n C\nC\n", &["A", " B", "C"][..]),
        (
            "<<A;\nfirst\nA\n<<~'B';\n    one\n  two\n  B\n",
            &["A", "  B"][..],
        ),
    ] {
        let code = format!("{prefix}# comment\n1;\n");
        let ast = parse(&code);
        let root = ast.root_node();
        assert!(!root.has_error(), "{code}");
        let terminators: Vec<_> = root
            .preorder()
            .filter(|node| node.kind() == "heredoc_end_identifier")
            .map(|node| node.utf8_text(code.as_bytes()).unwrap())
            .collect();
        assert_eq!(terminators, ends, "{code}");
        let stats = ast.metrics(MetricsOptions::default()).unwrap();
        let loc = &stats.metrics.loc;
        assert_eq!(loc.cloc(), 1);
        assert_eq!(loc.lloc(), ends.len() as u64 + 1);
    }
}

#[cfg(feature = "perl")]
#[test]
fn queued_heredocs_survive_incremental_reparse() {
    // Replace `|` with one byte, then edit it to two. Exercise both the full
    // queue and the remaining record after the first terminator (#2017).
    for (fixture, interpolation) in [
        ("print <<A, <<B;\n|\nA\nb\nB\n", None),
        (
            "print <<'A', <<~\"B\";\n$first\nA\n    | $second\n  B\n",
            Some("$second"),
        ),
        (
            "print <<A, <<~'B';\n$first\nA\n    | $second\n  B\n",
            Some("$first"),
        ),
    ] {
        let (edited, incremental) = reparse_heredoc(fixture);
        let second_end = edited.rfind('B').expect("second terminator");
        let node = incremental
            .root_node()
            .descendant_for_byte_range(second_end, second_end + 1)
            .expect("second terminator in tree");
        assert_eq!(node.kind(), "heredoc_end_identifier");
        assert_eq!(incremental.root_node().end_byte(), edited.len());
        let interpolated = big_code_analysis::Node::from_tree_sitter(incremental.root_node())
            .preorder()
            .filter(|node| node.kind() == "interpolation")
            .map(|node| node.utf8_text(edited.as_bytes()).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(interpolated, interpolation.as_slice(), "{fixture}");
        let ast = parse(&edited);
        let metrics = ast.metrics(MetricsOptions::default()).expect("metrics");
        let loc = &metrics.metrics.loc;
        assert_eq!(
            (loc.sloc(), loc.ploc(), loc.lloc(), loc.cloc(), loc.blank()),
            (7, 6, 2, 1, 0)
        );
    }
}

#[cfg(feature = "perl")]
fn reparse_heredoc(fixture: &str) -> (String, tree_sitter::Tree) {
    let (before, after) = fixture.split_once('|').unwrap();
    let original = format!("{before}a{after}# comment\n1;\n");
    let edited = format!("{before}xy{after}# comment\n1;\n");
    let row = before.matches('\n').count();
    let column = before.rsplit_once('\n').unwrap().1.len();
    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(&LANG::Perl.tree_sitter_language().expect("Perl enabled"))
        .expect("set language");
    let mut tree = parser.parse(&original, None).expect("initial parse");
    assert!(
        !tree.root_node().has_error(),
        "{}",
        tree.root_node().to_sexp()
    );
    tree.edit(&tree_sitter::InputEdit {
        start_byte: before.len(),
        old_end_byte: before.len() + 1,
        new_end_byte: before.len() + 2,
        start_position: tree_sitter::Point::new(row, column),
        old_end_position: tree_sitter::Point::new(row, column + 1),
        new_end_position: tree_sitter::Point::new(row, column + 2),
    });
    let incremental = parser
        .parse(&edited, Some(&tree))
        .expect("incremental parse");
    let fresh = parser.parse(&edited, None).expect("fresh parse");
    assert!(
        !fresh.root_node().has_error(),
        "{}",
        fresh.root_node().to_sexp()
    );
    let fresh_sexp = fresh.root_node().to_sexp();
    assert_eq!(fresh_sexp.matches("heredoc_body_statement").count(), 2);
    assert_eq!(fresh_sexp.matches("heredoc_end_identifier").count(), 2);
    assert_eq!(incremental.root_node().to_sexp(), fresh_sexp);
    (edited, incremental)
}
