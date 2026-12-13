//! Exact supported signature grammar, not a compiler type resolver.
//!
//! Base types are one non-keyword identifier or one of BUILTINS below. Each base
//! permits const/volatile before or after it, then pointer stars with pointer cv,
//! then at most one final &/&&. Parameters may append one non-keyword identifier.
//! Empty parameters and sole void are supported. Arrays, nested declarators,
//! qualified/template types, attributes, defaults and trailing qualifiers defer.
//!
//! A parameter list is keyed as Doxygen's `matchArguments2` compares it: by each
//! parameter's type without its name, without the const/volatile that qualifies
//! the parameter itself (`stripIrrelevantConstVolatile`), and with sole void as
//! an empty list. A type keys the const/volatile of each level in one order, so
//! `const char *` and `char const *` are one key. Unlike Doxygen, which moves
//! each such qualifier to the front of the type, the key keeps it on its level:
//! `char *const *` and `const char **` stay apart.

use crate::documentation::budget::WorkBudget;

const BUILTINS: &[&[&[u8]]] = &[
    &[b"void"],
    &[b"bool"],
    &[b"_Bool"],
    &[b"char"],
    &[b"signed", b"char"],
    &[b"unsigned", b"char"],
    &[b"wchar_t"],
    &[b"char8_t"],
    &[b"char16_t"],
    &[b"char32_t"],
    &[b"short"],
    &[b"short", b"int"],
    &[b"signed", b"short"],
    &[b"signed", b"short", b"int"],
    &[b"unsigned", b"short"],
    &[b"unsigned", b"short", b"int"],
    &[b"int"],
    &[b"signed"],
    &[b"signed", b"int"],
    &[b"unsigned"],
    &[b"unsigned", b"int"],
    &[b"long"],
    &[b"long", b"int"],
    &[b"signed", b"long"],
    &[b"signed", b"long", b"int"],
    &[b"unsigned", b"long"],
    &[b"unsigned", b"long", b"int"],
    &[b"long", b"long"],
    &[b"long", b"long", b"int"],
    &[b"signed", b"long", b"long"],
    &[b"signed", b"long", b"long", b"int"],
    &[b"unsigned", b"long", b"long"],
    &[b"unsigned", b"long", b"long", b"int"],
    &[b"float"],
    &[b"double"],
    &[b"long", b"double"],
];
/// The most words in one `BUILTINS` entry.
const MAX_BUILTIN_WORDS: usize = 4;

/// Whether `token` is a word of some `BUILTINS` entry.
fn builtin_word(token: &[u8]) -> bool {
    BUILTINS.iter().any(|words| words.contains(&token))
}

pub(super) fn identifier(token: &[u8]) -> bool {
    token
        .first()
        .is_some_and(|byte| byte.is_ascii_alphabetic() || *byte == b'_')
        && !keyword(token)
}

