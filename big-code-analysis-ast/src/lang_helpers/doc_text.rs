//! Doc-comment recognition by bytes, for the grammars that emit one
//! comment kind for every comment form (#1597).
//!
//! Rust (a doc marker child), Groovy (`groovydoc_comment`) and
//! Perl (`pod_statement`) mark documentation structurally. Every other
//! grammar parses `/** … */`, `///` or `---` to the same `comment` node
//! as a plain comment, so the opening marker is the only evidence, and
//! each language's own tool decides which markers count: Doxygen, javac,
//! Kotlin's lexer, JSDoc, PHP's scanner, Roslyn and LDoc disagree at the
//! edges (`/***`, `////`, `/**/`), and the predicates below follow each
//! tool rather than one rule for all. The slice they inspect is the
//! comment node's own span, which never reaches `to_string_lossy`
//! (grammar-dispatch rule 10): a comment's bytes may be any encoding,
//! and a marker is ASCII.
//!
//! Deliberate deviations, all on the strict side: `////` is never
//! documentation (tree-sitter-rust and Roslyn reject it; Doxygen's and
//! javac's lexers accept it, but a line of slashes is a banner, not
//! prose); the empty `/**/` is never documentation (javac lexes it as
//! an empty doc comment, which documents nothing); and a doc marker has
//! to open the comment — a `/**` found later in a comment's text is
//! text. Java's source documentation view does not use these markers:
//! its `Checker::is_source_doc_comment` (`checker/java.rs`) follows
//! javac and accepts `////` and `/**/`. The DLOC reading keeps
//! [`java_doc`].
//!
//! Every test here reads bytes only and never a `Node`; which of the
//! comments they accept document, and what, is the binding walk's
//! question in [`super::doc_comment`] (#1649).

use crate::work::budget::{NoBudget, WorkBudget, infallible};
use crate::work::bytes as scan;

/// `/**` opened by a byte that is neither `*` nor `/`: the Javadoc /
/// JSDoc / Doxygen block form. Rejects the empty `/**/` and the banner
/// `/***`, as JSDoc ("more than 3 stars will be ignored"), Doxygen
/// (`JAVADOC_BANNER` defaults to `NO`) and Roslyn do.
#[inline]
#[must_use]
pub(crate) fn javadoc_block(s: &[u8]) -> bool {
    matches!(s, [b'/', b'*', b'*', b, ..] if *b != b'*' && *b != b'/')
}

/// A JSDoc comment as tsc reads it (`isJSDocLikeText`): `/**` followed
/// by any byte but `/`. Unlike JSDoc itself it takes the banner `/***`;
/// only the empty `/**/` is rejected. TypeScript and TSX follow tsc, since
/// tsc is what reads their doc comments (#1597).
#[inline]
#[must_use]
pub(crate) fn tsdoc_block(s: &[u8]) -> bool {
    matches!(s, [b'/', b'*', b'*', b, ..] if *b != b'/')
}

/// `///` not followed by a fourth slash: the C# / Doxygen / Rust line
/// form, including the after-member `///<`. Rejects `////`.
#[inline]
#[must_use]
fn triple_slash(s: &[u8]) -> bool {
    matches!(s, [b'/', b'/', b'/', rest @ ..] if rest.first() != Some(&b'/'))
}

/// A Doxygen comment block in a C-family language: the Javadoc block,
/// the Qt `/*!` block, and the `///` / `//!` line forms, each also in
/// its after-member `<` spelling (Doxygen, "Comment blocks for C-like
/// languages"). `////` is rejected — stricter than Doxygen's own lexer,
/// see the module doc.
#[inline]
#[must_use]
pub(crate) fn doxygen(s: &[u8]) -> bool {
    javadoc_block(s) || s.starts_with(b"/*!") || triple_slash(s) || s.starts_with(b"//!")
}

/// A Javadoc comment: any `/**` block but the empty `/**/` (a third
/// `*` is just a leading asterisk the spec discards), plus the JEP 467
/// Markdown form `///`. Javac's lexer also takes `/**/` and `////` as
/// doc comments; this LOC marker, which DLOC reads, rejects both, as
/// the module doc says. Java's source documentation view accepts them.
#[inline]
#[must_use]
pub(crate) fn java_doc(s: &[u8]) -> bool {
    kotlin_doc(s) || triple_slash(s)
}

/// A KDoc block as Kotlin's lexer tokenises it: `/**` except the empty
/// `/**/`. `/***` is KDoc; line comments never are.
#[inline]
#[must_use]
pub(crate) fn kotlin_doc(s: &[u8]) -> bool {
    s.starts_with(b"/**") && s != b"/**/"
}

/// A PHPDoc block as the Zend scanner tokenises `T_DOC_COMMENT`: `/**`
/// followed by whitespace. `/**/`, `/***` and `/**x` are plain comments.
#[inline]
#[must_use]
pub(crate) fn phpdoc(s: &[u8]) -> bool {
    s.starts_with(b"/**") && s.get(3).is_some_and(u8::is_ascii_whitespace)
}

/// A C# XML documentation comment as Roslyn lexes it: `///` (not
/// `////`) or `/**` (not `/**/` nor `/***`). `//!` and `/*!` are the
/// Doxygen spellings and are plain comments here.
#[inline]
#[must_use]
pub(crate) fn csharp_doc(s: &[u8]) -> bool {
    triple_slash(s) || javadoc_block(s)
}

/// A doc comment's line with the delimiters JSDoc's `unwrap` strips: the
/// indent, one leading `*` and the space after it.
fn jsdoc_line<'s, B: WorkBudget>(line: &'s [u8], budget: &B) -> Result<&'s [u8], B::Error> {
    let line = scan::trim_start(line, budget)?;
    let line = line.strip_prefix(b"*").unwrap_or(line);
    Ok(line.strip_prefix(b" ").unwrap_or(line))
}

