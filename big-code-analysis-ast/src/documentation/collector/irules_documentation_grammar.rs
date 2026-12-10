use crate::{AnyParser, LANG};

#[cfg(feature = "irules")]
#[test]
fn irules_grammar_verbatim_shapes_precede_the_gate() {
    for (source, kind, has_error) in [
        (
            b"# doc\nwhen HTTP_REQUEST {}".as_slice(),
            "when_event",
            true,
        ),
        (
            b"# doc\r\nwhen HTTP_REQUEST {}\r\n".as_slice(),
            "when_event",
            false,
        ),
        (b"# doc\nproc f {} {}".as_slice(), "procedure", true),
    ] {
        let parser = AnyParser::parse(LANG::Irules, source.to_vec(), None, None).unwrap();
        let root = parser.ts_tree().root_node();
        assert_eq!(root.end_byte(), source.len());
        assert_eq!(root.has_error(), has_error, "{source:?}");
        assert!(
            root.children(&mut root.walk())
                .any(|child| child.kind() == kind)
        );
    }
}

#[cfg(feature = "irules")]
#[test]
fn irules_grammar_included_ranges_preserve_the_parse_boundary() {
    let source = b"# doc\nset x 1;when HTTP_REQUEST {}\n# kept\nwhen HTTP_RESPONSE {}\n";
    let point = |at: usize| {
        let before = &source[..at];
        let row = before
            .iter()
            .fold(0, |count, &byte| count + usize::from(byte == b'\n'));
        let column = before
            .iter()
            .rposition(|&byte| byte == b'\n')
            .map_or(at, |lf| at - lf - 1);
        tree_sitter::Point::new(row, column)
    };
    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(&LANG::Irules.tree_sitter_language().unwrap())
        .unwrap();
    let ranges = [(0, 6), (14, source.len())].map(|(start_byte, end_byte)| tree_sitter::Range {
        start_byte,
        end_byte,
        start_point: point(start_byte),
        end_point: point(end_byte),
    });
    parser.set_included_ranges(&ranges).unwrap();
    let tree = parser.parse(source, None).unwrap();
    assert_eq!(tree.included_ranges(), ranges);
    // expected: `set x 1;` (6..14) is excluded, so the grammar reads no `set` command and
    // no recovery node, and the comment at 0..5 is followed directly by the handler at
    // 14..34. Parsed whole, the same source has a `set` at 6..11 and an `ERROR` at 12..13.
    let root = tree.root_node();
    assert!(!root.has_error());
    let children: Vec<_> = root
        .named_children(&mut root.walk())
        .map(|node| (node.kind(), node.byte_range()))
        .collect();
    assert_eq!(
        children,
        [
            ("comment", 0..5),
            ("when_event", 14..34),
            ("comment", 35..41),
            ("when_event", 42..63),
        ]
    );
}
