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
        // A single label fits in the scanner's 1024-byte snapshot minus
        // the five-byte snapshot header and three-byte record header.
        for n in [999, 1000, 1016] {
            let word = "A".repeat(n);
            let source = format!("my $s = <<{word};\n{word}\n");
            let ast = parse(&source);
            let root = ast.root_node();
            assert!(!root.has_error(), "{n}-byte label");
            let end = root
                .preorder()
                .find(|node| node.kind() == "heredoc_end_identifier")
                .unwrap();
            assert_eq!(end.byte_range(), source.len() - n - 1..source.len() - 1);
        }
        // Longer labels may require recovery, but must not crash or truncate input.
        for n in [1017, 1100] {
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
        let ast = Ast::from_tree_sitter(LANG::Perl, incremental, edited.into_bytes(), None)
            .expect("adopt the incrementally updated tree");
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
    assert_same_heredoc_parse(&incremental, &fresh, fixture);
    (edited, incremental)
}

#[cfg(feature = "perl")]
fn assert_same_heredoc_parse(
    incremental: &tree_sitter::Tree,
    fresh: &tree_sitter::Tree,
    fixture: &str,
) {
    assert!(
        !fresh.root_node().has_error(),
        "{}",
        fresh.root_node().to_sexp()
    );
    let root = big_code_analysis::Node::from_tree_sitter(fresh.root_node());
    for kind in ["heredoc_body_statement", "heredoc_end_identifier"] {
        assert_eq!(
            root.preorder().filter(|n| n.kind() == kind).count(),
            2,
            "{kind}"
        );
    }
    assert_eq!(
        incremental.root_node().to_sexp(),
        fresh.root_node().to_sexp()
    );
    let updated = big_code_analysis::Node::from_tree_sitter(incremental.root_node());
    assert!(
        updated
            .preorder()
            .map(|n| n.byte_range())
            .eq(root.preorder().map(|n| n.byte_range())),
        "{fixture}"
    );
}

#[cfg(feature = "perl")]
#[test]
fn declarations_and_calls_named_method_or_func() {
    for keyword in ["method", "func"] {
        for signature in ["", "($x)"] {
            let source = format!("{keyword} foo{signature} {{ 1 }}\nsub g;\n");
            let ast = parse(&source);
            assert!(!ast.root_node().has_error(), "{source}");
            let unit = ast.metrics(MetricsOptions::default()).unwrap();
            let names: Vec<_> = unit.spaces.iter().map(|s| s.name.as_deref()).collect();
            assert_eq!(names, [Some("foo"), Some("g")], "{source}");
            assert_eq!(unit.metrics.nom.functions_sum(), 2, "{source}");
        }
    }
    let calls = parse("method(1); func(2);");
    assert!(!calls.root_node().has_error());
    let unit = calls.metrics(MetricsOptions::default()).unwrap();
    assert_eq!(unit.spaces.len(), 0);
    assert_eq!(unit.metrics.abc.branches_sum(), 2);
}

#[cfg(feature = "perl")]
#[test]
fn perl_declarations_at_eof_retain_their_function_space() {
    for (source, name) in [
        ("use feature 'class'; class C; method foo { 1 }", "foo"),
        ("method m { 1 }", "m"),
        ("use Method::Signatures; func foo($x) { 1 }", "foo"),
    ] {
        let ast = parse(source);
        assert!(!ast.root_node().has_error(), "{source}");
        let unit = ast.metrics(MetricsOptions::default()).unwrap();
        assert_eq!(unit.metrics.nom.functions_sum(), 1, "{source}");
        assert_eq!(unit.spaces[0].name.as_deref(), Some(name), "{source}");
    }
}