#[allow(clippy::too_many_lines)] // Explicit C/C++ keyword exclusions for the narrow grammar.
fn keyword(token: &[u8]) -> bool {
    matches!(
        token,
        b"alignas"
            | b"alignof"
            | b"and"
            | b"and_eq"
            | b"asm"
            | b"auto"
            | b"bitand"
            | b"bitor"
            | b"bool"
            | b"break"
            | b"case"
            | b"catch"
            | b"char"
            | b"char8_t"
            | b"char16_t"
            | b"char32_t"
            | b"class"
            | b"compl"
            | b"concept"
            | b"const"
            | b"consteval"
            | b"constexpr"
            | b"constinit"
            | b"const_cast"
            | b"continue"
            | b"co_await"
            | b"co_return"
            | b"co_yield"
            | b"decltype"
            | b"default"
            | b"delete"
            | b"do"
            | b"double"
            | b"dynamic_cast"
            | b"else"
            | b"enum"
            | b"explicit"
            | b"export"
            | b"extern"
            | b"false"
            | b"float"
            | b"for"
            | b"friend"
            | b"goto"
            | b"if"
            | b"inline"
            | b"int"
            | b"long"
            | b"mutable"
            | b"namespace"
            | b"new"
            | b"noexcept"
            | b"not"
            | b"not_eq"
            | b"nullptr"
            | b"operator"
            | b"or"
            | b"or_eq"
            | b"private"
            | b"protected"
            | b"public"
            | b"register"
            | b"reinterpret_cast"
            | b"requires"
            | b"return"
            | b"short"
            | b"signed"
            | b"sizeof"
            | b"static"
            | b"static_assert"
            | b"static_cast"
            | b"struct"
            | b"switch"
            | b"template"
            | b"this"
            | b"thread_local"
            | b"throw"
            | b"true"
            | b"try"
            | b"typedef"
            | b"typeid"
            | b"typename"
            | b"union"
            | b"unsigned"
            | b"using"
            | b"virtual"
            | b"void"
            | b"volatile"
            | b"wchar_t"
            | b"while"
            | b"xor"
            | b"xor_eq"
            | b"restrict"
            | b"_Alignas"
            | b"_Alignof"
            | b"_Atomic"
            | b"_Bool"
            | b"_Complex"
            | b"_Generic"
            | b"_Imaginary"
            | b"_Noreturn"
            | b"_Static_assert"
            | b"_Thread_local"
    )
}

/// The cv-qualifiers, in the order a key spells a group of them.
const QUALIFIERS: [&[u8]; 2] = [b"const", b"volatile"];

/// The bit of `token` in a set of [`QUALIFIERS`], or `None` for another token.
fn qualifier(token: &[u8]) -> Option<u8> {
    QUALIFIERS
        .iter()
        .position(|qualifier| *qualifier == token)
        .map(|at| 1 << at)
}

fn cv<B: WorkBudget>(
    tokens: &[&[u8]],
    at: &mut usize,
    seen: &mut u8,
    budget: &B,
) -> Result<bool, B::Error> {
    while let Some(token) = tokens.get(*at) {
        budget.step()?;
        let Some(bit) = qualifier(token) else {
            break;
        };
        if *seen & bit != 0 {
            return Ok(false);
        }
        *seen |= bit;
        *at += 1;
    }
    Ok(true)
}

/// Where a type ends in its tokens, and what the tokens up to there declare.
struct TypeEnd {
    end: usize,
    /// A `void` base without a pointer.
    void: bool,
    /// Where the const/volatile of the declared entity itself may start: after
    /// the last `*`, after a final `&`/`&&`, or at 0 for a type with neither,
    /// as a qualifier that a `*` or `&` follows qualifies what is pointed or
    /// referred to.
    own: usize,
}

fn type_end<B: WorkBudget>(tokens: &[&[u8]], budget: &B) -> Result<Option<TypeEnd>, B::Error> {
    let mut at = 0;
    let mut seen = 0;
    if !cv(tokens, &mut at, &mut seen, budget)? {
        return Ok(None);
    }
    let Some(&base) = tokens.get(at) else {
        return Ok(None);
    };
    let start = at;
    if identifier(base) {
        at += 1;
    } else {
        while tokens.get(at).copied().is_some_and(builtin_word) {
            budget.step()?;
            at += 1;
            if at - start > MAX_BUILTIN_WORDS {
                return Ok(None);
            }
        }
        if !BUILTINS.contains(&&tokens[start..at]) {
            return Ok(None);
        }
    }
    if !cv(tokens, &mut at, &mut seen, budget)? {
        return Ok(None);
    }
    let mut own = 0;
    let mut pointer = false;
    while tokens.get(at) == Some(&b"*".as_slice()) {
        budget.step()?;
        pointer = true;
        at += 1;
        own = at;
        if !cv(tokens, &mut at, &mut 0, budget)? {
            return Ok(None);
        }
    }
    if tokens
        .get(at)
        .is_some_and(|token| matches!(*token, b"&" | b"&&"))
    {
        at += 1;
        own = at;
        if base == b"void" && !pointer {
            return Ok(None);
        }
    }
    Ok(Some(TypeEnd {
        end: at,
        void: base == b"void" && !pointer,
        own,
    }))
}

