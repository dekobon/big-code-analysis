//! Append-only local text with exact origins and bounded UTF-8 validation.

use std::ops::Range;

use super::budget::{BYTE_INTERVAL, WorkBudget};
use super::{
    Content, Mapping, Origin, SourceContext, SourceError, SourcePiece, SourcePieces, TextRange,
    UnavailableReason,
};

pub(super) mod cleanup;
pub(super) mod comments;
pub(super) mod literals;
pub(super) mod python;
pub(super) mod rust;
pub(super) mod source_cursor;

#[derive(Debug)]
pub(super) enum TextError {
    Source(SourceError),
    Unavailable(UnavailableReason),
}

impl From<SourceError> for TextError {
    fn from(error: SourceError) -> Self {
        Self::Source(error)
    }
}

/// The complete scalars at the start of a carry buffer; a scalar cut off by
/// the buffer's end waits for the next piece, any other bad byte is final.
fn complete_prefix(buffer: &[u8]) -> Result<&str, TextError> {
    let invalid = || TextError::Unavailable(UnavailableReason::InvalidEncoding);
    match std::str::from_utf8(buffer) {
        Ok(text) => Ok(text),
        Err(error) if error.error_len().is_none() => {
            std::str::from_utf8(&buffer[..error.valid_up_to()]).map_err(|_| invalid())
        }
        Err(_) => Err(invalid()),
    }
}

pub(super) fn utf8_scalar<'a, B: WorkBudget>(
    bytes: &'a [u8],
    budget: &B,
) -> Result<&'a str, TextError> {
    let invalid = || TextError::Unavailable(UnavailableReason::InvalidEncoding);
    let width = match bytes.first() {
        Some(0..=0x7f) => 1,
        Some(0xc2..=0xdf) => 2,
        Some(0xe0..=0xef) => 3,
        Some(0xf0..=0xf4) => 4,
        _ => return Err(invalid()),
    };
    budget.bytes(width).map_err(Into::into)?;
    std::str::from_utf8(bytes.get(..width).ok_or_else(invalid)?).map_err(|_| invalid())
}

/// A scalar whose bytes adjacent included pieces divide, not yet mapped: its
/// output start and the slices of each piece holding its bytes so far.
struct DividedScalar<'s> {
    start: usize,
    pieces: Vec<SourcePiece<'s>>,
}

impl<'s> DividedScalar<'s> {
    /// Close the scalar inside `piece`, whose output begins at `piece_start`,
    /// once `text` holds the whole scalar: its output end and its one run.
    fn close(
        mut self,
        text: &str,
        piece: &SourcePiece<'s>,
        piece_start: usize,
    ) -> (usize, Mapping<'s>) {
        let end = self.start
            + text[self.start..]
                .chars()
                .next()
                .expect("invariant: the divided scalar was appended within this piece")
                .len_utf8();
        let head = piece.range().start;
        self.pieces
            .push(piece.slice(head..head + end - piece_start));
        let mapping = Mapping {
            output: TextRange::validated(self.start..end),
            origin: Origin::Decoded(SourcePieces::from_included_pieces(self.pieces)),
        };
        (end, mapping)
    }
}

#[derive(Default)]
pub(super) struct TextBuilder<'s> {
    text: String,
    mappings: Vec<Mapping<'s>>,
}

/// Columns between tab stops, as Python's `str.expandtabs` and
/// `inspect.cleandoc` count them.
pub(super) const TAB_STOP: usize = 8;
/// The spaces one tab can expand to, sliced to the distance to the next stop.
pub(super) const TAB_SPACES: &str = "        ";
/// A copy chunk plus the incomplete UTF-8 scalar carried from the previous
/// chunk (at most three bytes) stays within one byte interval.
const COPY_CHUNK: usize = BYTE_INTERVAL - 4;

// The same document must not be rendered once per association or retained read.
crate::observation::counter!(renders, cfg(any(test, feature = "test-support")));
crate::observation::counter!(copy_chunks, cfg(any(test, feature = "test-support")));

impl<'s> TextBuilder<'s> {
    pub(super) fn copied<B: WorkBudget>(
        &mut self,
        pieces: &SourcePieces<'s>,
        budget: &B,
    ) -> Result<(), TextError> {
        if pieces.has_excluded_gap() {
            return Err(TextError::Unavailable(UnavailableReason::ExcludedGap));
        }
        match pieces.pieces() {
            [] => Ok(()),
            [piece] => {
                budget.step().map_err(Into::into)?;
                let start = self.text.len();
                self.append_utf8(piece.bytes(), budget)?;
                self.push_mapping(start, Origin::Copied(piece.clone()));
                Ok(())
            }
            _ => self.copied_pieces(pieces, budget),
        }
    }

