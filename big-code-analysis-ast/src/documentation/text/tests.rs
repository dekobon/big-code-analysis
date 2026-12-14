#![allow(clippy::similar_names)]

use super::*;
use crate::documentation::budget::{CollectionBudget, NoBudget};
use crate::documentation::{CompleteText, OriginView, TextRangeError};
use crate::{AnyParser, LANG};

fn complete<'i, 's>(content: &'i Content<'s>) -> CompleteText<'i, 's> {
    content
        .complete()
        .unwrap_or_else(|| panic!("expected complete local text, got {content:?}"))
}

#[cfg(feature = "rust")]
#[test]
fn copied_decoded_expanded_and_synthetic_origins_keep_exact_responsibility() {
    let source = b"abcX\\x40Y\t";
    let parser = AnyParser::parse(LANG::Rust, source.to_vec(), None, None).unwrap();
    let context = SourceContext::new(parser.ts_tree(), source);
    let mut builder = TextBuilder::default();
    builder.source(&context, 0..3, &NoBudget).unwrap();
    builder
        .transformed(
            "@",
            Origin::Decoded(context.pieces(4..8).unwrap()),
            &NoBudget,
        )
        .unwrap();
    builder
        .transformed(
            "   ",
            Origin::Expanded(context.pieces(9..10).unwrap()),
            &NoBudget,
        )
        .unwrap();
    builder
        .transformed("\n", Origin::Synthetic, &NoBudget)
        .unwrap();
    let content = builder.finish();
    let view = complete(&content);
    assert_eq!(view.text(), "abc@   \n");
    let portions: Vec<_> = view.origins(1..8).unwrap().collect();
    assert_eq!(portions.len(), 4);
    assert_eq!(portions[0].output().range(), 1..3);
    let OriginView::Copied(piece) = portions[0].origin() else {
        panic!("copied origin")
    };
    assert_eq!(piece.range(), 1..3);
    assert_eq!(piece.bytes(), b"bc");
    let OriginView::Decoded(pieces) = portions[1].origin() else {
        panic!("decoded origin")
    };
    assert_eq!(pieces[0].range(), 4..8);
    assert_eq!(pieces[0].bytes(), b"\\x40");
    let portion = view.origins(5..6).unwrap().next().unwrap();
    let OriginView::Expanded(pieces) = portion.origin() else {
        panic!("expanded origin")
    };
    assert_eq!(pieces[0].range(), 9..10);
    assert_eq!(pieces[0].bytes(), b"\t");
    assert_eq!(portions[3].origin(), &OriginView::Synthetic);
    assert_eq!(portions[3].output().range(), 7..8);
}

#[cfg(feature = "rust")]
#[test]
fn transformed_queries_return_every_disjoint_responsible_piece() {
    let source = b"abcdefgh";
    let parser = AnyParser::parse(LANG::Rust, source.to_vec(), None, None).unwrap();
    let context = SourceContext::new(parser.ts_tree(), source);
    let pieces = || {
        SourcePieces::from_included_pieces(vec![
            context.pieces(0..2).unwrap().pieces()[0].clone(),
            context.pieces(5..8).unwrap().pieces()[0].clone(),
        ])
    };
    let mut builder = TextBuilder::default();
    builder
        .transformed("é", Origin::Decoded(pieces()), &NoBudget)
        .unwrap();
    builder
        .transformed("   ", Origin::Expanded(pieces()), &NoBudget)
        .unwrap();
    let content = builder.finish();
    let view = complete(&content);
    for range in [0..2, 3..4] {
        let part = view.origins(range.clone()).unwrap().next().unwrap();
        assert_eq!(part.output().range(), range);
        let (OriginView::Decoded(pieces) | OriginView::Expanded(pieces)) = part.origin() else {
            panic!("transformed")
        };
        assert_eq!(pieces.len(), 2);
        assert_eq!(pieces[0].range(), 0..2);
        assert_eq!(pieces[1].range(), 5..8);
        assert_eq!(pieces[0].bytes(), b"ab");
        assert_eq!(pieces[1].bytes(), b"fgh");
    }
}