/// Appends the key of `tokens`, a return type the grammar reads whole, or
/// answers `false`: its [`type_key`], which keeps every const/volatile.
/// Charged what reading and keying the type charge.
pub(super) fn return_type<'s, B: WorkBudget>(
    tokens: &[&'s [u8]],
    key: &mut Vec<&'s [u8]>,
    budget: &B,
) -> Result<bool, B::Error> {
    if type_end(tokens, budget)?.is_none_or(|parsed| parsed.end != tokens.len()) {
        return Ok(false);
    }
    type_key(tokens, tokens.len(), key, budget)?;
    Ok(true)
}

/// The key of a parameter list the grammar accepts, or `None`: each
/// parameter's key ([`parameter`]), `,` between parameters, and nothing
/// for sole void. Charged one step for each token of the list, and what
/// reading each parameter charges.
pub(super) fn parameter_key<'s, B: WorkBudget>(
    tokens: &[&'s [u8]],
    budget: &B,
) -> Result<Option<Vec<&'s [u8]>>, B::Error> {
    let mut key = Vec::new();
    if tokens.is_empty() || tokens == [b"void".as_slice()] {
        return Ok(Some(key));
    }
    let mut start = 0;
    for end in 0..=tokens.len() {
        budget.step()?;
        if end < tokens.len() && tokens[end] != b"," {
            continue;
        }
        if start != 0 {
            key.push(tokens[start - 1]);
        }
        if !parameter(&tokens[start..end], &mut key, budget)? {
            return Ok(None);
        }
        start = end + 1;
    }
    Ok(Some(key))
}

/// Appends the key of one parameter the grammar accepts, or answers
/// `false`: the key of its type ([`type_key`]) without the name after it,
/// and without each const/volatile that no `*` or `&` follows, which
/// qualifies the parameter itself. Charged what [`type_key`] and reading
/// the type charge.
fn parameter<'s, B: WorkBudget>(
    tokens: &[&'s [u8]],
    key: &mut Vec<&'s [u8]>,
    budget: &B,
) -> Result<bool, B::Error> {
    let Some(parsed) = type_end(tokens, budget)? else {
        return Ok(false);
    };
    let at = parsed.end;
    if parsed.void || !(at == tokens.len() || (at + 1 == tokens.len() && identifier(tokens[at]))) {
        return Ok(false);
    }
    type_key(&tokens[..at], parsed.own, key, budget)?;
    Ok(true)
}

/// Appends the key of `tokens`, a type that [`type_end`] reads whole: its
/// tokens in order, except that the const/volatile of each level follow the
/// level's other tokens, in the order of [`QUALIFIERS`]. The levels are the
/// base type and each `*`, so `const char *` and `char const *` key alike
/// and a qualifier never moves to another level. Each const/volatile at or
/// after `own` is left out. Charged one step for each token.
fn type_key<'s, B: WorkBudget>(
    tokens: &[&'s [u8]],
    own: usize,
    key: &mut Vec<&'s [u8]>,
    budget: &B,
) -> Result<(), B::Error> {
    let mut level = 0;
    for (position, &token) in tokens.iter().enumerate() {
        budget.step()?;
        if let Some(bit) = qualifier(token) {
            if position < own {
                level |= bit;
            }
            continue;
        }
        if matches!(token, b"*" | b"&" | b"&&") {
            push_qualifiers(key, std::mem::take(&mut level));
        }
        key.push(token);
    }
    push_qualifiers(key, level);
    Ok(())
}

/// Appends the qualifiers of the set `bits` in the order of [`QUALIFIERS`].
fn push_qualifiers(key: &mut Vec<&[u8]>, bits: u8) {
    for (at, qualifier) in QUALIFIERS.into_iter().enumerate() {
        if bits & (1 << at) != 0 {
            key.push(qualifier);
        }
    }
}
