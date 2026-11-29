use super::*;

#[allow(clippy::too_many_lines)] // Complete expected facts for one group of source inputs.
pub(super) fn expected(source: &[u8], retain: bool) -> Option<View> {
    match (source, retain) {
        (b"\x0b# doc\nwhen A\x0c{}\n" | b"\x0c# doc\nwhen A\x0b{}\n", false) => Some(View {
            owners: vec![
                ("source_file", 1..source.len()),
                ("when_event", 7..source.len() - 1),
            ],
            documents: vec![DocumentView {
                role: DocumentRole::LeadingComment,
                composition: Composition::Single,
                fragments: vec![1..6],
                text: Some("doc".to_owned()),
                unavailable: None,
                mappings: vec![(0..3, Some(3..6))],
            }],
            associations: vec![AssociationView {
                document: 0,
                resolution: Resolution::Resolved,
                binding: Some(("when_event", 7..source.len() - 1)),
                scope: ("source_file", 1..source.len()),
                owners: vec![("when_event", 7..source.len() - 1)],
            }],
            assessments: vec![],
            evidence: vec![],
        }),

        (b"# doc\n\x0bwhen A\x0c{}\n" | b"# doc\n\x0cwhen A\x0b{}\n", false) => Some(View {
            owners: vec![
                ("source_file", 0..source.len()),
                ("when_event", 7..source.len() - 1),
            ],
            documents: vec![DocumentView {
                role: DocumentRole::LeadingComment,
                composition: Composition::Single,
                fragments: vec![0..5],
                text: Some("doc".to_owned()),
                unavailable: None,
                mappings: vec![(0..3, Some(2..5))],
            }],
            associations: vec![AssociationView {
                document: 0,
                resolution: Resolution::Resolved,
                binding: Some(("when_event", 7..source.len() - 1)),
                scope: ("source_file", 0..source.len()),
                owners: vec![("when_event", 7..source.len() - 1)],
            }],
            assessments: vec![],
            evidence: vec![],
        }),
        (b"# a\n\nset x 1\n# b\n\nwhen HTTP_REQUEST {}\n", true) => Some(View {
            owners: vec![("source_file", 0..39), ("when_event", 18..38)],
            documents: vec![],
            associations: vec![],
            assessments: vec![],
            evidence: vec![
                (CandidateDisposition::Unattached, 0..3),
                (CandidateDisposition::Unattached, 13..16),
            ],
        }),

        (b"# a\n# b\nproc f {} {}\n", false) => Some(View {
            owners: vec![("source_file", 0..21), ("procedure", 8..20)],
            documents: vec![DocumentView {
                role: DocumentRole::LeadingComment,
                composition: Composition::CommentRun,
                fragments: vec![0..3, 4..7],
                text: Some("a\nb".to_owned()),
                unavailable: None,
                mappings: vec![(0..1, Some(2..3)), (1..2, None), (2..3, Some(6..7))],
            }],
            associations: vec![AssociationView {
                document: 0,
                resolution: Resolution::Resolved,
                binding: Some(("procedure", 8..20)),
                scope: ("source_file", 0..21),
                owners: vec![("procedure", 8..20)],
            }],
            assessments: vec![],
            evidence: vec![],
        }),

        (b"# a \\\n# b\nwhen HTTP_REQUEST {}\n", true) => Some(View {
            owners: vec![("source_file", 0..31), ("when_event", 10..30)],
            documents: vec![DocumentView {
                role: DocumentRole::LeadingComment,
                composition: Composition::CommentRun,
                fragments: vec![0..5, 6..9],
                text: None,
                unavailable: Some(UnavailableReason::GrammarBoundary),
                mappings: vec![],
            }],
            associations: vec![AssociationView {
                document: 0,
                resolution: Resolution::Resolved,
                binding: Some(("when_event", 10..30)),
                scope: ("source_file", 0..31),
                owners: vec![("when_event", 10..30)],
            }],
            assessments: vec![],
            evidence: vec![],
        }),

        (b"# audit\n\nwhen HTTP_REQUEST {}\n", false) => Some(View {
            owners: vec![("source_file", 0..30), ("when_event", 9..29)],
            documents: vec![],
            associations: vec![],
            assessments: vec![],
            evidence: vec![],
        }),

        (b"# audit\n\nwhen HTTP_REQUEST {}\n", true) => Some(View {
            owners: vec![("source_file", 0..30), ("when_event", 9..29)],
            documents: vec![],
            associations: vec![],
            assessments: vec![],
            evidence: vec![(CandidateDisposition::Unattached, 0..7)],
        }),

        (b"# audit\nproc f {} {}", false) => Some(View {
            owners: vec![("source_file", 0..20), ("procedure", 8..20)],
            documents: vec![DocumentView {
                role: DocumentRole::LeadingComment,
                composition: Composition::Single,
                fragments: vec![0..7],
                text: Some("audit".to_owned()),
                unavailable: None,
                mappings: vec![(0..5, Some(2..7))],
            }],
            associations: vec![AssociationView {
                document: 0,
                resolution: Resolution::Resolved,
                binding: Some(("procedure", 8..20)),
                scope: ("source_file", 0..20),
                owners: vec![("procedure", 8..20)],
            }],
            assessments: vec![],
            evidence: vec![],
        }),

        (b"# audit\r\nwhen HTTP_REQUEST {}\r\n", false) => Some(View {
            owners: vec![("source_file", 0..31), ("when_event", 9..29)],
            documents: vec![DocumentView {
                role: DocumentRole::LeadingComment,
                composition: Composition::Single,
                fragments: vec![0..7],
                text: Some("audit".to_owned()),
                unavailable: None,
                mappings: vec![(0..5, Some(2..7))],
            }],
            associations: vec![AssociationView {
                document: 0,
                resolution: Resolution::Resolved,
                binding: Some(("when_event", 9..29)),
                scope: ("source_file", 0..31),
                owners: vec![("when_event", 9..29)],
            }],
            assessments: vec![],
            evidence: vec![],
        }),

        (b"# doc\n\n\nwhen HTTP_REQUEST {}\n", true) => Some(View {
            owners: vec![("source_file", 0..29), ("when_event", 8..28)],
            documents: vec![],
            associations: vec![],
            assessments: vec![],
            evidence: vec![(CandidateDisposition::Unattached, 0..5)],
        }),

        (b"## audit\nwhen HTTP_REQUEST {}\n", false) => Some(View {
            owners: vec![("source_file", 0..30), ("when_event", 9..29)],
            documents: vec![DocumentView {
                role: DocumentRole::LeadingComment,
                composition: Composition::Single,
                fragments: vec![0..8],
                text: Some("# audit".to_owned()),
                unavailable: None,
                mappings: vec![(0..7, Some(1..8))],
            }],
            associations: vec![AssociationView {
                document: 0,
                resolution: Resolution::Resolved,
                binding: Some(("when_event", 9..29)),
                scope: ("source_file", 0..30),
                owners: vec![("when_event", 9..29)],
            }],
            assessments: vec![],
            evidence: vec![],
        }),

        (b"set x 1\n\n# doc\nwhen HTTP_REQUEST {}\n", true) => Some(View {
            owners: vec![("source_file", 0..36), ("when_event", 15..35)],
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
                resolution: Resolution::Resolved,
                binding: Some(("when_event", 15..35)),
                scope: ("source_file", 0..36),
                owners: vec![("when_event", 15..35)],
            }],
            assessments: vec![],
            evidence: vec![],
        }),

        (b"set x 1 ;# t\n# d\nwhen HTTP_REQUEST {}\n", true) => Some(View {
            owners: vec![("source_file", 0..38), ("when_event", 17..37)],
            documents: vec![DocumentView {
                role: DocumentRole::LeadingComment,
                composition: Composition::Single,
                fragments: vec![13..16],
                text: Some("d".to_owned()),
                unavailable: None,
                mappings: vec![(0..1, Some(15..16))],
            }],
            associations: vec![AssociationView {
                document: 0,
                resolution: Resolution::Resolved,
                binding: Some(("when_event", 17..37)),
                scope: ("source_file", 0..38),
                owners: vec![("when_event", 17..37)],
            }],
            assessments: vec![],
            evidence: vec![(CandidateDisposition::Unattached, 9..12)],
        }),

        (b"set x 1 ;# t \\\r\n# d\r\nwhen HTTP_REQUEST {}\r\n", true) => Some(View {
            owners: vec![("source_file", 0..43), ("when_event", 21..41)],
            documents: vec![],
            associations: vec![],
            assessments: vec![],
            evidence: vec![
                (CandidateDisposition::Unattached, 9..14),
                (CandidateDisposition::Unattached, 16..19),
            ],
        }),

        (b"set x 1 ;# trailing\n# doc\nwhen HTTP_REQUEST {}\n", true) => Some(View {
            owners: vec![("source_file", 0..47), ("when_event", 26..46)],
            documents: vec![DocumentView {
                role: DocumentRole::LeadingComment,
                composition: Composition::Single,
                fragments: vec![20..25],
                text: Some("doc".to_owned()),
                unavailable: None,
                mappings: vec![(0..3, Some(22..25))],
            }],
            associations: vec![AssociationView {
                document: 0,
                resolution: Resolution::Resolved,
                binding: Some(("when_event", 26..46)),
                scope: ("source_file", 0..47),
                owners: vec![("when_event", 26..46)],
            }],
            assessments: vec![],
            evidence: vec![(CandidateDisposition::Unattached, 9..19)],
        }),

        (b"set x 1 \\\n# a\n# b\nwhen HTTP_REQUEST {}\n", true) => Some(View {
            owners: vec![("source_file", 0..39), ("when_event", 18..38)],
            documents: vec![DocumentView {
                role: DocumentRole::LeadingComment,
                composition: Composition::Single,
                fragments: vec![14..17],
                text: Some("b".to_owned()),
                unavailable: None,
                mappings: vec![(0..1, Some(16..17))],
            }],
            associations: vec![AssociationView {
                document: 0,
                resolution: Resolution::Resolved,
                binding: Some(("when_event", 18..38)),
                scope: ("source_file", 0..39),
                owners: vec![("when_event", 18..38)],
            }],
            assessments: vec![],
            evidence: vec![(CandidateDisposition::Unattached, 10..13)],
        }),

        (b"set x 1 \\\n# doc\nwhen HTTP_REQUEST {}\n", true) => Some(View {
            owners: vec![("source_file", 0..37), ("when_event", 16..36)],
            documents: vec![],
            associations: vec![],
            assessments: vec![],
            evidence: vec![(CandidateDisposition::Unattached, 10..15)],
        }),

        (b"set x 1 \\\r\n# doc\r\nwhen HTTP_REQUEST {}\r\n", true) => Some(View {
            owners: vec![("source_file", 0..40), ("when_event", 18..38)],
            documents: vec![],
            associations: vec![],
            assessments: vec![],
            evidence: vec![(CandidateDisposition::Unattached, 11..16)],
        }),

        (b"when A {}\n\n# doc\nwhen B {}\n", true) => Some(View {
            owners: vec![
                ("source_file", 0..27),
                ("when_event", 0..9),
                ("when_event", 17..26),
            ],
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
                resolution: Resolution::Resolved,
                binding: Some(("when_event", 17..26)),
                scope: ("source_file", 0..27),
                owners: vec![("when_event", 17..26)],
            }],
            assessments: vec![],
            evidence: vec![],
        }),

        _ => None,
    }
}
