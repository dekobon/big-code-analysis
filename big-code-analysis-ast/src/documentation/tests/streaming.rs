#[cfg(feature = "java")]
#[test]
fn legacy_events_preserve_marker_vs_placement_and_inclusive_coverage_order() {
    use super::super::streaming::{CoverageKind, LegacyEvent};
    use crate::{AnyParser, LANG};
    let parser = AnyParser::parse(LANG::Java, b"/**/\nclass C {}".to_vec(), None, None).unwrap();
    let node = parser.root_node().children().next().unwrap();
    let events = [
        LegacyEvent::Comment {
            node,
            marker: false,
            by_placement: true,
        },
        LegacyEvent::BoundComment(node),
        LegacyEvent::Coverage {
            kind: CoverageKind::LeadingRun,
            first: 3,
            last: 7,
        },
    ];
    assert!(matches!(
        events[0],
        LegacyEvent::Comment {
            marker: false,
            by_placement: true,
            ..
        }
    ));
    let LegacyEvent::BoundComment(bound) = events[1] else {
        panic!("bound event");
    };
    assert_eq!(bound.as_tree_sitter().byte_range(), 0..4);
    assert!(matches!(
        events[2],
        LegacyEvent::Coverage {
            kind: CoverageKind::LeadingRun,
            first: 3,
            last: 7
        }
    ));
}