#[cfg(feature = "rust")]
#[test]
fn utf8_carry_and_invalid_source_are_not_lossily_decoded() {
    let source = format!("{}é🦀", "a".repeat(BYTE_INTERVAL - 1));
    let parser = AnyParser::parse(LANG::Rust, source.as_bytes().to_vec(), None, None).unwrap();
    let context = SourceContext::new(parser.ts_tree(), source.as_bytes());
    let mut builder = TextBuilder::default();
    builder
        .source(&context, 0..source.len(), &NoBudget)
        .unwrap();
    let content = builder.finish();
    let view = complete(&content);
    assert_eq!(view.text(), source);
    assert_eq!(view.mappings().len(), 1);
    assert_eq!(
        view.origins(BYTE_INTERVAL..BYTE_INTERVAL + 1).unwrap_err(),
        TextRangeError::ScalarBoundary
    );
    let mut builder = TextBuilder::default();
    assert!(matches!(
        builder.append_utf8(b"a\xffb", &NoBudget),
        Err(TextError::Unavailable(UnavailableReason::InvalidEncoding))
    ));
}

#[test]
fn late_and_empty_queries_do_not_scan_or_copy_preceding_runs() {
    let mut builder = TextBuilder::default();
    for _ in 0..4096 {
        builder
            .transformed("a", Origin::Synthetic, &NoBudget)
            .unwrap();
    }
    let content = builder.finish();
    let view = complete(&content);
    let before = crate::documentation::content::map_searches::observed();
    let portions: Vec<_> = view.origins(4095..4096).unwrap().collect();
    assert_eq!(portions.len(), 1);
    assert_eq!(portions[0].output().range(), 4095..4096);
    // expected: Rust slice::partition_point performs log2(4096) + 1 comparisons.
    assert_eq!(
        crate::documentation::content::map_searches::observed() - before,
        13
    );
    let before = crate::documentation::content::map_searches::observed();
    assert_eq!(view.origins(4096..4096).unwrap().count(), 0);
    assert_eq!(
        crate::documentation::content::map_searches::observed() - before,
        0
    );
    assert_eq!(
        view.origins(4097..4097).unwrap_err(),
        TextRangeError::Bounds
    );
}

#[test]
fn active_text_cancellation_is_an_error_and_the_next_operation_succeeds() {
    let cancel = crate::cancel::ParseCancel::new();
    cancel.cancel();
    let mut builder = TextBuilder::default();
    let result = cancel.run(|| builder.append_utf8(b"audit", &CollectionBudget::default()));
    assert!(matches!(
        result,
        Err(TextError::Source(SourceError::Cancelled))
    ));
    builder
        .append_utf8(b"audit", &CollectionBudget::default())
        .unwrap();
    assert_eq!(builder.text, "audit");
}

#[cfg(feature = "rust")]
#[test]
fn comment_cleanup_preserves_markup_hard_breaks_and_phase_two_splices() {
    use crate::documentation::{FragmentForm, Profile};
    for (profile, source, expected) in [
        (Profile::Jsdoc, "/**\n * a  \n *   b\n */", "a  \n  b"),
        (Profile::Javadoc, "/**/", ""),
        (Profile::Javadoc, "////", "/"),
        (Profile::Rust, "/*!*/", ""),
        (Profile::Rust, "/**\n * a  \n *   b\n */", "a  \n  b"),
        (Profile::GoDoc, "/* a\n * b */", "a\n * b"),
        (Profile::Doxygen, "///a\\\nb", "ab"),
        (Profile::Doxygen, "/**a\\\r\nb*/", "ab"),
        (Profile::Doxygen, "///a\\\\\nb", "a\\b"),
        (Profile::CsharpXml, "///a\\\nb", "a\\\nb"),
        (Profile::Ldoc, "--[==[-audit]==]", "audit"),
        (Profile::Yard, "=begin\naudit\n=end", "audit"),
        // `on_comment` strips `^(#+)\s{0,1}`: one blank of any kind, a tab included.
        (Profile::Yard, "#\tx", "x"),
        (Profile::Yard, "##\t x", " x"),
    ] {
        let parser = AnyParser::parse(LANG::Rust, source.as_bytes().to_vec(), None, None).unwrap();
        let context = SourceContext::new(parser.ts_tree(), source.as_bytes());
        let fragment = crate::documentation::Fragment {
            source: context.pieces(0..source.len()).unwrap(),
            node: None,
            form: FragmentForm::Comment,
        };
        let content = comments::render(profile, &context, &[&fragment], &NoBudget).unwrap();
        let view = complete(&content);
        assert_eq!(view.text(), expected, "{profile:?}: {source:?}");
        let portions: Vec<_> = view.origins(0..view.text().len()).unwrap().collect();
        let mut offset = 0;
        for portion in portions {
            assert_eq!(portion.output().range().start, offset);
            offset = portion.output().range().end;
            if let OriginView::Copied(piece) = portion.origin() {
                assert_eq!(
                    piece.bytes(),
                    &view.text().as_bytes()[portion.output().range()]
                );
                assert_eq!(piece.bytes(), &source.as_bytes()[piece.range()]);
            }
        }
        assert_eq!(offset, expected.len());
    }
}