#[cfg(feature = "perl")]
#[test]
fn escaped_interpolated_key_preserves_following_assignment() {
    let source = r#"my %h = (k => 5);
my $x = "$h{\"k\"}";
my $y = 1;
print $x;
"#;
    let ast = parse(source);
    let root = ast.root_node();
    let assignments: Vec<_> = root
        .children()
        .filter(|n| n.kind() == "binary_expression")
        .map(|n| n.utf8_text(source.as_bytes()).unwrap())
        .collect();
    assert_eq!(
        assignments,
        ["my %h = (k => 5)", r#"my $x = "$h{\"k\"}""#, "my $y = 1"]
    );
    assert!(!root.has_error());
}

#[cfg(feature = "perl")]
#[test]
fn perl_repetition_assignment_float_and_glob() {
    let ast = parse("my $x = 1.; $x x= 2; my @g = <*.pl>;");
    assert!(!ast.root_node().has_error());
    let unit = ast.metrics(MetricsOptions::default()).unwrap();
    assert_eq!(unit.metrics.abc.assignments_sum(), 3);
    assert_eq!(unit.metrics.abc.conditions_sum(), 0);
    assert_eq!(unit.metrics.halstead.total_operands(), 6);
    let mut ops = ast.ops().unwrap();
    ops.operands.sort();
    ops.operators.sort();
    assert_eq!(ops.operands, ["$x", "1.", "2", "<*.pl>", "@g"]);
    assert_eq!(ops.operators, ["$", ";", "=", "my", "x="]);
}

#[cfg(feature = "perl")]
#[test]
fn embedded_nul_in_comments_pod_data_and_heredocs() {
    type TopChild = (&'static str, std::ops::Range<usize>);
    let cases: &[(&str, &str, &[TopChild])] = &[
        (
            "comment_terminal_nul",
            "# c\0\nmy $x = 1;\n",
            &[
                ("comments", 0..4),
                ("binary_expression", 5..14),
                (";", 14..15),
            ],
        ),
        (
            "comment_mid_nul",
            "# c\0tail\nmy $x = 1;\n",
            &[
                ("comments", 0..8),
                ("binary_expression", 9..18),
                (";", 18..19),
            ],
        ),
        (
            "s_inter_block_comment_nul",
            "my $x = 'a';\n$x =~ s{a} # c\0tail\n{b};\n",
            &[
                ("binary_expression", 0..11),
                (";", 11..12),
                ("binary_expression", 13..36),
                (";", 36..37),
            ],
        ),
        (
            "pod_body_and_cut_nul",
            "=pod\n\na\0b\n\n=cut\0tail\nmy $x = 1;\n",
            &[
                ("pod_statement", 0..20),
                ("binary_expression", 21..30),
                (";", 30..31),
            ],
        ),
        (
            "data_section_nul",
            "my $x = 1;\n__DATA__\nraw\0data (\n",
            &[
                ("binary_expression", 0..9),
                (";", 9..10),
                ("special_literal", 11..31),
            ],
        ),
        (
            "heredoc_body_nul",
            "my $x = <<'EOF';\nhello\0world\nEOF\nmy $y = 1;\n",
            &[
                ("binary_expression", 0..15),
                (";", 15..16),
                ("heredoc_body_statement", 16..32),
                ("binary_expression", 33..42),
                (";", 42..43),
            ],
        ),
    ];
    for &(label, source, expected) in cases {
        let ast = parse(source);
        let root = ast.root_node();
        assert!(!root.has_error(), "{label} parsed with error");
        let got: Vec<_> = root
            .children()
            .map(|child| (child.kind(), child.byte_range()))
            .collect();
        assert_eq!(got, expected, "{label} top-level children");
    }

    let bare_nul = parse("my $x = 1;\0\n");
    assert!(bare_nul.root_node().has_error());
}

#[cfg(feature = "perl")]
#[test]
fn embedded_nul_stays_in_the_quoted_token() {
    for (literal, kind, token) in [
        ("'x\0y'", "string_single_quoted", "'x\0y'"),
        ("\"x\0y\"", "string_double_quoted", "\"x\0y\""),
        ("`x\0y`", "backtick_quoted", "`x\0y`"),
        ("qq(a (x\0y) b)", "string_qq_quoted", "qq(a (x\0y) b)"),
        ("/\u{10fffe}\0y/", "regex_pattern_content", "\u{10fffe}\0y"),
        ("qw(x\0y z)", "list_item", "x\0y"),
        ("/x\0y/", "regex_pattern_content", "x\0y"),
        ("s/x\0y/a\0b/", "substitution_pattern_s", "s/x\0y/a\0b/"),
        ("tr/x\0y/a\0b/", "transliteration_tr_or_y", "tr/x\0y/a\0b/"),
    ] {
        let source = format!("my $x = {literal}; my $tail = 1;\n");
        let ast = parse(&source);
        let root = ast.root_node();
        assert!(!root.has_error(), "{literal:?}");
        let start = source.find(token).unwrap();
        let node = root
            .preorder()
            .find(|node| node.kind() == kind)
            .unwrap_or_else(|| panic!("missing {kind} in {literal:?}"));
        assert_eq!(node.byte_range(), start..start + token.len(), "{literal:?}");
        let tail = root
            .children()
            .filter(|n| n.kind() == "binary_expression")
            .nth(1)
            .unwrap();
        assert_eq!(tail.utf8_text(source.as_bytes()), Some("my $tail = 1"));
    }
}
