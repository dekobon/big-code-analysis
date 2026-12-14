//! Static literal projection interfaces for deferred language adapters.

use super::source_cursor::SourceCursor;
use super::{TextBuilder, TextError};
use crate::documentation::budget::WorkBudget;
use crate::documentation::{Origin, SourceContext, SourcePieces, UnavailableReason};
use std::ops::Range;

#[derive(Clone, Copy)]
pub(super) enum LiteralPolicy {
    PythonCooked,
    Raw,
    // Only an `all-languages` build denies dead code (`lib.rs`); without any
    // language the whole enum is dead and rustc names no variant.
    #[cfg_attr(
        all(not(test), feature = "all-languages"),
        expect(
            dead_code,
            reason = "staged for the Tcl Ruff namespace-preamble adapter"
        )
    )]
    TclQuoted,
    #[cfg_attr(
        all(not(test), feature = "all-languages"),
        expect(
            dead_code,
            reason = "staged for the Tcl Ruff namespace-preamble adapter"
        )
    )]
    TclBraced,
}

/// [`decode`] with the included pieces of `interior` as the retained pieces,
/// for a test that has no fragment.
#[cfg(test)]
pub(super) fn decode_interior<'s, B: WorkBudget>(
    context: &SourceContext<'s>,
    interior: Range<usize>,
    policy: LiteralPolicy,
    output: &mut TextBuilder<'s>,
    budget: &B,
) -> Result<(), TextError> {
    let retained = context.pieces_with_budget(interior.clone(), budget)?;
    decode(context, &retained, interior, policy, output, budget)
}

/// Decodes `interior`, which `retained`, the included pieces of the literal's
/// fragment, holds. Copied text and escape origins are read from those
/// pieces in one forward pass, with no search of the included ranges.
pub(super) fn decode<'s, B: WorkBudget>(
    context: &SourceContext<'s>,
    retained: &SourcePieces<'s>,
    interior: Range<usize>,
    policy: LiteralPolicy,
    output: &mut TextBuilder<'s>,
    budget: &B,
) -> Result<(), TextError> {
    // bca: suppress(nargs) -- the buffer, the literal's retained pieces and interior, the policy, the output and the budget.
    if !context
        .covers_with_budget(interior.clone(), budget)
        .map_err(Into::into)?
    {
        return Err(TextError::Unavailable(UnavailableReason::ExcludedGap));
    }
    let mut source = SourceCursor::new(retained);
    let bytes = &context.bytes()[..interior.end];
    let mut at = interior.start;
    let mut copied = at;
    while at < interior.end {
        budget.bytes(1).map_err(Into::into)?;
        if matches!(policy, LiteralPolicy::TclQuoted)
            && (bytes[at] == b'[' || tcl_variable(&bytes[at..]))
        {
            return Err(TextError::Unavailable(UnavailableReason::Dynamic));
        }
        if bytes[at] != b'\\' || matches!(policy, LiteralPolicy::Raw) {
            at += 1;
            continue;
        }
        let next = bytes
            .get(at + 1)
            .copied()
            .ok_or_else(super::invalid_encoding)?;
        if matches!(policy, LiteralPolicy::TclBraced) && !matches!(next, b'\n' | b'\r') {
            at += 2;
            continue;
        }
        if matches!(policy, LiteralPolicy::TclBraced)
            && next == b'\r'
            && bytes.get(at + 2) != Some(&b'\n')
        {
            at += 2;
            continue;
        }
        source.copy(output, copied..at, budget)?;
        let start = at;
        at += 2;
        let scalar = match next {
            b'\n' | b'\r' => {
                let (scalar, consumed) = continuation(&bytes[at..], next, policy, budget)?;
                at += consumed;
                scalar
            }
            b'n' => Some('\n'),
            b'r' => Some('\r'),
            b't' => Some('\t'),
            b'a' => Some('\u{7}'),
            b'b' => Some('\u{8}'),
            b'f' => Some('\u{c}'),
            b'v' => Some('\u{b}'),
            b'\\' => Some('\\'),
            b'\'' => Some('\''),
            b'"' => Some('"'),
            b'N' if matches!(policy, LiteralPolicy::PythonCooked) => {
                return Err(TextError::Unavailable(
                    UnavailableReason::UnsupportedDecoding,
                ));
            }
            b'x' | b'u' | b'U' => {
                let (scalar, count) = hexadecimal(&bytes[at..], next, policy, budget)?;
                at += count;
                Some(scalar)
            }
            b'0'..=b'7' => {
                let (scalar, consumed) = octal(&bytes[at..], next, policy, budget)?;
                at += consumed;
                Some(scalar)
            }
            _ if matches!(policy, LiteralPolicy::PythonCooked) => {
                at = start + 1 + super::utf8_scalar(&bytes[start + 1..], budget)?.len();
                source.copy(output, start..at, budget)?;
                None
            }
            _ => {
                let scalar = super::utf8_scalar(&bytes[start + 1..], budget)?;
                at = start + 1 + scalar.len();
                scalar.chars().next()
            }
        };
        if let Some(scalar) = scalar {
            let mut buffer = [0; 4];
            output.transformed(
                scalar.encode_utf8(&mut buffer),
                Origin::Decoded(source.pieces(start..at, budget)?),
                budget,
            )?;
        }
        copied = at;
    }
    source.copy(output, copied..interior.end, budget)
}