#[cfg(feature = "rust")]
#[test]
fn copied_utf8_scalar_can_cross_adjacent_included_pieces() {
    let source = "é".as_bytes();
    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(&LANG::Rust.tree_sitter_language().unwrap())
        .unwrap();
    parser
        .set_included_ranges(&[
            tree_sitter::Range {
                start_byte: 0,
                end_byte: 1,
                start_point: tree_sitter::Point::new(0, 0),
                end_point: tree_sitter::Point::new(0, 1),
            },
            tree_sitter::Range {
                start_byte: 1,
                end_byte: 2,
                start_point: tree_sitter::Point::new(0, 1),
                end_point: tree_sitter::Point::new(0, 2),
            },
        ])
        .unwrap();
    let tree = parser.parse(source, None).unwrap();
    let context = SourceContext::new(&tree, source);
    let pieces = context.pieces(0..2).unwrap();
    assert_eq!(pieces.pieces().len(), 2);
    let mut builder = TextBuilder::default();
    builder.copied(&pieces, &NoBudget).unwrap();
    let content = builder.finish();
    let view = complete(&content);
    assert_eq!(view.text(), "é");
    // One run names both pieces, so no output range ends inside the scalar.
    let portions: Vec<_> = view.origins(0..2).unwrap().collect();
    assert_eq!(portions.len(), 1);
    assert_eq!(portions[0].output().range(), 0..2);
    let OriginView::Decoded(pieces) = portions[0].origin() else {
        panic!("one decoded run, found {:?}", portions[0].origin())
    };
    let ranges: Vec<_> = pieces.iter().map(SourcePiece::range).collect();
    assert_eq!(ranges, [0..1, 1..2]);
    assert_eq!(
        view.origins(0..1).unwrap_err(),
        TextRangeError::ScalarBoundary
    );
}

#[cfg(feature = "rust")]
#[test]
fn divided_scalars_map_as_whole_runs_and_copied_bytes_around_them_stay_copied() {
    /// One mapping: its output, its decoded piece ranges (`None` when copied)
    /// and the source span it covers.
    type DividedRun = (Range<usize>, Option<Vec<Range<usize>>>, Range<usize>);
    /// A source, its included ranges and every run its copy maps.
    type Case<'a> = (&'a str, &'a [Range<usize>], &'a [DividedRun]);
    // The source is copied verbatim, so output and source coordinates coincide.
    let cases: [Case<'_>; 3] = [
        // A four-byte scalar spread over four pieces, ASCII on either side.
        (
            "a\u{1f600}b",
            &[0..2, 2..3, 3..4, 4..6],
            &[
                (0..1, None, 0..1),
                (1..5, Some(vec![1..2, 2..3, 3..4, 4..5]), 1..5),
                (5..6, None, 5..6),
            ],
        ),
        // The middle piece finishes one scalar and starts the next.
        (
            "éxé",
            &[0..1, 1..4, 4..5],
            &[
                (0..2, Some(vec![0..1, 1..2]), 0..2),
                (2..3, None, 2..3),
                (3..5, Some(vec![3..4, 4..5]), 3..5),
            ],
        ),
        // The scalar ends exactly where its second piece does.
        (
            "xé",
            &[0..2, 2..3],
            &[(0..1, None, 0..1), (1..3, Some(vec![1..2, 2..3]), 1..3)],
        ),
    ];
    for (source, included, expected) in cases {
        let bytes = source.as_bytes();
        let ranges: Vec<_> = included
            .iter()
            .map(|range| tree_sitter::Range {
                start_byte: range.start,
                end_byte: range.end,
                start_point: tree_sitter::Point::new(0, range.start),
                end_point: tree_sitter::Point::new(0, range.end),
            })
            .collect();
        let mut parser = tree_sitter::Parser::new();
        parser
            .set_language(&LANG::Rust.tree_sitter_language().unwrap())
            .unwrap();
        parser.set_included_ranges(&ranges).unwrap();
        let tree = parser.parse(bytes, None).unwrap();
        let context = SourceContext::new(&tree, bytes);
        let pieces = context.pieces(0..bytes.len()).unwrap();
        assert_eq!(pieces.pieces().len(), included.len(), "{source:?}");
        let mut builder = TextBuilder::default();
        builder.copied(&pieces, &NoBudget).unwrap();
        let content = builder.finish();
        let view = complete(&content);
        assert_eq!(view.text(), source);
        let actual: Vec<DividedRun> = view
            .mappings()
            .iter()
            .map(|mapping| match &mapping.origin {
                Origin::Copied(piece) => (mapping.output.range(), None, piece.range()),
                Origin::Decoded(pieces) => {
                    let ranges: Vec<_> = pieces.pieces().iter().map(SourcePiece::range).collect();
                    let span = ranges[0].start..ranges[ranges.len() - 1].end;
                    (mapping.output.range(), Some(ranges), span)
                }
                other => panic!("{source:?}: unexpected origin {other:?}"),
            })
            .collect();
        assert_eq!(actual, expected, "{source:?}");
        for mapping in view.mappings() {
            let range = mapping.output.range();
            assert!(source.is_char_boundary(range.start) && source.is_char_boundary(range.end));
        }
    }
}

