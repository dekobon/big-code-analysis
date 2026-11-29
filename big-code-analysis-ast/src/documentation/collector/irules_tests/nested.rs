use super::*;

#[allow(clippy::too_many_lines)] // Complete expected facts for one group of source inputs.
pub(super) fn expected(source: &[u8], retain: bool) -> Option<View> {
    match (source, retain) {
        (b"if {1} {\n# doc\nproc f$x {} {}\n}", false) => Some(View {
            owners: vec![("source_file", 0..31)],
            documents: vec![DocumentView {
                role: DocumentRole::LeadingComment,
                composition: Composition::Single,
                fragments: vec![9..14],
                text: Some("doc".to_owned()),
                unavailable: None,
                mappings: vec![(0..3, Some(11..14))],
            }],
            associations: vec![AssociationView {
                document: 0,
                resolution: Resolution::Unresolved(UnresolvedReason::GrammarBoundary),
                binding: Some(("procedure", 15..29)),
                scope: ("braced_word", 7..31),
                owners: vec![],
            }],
            assessments: vec![
                AssessmentView {
                    axis: AssessmentAxis::Owner,
                    reason: "Recognized declaration requires a semantic projection",
                    node: Some(("procedure", 15..29)),
                    document: None,
                },
                AssessmentView {
                    axis: AssessmentAxis::Owner,
                    reason: "Selected local or wrapper form awaits owner projection",
                    node: Some(("procedure", 15..29)),
                    document: Some(0),
                },
            ],
            evidence: vec![],
        }),

        (b"# file?\nnamespace eval ns {\n# proc\nproc f {} {}\n}\n", true) => Some(View {
            owners: vec![("source_file", 0..50)],
            documents: vec![DocumentView {
                role: DocumentRole::LeadingComment,
                composition: Composition::Single,
                fragments: vec![28..34],
                text: Some("proc".to_owned()),
                unavailable: None,
                mappings: vec![(0..4, Some(30..34))],
            }],
            associations: vec![AssociationView {
                document: 0,
                resolution: Resolution::Unresolved(UnresolvedReason::GrammarBoundary),
                binding: Some(("procedure", 35..47)),
                scope: ("braced_word", 26..49),
                owners: vec![],
            }],
            assessments: vec![
                AssessmentView {
                    axis: AssessmentAxis::Owner,
                    reason: "Recognized declaration requires a semantic projection",
                    node: Some(("procedure", 35..47)),
                    document: None,
                },
                AssessmentView {
                    axis: AssessmentAxis::Owner,
                    reason: "Selected local or wrapper form awaits owner projection",
                    node: Some(("procedure", 35..47)),
                    document: Some(0),
                },
            ],
            evidence: vec![(CandidateDisposition::Unattached, 0..7)],
        }),
        (
            b"# first\nwhen HTTP_REQUEST {}\n# second\nwhen HTTP_REQUEST priority 200 {}\n",
            false,
        ) => Some(View {
            owners: vec![
                ("source_file", 0..72),
                ("when_event", 8..28),
                ("when_event", 38..71),
            ],
            documents: vec![
                DocumentView {
                    role: DocumentRole::LeadingComment,
                    composition: Composition::Single,
                    fragments: vec![0..7],
                    text: Some("first".to_owned()),
                    unavailable: None,
                    mappings: vec![(0..5, Some(2..7))],
                },
                DocumentView {
                    role: DocumentRole::LeadingComment,
                    composition: Composition::Single,
                    fragments: vec![29..37],
                    text: Some("second".to_owned()),
                    unavailable: None,
                    mappings: vec![(0..6, Some(31..37))],
                },
            ],
            associations: vec![
                AssociationView {
                    document: 0,
                    resolution: Resolution::Resolved,
                    binding: Some(("when_event", 8..28)),
                    scope: ("source_file", 0..72),
                    owners: vec![("when_event", 8..28)],
                },
                AssociationView {
                    document: 1,
                    resolution: Resolution::Resolved,
                    binding: Some(("when_event", 38..71)),
                    scope: ("source_file", 0..72),
                    owners: vec![("when_event", 38..71)],
                },
            ],
            assessments: vec![],
            evidence: vec![],
        }),

        (b"if { 1 } {\n# a\nwhen HTTP_REQUEST {}\n# b\nproc f {} {}\n}\n", false) => Some(View {
            owners: vec![("source_file", 0..55)],
            documents: vec![
                DocumentView {
                    role: DocumentRole::LeadingComment,
                    composition: Composition::Single,
                    fragments: vec![11..14],
                    text: Some("a".to_owned()),
                    unavailable: None,
                    mappings: vec![(0..1, Some(13..14))],
                },
                DocumentView {
                    role: DocumentRole::LeadingComment,
                    composition: Composition::Single,
                    fragments: vec![36..39],
                    text: Some("b".to_owned()),
                    unavailable: None,
                    mappings: vec![(0..1, Some(38..39))],
                },
            ],
            associations: vec![
                AssociationView {
                    document: 0,
                    resolution: Resolution::Unresolved(UnresolvedReason::GrammarBoundary),
                    binding: Some(("when_event", 15..35)),
                    scope: ("braced_word", 9..54),
                    owners: vec![],
                },
                AssociationView {
                    document: 1,
                    resolution: Resolution::Unresolved(UnresolvedReason::GrammarBoundary),
                    binding: Some(("procedure", 40..52)),
                    scope: ("braced_word", 9..54),
                    owners: vec![],
                },
            ],
            assessments: vec![
                AssessmentView {
                    axis: AssessmentAxis::Owner,
                    reason: "Recognized declaration requires a semantic projection",
                    node: Some(("procedure", 40..52)),
                    document: None,
                },
                AssessmentView {
                    axis: AssessmentAxis::Owner,
                    reason: "Recognized declaration requires a semantic projection",
                    node: Some(("when_event", 15..35)),
                    document: None,
                },
                AssessmentView {
                    axis: AssessmentAxis::Owner,
                    reason: "Selected local or wrapper form awaits owner projection",
                    node: Some(("procedure", 40..52)),
                    document: Some(1),
                },
                AssessmentView {
                    axis: AssessmentAxis::Owner,
                    reason: "Selected local or wrapper form awaits owner projection",
                    node: Some(("when_event", 15..35)),
                    document: Some(0),
                },
            ],
            evidence: vec![],
        }),

        (b"if { 1 } {\n# doc\nwhen HTTP_REQUEST {}\n}\n", false) => Some(View {
            owners: vec![("source_file", 0..40)],
            documents: vec![DocumentView {
                role: DocumentRole::LeadingComment,
                composition: Composition::Single,
                fragments: vec![11..16],
                text: Some("doc".to_owned()),
                unavailable: None,
                mappings: vec![(0..3, Some(13..16))],
            }],
            associations: vec![AssociationView {
                document: 0,
                resolution: Resolution::Unresolved(UnresolvedReason::GrammarBoundary),
                binding: Some(("when_event", 17..37)),
                scope: ("braced_word", 9..39),
                owners: vec![],
            }],
            assessments: vec![
                AssessmentView {
                    axis: AssessmentAxis::Owner,
                    reason: "Recognized declaration requires a semantic projection",
                    node: Some(("when_event", 17..37)),
                    document: None,
                },
                AssessmentView {
                    axis: AssessmentAxis::Owner,
                    reason: "Selected local or wrapper form awaits owner projection",
                    node: Some(("when_event", 17..37)),
                    document: Some(0),
                },
            ],
            evidence: vec![],
        }),

        (b"set s \"# doc\nwhen HTTP_REQUEST {}\"\n", true) => Some(View {
            owners: vec![("source_file", 0..35)],
            documents: vec![],
            associations: vec![],
            assessments: vec![],
            evidence: vec![],
        }),

        (b"set s \"# doc\\nwhen HTTP_REQUEST {}\"\n", false) => Some(View {
            owners: vec![("source_file", 0..36)],
            documents: vec![],
            associations: vec![],
            assessments: vec![],
            evidence: vec![],
        }),

        (b"set s {\n# doc\nwhen HTTP_REQUEST {}\n}\n", _) => Some(View {
            owners: vec![("source_file", 0..37)],
            documents: vec![],
            associations: vec![],
            assessments: vec![],
            evidence: vec![],
        }),

        _ => None,
    }
}
