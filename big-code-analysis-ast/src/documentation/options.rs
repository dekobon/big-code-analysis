//! Explicit attachment profiles and collection outcomes.

use super::SourceError;
use crate::LANG;

/// Caller metadata used by documentation rules, never a filesystem credential.
#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct DocumentationContext {
    pub(super) logical_filename: Option<String>,
}

impl DocumentationContext {
    /// Set the logical name used by source attachment rules, without filesystem access.
    #[must_use]
    pub fn with_logical_filename(mut self, filename: impl Into<String>) -> Self {
        self.logical_filename = Some(filename.into());
        self
    }

    /// The logical filename source attachment rules read. Display labels are
    /// never substituted for it.
    #[must_use]
    pub fn logical_filename(&self) -> Option<&str> {
        self.logical_filename.as_deref()
    }
}

/// One named source attachment convention that an adapter implements.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Profile {
    /// Compiler documentation attributes and comments.
    Rust,
    /// PEP 257/258 and Sphinx source documentation.
    Python,
    /// JDK 25 source attachment with BCA local cleanup.
    Javadoc,
    /// Kotlin documentation comments.
    Kdoc,
    /// Groovy documentation comments.
    Groovydoc,
    /// C# XML source documentation.
    CsharpXml,
    /// Declaration-before-file PHP source selection.
    BcaPhpSource,
    /// JavaScript source documentation.
    Jsdoc,
    /// TypeScript attachment with TypeDoc structural-file precedence.
    BcaTypescriptSource,
    /// Doxygen source documentation.
    Doxygen,
    /// go/doc source groups.
    GoDoc,
    /// Ruby YARD documentation.
    Yard,
    /// Lua LDoc documentation.
    Ldoc,
    /// Perl POD file documentation.
    Pod,
    /// Compiler source documentation attributes.
    Elixir,
    /// Bash shdoc comments.
    Shdoc,
    /// Static Ruff! 3.0.4 documentation.
    Ruff,
    /// BCA leading/body iRules convention.
    Irules,
}

impl Profile {
    /// Stable convention identifier used in associations and errors: ASCII
    /// lowercase words joined by `-`, like `kdoc` or `csharp-xml`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        // bca: suppress(cyclomatic) -- exhaustive profile identifier table.
        match self {
            Self::Rust => "rust",
            Self::Python => "python",
            Self::Javadoc => "javadoc",
            Self::Kdoc => "kdoc",
            Self::Groovydoc => "groovydoc",
            Self::CsharpXml => "csharp-xml",
            Self::BcaPhpSource => "bca-php-source",
            Self::Jsdoc => "jsdoc",
            Self::BcaTypescriptSource => "bca-typescript-source",
            Self::Doxygen => "doxygen",
            Self::GoDoc => "godoc",
            Self::Yard => "yard",
            Self::Ldoc => "ldoc",
            Self::Pod => "pod",
            Self::Elixir => "elixir",
            Self::Shdoc => "shdoc",
            Self::Ruff => "ruff",
            Self::Irules => "bca-irules",
        }
    }

    /// The language's own convention, or none for a helper grammar, which
    /// has no declaration model; a request for any other convention fails.
    pub(super) fn resolve(
        requested: Option<Self>,
        language: LANG,
    ) -> Result<Option<Self>, CollectionError> {
        // bca: suppress(cyclomatic, halstead) -- exhaustive language/profile compatibility table.
        let default = match language {
            LANG::Rust => Some(Self::Rust),
            LANG::Python => Some(Self::Python),
            LANG::Java => Some(Self::Javadoc),
            LANG::Kotlin => Some(Self::Kdoc),
            LANG::Groovy => Some(Self::Groovydoc),
            LANG::Csharp => Some(Self::CsharpXml),
            LANG::Php => Some(Self::BcaPhpSource),
            LANG::Javascript | LANG::Mozjs => Some(Self::Jsdoc),
            LANG::Typescript | LANG::Tsx => Some(Self::BcaTypescriptSource),
            LANG::C | LANG::Cpp | LANG::Mozcpp | LANG::Objc => Some(Self::Doxygen),
            LANG::Go => Some(Self::GoDoc),
            LANG::Ruby => Some(Self::Yard),
            LANG::Lua => Some(Self::Ldoc),
            LANG::Perl => Some(Self::Pod),
            LANG::Elixir => Some(Self::Elixir),
            LANG::Bash => Some(Self::Shdoc),
            LANG::Tcl => Some(Self::Ruff),
            LANG::Irules => Some(Self::Irules),
            LANG::Ccomment | LANG::Preproc => None,
        };
        match requested {
            Some(profile) if Some(profile) != default => {
                Err(CollectionError::UnsupportedProfile { language, profile })
            }
            _ => Ok(default),
        }
    }
}

