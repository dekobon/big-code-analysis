/// The stream `positional_comment` emits for an empty `/**/` above a
/// three-row Javadoc. expected: the empty block is no marker and the
/// Javadoc is one, neither documents where it sits (Java binds forward),
/// and only the Javadoc is bound. The run's coverage follows the final
/// member's billing, one inclusive row range per member: row 0, then
/// rows 1 to 3.
#[cfg(feature = "java")]
#[test]
fn legacy_events_preserve_marker_vs_placement_and_inclusive_coverage_order() {
    use super::super::streaming::{CoverageKind, LegacyEvent, positional_comment};
    use crate::{AnyParser, Checker, JavaCode, LANG, Search};
    let source = b"/**/\n/**\n * a\n */\nclass C {}";
    let parser = AnyParser::parse(LANG::Java, source.to_vec(), None, None).unwrap();
    let mut events = Vec::new();
    parser.root_node().act_on_node(&mut |node, ancestors| {
        if JavaCode::is_comment(node) {
            positional_comment::<JavaCode>(node, source, ancestors, |event| {
                events.push(match event {
                    LegacyEvent::Comment {
                        node,
                        marker,
                        by_placement,
                    } => format!(
                        "comment {:?} marker={marker} by_placement={by_placement}",
                        node.as_tree_sitter().byte_range()
                    ),
                    LegacyEvent::BoundComment(node) => {
                        format!("bound {:?}", node.as_tree_sitter().byte_range())
                    }
                    LegacyEvent::Coverage {
                        kind: CoverageKind::LeadingRun,
                        first,
                        last,
                    } => format!("coverage {first}..={last}"),
                });
            });
        }
    });
    assert_eq!(
        events,
        [
            "comment 0..4 marker=false by_placement=false",
            "comment 5..17 marker=true by_placement=false",
            "bound 5..17",
            "coverage 0..=0",
            "coverage 1..=3",
        ]
    );
}