    fn copied_pieces<B: WorkBudget>(
        &mut self,
        pieces: &SourcePieces<'s>,
        budget: &B,
    ) -> Result<(), TextError> {
        let mut buffer = Vec::with_capacity(BYTE_INTERVAL);
        let mut output = self.text.len();
        let mut divided = None;
        for piece in pieces.pieces() {
            budget.step().map_err(Into::into)?;
            for chunk in piece.bytes().chunks(COPY_CHUNK) {
                budget.checkpoint().map_err(Into::into)?;
                budget.bytes(chunk.len()).map_err(Into::into)?;
                buffer.extend_from_slice(chunk);
                budget.checkpoint().map_err(Into::into)?;
                budget.bytes(buffer.len()).map_err(Into::into)?;
                let complete = complete_prefix(&buffer)?;
                let valid = complete.len();
                self.append_validated(complete, budget)?;
                buffer.drain(..valid);
            }
            let end = output + piece.bytes().len();
            self.map_piece(piece, output..end, &mut divided);
            output = end;
        }
        if !buffer.is_empty() {
            return Err(TextError::Unavailable(UnavailableReason::InvalidEncoding));
        }
        Ok(())
    }

    /// Map one piece of a multi-piece copy whose complete scalars are already
    /// appended. Bytes past `self.text` belong to a scalar the next piece
    /// continues; that scalar becomes one `Decoded` run naming every piece slice
    /// it spans, because a `Copied` run per piece would end inside it.
    fn map_piece(
        &mut self,
        piece: &SourcePiece<'s>,
        output: Range<usize>,
        divided: &mut Option<DividedScalar<'s>>,
    ) {
        let source = |at: usize| piece.range().start + at - output.start;
        let complete = self.text.len();
        let copied = if let Some(mut scalar) = divided.take() {
            if complete == scalar.start {
                scalar.pieces.push(piece.clone());
                *divided = Some(scalar);
                return;
            }
            let (end, mapping) = scalar.close(&self.text, piece, output.start);
            self.mappings.push(mapping);
            end
        } else {
            output.start
        };
        if copied < complete {
            self.mappings.push(Mapping {
                output: TextRange::validated(copied..complete),
                origin: Origin::Copied(piece.slice(source(copied)..source(complete))),
            });
        }
        if complete < output.end {
            *divided = Some(DividedScalar {
                start: complete,
                pieces: vec![piece.slice(source(complete)..piece.range().end)],
            });
        }
    }

    pub(super) fn transformed<B: WorkBudget>(
        &mut self,
        text: &str,
        origin: Origin<'s>,
        budget: &B,
    ) -> Result<(), TextError> {
        let start = self.text.len();
        self.append_utf8(text.as_bytes(), budget)?;
        self.push_mapping(start, origin);
        Ok(())
    }

    pub(super) fn source<B: WorkBudget>(
        &mut self,
        context: &SourceContext<'s>,
        range: Range<usize>,
        budget: &B,
    ) -> Result<(), TextError> {
        if !range.is_empty() {
            self.copied(&context.pieces_with_budget(range, budget)?, budget)?;
        }
        Ok(())
    }

    /// Append `text`, which the caller has already validated and charged, at
    /// most one byte interval long: only the copy is charged.
    fn append_validated<B: WorkBudget>(&mut self, text: &str, budget: &B) -> Result<(), TextError> {
        if text.is_empty() {
            return Ok(());
        }
        super::budget::in_phase(budget, super::budget::WorkPhase::Text, || {
            budget.checkpoint().map_err(Into::into)?;
            budget.bytes(text.len()).map_err(Into::into)?;
            self.text.push_str(text);
            copy_chunks::record();
            Ok(())
        })
    }

    fn append_utf8<B: WorkBudget>(&mut self, bytes: &[u8], budget: &B) -> Result<(), TextError> {
        super::budget::in_phase(budget, super::budget::WorkPhase::Text, || {
            self.append_chunks(bytes, budget)
        })
    }

    fn append_chunks<B: WorkBudget>(&mut self, bytes: &[u8], budget: &B) -> Result<(), TextError> {
        // bca: suppress(nexits, halstead) -- validation, scalar carry and copying each require a separate fallible checkpoint.
        let mut at = 0;
        while at < bytes.len() {
            let end = (at + BYTE_INTERVAL).min(bytes.len());
            budget.checkpoint().map_err(Into::into)?;
            budget.bytes(end - at).map_err(Into::into)?;
            let valid = match std::str::from_utf8(&bytes[at..end]) {
                Ok(text) => text,
                Err(error) if error.error_len().is_none() && end < bytes.len() => {
                    budget.checkpoint().map_err(Into::into)?;
                    budget.bytes(error.valid_up_to()).map_err(Into::into)?;
                    std::str::from_utf8(&bytes[at..at + error.valid_up_to()])
                        .map_err(|_| TextError::Unavailable(UnavailableReason::InvalidEncoding))?
                }
                Err(_) => return Err(TextError::Unavailable(UnavailableReason::InvalidEncoding)),
            };
            budget.checkpoint().map_err(Into::into)?;
            budget.bytes(valid.len()).map_err(Into::into)?;
            self.text.push_str(valid);
            copy_chunks::record();
            at += valid.len();
        }
        Ok(())
    }

    fn push_mapping(&mut self, start: usize, origin: Origin<'s>) {
        if start != self.text.len() {
            self.mappings.push(Mapping {
                output: TextRange::validated(start..self.text.len()),
                origin,
            });
        }
    }

    pub(super) fn finish(self) -> Content<'s> {
        renders::record();
        Content::Complete {
            text: self.text,
            mappings: self.mappings,
        }
    }
}

#[cfg(test)]
mod tests;
