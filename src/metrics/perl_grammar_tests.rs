//! Parse-shape regressions for comparisons and auto-quoted Perl keys.

#![cfg(feature = "perl")]

use crate::test_support::{assert_parses_cleanly, assert_perl_fixture_spells};
use crate::{Perl, PerlParser};
use big_code_analysis_ast::ParserTrait;

#[test]
fn comparison_is_the_ternary_predicate_not_its_parent() {
    for (bare, grouped, comparison) in [
        ("$a > $b ? 1 : 2", "($a > $b) ? 1 : 2", ">"),
        ("$a == $b ? $c : $d", "($a == $b) ? $c : $d", "=="),
        ("$a < $b < $c ? 1 : 2", "($a < $b < $c) ? 1 : 2", "<"),
    ] {
        for expression in [bare, grouped] {
            let source = format!("sub f {{ my $m = {expression}; }}\n");
            assert_parses_cleanly::<PerlParser>(&source, "foo.pl");
            let parser = PerlParser::new(
                source.as_bytes().to_vec(),
                std::path::Path::new("foo.pl"),
                None,
            );
            let ternary = parser
                .root()
                .preorder()
                .find(|node| node.kind() == "ternary_expression")
                .unwrap();
            let condition = ternary.child_by_field_name("condition").unwrap();
            assert!(
                condition
                    .preorder()
                    .any(|node| node.kind() == "binary_expression"
                        && node
                            .child_by_field_name("operator")
                            .and_then(|operator| operator.utf8_text(source.as_bytes()))
                            == Some(comparison)),
                "comparison must be in the ternary condition: {expression}"
            );
        }
    }
}

#[test]
fn comparison_is_the_left_operand_of_a_logical_chain() {
    for (bare, grouped, operator) in [
        ("$a > $b && $c", "($a > $b) && $c", "&&"),
        ("$a > $b || $c", "($a > $b) || $c", "||"),
        ("$a > $b // $c", "($a > $b) // $c", "//"),
        ("$a > $b and $c", "($a > $b) and $c", "and"),
        ("$a > $b or $c", "($a > $b) or $c", "or"),
    ] {
        for expression in [bare, grouped] {
            let source = format!("sub f {{ my $m = {expression}; }}\n");
            assert_parses_cleanly::<PerlParser>(&source, "foo.pl");
            let parser = PerlParser::new(
                source.as_bytes().to_vec(),
                std::path::Path::new("foo.pl"),
                None,
            );
            let logical = parser
                .root()
                .preorder()
                .find(|node| {
                    matches!(node.kind(), "binary_expression" | "unary_expression")
                        && node
                            .child_by_field_name("operator")
                            .and_then(|operator_node| operator_node.utf8_text(source.as_bytes()))
                            == Some(operator)
                })
                .unwrap();
            assert!(
                logical.preorder().any(|node| {
                    node.kind() == "binary_expression"
                        && node
                            .child_by_field_name("operator")
                            .and_then(|operator_node| operator_node.utf8_text(source.as_bytes()))
                            == Some(">")
                }),
                "comparison must be inside `{operator}`: {expression}"
            );
        }
    }
}

#[test]
fn autoquoted_keyword_and_dash_keys_are_not_operators() {
    for (source, key_kind) in [
        ("sub f { my %h = (and => 1); }", "keywords_in_hash_key"),
        ("sub f { my %h = (not => 1); }", "keywords_in_hash_key"),
        ("sub f { my %h = (-text => 1); }", "dash_bareword"),
        ("sub f { my $v = $h{and}; }", "keywords_in_hash_key"),
        ("sub f { my $v = $h{not}; }", "keywords_in_hash_key"),
        ("sub f { my $v = $h{-foo}; }", "dash_bareword"),
    ] {
        assert_parses_cleanly::<PerlParser>(source, "foo.pl");
        let parser = PerlParser::new(
            source.as_bytes().to_vec(),
            std::path::Path::new("foo.pl"),
            None,
        );
        let keys: Vec<_> = parser
            .root()
            .preorder()
            .filter(|node| node.kind() == key_kind)
            .collect();
        assert_eq!(keys.len(), 1, "{source}");
        for key in keys {
            assert!(
                !key.preorder().any(|node| matches!(
                    node.kind(),
                    "binary_expression" | "unary_expression" | "file_handle_operator"
                )),
                "key is not an operator: {source}"
            );
            assert!(
                !key.parent().is_some_and(|parent| {
                    matches!(parent.kind(), "unary_expression" | "file_handle_operator")
                }),
                "auto-quoted key is not the operand of a unary operator: {source}"
            );
        }
    }

    for (source, kind) in [
        ("sub f { my $v = $a and $b; }", "unary_expression"),
        ("sub f { my $v = not $a; }", "unary_expression"),
        ("sub f { my $v = -e $file; }", "file_handle_operator"),
        ("sub f { my %h = ('and' => 1); }", "string_single_quoted"),
        ("sub f { my $v = $h{'not'}; }", "string_single_quoted"),
    ] {
        assert_parses_cleanly::<PerlParser>(source, "foo.pl");
        let parser = PerlParser::new(
            source.as_bytes().to_vec(),
            std::path::Path::new("foo.pl"),
            None,
        );
        assert!(
            parser.root().preorder().any(|node| node.kind() == kind),
            "{source}"
        );
    }
}

#[test]
fn require_expressions_retain_their_decisions_and_separate_semicolon() {
    for (expression, modifier, modifier_kind) in [
        ("Foo::Bar", "", None),
        ("5.010", "", None),
        ("$file", "", None),
        ("($a ? $file : $other)", "", None),
        ("Foo::Bar", " if $a", Some("if_simple_statement")),
        ("$file", " unless $a", Some("unless_simple_statement")),
        ("$file", " while $a", Some("while_simple_statement")),
    ] {
        let source = format!("sub f {{ require {expression}{modifier}; }}\n");
        assert_perl_fixture_spells(
            &source,
            &[(Perl::RequireStatement as u16, 1, "require_statement")],
        );
        let parser = PerlParser::new(
            source.as_bytes().to_vec(),
            std::path::Path::new("foo.pl"),
            None,
        );
        let root = parser.root();
        let require = root
            .preorder()
            .find(|node| node.kind() == "require_statement")
            .unwrap();
        let expected = format!("require {expression}");
        assert_eq!(
            require.utf8_text(source.as_bytes()),
            Some(expected.as_str()),
            "require owns its expression, but neither modifier nor semicolon"
        );
        let semicolons: Vec<_> = root.preorder().filter(|node| node.kind() == ";").collect();
        assert_eq!(semicolons.len(), 1, "{expression}{modifier}");
        assert!(require.end_byte() <= semicolons[0].start_byte());
        if let Some(kind) = modifier_kind {
            assert!(root.preorder().any(|node| node.kind() == kind));
            assert!(
                root.preorder()
                    .any(|node| node.kind() == "single_line_statement")
            );
        } else {
            assert!(
                !root
                    .preorder()
                    .any(|node| node.kind() == "single_line_statement")
            );
        }
    }
}
