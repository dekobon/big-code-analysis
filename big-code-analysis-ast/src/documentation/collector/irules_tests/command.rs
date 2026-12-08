use super::*;

#[allow(clippy::too_many_lines)] // Complete expected facts for one group of source inputs.
pub(super) fn expected(source: &[u8], retain: bool) -> Option<View> {
    match (source, retain) {
        (
            b"# doc\n\"proc\" f {} {}\n"
            | b"# doc\n\"when\" f {} {}\n"
            | b"# doc\n::proc f {} {}\n"
            | b"# doc\n::when f {} {}\n",
            true,
        ) => Some(View {
            owners: vec![("source_file", 0..21)],
            documents: vec![],
            associations: vec![],
            assessments: vec![],
            evidence: vec![(CandidateDisposition::Unattached, 0..5)],
        }),

        (b"# doc\n; when HTTP_REQUEST {}\n", true) => Some(View {
            owners: vec![("source_file", 0..29), ("when_event", 8..28)],
            documents: vec![],
            associations: vec![],
            assessments: vec![],
            evidence: vec![(CandidateDisposition::Unattached, 0..5)],
        }),

        (b"# doc\n;when HTTP_REQUEST {}\n", true) => Some(View {
            owners: vec![("source_file", 0..28), ("when_event", 7..27)],
            documents: vec![],
            associations: vec![],
            assessments: vec![],
            evidence: vec![(CandidateDisposition::Unattached, 0..5)],
        }),

        (b"# doc\nset x 1\nwhen HTTP_REQUEST {}\n", true) => Some(View {
            owners: vec![("source_file", 0..35), ("when_event", 14..34)],
            documents: vec![],
            associations: vec![],
            assessments: vec![],
            evidence: vec![(CandidateDisposition::Unattached, 0..5)],
        }),

        (b"# doc\nwhen HTTP_REQUEST priority\n100 {}\n", false) => Some(View {
            owners: vec![("source_file", 0..40)],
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
                resolution: Resolution::Unresolved(UnresolvedReason::GrammarBoundary),
                binding: Some(("when_event", 6..39)),
                scope: ("source_file", 0..40),
                owners: vec![],
            }],
            assessments: vec![
                AssessmentView {
                    axis: AssessmentAxis::Owner,
                    reason: "Recognized declaration requires a semantic projection",
                    node: Some(("when_event", 6..39)),
                    document: None,
                },
                AssessmentView {
                    axis: AssessmentAxis::Owner,
                    reason: "Selected local or wrapper form awaits owner projection",
                    node: Some(("when_event", 6..39)),
                    document: Some(0),
                },
            ],
            evidence: vec![],
        }),

        (b"# doc\nwhen HTTP_REQUEST priority 100\n{\n}\n", false) => Some(View {
            owners: vec![("source_file", 0..41)],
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
                resolution: Resolution::Unresolved(UnresolvedReason::GrammarBoundary),
                binding: Some(("when_event", 6..40)),
                scope: ("source_file", 0..41),
                owners: vec![],
            }],
            assessments: vec![
                AssessmentView {
                    axis: AssessmentAxis::Owner,
                    reason: "Recognized declaration requires a semantic projection",
                    node: Some(("when_event", 6..40)),
                    document: None,
                },
                AssessmentView {
                    axis: AssessmentAxis::Owner,
                    reason: "Selected local or wrapper form awaits owner projection",
                    node: Some(("when_event", 6..40)),
                    document: Some(0),
                },
            ],
            evidence: vec![],
        }),

        (b"# doc\nwhen HTTP_REQUEST priority 100 timing on\n{\n}\n", false) => Some(View {
            owners: vec![("source_file", 0..51)],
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
                resolution: Resolution::Unresolved(UnresolvedReason::GrammarBoundary),
                binding: Some(("when_event", 6..50)),
                scope: ("source_file", 0..51),
                owners: vec![],
            }],
            assessments: vec![
                AssessmentView {
                    axis: AssessmentAxis::Owner,
                    reason: "Recognized declaration requires a semantic projection",
                    node: Some(("when_event", 6..50)),
                    document: None,
                },
                AssessmentView {
                    axis: AssessmentAxis::Owner,
                    reason: "Selected local or wrapper form awaits owner projection",
                    node: Some(("when_event", 6..50)),
                    document: Some(0),
                },
            ],
            evidence: vec![],
        }),

        (
            b"# doc\nwhen A priority 1 timing on{}\n" | b"# doc\nwhen HTTP_REQUEST {\nset x ]\n}\n",
            false,
        ) => Some(View {
            owners: vec![("source_file", 0..36)],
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
                resolution: Resolution::Unresolved(UnresolvedReason::GrammarBoundary),
                binding: Some(("when_event", 6..35)),
                scope: ("source_file", 0..36),
                owners: vec![],
            }],
            assessments: vec![
                AssessmentView {
                    axis: AssessmentAxis::Owner,
                    reason: "Recognized declaration requires a semantic projection",
                    node: Some(("when_event", 6..35)),
                    document: None,
                },
                AssessmentView {
                    axis: AssessmentAxis::Owner,
                    reason: "Selected local or wrapper form awaits owner projection",
                    node: Some(("when_event", 6..35)),
                    document: Some(0),
                },
            ],
            evidence: vec![],
        }),

        (b"# doc\nwhen HTTP_REQUEST {} priority 5\n# next\nwhen HTTP_RESPONSE {}\n", true) => {
            Some(View {
                owners: vec![("source_file", 0..67), ("when_event", 45..66)],
                documents: vec![
                    DocumentView {
                        role: DocumentRole::LeadingComment,
                        composition: Composition::Single,
                        fragments: vec![0..5],
                        text: Some("doc".to_owned()),
                        unavailable: None,
                        mappings: vec![(0..3, Some(2..5))],
                    },
                    DocumentView {
                        role: DocumentRole::LeadingComment,
                        composition: Composition::Single,
                        fragments: vec![38..44],
                        text: Some("next".to_owned()),
                        unavailable: None,
                        mappings: vec![(0..4, Some(40..44))],
                    },
                ],
                associations: vec![
                    AssociationView {
                        document: 0,
                        resolution: Resolution::Unresolved(UnresolvedReason::GrammarBoundary),
                        binding: Some(("when_event", 6..26)),
                        scope: ("source_file", 0..67),
                        owners: vec![],
                    },
                    AssociationView {
                        document: 1,
                        resolution: Resolution::Resolved,
                        binding: Some(("when_event", 45..66)),
                        scope: ("source_file", 0..67),
                        owners: vec![("when_event", 45..66)],
                    },
                ],
                assessments: vec![
                    AssessmentView {
                        axis: AssessmentAxis::Owner,
                        reason: "Recognized declaration requires a semantic projection",
                        node: Some(("when_event", 6..26)),
                        document: None,
                    },
                    AssessmentView {
                        axis: AssessmentAxis::Owner,
                        reason: "Selected local or wrapper form awaits owner projection",
                        node: Some(("when_event", 6..26)),
                        document: Some(0),
                    },
                ],
                evidence: vec![],
            })
        }

        (b"# doc \\\nwhen HTTP_REQUEST {}\n", false) => Some(View {
            owners: vec![("source_file", 0..29)],
            documents: vec![DocumentView {
                role: DocumentRole::LeadingComment,
                composition: Composition::Single,
                fragments: vec![0..7],
                text: Some("doc \\".to_owned()),
                unavailable: None,
                mappings: vec![(0..5, Some(2..7))],
            }],
            associations: vec![AssociationView {
                document: 0,
                resolution: Resolution::Unresolved(UnresolvedReason::GrammarBoundary),
                binding: Some(("when_event", 8..28)),
                scope: ("source_file", 0..29),
                owners: vec![],
            }],
            assessments: vec![
                AssessmentView {
                    axis: AssessmentAxis::Owner,
                    reason: "Recognized declaration requires a semantic projection",
                    node: Some(("when_event", 8..28)),
                    document: None,
                },
                AssessmentView {
                    axis: AssessmentAxis::Owner,
                    reason: "Selected local or wrapper form awaits owner projection",
                    node: Some(("when_event", 8..28)),
                    document: Some(0),
                },
            ],
            evidence: vec![],
        }),

        _ => None,
    }
}
