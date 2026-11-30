use big_code_analysis_ast::documentation::{
    CompleteText, Document, DocumentationIndex, FactRef, Origin, OriginView, SourcePiece,
    TextRangeError,
};
use std::ops::Range;

use super::{Check, MAX_QUERIES, require};

pub(super) struct Coverage<'s> {
    source: &'s [u8],
    excluded: Vec<usize>,
}

impl<'s> Coverage<'s> {
    pub fn new(tree: &tree_sitter::Tree, source: &'s [u8]) -> Self {
        let ranges = tree.included_ranges();
        let mut at = 0;
        let mut excluded = Vec::with_capacity(source.len() + 1);
        excluded.push(0);
        for byte in 0..source.len() {
            while ranges.get(at).is_some_and(|range| range.end_byte <= byte) {
                at += 1;
            }
            let included = ranges.get(at).is_some_and(|range| range.start_byte <= byte);
            excluded.push(excluded[byte] + usize::from(!included));
        }
        Self { source, excluded }
    }

    pub fn piece(&self, piece: &SourcePiece<'_>) -> Check {
        let range = piece.range();
        require(
            range.start < range.end && range.end <= self.source.len(),
            "piece bounds",
        )?;
        require(
            self.source.get(range.clone()) == Some(piece.bytes()),
            "piece bytes",
        )?;
        require(
            self.excluded[range.start] == self.excluded[range.end],
            "piece crosses excluded bytes",
        )
    }

    pub fn pieces(&self, pieces: &[SourcePiece<'_>]) -> Check {
        require(!pieces.is_empty(), "empty raw spelling")?;
        let mut end = 0;
        for piece in pieces {
            self.piece(piece)?;
            require(end <= piece.range().start, "piece source order")?;
            end = piece.range().end;
        }
        Ok(())
    }
}

/// Replace `owned` with the source ranges of `document`'s fragment pieces, in
/// the source order the fragment-order property checks.
pub(super) fn fragment_ranges<'s>(
    index: &DocumentationIndex<'s>,
    document: FactRef<'_, Document<'s>>,
    owned: &mut Vec<Range<usize>>,
) -> Check {
    owned.clear();
    for at in 0..document.get().fragment_count() {
        let fragment = index
            .document_fragment(document, at)
            .map_err(|_| "document fragment navigation")?;
        owned.extend(
            fragment
                .get()
                .source()
                .pieces()
                .iter()
                .map(SourcePiece::range),
        );
    }
    Ok(())
}

/// Check that the maps partition `complete` and that every origin piece is
/// in-bounds source inside one of `owned`, the document's sorted, disjoint
/// fragment pieces ([`fragment_ranges`]).
pub(super) fn validate(
    complete: CompleteText<'_, '_>,
    coverage: &Coverage<'_>,
    owned: &[Range<usize>],
) -> Check {
    let inside = |piece: &SourcePiece<'_>| {
        let range = piece.range();
        // Sorted and disjoint, so only the first fragment ending at or after
        // the piece's end can hold it.
        let at = owned.partition_point(|fragment| fragment.end < range.end);
        require(
            owned
                .get(at)
                .is_some_and(|fragment| fragment.start <= range.start && range.end <= fragment.end),
            "map origin outside the document's fragments",
        )
    };
    let mut end = 0;
    for mapping in complete.mappings() {
        let range = mapping.output.range();
        require(
            range.start == end && range.start < range.end && range.end <= complete.text().len(),
            "map must partition output",
        )?;
        match &mapping.origin {
            Origin::Copied(piece) => {
                coverage.pieces(std::slice::from_ref(piece))?;
                inside(piece)?;
                require(
                    complete.text().as_bytes().get(range.clone()) == Some(piece.bytes()),
                    "copied output differs from source",
                )?;
            }
            Origin::Decoded(pieces) | Origin::Expanded(pieces) => {
                coverage.pieces(pieces.pieces())?;
                pieces.pieces().iter().try_for_each(inside)?;
            }
            Origin::Synthetic => {}
            _ => return Err("unhandled origin variant"),
        }
        // A scalar divided between included pieces is one decoded run.
        require(
            complete.text().is_char_boundary(range.start)
                && complete.text().is_char_boundary(range.end),
            "map run divides a scalar",
        )?;
        end = range.end;
    }
    require(
        end == complete.text().len(),
        "map does not cover complete text",
    )
}

pub(super) fn queries(complete: CompleteText<'_, '_>, selector: u8) -> Check {
    let text = complete.text();
    let len = text.len();
    let boundaries: Vec<_> = text.char_indices().map(|(at, _)| at).chain([len]).collect();
    let chosen = usize::from(selector) % boundaries.len();
    let start = boundaries[chosen];
    let end = boundaries.get(chosen + 1).copied().unwrap_or(len);
    let late = boundaries[boundaries.len().saturating_sub(2)];
    let split = text
        .char_indices()
        .find(|(_, scalar)| scalar.len_utf8() > 1)
        .map_or(len + 1, |(at, _)| at + 1);
    let ranges: [Range<usize>; MAX_QUERIES] = [
        0..len,
        len..len,
        Range { start: 1, end: 0 },
        0..len + 1,
        split..split,
        start..end,
        late..len,
        0..0,
    ];
    for query in ranges {
        let expected = if query.start > query.end || query.end > len {
            Err(TextRangeError::Bounds)
        } else if !text.is_char_boundary(query.start) || !text.is_char_boundary(query.end) {
            Err(TextRangeError::ScalarBoundary)
        } else {
            Ok(())
        };
        match (expected, complete.origins(query.clone())) {
            (Err(expected), Err(actual)) => {
                require(expected == actual, "wrong map query rejection")?;
            }
            (Ok(()), Ok(mut actual)) => {
                if !query.is_empty() {
                    for mapping in complete.mappings() {
                        let range = mapping.output.range();
                        let intersection = range.start.max(query.start)..range.end.min(query.end);
                        if intersection.start >= intersection.end {
                            continue;
                        }
                        let portion = actual.next().ok_or("missing map query portion")?;
                        require(portion.output.range() == intersection, "map query clipping")?;
                        match (&mapping.origin, portion.origin) {
                            (Origin::Copied(source), OriginView::Copied(piece)) => {
                                let start = source.range().start + intersection.start - range.start;
                                require(
                                    piece.range() == (start..start + intersection.len()),
                                    "copied query source offset",
                                )?;
                                require(
                                    piece.bytes() == &text.as_bytes()[intersection],
                                    "copied query bytes",
                                )?;
                            }
                            (Origin::Decoded(pieces), OriginView::Decoded(actual))
                            | (Origin::Expanded(pieces), OriginView::Expanded(actual)) => require(
                                pieces.pieces() == actual,
                                "transformed query lost token pieces",
                            )?,
                            (Origin::Synthetic, OriginView::Synthetic) => {}
                            _ => return Err("query changed origin kind"),
                        }
                    }
                }
                require(actual.next().is_none(), "extra map query portion")?;
                require(actual.next().is_none(), "map iterator is not fused")?;
            }
            _ => return Err("map query acceptance mismatch"),
        }
    }
    Ok(())
}