#[cfg(feature = "rust")]
#[test]
fn rust_cleanup_keeps_unicode_blank_lines_and_removes_only_assembly_newline() {
    for (source, expected) in [
        ("/**\n * a  \n *   b\n */\nfn f() {}", "a  \n  b"),
        ("///   a\n///\u{a0}\n///     b\nfn f() {}", "a\n\u{a0}\n  b"),
        ("/**a /* nested */ b*/\nfn f() {}", "a /* nested */ b"),
        ("/**a\n\n*/\nfn f() {}", "a\n"),
        ("/**\n\n*/\nfn f() {}", ""),
        ("/**\n *a\n *b\n */\nfn f() {}", "*a\n*b"),
        ("/**\n * a\n ***/\nfn f() {}", " a\n*"),
    ] {
        let parser = AnyParser::parse(LANG::Rust, source.as_bytes().to_vec(), None, None).unwrap();
        let index = parser
            .documentation(
                &crate::documentation::DocumentationContext::default(),
                &crate::documentation::DocumentationOptions::default(),
            )
            .unwrap();
        let document = index.documents().next().unwrap();
        assert_eq!(
            index.complete_text(document).unwrap().unwrap().text(),
            expected,
            "{source}"
        );
    }
}

#[cfg(feature = "rust")]
#[test]
fn multi_piece_copy_validates_each_buffer_once() {
    #[derive(Default)]
    struct Counting {
        bytes: std::cell::Cell<usize>,
        steps: std::cell::Cell<usize>,
        checkpoints: std::cell::Cell<usize>,
    }
    impl WorkBudget for Counting {
        type Error = SourceError;
        fn checkpoint(&self) -> Result<(), SourceError> {
            self.checkpoints.set(self.checkpoints.get() + 1);
            Ok(())
        }
        fn step(&self) -> Result<(), SourceError> {
            self.steps.set(self.steps.get() + 1);
            Ok(())
        }
        fn bytes(&self, count: usize) -> Result<(), SourceError> {
            self.bytes.set(self.bytes.get() + count);
            Ok(())
        }
    }
    // `xé` with the scalar divided between two included pieces.
    let source = "xé".as_bytes();
    let point = |at| tree_sitter::Point::new(0, at);
    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(&LANG::Rust.tree_sitter_language().unwrap())
        .unwrap();
    parser
        .set_included_ranges(&[
            tree_sitter::Range {
                start_byte: 0,
                end_byte: 2,
                start_point: point(0),
                end_point: point(2),
            },
            tree_sitter::Range {
                start_byte: 2,
                end_byte: 3,
                start_point: point(2),
                end_point: point(3),
            },
        ])
        .unwrap();
    let tree = parser.parse(source, None).unwrap();
    let context = SourceContext::new(&tree, source);
    let pieces = context.pieces(0..3).unwrap();
    assert_eq!(pieces.pieces().len(), 2);
    let budget = Counting::default();
    let copies = copy_chunks::observed();
    let mut builder = TextBuilder::default();
    builder.copied(&pieces, &budget).unwrap();
    assert_eq!(complete(&builder.finish()).text(), "xé");
    // expected: piece 0 (`x` and the lead byte of `é`) reads 2 bytes, validates
    // the 2-byte buffer and appends `x` (1); piece 1 reads 1 byte, validates the
    // 2-byte buffer and appends `é` (2). 2 + 2 + 1 + 1 + 2 + 2 = 10 bytes, with
    // one read, one validation and one append checkpoint per piece. Each
    // appended text is charged once, after the one validation of its buffer.
    assert_eq!(
        (
            budget.bytes.get(),
            budget.steps.get(),
            budget.checkpoints.get()
        ),
        (10, 2, 6)
    );
    assert_eq!(copy_chunks::observed() - copies, 2);
}