/// Immutable collection choices; pending assessments are always retained.
///
/// Not `Copy`, so that a later option need not be: clone it to reuse it.
#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct DocumentationOptions {
    pub(super) profile: Option<Profile>,
    pub(super) retain_unbound: bool,
    pub(super) retain_directives: bool,
}

impl DocumentationOptions {
    /// Select a named source attachment convention.
    #[must_use]
    pub fn with_profile(mut self, profile: Profile) -> Self {
        self.profile = Some(profile);
        self
    }

    /// Retain superseded and unattached source candidates.
    #[must_use]
    pub fn with_unbound_evidence(mut self, retain: bool) -> Self {
        self.retain_unbound = retain;
        self
    }

    /// Retain recognized non-prose directives.
    #[must_use]
    pub fn with_directive_evidence(mut self, retain: bool) -> Self {
        self.retain_directives = retain;
        self
    }

    /// The requested attachment convention; `None` requests the language's
    /// default.
    #[must_use]
    pub fn profile(&self) -> Option<Profile> {
        self.profile
    }

    /// Whether superseded and unattached source candidates are retained.
    #[must_use]
    pub fn unbound_evidence(&self) -> bool {
        self.retain_unbound
    }

    /// Whether recognized non-prose directives are retained.
    #[must_use]
    pub fn directive_evidence(&self) -> bool {
        self.retain_directives
    }
}

/// Failure before a complete immutable index can be returned.
///
/// `Copy` by design, like an error kind: variants carry only small identifiers
/// such as a [`LANG`] or a [`Profile`], and a later variant keeps to that.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CollectionError {
    /// Active collection cancellation or retained typed parse abort.
    Cancelled,
    /// The grammar feature is disabled.
    LanguageDisabled(LANG),
    /// The named profile does not apply to this language.
    #[non_exhaustive]
    UnsupportedProfile {
        /// Requested source language.
        language: LANG,
        /// Requested profile.
        profile: Profile,
    },
    /// The supplied tree uses a different pinned grammar.
    GrammarMismatch,
    /// A root or visited node has invalid source-buffer bounds.
    SourceBounds,
    /// A source operation failed; cancellation has its own top-level variant.
    Source(SourceError),
}

impl CollectionError {
    /// Construct a profile/language incompatibility without depending on the
    /// fields of this extensible error variant.
    #[must_use]
    #[doc(hidden)]
    pub const fn unsupported_profile(language: LANG, profile: Profile) -> Self {
        Self::UnsupportedProfile { language, profile }
    }
}

impl From<SourceError> for CollectionError {
    fn from(error: SourceError) -> Self {
        match error {
            SourceError::Cancelled => Self::Cancelled,
            error => Self::Source(error),
        }
    }
}

impl std::fmt::Display for CollectionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cancelled => f.write_str("documentation collection cancelled"),
            Self::LanguageDisabled(language) => {
                write!(f, "documentation language disabled: {language}")
            }
            Self::UnsupportedProfile { language, profile } => {
                write!(
                    f,
                    "documentation profile {} is unsupported for {language}",
                    profile.name()
                )
            }
            Self::GrammarMismatch => f.write_str("documentation grammar mismatch"),
            Self::SourceBounds => f.write_str("documentation source bounds are invalid"),
            Self::Source(error) => write!(f, "documentation source: {error}"),
        }
    }
}

impl std::error::Error for CollectionError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Source(error) => Some(error),
            _ => None,
        }
    }
}
