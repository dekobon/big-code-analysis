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

const PROFILES: [Option<Profile>; 22] = [
    None,
    Some(Profile::Rust),
    Some(Profile::Python),
    Some(Profile::Javadoc),
    Some(Profile::Kdoc),
    Some(Profile::Groovydoc),
    Some(Profile::CsharpXml),
    Some(Profile::BcaPhpSource),
    Some(Profile::PhpDocumentor),
    Some(Profile::Jsdoc),
    Some(Profile::BcaTypescriptSource),
    Some(Profile::Doxygen),
    Some(Profile::GoDoc),
    Some(Profile::Yard),
    Some(Profile::Rdoc),
    Some(Profile::Ldoc),
    Some(Profile::Pod),
    Some(Profile::Elixir),
    Some(Profile::Shdoc),
    Some(Profile::Ruff),
    Some(Profile::Irules),
    Some(Profile::Helper),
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
    /// Query nodes that hold no documentation.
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
        let profile = *PROFILES
            .get(usize::from(flags & 0x1f))
            .ok_or(Skip::UnknownProfile)?;
        let options = DocumentationOptions::default()
            .with_unbound_evidence(flags & 0x20 != 0)
            .with_directive_evidence(flags & 0x40 != 0);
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
            options: match profile {
                Some(profile) => options.with_profile(profile),
                None => options,
            },
            source,
        })
    }
}

pub(super) fn expected_profile(
    language: LANG,
    requested: Option<Profile>,
) -> Result<Profile, CollectionError> {
    let default = match language {
        LANG::Rust => Profile::Rust,
        LANG::Python => Profile::Python,
        LANG::Java => Profile::Javadoc,
        LANG::Kotlin => Profile::Kdoc,
        LANG::Groovy => Profile::Groovydoc,
        LANG::Csharp => Profile::CsharpXml,
        LANG::Php => Profile::BcaPhpSource,
        LANG::Javascript | LANG::Mozjs => Profile::Jsdoc,
        LANG::Typescript | LANG::Tsx => Profile::BcaTypescriptSource,
        LANG::C | LANG::Cpp | LANG::Mozcpp | LANG::Objc => Profile::Doxygen,
        LANG::Go => Profile::GoDoc,
        LANG::Ruby => Profile::Yard,
        LANG::Lua => Profile::Ldoc,
        LANG::Perl => Profile::Pod,
        LANG::Elixir => Profile::Elixir,
        LANG::Bash => Profile::Shdoc,
        LANG::Tcl => Profile::Ruff,
        LANG::Irules => Profile::Irules,
        LANG::Ccomment | LANG::Preproc => Profile::Helper,
    };
    let profile = requested.unwrap_or(default);
    let alternate = matches!(
        (language, profile),
        (LANG::Php, Profile::PhpDocumentor) | (LANG::Ruby, Profile::Rdoc)
    );
    if alternate {
        Err(CollectionError::adapter_unavailable(language, profile))
    } else if profile != default {
        Err(CollectionError::unsupported_profile(language, profile))
    } else {
        Ok(profile)
    }
}
