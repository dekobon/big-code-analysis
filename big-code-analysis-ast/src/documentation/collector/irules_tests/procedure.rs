use super::*;

#[allow(clippy::too_many_lines)] // Complete expected facts for one group of source inputs.
pub(super) fn expected(source: &[u8], retain: bool) -> Option<View> {
    match (source, retain) {
        (b"# doc\nproc \"f\" {} {}\n" | b"# doc\nproc {f} {} {}\n", false) => Some(View {
            owners: vec![("source_file", 0..21)],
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
                resolution: Resolution::Unresolved(UnresolvedReason::Dynamic),
                binding: Some(("procedure", 6..20)),
                scope: ("source_file", 0..21),
                owners: vec![],
            }],
            assessments: vec![
                AssessmentView {
                    axis: AssessmentAxis::Owner,
                    reason: "Recognized declaration requires a semantic projection",
                    node: Some(("procedure", 6..20)),
                    document: None,
                },
                AssessmentView {
                    axis: AssessmentAxis::Owner,
                    reason: "Selected local or wrapper form awaits owner projection",
                    node: Some(("procedure", 6..20)),
                    document: Some(0),
                },
            ],
            evidence: vec![],
        }),

        (b"# doc\nproc $name {} {}\n" | b"# doc\nproc f$x {} {}\n", false) => Some(View {
            owners: vec![("source_file", 0..source.len())],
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
                resolution: Resolution::Unresolved(UnresolvedReason::Dynamic),
                binding: Some(("procedure", 6..source.len() - 1)),
                scope: ("source_file", 0..source.len()),
                owners: vec![],
            }],
            assessments: vec![
                AssessmentView {
                    axis: AssessmentAxis::Owner,
                    reason: "Recognized declaration requires a semantic projection",
                    node: Some(("procedure", 6..source.len() - 1)),
                    document: None,
                },
                AssessmentView {
                    axis: AssessmentAxis::Owner,
                    reason: "Selected local or wrapper form awaits owner projection",
                    node: Some(("procedure", 6..source.len() - 1)),
                    document: Some(0),
                },
            ],
            evidence: vec![],
        }),

        // Tcl defines `f`; the grammar reads a recovery node, behind which the row of
        // `proc` is found.
        (b"# doc\nproc f \"a b\" {}\n", true) => Some(View {
            owners: vec![("source_file", 0..22)],
            documents: vec![],
            associations: vec![],
            assessments: vec![AssessmentView {
                axis: AssessmentAxis::Occurrence,
                reason: HIDDEN,
                node: Some(("ERROR", 6..21)),
                document: None,
            }],
            evidence: vec![(CandidateDisposition::Unattached, 0..5)],
        }),

        (b"# doc\nproc f args {}\n", false) => Some(View {
            owners: vec![("source_file", 0..21), ("procedure", 6..20)],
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
                binding: Some(("procedure", 6..20)),
                scope: ("source_file", 0..21),
                owners: vec![("procedure", 6..20)],
            }],
            assessments: vec![],
            evidence: vec![],
        }),

        (b"# doc\nproc f x {}\n", false) => Some(View {
            owners: vec![("source_file", 0..18), ("procedure", 6..17)],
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
                binding: Some(("procedure", 6..17)),
                scope: ("source_file", 0..18),
                owners: vec![("procedure", 6..17)],
            }],
            assessments: vec![],
            evidence: vec![],
        }),

        (b"# doc\nproc f {} {\nset x ]\n}\n# next\nwhen HTTP_REQUEST {}\n", false) => Some(View {
            owners: vec![("source_file", 0..56), ("when_event", 35..55)],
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
                    fragments: vec![28..34],
                    text: Some("next".to_owned()),
                    unavailable: None,
                    mappings: vec![(0..4, Some(30..34))],
                },
            ],
            associations: vec![
                AssociationView {
                    document: 0,
                    resolution: Resolution::Unresolved(UnresolvedReason::GrammarBoundary),
                    binding: Some(("procedure", 6..27)),
                    scope: ("source_file", 0..56),
                    owners: vec![],
                },
                AssociationView {
                    document: 1,
                    resolution: Resolution::Resolved,
                    binding: Some(("when_event", 35..55)),
                    scope: ("source_file", 0..56),
                    owners: vec![("when_event", 35..55)],
                },
            ],
            assessments: vec![
                AssessmentView {
                    axis: AssessmentAxis::Owner,
                    reason: "Recognized declaration requires a semantic projection",
                    node: Some(("procedure", 6..27)),
                    document: None,
                },
                AssessmentView {
                    axis: AssessmentAxis::Owner,
                    reason: "Selected local or wrapper form awaits owner projection",
                    node: Some(("procedure", 6..27)),
                    document: Some(0),
                },
            ],
            evidence: vec![],
        }),

        (b"# doc\nproc f {} {}\n", false) => Some(View {
            owners: vec![("source_file", 0..19), ("procedure", 6..18)],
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
                binding: Some(("procedure", 6..18)),
                scope: ("source_file", 0..19),
                owners: vec![("procedure", 6..18)],
            }],
            assessments: vec![],
            evidence: vec![],
        }),

        (b"# doc\nproc f\\ g {} {}\n", false) => Some(View {
            owners: vec![("source_file", 0..22), ("procedure", 6..21)],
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
                binding: Some(("procedure", 6..21)),
                scope: ("source_file", 0..22),
                owners: vec![("procedure", 6..21)],
            }],
            assessments: vec![],
            evidence: vec![],
        }),

        (b"# doc\n{proc} f {} {}\n" | b"# doc\n{when} f {} {}\n", true) => Some(View {
            owners: vec![("source_file", 0..21)],
            documents: vec![],
            associations: vec![],
            assessments: vec![],
            evidence: vec![(CandidateDisposition::Unattached, 0..5)],
        }),

        _ => None,
    }
}