#[cfg(feature = "rust")]
#[test]
fn rust_comment_inputs_are_charged_one_step_each_before_preparation() {
    /// Counts `step` and `bytes` calls, keeps their order, and fails every step from
    /// the `fail_at`-th on.
    #[derive(Default)]
    struct OrderedCharges {
        made: std::cell::RefCell<Vec<char>>,
        fail_at: Option<usize>,
    }

    impl WorkBudget for OrderedCharges {
        type Error = SourceError;
        fn checkpoint(&self) -> Result<(), SourceError> {
            Ok(())
        }
        fn step(&self) -> Result<(), SourceError> {
            let mut made = self.made.borrow_mut();
            made.push('s');
            let steps = made.iter().filter(|&&charge| charge == 's').count();
            if self.fail_at.is_some_and(|at| steps >= at) {
                Err(SourceError::Cancelled)
            } else {
                Ok(())
            }
        }
        fn bytes(&self, count: usize) -> Result<(), SourceError> {
            self.made
                .borrow_mut()
                .extend(std::iter::repeat_n('b', count));
            Ok(())
        }
    }
    use crate::documentation::{FragmentForm, Profile};
    for rows in [1, 4, 64] {
        let source = "///a\n".repeat(rows);
        let parser = AnyParser::parse(LANG::Rust, source.as_bytes().to_vec(), None, None).unwrap();
        let context = SourceContext::new(parser.ts_tree(), source.as_bytes());
        let owned: Vec<_> = (0..rows)
            .map(|row| crate::documentation::Fragment {
                source: context.pieces(5 * row..5 * row + 4).unwrap(),
                node: None,
                form: FragmentForm::Comment,
            })
            .collect();
        let fragments: Vec<_> = owned.iter().collect();
        let budget = OrderedCharges::default();
        let content = comments::render(Profile::Rust, &context, &fragments, &budget).unwrap();
        assert_eq!(complete(&content).text(), vec!["a"; rows].join("\n"));
        let made = budget.made.into_inner();
        // expected: one step for each fragment made an input, then the loop
        // that prepares them, whose first charge is its own step for the first
        // input: `rows + 1` steps before any byte is read.
        let leading = made.iter().take_while(|&&charge| charge == 's').count();
        assert_eq!(leading, rows + 1, "{rows}");
        // expected: the conversion is the only work the entry adds to the
        // Rust renderer given the same inputs: exactly one step per fragment.
        let inputs: Vec<_> = fragments
            .iter()
            .map(|&fragment| rust::Input::Comment(fragment))
            .collect();
        let direct = OrderedCharges::default();
        rust::render(&context, &inputs, &direct).unwrap();
        let direct = direct.made.into_inner();
        let count = |made: &[char], kind| made.iter().filter(|&&charge| charge == kind).count();
        assert_eq!(count(&made, 's') - count(&direct, 's'), rows, "{rows}");
        assert_eq!(count(&made, 'b'), count(&direct, 'b'), "{rows}");
        // expected: a budget that stops at the first conversion step, or at
        // the last, stops before any fragment is prepared or any text copied:
        // that many steps and no byte.
        for fail_at in [1, rows] {
            let stopped = OrderedCharges {
                fail_at: Some(fail_at),
                ..OrderedCharges::default()
            };
            let result = comments::render(Profile::Rust, &context, &fragments, &stopped);
            assert!(
                matches!(result, Err(TextError::Source(SourceError::Cancelled))),
                "{rows}"
            );
            assert_eq!(stopped.made.into_inner(), vec!['s'; fail_at], "{rows}");
        }
    }
}