fn continuation<B: WorkBudget>(
    tail: &[u8],
    ending: u8,
    policy: LiteralPolicy,
    budget: &B,
) -> Result<(Option<char>, usize), TextError> {
    let mut consumed = usize::from(ending == b'\r' && tail.first() == Some(&b'\n'));
    if matches!(policy, LiteralPolicy::PythonCooked) {
        return Ok((None, consumed));
    }
    if ending == b'\r' && consumed == 0 {
        return Ok((Some('\r'), 0));
    }
    while tail
        .get(consumed)
        .is_some_and(|byte| matches!(byte, b' ' | b'\t'))
    {
        budget.bytes(1).map_err(Into::into)?;
        consumed += 1;
    }
    Ok((Some(' '), consumed))
}

fn octal<B: WorkBudget>(
    tail: &[u8],
    first: u8,
    policy: LiteralPolicy,
    budget: &B,
) -> Result<(char, usize), TextError> {
    let mut value = u32::from(first - b'0');
    let mut consumed = 0;
    for &byte in tail.iter().take(2) {
        budget.bytes(1).map_err(Into::into)?;
        if !matches!(byte, b'0'..=b'7') {
            break;
        }
        let next = value * 8 + u32::from(byte - b'0');
        if matches!(policy, LiteralPolicy::TclQuoted) && next > 255 {
            break;
        }
        value = next;
        consumed += 1;
    }
    Ok((
        char::from_u32(value).ok_or(TextError::Unavailable(UnavailableReason::NonScalar))?,
        consumed,
    ))
}

fn tcl_variable(bytes: &[u8]) -> bool {
    bytes.first() == Some(&b'$')
        && bytes.get(1).is_some_and(|byte| {
            byte.is_ascii_alphanumeric()
                || matches!(byte, b'_' | b'{' | b'(')
                || bytes.get(1..3) == Some(b"::")
        })
}

