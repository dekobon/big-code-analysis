use big_code_analysis::LANG;
use big_code_analysis_ast::documentation::{CollectionError, DocumentationOptions, Profile};

use super::Skip;

// This table is a corpus format, independent of LANG discriminants and iteration order.
pub(super) const LANGUAGES: [LANG; 25] = [
    LANG::Rust,
    LANG::Python,
    LANG::Java,
    LANG::Kotlin,
    LANG::Groovy,
    LANG::Csharp,
    LANG::Php,
    LANG::Javascript,
    LANG::Mozjs,
    LANG::Typescript,
    LANG::Tsx,
    LANG::C,
    LANG::Cpp,
    LANG::Mozcpp,
    LANG::Objc,
    LANG::Go,
    LANG::Ruby,
    LANG::Lua,
    LANG::Perl,
    LANG::Elixir,
    LANG::Bash,
    LANG::Tcl,
    LANG::Irules,
    LANG::Ccomment,
    LANG::Preproc,
];

/// A profile selector: no request (the language's default), a named
/// convention, or a retired tag the decoder rejects. A tag is never reused.
#[derive(Clone, Copy)]
enum Selector {
    Default,
    Named(Profile),
    Retired,
}

// Tags 8, 14 and 21 named phpDocumentor, RDoc and the helper grammars,
// conventions that no adapter implements; they stay retired.
const PROFILES: [Selector; 22] = [
    Selector::Default,
    Selector::Named(Profile::Rust),
    Selector::Named(Profile::Python),
    Selector::Named(Profile::Javadoc),
    Selector::Named(Profile::Kdoc),
    Selector::Named(Profile::Groovydoc),
    Selector::Named(Profile::CsharpXml),
    Selector::Named(Profile::BcaPhpSource),
    Selector::Retired,
    Selector::Named(Profile::Jsdoc),
    Selector::Named(Profile::BcaTypescriptSource),
    Selector::Named(Profile::Doxygen),
    Selector::Named(Profile::GoDoc),
    Selector::Named(Profile::Yard),
    Selector::Retired,
    Selector::Named(Profile::Ldoc),
    Selector::Named(Profile::Pod),
    Selector::Named(Profile::Elixir),
    Selector::Named(Profile::Shdoc),
    Selector::Named(Profile::Ruff),
    Selector::Named(Profile::Irules),
    Selector::Retired,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    Raw,
    IncludedRanges,
    CancelledScope,
    ActiveScope,
}

/// The optional checks a header's mode byte selects beyond the default ones.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ExtraChecks {
    /// Collect a second time and compare the two indexes.
    pub repeat: bool,
    /// Reject cloned-tree nodes and shifted or edited node views.
    pub identity: bool,
}

pub(super) struct Input<'a> {
    pub language: LANG,
    pub mode: Mode,
    pub extra: ExtraChecks,
    pub options: DocumentationOptions,
    pub source: &'a [u8],
}

impl<'a> Input<'a> {
    pub fn decode(bytes: &'a [u8]) -> Result<Self, Skip> {
        let [tag, mode, flags, source @ ..] = bytes else {
            return Err(Skip::ShortHeader);
        };
        let language = *LANGUAGES
            .get(usize::from(*tag))
            .ok_or(Skip::UnknownLanguage)?;
        if mode & 0xf0 != 0 || flags & 0x80 != 0 {
            return Err(Skip::ReservedBits);
        }
        let selector = *PROFILES
            .get(usize::from(flags & 0x1f))
            .ok_or(Skip::UnknownProfile)?;
        let options = DocumentationOptions::default()
            .with_unbound_evidence(flags & 0x20 != 0)
            .with_directive_evidence(flags & 0x40 != 0);
        let options = match selector {
            Selector::Default => options,
            Selector::Named(profile) => options.with_profile(profile),
            Selector::Retired => return Err(Skip::RetiredProfile),
        };
        Ok(Self {
            language,
            mode: match (mode >> 2) & 3 {
                0 => Mode::Raw,
                1 => Mode::IncludedRanges,
                2 => Mode::CancelledScope,
                _ => Mode::ActiveScope,
            },
            extra: ExtraChecks {
                repeat: mode & 1 != 0,
                identity: mode & 2 != 0,
            },
            options,
            source,
        })
    }
}

pub(super) fn expected_profile(
    language: LANG,
    requested: Option<Profile>,
) -> Result<Option<Profile>, CollectionError> {
    let default = match language {
        LANG::Rust => Some(Profile::Rust),
        LANG::Python => Some(Profile::Python),
        LANG::Java => Some(Profile::Javadoc),
        LANG::Kotlin => Some(Profile::Kdoc),
        LANG::Groovy => Some(Profile::Groovydoc),
        LANG::Csharp => Some(Profile::CsharpXml),
        LANG::Php => Some(Profile::BcaPhpSource),
        LANG::Javascript | LANG::Mozjs => Some(Profile::Jsdoc),
        LANG::Typescript | LANG::Tsx => Some(Profile::BcaTypescriptSource),
        LANG::C | LANG::Cpp | LANG::Mozcpp | LANG::Objc => Some(Profile::Doxygen),
        LANG::Go => Some(Profile::GoDoc),
        LANG::Ruby => Some(Profile::Yard),
        LANG::Lua => Some(Profile::Ldoc),
        LANG::Perl => Some(Profile::Pod),
        LANG::Elixir => Some(Profile::Elixir),
        LANG::Bash => Some(Profile::Shdoc),
        LANG::Tcl => Some(Profile::Ruff),
        LANG::Irules => Some(Profile::Irules),
        LANG::Ccomment | LANG::Preproc => None,
    };
    match requested {
        Some(profile) if Some(profile) != default => {
            Err(CollectionError::unsupported_profile(language, profile))
        }
        _ => Ok(default),
    }
}
