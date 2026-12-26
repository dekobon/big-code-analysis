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
fn scanner_subprocess(name: &str, check: impl FnOnce()) {
    if std::env::var(CHILD).as_deref() == Ok(name) {
        check();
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
fn assert_consumed(source: &str) {
    assert_eq!(parse(source).root_node().end_byte(), source.len());
}

#[cfg(feature = "perl")]
#[test]
fn long_heredoc_terminator() {
    scanner_subprocess("long_heredoc_terminator", || {
        for n in [999, 1000, 1100] {
            let word = "A".repeat(n);
            assert_consumed(&format!("my $s = <<{word};\n{word}\n"));
        }
    });
}

#[cfg(feature = "perl")]
#[test]
fn long_heredoc_body_word() {
    scanner_subprocess("long_heredoc_body_word", || {
        for n in [999, 1000, 1100, 1500] {
            for letter in ["a", "é"] {
                let word = letter.repeat(n);
                for source in [
                    format!("my $s = <<END;\n{word}\nEND\n"),
                    format!("my $s = <<~END;\n  {word}\n  END\n"),
                    format!("my $s = <<END;\n{word} more\nEND\n"),
                    format!("my $s = <<END;\nx {word}\nEND\n"),
                    format!("my $s = '{word}';\n"),
                ] {
                    let ast = parse(&source);
                    assert!(!ast.root_node().has_error(), "{n} copies of {letter}");
                    assert_eq!(ast.root_node().end_byte(), source.len());
                }
            }
        }
    });
}

#[cfg(feature = "perl")]
#[test]
fn deeply_nested_quote_delimiters() {
    scanner_subprocess("deeply_nested_quote_delimiters", || {
        for prefix in [
            "qq{", "q{", "m{", "s{", "tr{", "y{", "qx{", "qr{", "s{}{", "tr{}{", "y{}{",
        ] {
            assert_consumed(&format!("{prefix}{}", "{".repeat(100_000)));
        }
        for (prefix, unit) in [
            ("qq(", "("),
            ("qq[", "["),
            ("qq<", "<"),
            ("qq{", "{ "),
            ("qq[", "{"),
            ("qw{", "{"),
        ] {
            assert_consumed(&format!("{prefix}{}", unit.repeat(100_000)));
        }
    });
}

#[cfg(feature = "perl")]
#[test]
fn balanced_nested_delimiters_retain_the_following_statement() {
    for (expression, kind) in [
        ("qq{a{b}c}", "string_qq_quoted"),
        ("s{a{b}}{c{d}}", "substitution_pattern_s"),
        ("tr{a{b}}{c{d}}", "transliteration_tr_or_y"),
    ] {
        let source = format!("{expression};\n1;\n");
        let ast = parse(&source);
        let root = ast.root_node();
        assert!(!root.has_error(), "{expression}");
        let first = root.child(0).unwrap();
        assert_eq!(first.kind(), kind);
        assert_eq!(first.byte_range(), 0..expression.len());
        assert_eq!(root.child(2).unwrap().kind(), "integer");
    }
}

#[cfg(feature = "perl")]
#[test]
fn special_scalar_unicode() {
    scanner_subprocess("special_scalar_unicode", || assert_consumed("$\u{390c3}"));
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
