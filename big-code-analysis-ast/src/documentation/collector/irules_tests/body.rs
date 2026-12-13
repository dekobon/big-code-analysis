use super::*;

#[allow(clippy::too_many_lines)] // Complete expected facts for one group of source inputs.
pub(super) fn expected(source: &[u8], retain: bool) -> Option<View> {
    match (source, retain) {
        (b"# lead\nwhen HTTP_REQUEST {\n# body\n}\n", true) => Some(View {
            owners: vec![("source_file", 0..36), ("when_event", 7..35)],
            documents: vec![DocumentView {
                role: DocumentRole::LeadingComment,
                composition: Composition::Single,
                fragments: vec![0..6],
                text: Some("lead".to_owned()),
                unavailable: None,
                mappings: vec![(0..4, Some(2..6))],
            }],
            associations: vec![AssociationView {
                document: 0,
                resolution: Resolution::Resolved,
                binding: Some(("when_event", 7..35)),
                scope: ("source_file", 0..36),
                owners: vec![("when_event", 7..35)],
            }],
            assessments: vec![AssessmentView {
                axis: AssessmentAxis::Occurrence,
                reason: "Initial iRules body block awaits source documentation support",
                node: Some(("comment", 27..33)),
                document: None,
            }],
            evidence: vec![],
        }),

        // Blank rows may precede the initial block, as they may precede Tcl's lead block.
        (b"when HTTP_REQUEST {\n\n# late\n}\n", true) => Some(View {
            owners: vec![("source_file", 0..30), ("when_event", 0..29)],
            documents: vec![],
            associations: vec![],
            assessments: vec![AssessmentView {
                axis: AssessmentAxis::Occurrence,
                reason: "Initial iRules body block awaits source documentation support",
                node: Some(("comment", 21..27)),
                document: None,
            }],
            evidence: vec![],
        }),

        (b"when HTTP_REQUEST {\n# a\n# b\n}\n", true) => Some(View {
            owners: vec![("source_file", 0..30), ("when_event", 0..29)],
            documents: vec![],
            associations: vec![],
            assessments: vec![AssessmentView {
                axis: AssessmentAxis::Occurrence,
                reason: "Initial iRules body block awaits source documentation support",
                node: Some(("comment", 20..23)),
                document: None,
            }],
            evidence: vec![],
        }),

        (b"when HTTP_REQUEST {\n# a \\\n# b\n}\n", true) => Some(View {
            owners: vec![("source_file", 0..32), ("when_event", 0..31)],
            documents: vec![],
            associations: vec![],
            assessments: vec![AssessmentView {
                axis: AssessmentAxis::Occurrence,
                reason: "Initial iRules body block awaits source documentation support",
                node: Some(("comment", 20..25)),
                document: None,
            }],
            evidence: vec![],
        }),

        (b"when HTTP_REQUEST {\n# body\n}\n", true) => Some(View {
            owners: vec![("source_file", 0..29), ("when_event", 0..28)],
            documents: vec![],
            associations: vec![],
            assessments: vec![AssessmentView {
                axis: AssessmentAxis::Occurrence,
                reason: "Initial iRules body block awaits source documentation support",
                node: Some(("comment", 20..26)),
                document: None,
            }],
            evidence: vec![],
        }),

        (b"when HTTP_REQUEST {\n# inside\n}\n", true) => Some(View {
            owners: vec![("source_file", 0..31), ("when_event", 0..30)],
            documents: vec![],
            associations: vec![],
            assessments: vec![AssessmentView {
                axis: AssessmentAxis::Occurrence,
                reason: "Initial iRules body block awaits source documentation support",
                node: Some(("comment", 20..28)),
                document: None,
            }],
            evidence: vec![],
        }),

        (b"when HTTP_REQUEST {\nif {1} {\n# deep\n}\n}\n# top\nset x 1\n", true) => Some(View {
            owners: vec![("source_file", 0..54), ("when_event", 0..39)],
            documents: vec![],
            associations: vec![],
            assessments: vec![],
            evidence: vec![
                (CandidateDisposition::Unattached, 29..35),
                (CandidateDisposition::Unattached, 40..45),
            ],
        }),

        (b"when HTTP_REQUEST {\nif {1} {\n# note\nset x 1\n}\n}\n", true) => Some(View {
            owners: vec![("source_file", 0..48), ("when_event", 0..47)],
            documents: vec![],
            associations: vec![],
            assessments: vec![],
            evidence: vec![(CandidateDisposition::Unattached, 29..35)],
        }),

        // expected: the body text starts after `{` at 18, so its first row is `# a` (20..23).
        (b"when HTTP_REQUEST { # a\n}\n", true) => Some(View {
            owners: vec![("source_file", 0..26), ("when_event", 0..25)],
            documents: vec![],
            associations: vec![],
            assessments: vec![AssessmentView {
                axis: AssessmentAxis::Occurrence,
                reason: "Initial iRules body block awaits source documentation support",
                node: Some(("comment", 20..23)),
                document: None,
            }],
            evidence: vec![],
        }),

        // expected: `{` at 18, then `# a` (19..22) and `# b` (23..26) on the next row.
        (b"when HTTP_REQUEST {# a\n# b\n}\n", true) => Some(View {
            owners: vec![("source_file", 0..29), ("when_event", 0..28)],
            documents: vec![],
            associations: vec![],
            assessments: vec![AssessmentView {
                axis: AssessmentAxis::Occurrence,
                reason: "Initial iRules body block awaits source documentation support",
                node: Some(("comment", 19..22)),
                document: None,
            }],
            evidence: vec![],
        }),

        // Tcl joins a backslash and the line end after it into one blank, also inside
        // braces: `info body` of `proc f {} { \<LF># doc<LF>set x 1<LF>}` is
        // `  # doc\nset x 1\n` (tclsh 8.6.12, LF and CR LF alike), so `# doc` is the first
        // row of the body text. expected: `{` at 18, the backslash at 20, `# doc` 22..27.
        (b"when HTTP_REQUEST { \\\n# doc\nset x 1\n}\n", true) => Some(View {
            owners: vec![("source_file", 0..38), ("when_event", 0..37)],
            documents: vec![],
            associations: vec![],
            assessments: vec![AssessmentView {
                axis: AssessmentAxis::Occurrence,
                reason: "Initial iRules body block awaits source documentation support",
                node: Some(("comment", 22..27)),
                document: None,
            }],
            evidence: vec![],
        }),

        // expected: the CR LF twin; `# doc` is 23..28 and its node holds the CR.
        (b"when HTTP_REQUEST { \\\r\n# doc\r\nset x 1\r\n}\r\n", true) => Some(View {
            owners: vec![("source_file", 0..42), ("when_event", 0..40)],
            documents: vec![],
            associations: vec![],
            assessments: vec![AssessmentView {
                axis: AssessmentAxis::Occurrence,
                reason: "Initial iRules body block awaits source documentation support",
                node: Some(("comment", 23..29)),
                document: None,
            }],
            evidence: vec![],
        }),

        // expected: the backslash right after the brace, before CR LF; `# doc` is 22..27.
        (b"when HTTP_REQUEST {\\\r\n# doc\r\nset x 1\r\n}\r\n", true) => Some(View {
            owners: vec![("source_file", 0..41), ("when_event", 0..39)],
            documents: vec![],
            associations: vec![],
            assessments: vec![AssessmentView {
                axis: AssessmentAxis::Occurrence,
                reason: "Initial iRules body block awaits source documentation support",
                node: Some(("comment", 22..28)),
                document: None,
            }],
            evidence: vec![],
        }),

        _ => None,
    }
}