/// The lines of a `/** … */` body, delimiters and the extra stars at
/// either end stripped (`unwrap`), each with its leading ` * ` stripped
/// ([`jsdoc_line`]). `Clone`, so a tag's text — every line up to the next
/// tag, as JSDoc's `toTags` reads it — can be read in place from the line
/// that opened it.
fn jsdoc_lines<'s, 'b, B: WorkBudget>(
    s: &'s [u8],
    budget: &'b B,
) -> Result<impl Iterator<Item = Result<&'s [u8], B::Error>> + Clone + use<'s, 'b, B>, B::Error> {
    let body = s.strip_prefix(b"/**").unwrap_or(s);
    let body = body.strip_suffix(b"*/").unwrap_or(body);
    let start = scan::position(body, |b| b != b'*', budget)?.unwrap_or(body.len());
    let end = scan::rposition(body, |b| b != b'*', budget)?.map_or(start, |at| at + 1);
    Ok(scan::lines(&body[start..end], budget).map(move |line| jsdoc_line(line?, budget)))
}

/// A tag that a line opens: its title and the text after it on the line.
struct JsdocTag<'s> {
    title: &'s [u8],
    text: &'s [u8],
}

/// The tag a line opens, if it starts one.
fn jsdoc_tag_open<'s, B: WorkBudget>(
    line: &'s [u8],
    budget: &B,
) -> Result<Option<JsdocTag<'s>>, B::Error> {
    let Some(tag) = scan::trim_start(line, budget)?.strip_prefix(b"@") else {
        return Ok(None);
    };
    let title =
        scan::position(tag, |byte| byte.is_ascii_whitespace(), budget)?.unwrap_or(tag.len());
    Ok((title > 0).then(|| {
        let (title, text) = tag.split_at(title);
        JsdocTag { title, text }
    }))
}

/// The JSDoc tags that always make a comment a file's: `@file`,
/// `@fileoverview`, `@overview` and `@module`.
const JSDOC_FILE_TAGS: [&[u8]; 4] = [b"file", b"fileoverview", b"overview", b"module"];

/// Whether `title` is one of `names`, in any case, as JSDoc's tag
/// dictionary `normalize`s titles.
fn jsdoc_title_in(title: &[u8], names: &[&[u8]]) -> bool {
    names.iter().any(|name| title.eq_ignore_ascii_case(name))
}

