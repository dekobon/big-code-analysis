//! Narrow lexical keys for exact static C-family signatures.
//! Each consumed input byte is charged once in this scanner, including delimiters.

use super::charge;
use crate::documentation::budget::WorkBudget;

pub(super) fn tokens<'s, B: WorkBudget>(
    bytes: &'s [u8],
    budget: &B,
) -> Result<Option<Vec<&'s [u8]>>, B::Error> {
    let mut result = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        charge(1, budget)?;
        if bytes[at].is_ascii_whitespace() {
            at += 1;
            continue;
        }
        let start = at;
        if bytes[at].is_ascii_alphanumeric() || bytes[at] == b'_' {
            at += 1;
            while at < bytes.len() && (bytes[at].is_ascii_alphanumeric() || bytes[at] == b'_') {
                charge(1, budget)?;
                at += 1;
            }
        } else if bytes[at..].starts_with(b"/*") {
            charge(1, budget)?;
            at += 2;
            while at < bytes.len() && !bytes[at..].starts_with(b"*/") {
                charge(1, budget)?;
                at += 1;
            }
            if at == bytes.len() {
                return Ok(None);
            }
            charge(2, budget)?;
            at += 2;
            continue;
        } else if bytes[at..].starts_with(b"&&") || bytes[at..].starts_with(b"::") {
            charge(1, budget)?;
            at += 2;
        } else if matches!(bytes[at], b'(' | b')' | b',' | b'*' | b'&') {
            at += 1;
        } else {
            return Ok(None);
        }
        budget.step()?;
        result.push(&bytes[start..at]);
    }
    Ok(Some(result))
}

/// A name or a signature the narrow grammar reads.
pub(super) struct Reference<'s> {
    pub(super) name: &'s [u8],
    /// The tokens it is keyed by: the name alone, or the return type's key
    /// ([`super::grammar::return_type`]), the name and the parameter list's
    /// key ([`super::grammar::parameter_key`]) in its parentheses.
    pub(super) key: Vec<&'s [u8]>,
}

pub(super) fn reference<'s, B: WorkBudget>(
    tokens: &[&'s [u8]],
    budget: &B,
) -> Result<Option<Reference<'s>>, B::Error> {
    // bca: suppress(nexits) -- one exit for each rejected part and each charged read.
    if tokens.len() == 1 && super::grammar::identifier(tokens[0]) {
        return Ok(Some(Reference {
            name: tokens[0],
            key: tokens.to_vec(),
        }));
    }
    let Some(open) = signature_open(tokens, budget)? else {
        return Ok(None);
    };
    let name = tokens[open - 1];
    let mut key = Vec::new();
    if !super::grammar::identifier(name)
        || !super::grammar::return_type(&tokens[..open - 1], &mut key, budget)?
    {
        return Ok(None);
    }
    let close = tokens.len() - 1;
    Ok(
        super::grammar::parameter_key(&tokens[open + 1..close], budget)?.map(|parameters| {
            key.extend([name, tokens[open]]);
            // Not charged again: `parameter_key` pushed each element after the
            // step it charged for its token (a deferred qualifier, after the
            // step for that qualifier), so this moves a counted buffer.
            key.extend(parameters);
            key.push(tokens[close]);
            Reference { name, key }
        }),
    )
}

/// Where the `(` of a signature stands: the one `(` of `tokens`, with at
/// least a return type and a name before it, `)` as the last token and no
/// `::`. `None` for any other form. Charged one step for each token.
fn signature_open<B: WorkBudget>(tokens: &[&[u8]], budget: &B) -> Result<Option<usize>, B::Error> {
    let mut open = None;
    for (at, token) in tokens.iter().enumerate() {
        budget.step()?;
        if *token == b"::" {
            return Ok(None);
        }
        if *token == b"(" {
            if open.is_some() {
                return Ok(None);
            }
            open = Some(at);
        }
        if *token == b")" && at + 1 != tokens.len() {
            return Ok(None);
        }
    }
    Ok(open.filter(|&open| open >= 2 && tokens.last() == Some(&b")".as_slice())))
}