/// After a prefix the builder already holds, a copy whose first piece is
/// longer than one copy chunk and whose four-byte scalar starts on the last
/// byte of that chunk and runs on over two more pieces.
#[cfg(feature = "rust")]
#[test]
#[allow(clippy::single_range_in_vec_init)] // A run's pieces, one piece for a copied run.
fn a_scalar_across_a_chunk_and_pieces_is_one_run_after_a_prefix() {
    let scalar = COPY_CHUNK - 1;
    let source = format!("{}\u{1f600}b", "a".repeat(scalar));
    let bytes = source.as_bytes();
    // Piece 0 ends after the scalar's second byte, so its chunk boundary at
    // COPY_CHUNK falls between the scalar's first and second bytes; pieces 1
    // and 2 hold its third byte, and its fourth with the `b`.
    let included = [
        0..scalar + 2,
        scalar + 2..scalar + 3,
        scalar + 3..bytes.len(),
    ];
    assert!(included[0].len() > COPY_CHUNK);
    let ranges: Vec<_> = included
        .iter()
        .map(|range| tree_sitter::Range {
            start_byte: range.start,
            end_byte: range.end,
            start_point: tree_sitter::Point::new(0, range.start),
            end_point: tree_sitter::Point::new(0, range.end),
        })
        .collect();
    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(&LANG::Rust.tree_sitter_language().unwrap())
        .unwrap();
    parser.set_included_ranges(&ranges).unwrap();
    let tree = parser.parse(bytes, None).unwrap();
    let context = SourceContext::new(&tree, bytes);
    let pieces = context.pieces(0..bytes.len()).unwrap();
    assert_eq!(pieces.pieces().len(), 3);
    let mut builder = TextBuilder::default();
    builder
        .transformed("pré", Origin::Synthetic, &NoBudget)
        .unwrap();
    let prefix = "pré".len();
    let appends = copy_chunks::observed();
    builder.copied(&pieces, &NoBudget).unwrap();
    // expected: the first chunk appends the `a` run and carries the scalar's
    // first byte; the second chunk and piece 1 complete nothing; piece 2
    // appends the scalar and the `b`: two appends.
    assert_eq!(copy_chunks::observed() - appends, 2);
    let content = builder.finish();
    let view = complete(&content);
    assert_eq!(view.text(), format!("pré{source}"));
    let runs: Vec<_> = view
        .mappings()
        .iter()
        .map(|mapping| {
            let (kind, pieces) = match &mapping.origin {
                Origin::Copied(piece) => ("copied", vec![piece.range()]),
                Origin::Decoded(pieces) => (
                    "decoded",
                    pieces.pieces().iter().map(SourcePiece::range).collect(),
                ),
                Origin::Synthetic => ("synthetic", Vec::new()),
                Origin::Expanded(_) => panic!("no expansion"),
            };
            (mapping.output.range(), kind, pieces)
        })
        .collect();
    // expected: the prefix; the `a` run copied from piece 0; the scalar as
    // one decoded run naming the slice of each piece that holds its bytes
    // (two bytes of piece 0, piece 1, one byte of piece 2); the `b` copied
    // from the rest of piece 2. Output is the source shifted by the prefix.
    let at = |offset: usize| prefix + offset;
    assert_eq!(
        runs,
        [
            (0..prefix, "synthetic", vec![]),
            (at(0)..at(scalar), "copied", vec![0..scalar]),
            (
                at(scalar)..at(scalar + 4),
                "decoded",
                vec![
                    scalar..scalar + 2,
                    scalar + 2..scalar + 3,
                    scalar + 3..scalar + 4
                ],
            ),
            (
                at(scalar + 4)..at(scalar + 5),
                "copied",
                vec![scalar + 4..scalar + 5],
            ),
        ]
    );
    // expected: the runs partition the text, each starts and ends on a
    // scalar boundary, and each copied run spells its source bytes.
    let mut end = 0;
    for mapping in view.mappings() {
        let range = mapping.output.range();
        assert_eq!(range.start, end);
        assert!(view.text().is_char_boundary(range.start));
        assert!(view.text().is_char_boundary(range.end));
        if let Origin::Copied(piece) = &mapping.origin {
            assert_eq!(piece.bytes(), &view.text().as_bytes()[range.clone()]);
        }
        end = range.end;
    }
    assert_eq!(end, view.text().len());
}