/// Whether a line of the `/** … */` body `s` opens a tag whose title
/// `wanted` accepts.
fn jsdoc_has_tag<B: WorkBudget>(
    s: &[u8],
    wanted: impl Fn(&[u8]) -> bool,
    budget: &B,
) -> Result<bool, B::Error> {
    for line in jsdoc_lines(s, budget)? {
        if let Some(tag) = jsdoc_tag_open(line?, budget)?
            && wanted(tag.title)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether a JSDoc tag's text names a symbol: anything left once the
/// `{type}` that may lead it is set aside.
fn jsdoc_names<'a, B: WorkBudget>(
    lines: impl IntoIterator<Item = Result<&'a [u8], B::Error>>,
    budget: &B,
) -> Result<bool, B::Error> {
    // The lines joined, read once without joining them: a `{type}` is
    // skipped by brace depth, and anything non-blank after it names.
    let mut leading = true;
    let mut depth = 0_usize;
    for line in lines {
        for &byte in line? {
            budget.bytes(1)?;
            if leading && !byte.is_ascii_whitespace() {
                leading = false;
                if byte == b'{' {
                    depth = 1;
                    continue;
                }
            }
            if depth > 0 {
                match byte {
                    b'{' => depth += 1,
                    b'}' => depth -= 1,
                    _ => {}
                }
            } else if !byte.is_ascii_whitespace() {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// [`jsdoc_virtual_with_budget`] without a budget.
#[must_use]
pub(crate) fn jsdoc_virtual(s: &[u8]) -> bool {
    infallible(jsdoc_virtual_with_budget(s, &NoBudget))
}

/// A JSDoc *virtual* comment, which stands alone: it documents the symbol
/// its tags name rather than the code after it, and the code after it gets
/// no doc from it (`createSymbolDoclet` drops a comment that set a name).
/// `@file`, `@fileoverview`, `@overview` and `@module` always set one; the
/// tags that take a name set one only when given it. `@license` sets none,
/// so a licence comment documents what follows like any other (#1613).
/// Titles match in any case, as the tag dictionary's `normalize` does.
pub(crate) fn jsdoc_virtual_with_budget<B: WorkBudget>(
    s: &[u8],
    budget: &B,
) -> Result<bool, B::Error> {
    const NAMING: [&[u8]; 18] = [
        b"name",
        b"function",
        b"func",
        b"method",
        b"class",
        b"constructor",
        b"constant",
        b"const",
        b"member",
        b"var",
        b"namespace",
        b"mixin",
        b"interface",
        b"event",
        b"external",
        b"host",
        b"typedef",
        b"callback",
    ];
    let mut lines = jsdoc_lines(s, budget)?;
    while let Some(line) = lines.next() {
        budget.step()?;
        let Some(JsdocTag { title, text }) = jsdoc_tag_open(line?, budget)? else {
            continue;
        };
        if jsdoc_title_in(title, &JSDOC_FILE_TAGS) {
            return Ok(true);
        }
        // The tag's text runs over every line up to the next tag.
        // `jsdoc_names` returns at the first error it reads, so the lines
        // after one are never asked.
        if jsdoc_title_in(title, &NAMING) {
            let rest = lines.clone().map_while(|line| {
                line.and_then(|line| Ok(jsdoc_tag_open(line, budget)?.is_none().then_some(line)))
                    .transpose()
            });
            if jsdoc_names(std::iter::once(Ok(text)).chain(rest), budget)? {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// Whether a JSDoc comment carries a file tag (`@file`, `@fileoverview`,
/// `@overview` or `@module`, in any case), which makes it the file's
/// documentation.
pub(crate) fn jsdoc_file_with_budget<B: WorkBudget>(
    s: &[u8],
    budget: &B,
) -> Result<bool, B::Error> {
    jsdoc_has_tag(s, |title| jsdoc_title_in(title, &JSDOC_FILE_TAGS), budget)
}

/// [`tsdoc_module_with_budget`] without a budget.
#[must_use]
pub(crate) fn tsdoc_module(s: &[u8]) -> bool {
    infallible(tsdoc_module_with_budget(s, &NoBudget))
}

/// A TypeDoc module comment: one carrying `@module` or
/// `@packageDocumentation`, which `getCommentImpl` withholds from any
/// declaration and reads as the file's documentation (#1613).
pub(crate) fn tsdoc_module_with_budget<B: WorkBudget>(
    s: &[u8],
    budget: &B,
) -> Result<bool, B::Error> {
    jsdoc_has_tag(
        s,
        |title| title == b"module" || title == b"packageDocumentation",
        budget,
    )
}

/// [`go_directive_with_budget`] without a budget.
#[must_use]
pub(crate) fn go_directive(s: &[u8]) -> bool {
    infallible(go_directive_with_budget(s, &NoBudget))
}

/// A go/doc directive line, part of a lead comment group but not of
/// its text (go.dev/doc/comment, "Directives"): `//go:build`,
/// `//line `, `//extern `, `//export `, and the general
/// `//[a-z0-9]+:[a-z0-9]` form. A directive has no space after `//`.
pub(crate) fn go_directive_with_budget<B: WorkBudget>(
    s: &[u8],
    budget: &B,
) -> Result<bool, B::Error> {
    let Some(rest) = s.strip_prefix(b"//") else {
        return Ok(false);
    };
    if rest.starts_with(b"line ") || rest.starts_with(b"extern ") || rest.starts_with(b"export ") {
        return Ok(true);
    }
    let word = scan::position(
        rest,
        |b| !b.is_ascii_lowercase() && !b.is_ascii_digit(),
        budget,
    )?
    .unwrap_or(rest.len());
    Ok(word > 0
        && rest.get(word) == Some(&b':')
        && rest
            .get(word.saturating_add(1))
            .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit()))
}

/// A Ruby comment that opens a documentation block whatever follows it:
/// RDoc's `##`, which introduces a metaprogrammed method's docs
/// (`RDoc::Parser::Ruby`), or a YARD `@!` directive (`# @!method`,
/// `# @!attribute`, `# @!macro`, `# @!parse`), which documents a DSL call
/// rather than a `def` (#1597). The `##` is exactly two `#`: YARD sets its
/// hash flag only for a `##` prefix and RDoc reads a lone `##` line, so a
/// `####…` banner or a `##### Helpers #####` divider opens nothing.
#[must_use]
pub(crate) fn ruby_directive_opener(s: &[u8]) -> bool {
    if s.starts_with(b"##") && s.get(2) != Some(&b'#') {
        return true;
    }
    s.strip_prefix(b"#").is_some_and(|rest| {
        rest.iter()
            .position(|b| *b != b' ' && *b != b'\t')
            .is_some_and(|at| rest[at..].starts_with(b"@!"))
    })
}

/// [`ruby_magic_comment_with_budget`] without a budget.
#[must_use]
pub(crate) fn ruby_magic_comment(s: &[u8]) -> bool {
    infallible(ruby_magic_comment_with_budget(s, &NoBudget))
}

/// The comment lines YARD drops before documenting: a shebang, an
/// encoding line and the `frozen_string_literal` magic comment, as
/// YARD's `SHEBANG_LINE`, `ENCODING_LINE` and `FROZEN_STRING_LINE` name
/// them, case-insensitively. YARD applies them only before the first
/// token; here a line is excluded wherever it sits, so the match is on
/// the whole comment — `# coding: utf-8`, `# -*- coding: utf-8 -*-`,
/// `# vim: set fileencoding=utf-8 :`, `# frozen_string_literal: true` —
/// and a documentation row that only mentions an encoding (`# Encoding:
/// defaults to UTF-8.`) stays documentation. What this loses is a
/// comment that repeats a magic line mid-file.
pub(crate) fn ruby_magic_comment_with_budget<B: WorkBudget>(
    s: &[u8],
    budget: &B,
) -> Result<bool, B::Error> {
    if s.starts_with(b"#!") {
        return Ok(true);
    }
    let Some(body) = s.strip_prefix(b"#") else {
        return Ok(false);
    };
    let body = scan::trim(body, budget)?;
    Ok(ruby_modeline(body, budget)? || ruby_magic_setting(body, budget)?)
}

/// An Emacs (`-*- … -*-`) or Vim (`vim: …`) modeline that carries the
/// magic setting among others: an encoding, or for Emacs the
/// frozen-string flag. A modeline's key is never a magic one, so
/// `ruby_magic_setting` cannot also match it.
fn ruby_modeline<B: WorkBudget>(body: &[u8], budget: &B) -> Result<bool, B::Error> {
    if body.len() >= 6 && body.starts_with(b"-*-") && body.ends_with(b"-*-") {
        return Ok(scan::contains_ci(body, b"coding", budget)?
            || scan::contains_ci(body, b"frozen", budget)?);
    }
    Ok(body
        .get(..4)
        .is_some_and(|head| head.eq_ignore_ascii_case(b"vim:"))
        && scan::contains_ci(body, b"coding", budget)?)
}

/// A comment that is one magic setting and nothing else: `key: value`
/// or `key=value`, the key a magic one and the value a single word.
fn ruby_magic_setting<B: WorkBudget>(body: &[u8], budget: &B) -> Result<bool, B::Error> {
    let Some(separator) = scan::position(body, |b| matches!(b, b':' | b'='), budget)? else {
        return Ok(false);
    };
    let (key, value) = body.split_at(separator);
    let value = scan::trim_start(value.get(1..).unwrap_or_default(), budget)?;
    let key = scan::trim_end(key, budget)?;
    let known = [
        &b"coding"[..],
        b"encoding",
        b"frozen_string_literal",
        b"frozen-string-literal",
    ]
    .iter()
    .any(|known| key.eq_ignore_ascii_case(known));
    Ok(known
        && !value.is_empty()
        && scan::position(
            value,
            |b| !b.is_ascii_alphanumeric() && !matches!(b, b'-' | b'_' | b'.'),
            budget,
        )?
        .is_none())
}

/// [`pod_comment_region_with_budget`] without a budget.
#[must_use]
pub(crate) fn pod_comment_region(s: &[u8]) -> bool {
    infallible(pod_comment_region_with_budget(s, &NoBudget))
}

/// A POD block that is nothing but `comment` regions — `=begin comment`
/// … `=end comment` or a `=for comment` paragraph — which perlpod leaves
/// to no formatter and perlfaq7 recommends for commenting code out: POD
/// syntax, not documentation. A region covers only its own text, as
/// perlpod scopes it: a `=for comment` paragraph ends at the next blank
/// line and a `=begin comment` region at its `=end comment`, so a block
/// that goes on to document something (`=head1 NAME` …) is documentation.
/// White space is ASCII white space, without the vertical tab, as the
/// LOC rule has always read it.
pub(crate) fn pod_comment_region_with_budget<B: WorkBudget>(
    s: &[u8],
    budget: &B,
) -> Result<bool, B::Error> {
    enum Region {
        Outside,
        Paragraph,
        Begin,
    }
    let mut region = Region::Outside;
    let mut saw_comment = false;
    for line in scan::lines(s, budget) {
        let line = line?;
        match (&region, PodLine::read(line, ascii_space, budget)?) {
            // Pod::Simple closes a paragraph at a cut prefix. An open
            // `=begin comment` still needs its matching `=end comment`.
            (Region::Paragraph, PodLine::Blank | PodLine::Cut)
            | (Region::Begin, PodLine::EndComment) => {
                region = Region::Outside;
            }
            (Region::Paragraph | Region::Begin, _)
            | (Region::Outside, PodLine::Blank | PodLine::Cut) => {}
            (Region::Outside, PodLine::ForComment) => {
                region = Region::Paragraph;
                saw_comment = true;
            }
            (Region::Outside, PodLine::BeginComment) => {
                region = Region::Begin;
                saw_comment = true;
            }
            (Region::Outside, PodLine::EndComment | PodLine::Other) => {
                return Ok(false);
            }
        }
    }
    Ok(saw_comment)
}

/// White space as the LOC row count reads it, without the vertical tab
/// that Perl's `\s` takes.
fn ascii_space(byte: u8) -> bool {
    byte.is_ascii_whitespace()
}

/// Whether a POD block holds `comment` regions and nothing a POD processor
/// shows, read as `Pod::Simple` reads it: the question of the documentation,
/// where [`pod_comment_region`] keeps the LOC rule of the documentation
/// row count. White space is Perl's `\s`, as in `Pod::Simple`'s patterns. A
/// command counts only where it opens a paragraph. The paragraph of a `=pod`
/// or `=encoding` command says nothing, nor does the rest of the paragraph of
/// the `=end comment` that ends a region. A `=begin comment` region holds
/// nested ones: only its matching `=end comment` ends it.
pub(crate) fn pod_comment_only_with_budget<B: WorkBudget>(
    block: &[u8],
    budget: &B,
) -> Result<bool, B::Error> {
    // The open regions, whether the paragraph says nothing up to the next
    // blank line, whether the line opens a paragraph, and whether a region
    // was seen.
    let (mut depth, mut silent, mut opens, mut regions) = (0_usize, false, true, false);
    for line in scan::lines(block, budget) {
        let line = line?;
        let read = PodLine::read(line, scan::regex_space, budget)?;
        let command = opens;
        opens = matches!(read, PodLine::Blank);
        if depth > 0 {
            depth = nested(depth, &read, command);
            silent = depth == 0;
        } else if silent {
            silent = !opens;
        } else {
            match read {
                PodLine::Blank => {}
                PodLine::ForComment => (silent, regions) = (true, true),
                PodLine::BeginComment => (depth, regions) = (1, true),
                _ if says_nothing(line) => silent = true,
                PodLine::Cut => return Ok(regions),
                PodLine::EndComment | PodLine::Other => return Ok(false),
            }
        }
    }
    Ok(regions)
}

/// The regions open behind a line in a `=begin comment` region: a command
/// that opens a paragraph opens a nested region or ends one.
fn nested(depth: usize, read: &PodLine, command: bool) -> usize {
    match read {
        PodLine::BeginComment if command => depth + 1,
        PodLine::EndComment if command => depth - 1,
        _ => depth,
    }
}

/// Whether `line` is a `=pod` or `=encoding` command: the word, then white
/// space or the end of the line. A POD processor shows neither.
fn says_nothing(line: &[u8]) -> bool {
    [&b"=pod"[..], b"=encoding"].iter().any(|command| {
        line.strip_prefix(*command)
            .is_some_and(|rest| rest.first().copied().is_none_or(scan::regex_space))
    })
}

/// What one line of a POD block is to its `comment` regions.
enum PodLine {
    Blank,
    Cut,
    ForComment,
    BeginComment,
    EndComment,
    Other,
}

impl PodLine {
    /// The line read with `space` as white space.
    fn read<B: WorkBudget>(
        line: &[u8],
        space: fn(u8) -> bool,
        budget: &B,
    ) -> Result<Self, B::Error> {
        Ok(
            if scan::position(line, |byte| !space(byte), budget)?.is_none() {
                Self::Blank
            } else if line.starts_with(b"=cut") {
                Self::Cut
            } else if pod_comment_command(line, b"=for", space, budget)? {
                Self::ForComment
            } else if pod_comment_command(line, b"=begin", space, budget)? {
                Self::BeginComment
            } else if pod_comment_command(line, b"=end", space, budget)? {
                Self::EndComment
            } else {
                Self::Other
            },
        )
    }
}

/// Whether `line` is the POD command `command` (`=begin`, `=end` or
/// `=for`) with the format name `comment`: the command, white space, then
/// the name. `space` is the white space of the reading: Perl's `\s`
/// ([`scan::regex_space`]) for the documentation, ASCII white space for the
/// LOC row count.
pub(crate) fn pod_comment_command<B: WorkBudget>(
    line: &[u8],
    command: &[u8],
    space: fn(u8) -> bool,
    budget: &B,
) -> Result<bool, B::Error> {
    let Some(rest) = line.strip_prefix(command) else {
        return Ok(false);
    };
    if !rest.first().copied().is_some_and(space) {
        return Ok(false);
    }
    let format = scan::position(rest, |byte| !space(byte), budget)?.unwrap_or(rest.len());
    Ok(is_comment_format(&rest[format..], space))
}

/// Whether a POD command's format name is `comment`.
fn is_comment_format(format: &[u8], space: fn(u8) -> bool) -> bool {
    format
        .strip_prefix(b"comment")
        .is_some_and(|after| after.first().copied().is_none_or(space))
}

/// An LDoc block opener, per `lang.lua`: a line comment starting with
/// three or more dashes (`start_comment_ = '^%-%-%-+'`, so a line of
/// dashes alone opens too) unless it ends in a dash run preceded by a
/// non-dash (`end_comment_ = '[^%-]%-%-+[^-]*\n$'` — `--- x ---` is an
/// end marker), or a long comment whose body opens with a dash
/// (`block_comment = '^%-%-%[=*%[%-+'`).
pub(crate) fn ldoc_opener_with_budget<B: WorkBudget>(
    s: &[u8],
    budget: &B,
) -> Result<bool, B::Error> {
    if let Some(body) = lua_long_comment_body(s, budget)? {
        return Ok(body.first() == Some(&b'-'));
    }
    Ok(s.starts_with(b"---") && !ldoc_end_marker(s, budget)?)
}

/// [`lua_long_comment_with_budget`] without a budget.
#[must_use]
pub(crate) fn lua_long_comment(s: &[u8]) -> bool {
    infallible(lua_long_comment_with_budget(s, &NoBudget))
}

/// A Lua long comment, `--[[ … ]]` or a levelled `--[==[ … ]==]`, as
/// opposed to a line comment that merely starts `--[`.
pub(crate) fn lua_long_comment_with_budget<B: WorkBudget>(
    s: &[u8],
    budget: &B,
) -> Result<bool, B::Error> {
    Ok(lua_long_comment_body(s, budget)?.is_some())
}

/// The text after a long comment's opening bracket, or `None` when `s`
/// is not a long comment.
pub(crate) fn lua_long_comment_body<'s, B: WorkBudget>(
    s: &'s [u8],
    budget: &B,
) -> Result<Option<&'s [u8]>, B::Error> {
    let Some(rest) = s.strip_prefix(b"--[") else {
        return Ok(None);
    };
    let levels = scan::position(rest, |b| b != b'=', budget)?.unwrap_or(rest.len());
    Ok(rest[levels..].strip_prefix(b"["))
}

/// The part of comment `s` whose text LDoc reads: all of it, except that a
/// long comment spanning rows loses its closing row and the line end above
/// it, since LDoc's `tools.grab_block_comment` drops the whole row that
/// holds the closer (`--]]` included).
pub(crate) fn ldoc_read_spelling<'s, B: WorkBudget>(
    s: &'s [u8],
    budget: &B,
) -> Result<&'s [u8], B::Error> {
    if !lua_long_comment_with_budget(s, budget)? {
        return Ok(s);
    }
    Ok(match scan::rposition(s, |b| b == b'\n', budget)? {
        Some(lf) => s[..lf].strip_suffix(b"\r").unwrap_or(&s[..lf]),
        None => s,
    })
}

/// `[^-]--+[^-]*$`: the line's final dash run has two or more dashes and
/// something other than a dash before it.
fn ldoc_end_marker<B: WorkBudget>(s: &[u8], budget: &B) -> Result<bool, B::Error> {
    let trimmed = scan::rposition(s, |b| b == b'-', budget)?.map_or(0, |at| at + 1);
    let start = scan::rposition(&s[..trimmed], |b| b != b'-', budget)?.map_or(0, |at| at + 1);
    let dashes = trimmed - start;
    Ok(dashes >= 2 && trimmed > dashes)
}

/// How shdoc 1.4 reads one comment row, by the pattern rules of its
/// program: a tag line, a tag line whose text shdoc gives to the file
/// (`@name`, `@file`, `@brief`), or text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ShdocRow {
    Text,
    Tag,
    FileTag,
}

// shdoc matches these as `# @name`: exactly one space, and any bytes
// after the name, so `# @seealso` is its `@see`.
const SHDOC_FILE_TAGS: [&[u8]; 3] = [b"name", b"file", b"brief"];
const SHDOC_LINE_TAGS: [&[u8]; 8] = [
    b"internal",
    b"description",
    b"section",
    b"example",
    b"set",
    b"exitcode",
    b"see",
    b"deprecated",
];
// shdoc matches these after one or more blanks, and wants blanks and
// then text after the name.
const SHDOC_VALUE_TAGS: [&[u8]; 5] = [b"option", b"arg", b"stdin", b"stdout", b"stderr"];

/// The class of the comment row `s`, which starts at its `#`.
pub(crate) fn shdoc_row_with_budget<B: WorkBudget>(
    s: &[u8],
    budget: &B,
) -> Result<ShdocRow, B::Error> {
    let Some(rest) = s.strip_prefix(b"#") else {
        return Ok(ShdocRow::Text);
    };
    if let Some(row) = rest.strip_prefix(b" @").and_then(shdoc_fixed_tag) {
        return Ok(row);
    }
    let blanks = shdoc_blanks(rest, budget)?;
    Ok(match rest[blanks..].strip_prefix(b"@") {
        Some(name) if blanks > 0 && shdoc_value_tag(name, budget)? => ShdocRow::Tag,
        _ => ShdocRow::Text,
    })
}

/// A tag that shdoc matches as `# @name`, by the name that `name` opens with.
fn shdoc_fixed_tag(name: &[u8]) -> Option<ShdocRow> {
    if SHDOC_FILE_TAGS.iter().any(|tag| name.starts_with(tag)) {
        Some(ShdocRow::FileTag)
    } else if SHDOC_LINE_TAGS.iter().any(|tag| name.starts_with(tag)) {
        Some(ShdocRow::Tag)
    } else {
        None
    }
}

/// A tag that shdoc matches after one or more blanks: `noargs` with
/// nothing but blanks after it, or one of the five names that want blanks
/// and then text.
fn shdoc_value_tag<B: WorkBudget>(name: &[u8], budget: &B) -> Result<bool, B::Error> {
    if let Some(after) = name.strip_prefix(b"noargs")
        && shdoc_blanks(after, budget)? == after.len()
    {
        return Ok(true);
    }
    for tag in SHDOC_VALUE_TAGS {
        if let Some(after) = name.strip_prefix(tag) {
            let blanks = shdoc_blanks(after, budget)?;
            if blanks > 0 && blanks < after.len() {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// The length of the run of spaces and tabs that `s` opens with.
fn shdoc_blanks<B: WorkBudget>(s: &[u8], budget: &B) -> Result<usize, B::Error> {
    Ok(scan::position(s, |b| !matches!(b, b' ' | b'\t'), budget)?.unwrap_or(s.len()))
}

/// A row that ShellCheck 0.8.0 reads as a directive: `#`, optional
/// blanks, then `shellcheck`. It reports a parse error for a row that goes
/// on in another way (`# shellchecker x`), so such a row is no prose
/// either.
pub(crate) fn shellcheck_directive_with_budget<B: WorkBudget>(
    s: &[u8],
    budget: &B,
) -> Result<bool, B::Error> {
    let Some(rest) = s.strip_prefix(b"#") else {
        return Ok(false);
    };
    Ok(rest[shdoc_blanks(rest, budget)?..].starts_with(b"shellcheck"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ruby_directive_opener_accepts_rdoc_and_yard_forms() {
        assert!(ruby_directive_opener(b"##"));
        assert!(ruby_directive_opener(b"## Section"));
        assert!(ruby_directive_opener(b"# @!method foo"));
        assert!(ruby_directive_opener(b"#\t@!macro bar"));
        assert!(!ruby_directive_opener(b"# plain"));
        assert!(!ruby_directive_opener(b"# @param x"));
        assert!(!ruby_directive_opener(b"#!/usr/bin/env ruby"));
        // A banner or divider: three or more `#` are neither RDoc's lone
        // `##` nor YARD's `##` prefix.
        assert!(!ruby_directive_opener(b"###"));
        assert!(!ruby_directive_opener(b"########################"));
        assert!(!ruby_directive_opener(b"##### Private helpers #####"));
    }

    #[test]
    fn javadoc_block_accepts_the_block_form_only() {
        assert!(javadoc_block(b"/** doc */"));
        assert!(javadoc_block(b"/**\n * doc\n */"));
        assert!(!javadoc_block(b"/**/"), "empty block");
        assert!(!javadoc_block(b"/*** banner */"), "three stars");
        assert!(!javadoc_block(b"/* plain */"));
        assert!(!javadoc_block(b"// plain"));
        assert!(!javadoc_block(b"/**"), "nothing after the marker");
    }

    #[test]
    fn triple_slash_rejects_a_fourth_slash() {
        assert!(triple_slash(b"/// doc"));
        assert!(triple_slash(b"///"), "bare marker still opens a doc line");
        assert!(triple_slash(b"///< after member"));
        assert!(!triple_slash(b"//// banner"));
        assert!(!triple_slash(b"// plain"));
    }

    #[test]
    fn doxygen_covers_the_four_markers_and_their_member_forms() {
        for doc in [
            &b"/** d */"[..],
            b"/*! d */",
            b"/// d",
            b"//! d",
            b"/**< d */",
            b"/*!< d */",
            b"///< d",
            b"//!< d",
        ] {
            assert!(doxygen(doc), "{}", String::from_utf8_lossy(doc));
        }
        for plain in [&b"/* d */"[..], b"// d", b"/**/", b"/*** d */", b"//// d"] {
            assert!(!doxygen(plain), "{}", String::from_utf8_lossy(plain));
        }
    }

    #[test]
    fn java_doc_follows_javac_on_three_stars_and_jep_467() {
        assert!(java_doc(b"/** d */"));
        assert!(java_doc(b"/*** d */"), "javac discards leading asterisks");
        assert!(java_doc(b"/// d"), "JEP 467 Markdown doc comment");
        assert!(!java_doc(b"/**/"));
        assert!(!java_doc(b"//// d"));
        assert!(!java_doc(b"/* d */"));
        assert!(!java_doc(b"// d"));
    }

    #[test]
    fn kotlin_doc_is_any_block_but_the_empty_one() {
        assert!(kotlin_doc(b"/** d */"));
        assert!(kotlin_doc(b"/*** d */"));
        assert!(!kotlin_doc(b"/**/"));
        assert!(!kotlin_doc(b"/// d"), "KDoc has no line form");
    }

    #[test]
    fn phpdoc_needs_whitespace_after_the_marker() {
        assert!(phpdoc(b"/** d */"));
        assert!(phpdoc(b"/**\n * d\n */"));
        assert!(!phpdoc(b"/**/"));
        assert!(!phpdoc(b"/*** d */"));
        assert!(!phpdoc(b"/**d */"));
        assert!(!phpdoc(b"# d"));
        assert!(!phpdoc(b"// d"));
    }

    #[test]
    fn csharp_doc_rejects_the_doxygen_only_spellings() {
        assert!(csharp_doc(b"/// <summary>d</summary>"));
        assert!(csharp_doc(b"/** d */"));
        for plain in [
            &b"//! d"[..],
            b"/*! d */",
            b"//// d",
            b"/**/",
            b"/*** d */",
            b"// d",
        ] {
            assert!(!csharp_doc(plain), "{}", String::from_utf8_lossy(plain));
        }
    }

    /// Each row is what `jsdoc -X` 4.x made of the comment above a call:
    /// a doclet of its own (virtual) or nothing. A name may sit on the
    /// line after its tag, and a tag inline in the description is text.
    #[test]
    fn jsdoc_virtual_follows_jsdoc_naming_tags() {
        crate::test_support::assert_classifies(
            jsdoc_virtual,
            &[
                b"/** @file */",
                b"/**\n * @fileoverview x\n */",
                b"/** @overview */",
                b"/** @module */",
                b"/**\n * @typedef {Object} T\n */",
                b"/**\n * @typedef {Object}\n * T\n */",
                b"/**\n * @function f\n */",
                b"/**\n * @callback cb\n */",
                b"/** @FILE */",
                b"/** @FileOverview */",
                b"/** @Typedef {Object} T */",
                b"/** @function f **/",
            ],
            &[
                b"/**\n * @license MIT\n */",
                b"/**\n * @typedef {Object}\n */",
                b"/**\n * @function\n */",
                b"/** @function **/",
                // A nested `{type}` is one type: no name follows it.
                b"/**\n * @typedef {{a: number}}\n */",
                b"/** x @file */",
                b"/** d */",
            ],
        );
        assert!(tsdoc_module(b"/**\n * @packageDocumentation\n */"));
        assert!(tsdoc_module(b"/**\n * @module m\n */"));
        assert!(!tsdoc_module(b"/**\n * @license MIT\n */"));
    }

    #[test]
    fn go_directive_matches_go_ast_is_directive() {
        for directive in [
            &b"//go:build linux"[..],
            b"//go:generate go run x",
            b"//line foo.go:12",
            b"//extern f",
            b"//export F",
            b"//nolint:errcheck",
            b"//x:1",
        ] {
            assert!(
                go_directive(directive),
                "{}",
                String::from_utf8_lossy(directive)
            );
        }
        for text in [
            &b"// go:build linux"[..],
            b"//Note: not a directive",
            b"//x:",
            b"//exported F",
            b"// d",
        ] {
            assert!(!go_directive(text), "{}", String::from_utf8_lossy(text));
        }
    }

    /// A block is a comment only while nothing but `comment` regions fill
    /// it: POD after a region's end (`=head1 NAME` past a `=for comment`
    /// paragraph or an `=end comment`) is documentation pod2text renders.
    #[test]
    fn pod_comment_region_is_the_comment_format_only() {
        for region in [
            &b"=begin comment\n\nold();\n\n=end comment\n\n=cut"[..],
            b"=for comment\nold();\n\n=cut",
            b"=begin  comment\n=end comment\n=cut",
            b"=for comment\nold();\n",
            b"=begin comment\nold();\n",
            b"=for comment a\n\n=for comment b\n\n=cut",
            b"=begin comment\nx\n=end comment\n=for comment y\n\n=cut",
            b"=for comment\r\nold();\r\n\r\n=cut\r\n",
        ] {
            assert!(
                pod_comment_region(region),
                "{}",
                String::from_utf8_lossy(region)
            );
        }
        for doc in [
            &b"=pod\n\nText.\n\n=cut"[..],
            b"=head1 NAME\n\nFoo\n\n=cut",
            b"=begin html\n\n<p>x</p>\n\n=end html\n\n=cut",
            b"=begin comments\n=end comments\n=cut",
            b"=beginning",
            b"=for comment\nInternal note.\n\n=head1 NAME\n\nFoo - bar\n\n=cut",
            b"=begin comment\n\nold();\n\n=end comment\n\n=head1 X\n\nDoc.\n\n=cut",
            b"=for comment\nnote\n\nPlain text paragraph.\n\n=cut",
        ] {
            assert!(!pod_comment_region(doc), "{}", String::from_utf8_lossy(doc));
        }
    }

    /// The documentation reads comment regions by paragraphs, as
    /// `Pod::Simple` does, and the row count keeps its LOC rule: the two
    /// answer alike on the LOC cases above and differ where a `=pod` or
    /// `=encoding` paragraph leads, where regions nest, and where an
    /// `=end comment` line stands inside a paragraph.
    #[test]
    fn pod_comment_only_reads_paragraphs_as_pod_simple_does() {
        let cases: [(&[u8], bool, bool); 8] = [
            (b"=begin comment\n\nold();\n\n=end comment\n\n=cut", true, true),
            (b"=begin comment\nx\n=end comment\n=for comment y\n\n=cut", true, true),
            (b"=for comment\nnote\n\nPlain text paragraph.\n\n=cut", false, false),
            (b"=begin comment\n\na\n=begin comment\n\nb\n\n=end comment\n\n=head1 X\n\n=cut", false, false),
            (b"=pod\n\n=begin comment\n\nold();\n\n=end comment\n\n=cut", false, true),
            (b"=encoding utf8\n\n=for comment\nx\n\n=cut", false, true),
            (b"=begin comment\n\na\n\n=begin comment\n\nb\n\n=end comment\n\nc\n\n=end comment\n\n=cut", false, true),
            (b"=begin comment\n\na\n=end comment\n\n=head1 X\n\nDoc.\n\n=cut", false, true),
        ];
        for (block, rows, documentation) in cases {
            let text = String::from_utf8_lossy(block);
            assert_eq!(pod_comment_region(block), rows, "{text}");
            let only = infallible(pod_comment_only_with_budget(block, &NoBudget));
            assert_eq!(only, documentation, "{text}");
        }
    }

    /// The match is on the whole comment, because it is applied anywhere
    /// in the file: a documentation row that mentions an encoding, or
    /// names `frozen_string_literal` in prose, is not a magic line.
    #[test]
    fn ruby_magic_comment_matches_whole_magic_lines_only() {
        for magic in [
            &b"#!/usr/bin/env ruby"[..],
            b"# coding: utf-8",
            b"# encoding: UTF-8",
            b"# Encoding: binary",
            b"#coding=utf-8",
            b"# -*- coding: utf-8 -*-",
            b"# -*- mode: ruby; encoding: utf-8 -*-",
            b"# -*- frozen_string_literal: true -*-",
            b"# vim: set fileencoding=utf-8 :",
            b"# frozen_string_literal: true",
            b"# frozen-string-literal: false",
        ] {
            assert!(
                ruby_magic_comment(magic),
                "{}",
                String::from_utf8_lossy(magic)
            );
        }
        for doc in [
            &b"# Encoding: defaults to UTF-8."[..],
            b"# Handles transcoding: see below",
            b"# Pass `frozen_string_literal: true` to opt in.",
            b"# Sets the encoding= attribute",
            b"# d",
            b"#",
        ] {
            assert!(!ruby_magic_comment(doc), "{}", String::from_utf8_lossy(doc));
        }
    }

    /// Sums the bytes a classifier is charged for, and can fail at one charge.
    #[derive(Default)]
    struct Charged {
        bytes: std::cell::Cell<usize>,
        charges: std::cell::Cell<usize>,
        fail_at: Option<usize>,
    }

    impl WorkBudget for Charged {
        type Error = crate::work::SourceError;

        fn checkpoint(&self) -> Result<(), Self::Error> {
            Ok(())
        }

        fn step(&self) -> Result<(), Self::Error> {
            panic!("the row classifiers charge bytes only")
        }

        fn bytes(&self, count: usize) -> Result<(), Self::Error> {
            self.bytes.set(self.bytes.get() + count);
            self.charges.set(self.charges.get() + 1);
            if self.fail_at == Some(self.charges.get()) {
                Err(crate::work::SourceError::Cancelled)
            } else {
                Ok(())
            }
        }
    }

    /// The answer of `rule` and the bytes it is charged, after showing that a budget
    /// which fails at any one of its charges stops it there.
    fn charged<T>(rule: impl Fn(&Charged) -> Result<T, crate::work::SourceError>) -> (T, usize) {
        let budget = Charged::default();
        let Ok(answer) = rule(&budget) else {
            panic!("a counting budget does not fail")
        };
        for fail_at in 1..=budget.charges.get() {
            let failing = Charged {
                fail_at: Some(fail_at),
                ..Charged::default()
            };
            assert!(rule(&failing).is_err(), "charge {fail_at}");
            assert_eq!(failing.charges.get(), fail_at);
        }
        (answer, budget.bytes.get())
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn shdoc_row_classifier_follows_the_tag_patterns_and_charges_the_blanks_it_reads() {
        use ShdocRow::{FileTag, Tag, Text};
        // Each count is the bytes the classifier reads: a run of blanks and the byte
        // that ends it, once after `#` and once after an `@option`-like name. A row
        // that matches a `# @name` pattern is told by fixed prefixes and reads none.
        let rows: [(&[u8], ShdocRow, usize); 46] = [
            (b"# @internal", Tag, 0),
            (b"# @description x", Tag, 0),
            (b"# @description", Tag, 0),
            (b"# @descriptionx", Tag, 0),
            (b"# @section s", Tag, 0),
            (b"# @example", Tag, 0),
            (b"# @set V string x", Tag, 0),
            (b"# @exitcode 0 ok", Tag, 0),
            (b"# @see other", Tag, 0),
            (b"# @seealso x", Tag, 0),
            (b"# @deprecated", Tag, 0),
            (b"# @name x", FileTag, 0),
            (b"# @file x", FileTag, 0),
            (b"# @files x", FileTag, 0),
            (b"# @brief x", FileTag, 0),
            (b"# @option -h Help", Tag, 4),
            (b"#  @option -h Help", Tag, 5),
            (b"#\t@option -h x", Tag, 4),
            (b"# @arg $1 string Name", Tag, 4),
            (b"#  @arg $1 x", Tag, 5),
            (b"# @noargs", Tag, 2),
            (b"#  @noargs  ", Tag, 5),
            (b"# @stdin Data", Tag, 4),
            (b"# @stdout Data", Tag, 4),
            (b"# @stderr Data", Tag, 4),
            (b"#@description audit", Text, 1),
            (b"## @description audit", Text, 1),
            (b"#  @description x", Text, 3),
            (b"#\t@description x", Text, 2),
            (b"# @Description x", Text, 2),
            (b"# @ description x", Text, 2),
            (b"#\t@name x", Text, 2),
            (b"# @arg", Text, 2),
            (b"# @arg  ", Text, 4),
            (b"# @argument x", Text, 3),
            (b"# @option", Text, 2),
            (b"# @optionx y", Text, 3),
            (b"# @noargs x", Text, 4),
            (b"# @stdout", Text, 2),
            (b"# @stdoutx y", Text, 3),
            (b"# @todo x", Text, 2),
            (b"# plain", Text, 2),
            (b"# mail dev@example.com", Text, 2),
            (b"#", Text, 0),
            (b"#!/bin/bash", Text, 1),
            (b"x", Text, 0),
        ];
        for (comment, class, bytes) in rows {
            assert_eq!(
                charged(|budget| shdoc_row_with_budget(comment, budget)),
                (class, bytes),
                "{}",
                comment.escape_ascii()
            );
        }
    }

    #[test]
    fn shellcheck_directive_rows_are_the_rows_shellcheck_reads_as_directives() {
        // The thirteen probes of the ShellCheck 0.8.0 run: a row is a directive where
        // ShellCheck suppressed the warning or reported a parse error for the row.
        // Each count is the blanks after `#` and the byte that ends them.
        let rows: [(&[u8], bool, usize); 13] = [
            (b"# shellcheck disable=SC2086", true, 2),
            (b"#shellcheck disable=SC2086", true, 1),
            (b"## shellcheck disable=SC2086", false, 1),
            (b"#  shellcheck disable=SC2086", true, 3),
            (b"#\tshellcheck disable=SC2086", true, 2),
            (b"# ShellCheck disable=SC2086", false, 2),
            (b"# shellcheck disable=SC2086 # because", true, 2),
            (b"# shellcheck: disable=SC2086", true, 2),
            (b"# note shellcheck disable=SC2086", false, 2),
            (b"# shellcheck is noisy here", true, 2),
            (b"# shellcheck disable =SC2086", true, 2),
            (b"# plain comment", false, 2),
            (b"# shellchecker disable=SC2086", true, 2),
        ];
        for (comment, directive, bytes) in rows {
            assert_eq!(
                charged(|budget| shellcheck_directive_with_budget(comment, budget)),
                (directive, bytes),
                "{}",
                comment.escape_ascii()
            );
        }
    }
}