fn hexadecimal<B: WorkBudget>(
    bytes: &[u8],
    marker: u8,
    policy: LiteralPolicy,
    budget: &B,
) -> Result<(char, usize), TextError> {
    let width = match marker {
        b'x' => 2,
        b'u' => 4,
        _ => 8,
    };
    let python = matches!(policy, LiteralPolicy::PythonCooked);
    let mut count = 0;
    let mut value = 0_u32;
    for &byte in bytes.iter().take(width) {
        budget.bytes(1).map_err(Into::into)?;
        let Some(digit) = char::from(byte).to_digit(16) else {
            break;
        };
        let next = value * 16 + digit;
        if !python && marker == b'U' && next > 0x10_ffff {
            break;
        }
        value = next;
        count += 1;
    }
    if python && count != width {
        return Err(super::invalid_encoding());
    }
    if count == 0 {
        return Ok((char::from(marker), 0));
    }
    let scalar =
        char::from_u32(value).ok_or(TextError::Unavailable(UnavailableReason::NonScalar))?;
    Ok((scalar, count))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::similar_names)]
    use super::*;
    use crate::documentation::budget::NoBudget;
    use crate::documentation::{CompleteContent, CompleteText, Content, OriginView};
    use crate::{AnyParser, LANG};

    #[cfg(any(feature = "python", feature = "tcl"))]
    fn view<'i, 's>(content: &'i Content<'s>) -> CompleteText<'i, 's> {
        content.complete().expect("complete text")
    }

    #[cfg(feature = "python")]
    #[test]
    fn python_raw_concatenation_and_escape_origins_are_independent() {
        let source = b"(\"@au\" # ordinary\n \"dit\\x40\")";
        let parser = AnyParser::parse(LANG::Python, source.to_vec(), None, None).unwrap();
        let context = SourceContext::new(parser.ts_tree(), source);
        let mut builder = TextBuilder::default();
        decode_interior(&context, 2..5, LiteralPolicy::Raw, &mut builder, &NoBudget).unwrap();
        decode_interior(
            &context,
            20..27,
            LiteralPolicy::PythonCooked,
            &mut builder,
            &NoBudget,
        )
        .unwrap();
        let content = builder.finish();
        let text = view(&content);
        assert_eq!(text.text(), "@audit@");
        let pieces: Vec<_> = text.origins(0..7).unwrap().collect();
        assert_eq!(pieces.len(), 3);
        let OriginView::Decoded(tokens) = pieces[2].origin() else {
            panic!("decoded escape")
        };
        assert_eq!(tokens[0].range(), 23..27);
    }

    #[cfg(feature = "tcl")]
    #[test]
    fn tcl_quoted_and_braced_preambles_use_distinct_substitution_rules() {
        for (source, policy, expected) in [
            (
                "{# Heading\\n  detail}",
                LiteralPolicy::TclBraced,
                "# Heading\\n  detail",
            ),
            (
                "\"# Heading\\n  detail\"",
                LiteralPolicy::TclQuoted,
                "# Heading\n  detail",
            ),
            (
                "{# $name [call]}",
                LiteralPolicy::TclBraced,
                "# $name [call]",
            ),
            ("{a\\\n  b}", LiteralPolicy::TclBraced, "a b"),
        ] {
            let parser =
                AnyParser::parse(LANG::Tcl, source.as_bytes().to_vec(), None, None).unwrap();
            let context = SourceContext::new(parser.ts_tree(), source.as_bytes());
            let mut builder = TextBuilder::default();
            decode_interior(
                &context,
                1..source.len() - 1,
                policy,
                &mut builder,
                &NoBudget,
            )
            .unwrap();
            assert_eq!(view(&builder.finish()).text(), expected);
        }
    }

    #[cfg(feature = "bash")]
    #[test]
    fn bash_comment_projection_preserves_literal_backslash_newline() {
        let source = b"# @description a\\\n# b\nf() { :; }";
        let parser = AnyParser::parse(LANG::Bash, source.to_vec(), None, None).unwrap();
        let context = SourceContext::new(parser.ts_tree(), source);
        let mut output = TextBuilder::default();
        decode_interior(&context, 2..18, LiteralPolicy::Raw, &mut output, &NoBudget).unwrap();
        let Content::Complete(CompleteContent { text, .. }) = output.finish() else {
            panic!("raw projection")
        };
        assert_eq!(text, "@description a\\\n");
        // The collected document keeps the backslash as text: it ends the first row
        // and joins nothing, so the line feed between the rows is the synthetic one.
        let index = parser
            .documentation(
                &crate::documentation::DocumentationContext::default(),
                &crate::documentation::DocumentationOptions::default(),
            )
            .unwrap();
        let documents: Vec<_> = index.documents().collect();
        let [document] = documents[..] else {
            panic!("one document, found {}", documents.len())
        };
        let collected = index.complete_text(document).unwrap().unwrap();
        assert_eq!(collected.text(), "@description a\\\nb");
        assert!(matches!(
            collected.mappings()[1].origin,
            crate::documentation::Origin::Synthetic
        ));
    }

    #[cfg(feature = "python")]
    #[test]
    fn python_unknown_unicode_escape_is_copied_and_invalid_scalars_stay_unavailable() {
        for (source, expected) in [
            ("\"\\é\"", Ok("\\é")),
            ("\"\\x4\"", Err(UnavailableReason::InvalidEncoding)),
            ("\"\\ud800\"", Err(UnavailableReason::NonScalar)),
            ("\"\\Uffffffff\"", Err(UnavailableReason::NonScalar)),
            (
                "\"\\N{COMMERCIAL AT}audit\"",
                Err(UnavailableReason::UnsupportedDecoding),
            ),
        ] {
            let parser =
                AnyParser::parse(LANG::Python, source.as_bytes().to_vec(), None, None).unwrap();
            let context = SourceContext::new(parser.ts_tree(), source.as_bytes());
            let mut output = TextBuilder::default();
            let result = decode_interior(
                &context,
                1..source.len() - 1,
                LiteralPolicy::PythonCooked,
                &mut output,
                &NoBudget,
            );
            match expected {
                Ok(expected) => {
                    result.unwrap();
                    let content = output.finish();
                    assert_eq!(view(&content).text(), expected);
                    assert!(matches!(
                        view(&content)
                            .origins(0..expected.len())
                            .unwrap()
                            .next()
                            .unwrap()
                            .origin(),
                        OriginView::Copied(_)
                    ));
                }
                Err(reason) => assert!(
                    matches!(result, Err(TextError::Unavailable(actual)) if actual == reason)
                ),
            }
        }
    }

    #[cfg(any(feature = "tcl", feature = "irules"))]
    fn tcl_escapes(language: LANG) {
        for (source, expected, token) in [
            ("\"\\x4!\"", "\u{4}!", 1..4),
            ("\"\\u41!\"", "A!", 1..5),
            ("\"\\U00000041!\"", "A!", 1..11),
            ("\"\\777\"", "?7", 1..4),
            ("\"\\é\"", "é", 1..4),
            ("\"\\xZ\"", "xZ", 1..3),
            ("\"\\\r\n  b\"", " b", 1..6),
        ] {
            let parser =
                AnyParser::parse(language, source.as_bytes().to_vec(), None, None).unwrap();
            let context = SourceContext::new(parser.ts_tree(), source.as_bytes());
            let mut output = TextBuilder::default();
            decode_interior(
                &context,
                1..source.len() - 1,
                LiteralPolicy::TclQuoted,
                &mut output,
                &NoBudget,
            )
            .unwrap();
            let content = output.finish();
            let Content::Complete(CompleteContent { text, mappings }) = &content else {
                panic!("complete literal")
            };
            assert_eq!(text, expected);
            let Origin::Decoded(pieces) = &mappings[0].origin else {
                panic!("decoded token")
            };
            assert_eq!(pieces.pieces()[0].range(), token);
        }
    }

    #[cfg(feature = "tcl")]
    #[test]
    fn tcl_variable_width_escapes_preserve_token_origins() {
        tcl_escapes(LANG::Tcl);
    }
    #[cfg(feature = "irules")]
    #[test]
    fn irules_variable_width_escapes_preserve_token_origins() {
        tcl_escapes(LANG::Irules);
    }

    #[cfg(feature = "tcl")]
    #[test]
    fn ruff_preamble_cleanup_preserves_hashes_relative_indent_and_crlf_tokens() {
        for (source, policy) in [
            (
                "{\r\n  # Heading\r\n    detail\r\n}",
                LiteralPolicy::TclBraced,
            ),
            (
                "\"\\n  # Heading\\n    detail\\n\"",
                LiteralPolicy::TclQuoted,
            ),
        ] {
            let parser =
                AnyParser::parse(LANG::Tcl, source.as_bytes().to_vec(), None, None).unwrap();
            let context = SourceContext::new(parser.ts_tree(), source.as_bytes());
            let mut builder = TextBuilder::default();
            decode_interior(
                &context,
                1..source.len() - 1,
                policy,
                &mut builder,
                &NoBudget,
            )
            .unwrap();
            let content = crate::documentation::text::cleanup::ruff(&builder, &NoBudget).unwrap();
            let text = view(&content);
            assert_eq!(text.text(), "# Heading\n  detail");
            let portion = text.origins(9..10).unwrap().next().unwrap();
            let OriginView::Decoded(pieces) = portion.origin() else {
                panic!("decoded newline")
            };
            assert_eq!(
                pieces
                    .iter()
                    .flat_map(crate::documentation::SourcePiece::bytes)
                    .copied()
                    .collect::<Vec<_>>(),
                if source.starts_with('{') {
                    b"\r\n"
                } else {
                    b"\\n"
                }
            );
        }
    }
}
