//! Stable workload identities and source generators; shared by both timing methods.

use big_code_analysis_ast::LANG;
use big_code_analysis_ast::documentation::DocumentationOptions;
use std::fmt::Write;

use super::{HarnessError, require};

/// Statistic implied by the operation's declared input/output growth.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatisticClass {
    /// Construction with linear or linearithmic legitimate work/output.
    Exponent,
    /// Indexed query with a fixed number of returned records.
    FixedOutputRatio,
    /// Fixed-output map query, normalized by log2(mapping segments + 1).
    LogMapRatio,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Operation {
    Collect,
    Owner,
    Pending,
    OwnerQualifications,
    DocumentQualifications,
    Map,
    MapPieces,
    Retained,
    Render,
    EvidencePair,
}

/// A workload's source generator, grouped by the validator that checks it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fixture {
    Original(OriginalFixture),
    Additional(AdditionalFixture),
    Rust(RustFixture),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OriginalFixture {
    Depth,
    Width,
    Fragments,
    SingleLineLua,
    SingleLineJsdoc,
    CSlots,
    WideError,
    Missing,
    Names,
    SingleLinePhp,
    SingleLineRuby,
    SingleLineDoxygen,
    TextFixedFanout,
    FanoutFixedText,
    VisibleDeclaratorDepth,
    RubyModifiers,
    JavaUndocumented,
    PendingScope,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AdditionalFixture {
    Prepared,
    Ranges,
    InlineSpans,
    GatheredDisposition,
    ComplexSignatures,
    TextBudgetBoundary,
    GoFold,
    RubyFold,
    MultilineAdjacentRanges,
    QualifiedCandidates,
    QualifiedReferences,
    QualifiedUnrelated,
    QualifiedPairs,
    PendingAncestry,
    PendingLate,
    WideDepth,
    RecoveryDepth,
    CommentRunDepth,
    ConditionalDepth,
    NoMatchingTarget,
    Rejected,
    Directives,
    TrailingEnumerators,
    ReferenceDiagonal,
    TemplateSlotsDiagonal,
    ModifierSlotsDiagonal,
    TrailingMembersAfterComma,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RustFixture {
    Mixed,
    Cooked,
    Raw,
    AttributeWidth,
    AttributeDepth,
    AttributeDepthWidth,
    EscapesContiguous,
    EscapesSplit,
}

impl Fixture {
    /// Whether the fixture is parsed with explicit included ranges.
    pub(super) fn restricted_parse(self) -> bool {
        matches!(
            self,
            Self::Additional(
                AdditionalFixture::Ranges | AdditionalFixture::MultilineAdjacentRanges
            ) | Self::Rust(RustFixture::EscapesSplit)
        )
    }

    /// The registry key each fixture had as a string, which the frozen
    /// registry manifest still hashes.
    #[cfg(test)]
    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::Original(fixture) => fixture.as_str(),
            Self::Additional(fixture) => match fixture {
                AdditionalFixture::Prepared => "prepared",
                AdditionalFixture::Ranges => "ranges",
                AdditionalFixture::InlineSpans => "inline-spans",
                AdditionalFixture::GatheredDisposition => "gathered-disposition",
                AdditionalFixture::ComplexSignatures => "complex-signatures",
                AdditionalFixture::TextBudgetBoundary => "text-budget-boundary",
                AdditionalFixture::GoFold => "go-fold",
                AdditionalFixture::RubyFold => "ruby-fold",
                AdditionalFixture::MultilineAdjacentRanges => "multiline-adjacent-ranges",
                AdditionalFixture::QualifiedCandidates => "qualified-candidates",
                AdditionalFixture::QualifiedReferences => "qualified-references",
                AdditionalFixture::QualifiedUnrelated => "qualified-unrelated",
                AdditionalFixture::QualifiedPairs => "qualified-pairs",
                AdditionalFixture::PendingAncestry => "pending-ancestry",
                AdditionalFixture::PendingLate => "pending-late",
                AdditionalFixture::WideDepth => "wide-depth",
                AdditionalFixture::RecoveryDepth => "recovery-depth",
                AdditionalFixture::CommentRunDepth => "comment-run-depth",
                AdditionalFixture::ConditionalDepth => "conditional-depth",
                // The key is frozen by
                // `infrastructure_registry_preserves_every_original_cell_and_policy`.
                AdditionalFixture::NoMatchingTarget => "missing-name",
                AdditionalFixture::Rejected => "rejected",
                AdditionalFixture::Directives => "directives",
                AdditionalFixture::TrailingEnumerators => "trailing-enumerators",
                AdditionalFixture::ReferenceDiagonal => "reference-diagonal",
                AdditionalFixture::TemplateSlotsDiagonal => "template-slots-diagonal",
                AdditionalFixture::ModifierSlotsDiagonal => "modifier-slots-diagonal",
                AdditionalFixture::TrailingMembersAfterComma => "trailing-members-after-comma",
            },
            Self::Rust(fixture) => match fixture {
                RustFixture::Mixed => "rust-mixed",
                RustFixture::Cooked => "rust-cooked",
                RustFixture::Raw => "rust-raw",
                RustFixture::AttributeWidth => "rust-attribute-width",
                RustFixture::AttributeDepth => "rust-attribute-depth",
                RustFixture::AttributeDepthWidth => "rust-attribute-depth-width",
                RustFixture::EscapesContiguous => "rust-escapes-contiguous",
                RustFixture::EscapesSplit => "rust-escapes-split",
            },
        }
    }
}

impl OriginalFixture {
    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::Depth => "depth",
            Self::Width => "width",
            Self::Fragments => "fragments",
            Self::SingleLineLua => "single-line-lua",
            Self::SingleLineJsdoc => "single-line-jsdoc",
            Self::CSlots => "c-slots",
            Self::WideError => "wide-error",
            Self::Missing => "missing",
            Self::Names => "names",
            Self::SingleLinePhp => "single-line-php",
            Self::SingleLineRuby => "single-line-ruby",
            Self::SingleLineDoxygen => "single-line-doxygen",
            Self::TextFixedFanout => "text-fixed-fanout",
            Self::FanoutFixedText => "fanout-fixed-text",
            Self::VisibleDeclaratorDepth => "visible-declarator-depth",
            Self::RubyModifiers => "ruby-modifiers",
            Self::JavaUndocumented => "java-undocumented",
            Self::PendingScope => "pending-scope",
        }
    }
}

/// One source workload, including the declared timing and growth policy.
#[derive(Clone, Copy, Debug)]
pub struct SourceProbe {
    /// Stable full Criterion/gate identifier.
    pub id: &'static str,
    /// Source grammar; the default profile is used unless explicitly overridden.
    pub language: LANG,
    /// Actual measured size ladder.
    pub sizes: [usize; 3],
    /// Class-specific statistic, never an untyped exponent/ratio field.
    pub class: StatisticClass,
    /// Frozen bound, from the approved documentation infrastructure policy.
    pub bound: f64,
    /// Varied dimensions and held-fixed dimensions.
    pub dimensions: &'static str,
    /// Timed work, preparation and destruction boundary.
    pub timing: &'static str,
    /// Policy provenance, independent of observed timings.
    pub policy: &'static str,
    pub(super) operation: Operation,
    pub(super) fixture: Fixture,
}

// Generator size parameters; each fixture defines their relationship to bytes and nodes.
const SIZES_256_TO_1024: [usize; 3] = [256, 512, 1_024];
const SIZES_1024_TO_4096: [usize; 3] = [1_024, 2_048, 4_096];
const SIZES_4096_TO_16384: [usize; 3] = [4_096, 8_192, 16_384];

const fn probe(
    id: &'static str,
    fixture: Fixture,
    language: LANG,
    sizes: [usize; 3],
    operation: Operation,
    dimensions: &'static str,
) -> SourceProbe {
    SourceProbe {
        id,
        fixture,
        language,
        sizes,
        class: match operation {
            Operation::Collect | Operation::Render | Operation::EvidencePair => {
                StatisticClass::Exponent
            }
            Operation::Map | Operation::MapPieces => StatisticClass::LogMapRatio,
            Operation::Owner
            | Operation::Pending
            | Operation::OwnerQualifications
            | Operation::DocumentQualifications
            | Operation::Retained => StatisticClass::FixedOutputRatio,
        },
        bound: 1.50,
        dimensions,
        timing: match operation {
            Operation::Collect => "parse excluded; collect eager text/maps and drop index included",
            Operation::EvidencePair => {
                "parse excluded; off collection/drop then on collection/drop included; both outputs validated separately"
            }
            Operation::Render => {
                "parse/index/validated fragment preparation excluded; fresh render and content drop included"
            }
            Operation::Owner
            | Operation::Pending
            | Operation::OwnerQualifications
            | Operation::DocumentQualifications
            | Operation::Map
            | Operation::MapPieces
            | Operation::Retained => {
                "parse/index/query handles excluded; lookup and lazy record consumption included; borrowed result drop included"
            }
        },
        policy: "docs/development/benchmarking.md#source-documentation: premeasurement median/exponent/fixed-K policy, bound 1.50",
        operation,
    }
}

/// Words in the comment of `fanout-fixed-text`, held fixed so that only the
/// slot fanout grows with the size.
pub(super) const FANOUT_TEXT_WORDS: usize = 1_024;

/// The largest size any fixture is generated at.
pub(super) const MAX_FIXTURE_SIZE: usize = 1 << 20;

/// Documented siblings in the innermost scope of `wide-depth` and
/// `recovery-depth`, held fixed so that only the depth grows.
pub(super) const INNER_WIDTH: usize = 32;

/// One documented function of the `width` and `ranges` fixtures; `ranges`
/// gives each unit its own included range.
pub(super) const WIDTH_UNIT: &str = "///audit\nfn f() {}\n";

/// The doc comment that precedes each `width` unit's function.
pub(super) const WIDTH_DOC: &str = "///audit\n";

/// The original workloads followed by infrastructure and Rust literal ladders.
pub const REGISTRY: &[SourceProbe] = &[
    probe(
        "documentation/cold/depth",
        Fixture::Original(OriginalFixture::Depth),
        LANG::Rust,
        SIZES_256_TO_1024,
        Operation::Collect,
        "grow lexical depth/nodes/bytes; F=E=1, text=5, K fixed",
    ),
    probe(
        "documentation/cold/width",
        Fixture::Original(OriginalFixture::Width),
        LANG::Rust,
        SIZES_256_TO_1024,
        Operation::Collect,
        "grow siblings/docs/F/E/text/maps; lexical depth fixed",
    ),
    probe(
        "documentation/cold/fragments",
        Fixture::Original(OriginalFixture::Fragments),
        LANG::Go,
        SIZES_256_TO_1024,
        Operation::Collect,
        "grow fragments/text/maps/bytes; D=E=1, depth fixed",
    ),
    probe(
        "documentation/cold/single-line-lua",
        Fixture::Original(OriginalFixture::SingleLineLua),
        LANG::Lua,
        SIZES_256_TO_1024,
        Operation::Collect,
        "grow comment bytes/text; D=F=E=1, nodes fixed",
    ),
    probe(
        "documentation/cold/single-line-jsdoc",
        Fixture::Original(OriginalFixture::SingleLineJsdoc),
        LANG::Javascript,
        SIZES_256_TO_1024,
        Operation::Collect,
        "grow comment bytes/text; D=F=E=1, nodes fixed",
    ),
    probe(
        "documentation/cold/c-slots",
        Fixture::Original(OriginalFixture::CSlots),
        LANG::C,
        SIZES_256_TO_1024,
        Operation::Collect,
        "grow slots/edges/name bytes; D=F=1, text=5",
    ),
    probe(
        "documentation/cold/wide-error",
        Fixture::Original(OriginalFixture::WideError),
        LANG::C,
        SIZES_256_TO_1024,
        Operation::Collect,
        "grow recovery siblings; one unresolved document, E=0",
    ),
    probe(
        "documentation/cold/missing",
        Fixture::Original(OriginalFixture::Missing),
        LANG::Rust,
        SIZES_256_TO_1024,
        Operation::Collect,
        "grow visible parentheses; one missing token, D=E=0",
    ),
    probe(
        "documentation/cold/names",
        Fixture::Original(OriginalFixture::Names),
        LANG::Cpp,
        SIZES_256_TO_1024,
        Operation::Collect,
        // The wording is frozen by `infrastructure_registry_preserves_every_original_cell_and_policy`;
        // "legacy names" refers to the original fixture's name spellings.
        "grow names/references/docs/edges; distinct buckets, variable-width legacy names",
    ),
    probe(
        "documentation/secondary/single-line-php",
        Fixture::Original(OriginalFixture::SingleLinePhp),
        LANG::Php,
        SIZES_256_TO_1024,
        Operation::Collect,
        "grow comment bytes/text; D=F=E=1",
    ),
    probe(
        "documentation/secondary/single-line-ruby",
        Fixture::Original(OriginalFixture::SingleLineRuby),
        LANG::Ruby,
        SIZES_256_TO_1024,
        Operation::Collect,
        "grow comment bytes/text; D=F=E=1",
    ),
    probe(
        "documentation/secondary/single-line-doxygen",
        Fixture::Original(OriginalFixture::SingleLineDoxygen),
        LANG::Cpp,
        SIZES_256_TO_1024,
        Operation::Collect,
        "grow comment bytes/text; D=F=E=1",
    ),
    probe(
        "documentation/secondary/text-fixed-fanout",
        Fixture::Original(OriginalFixture::TextFixedFanout),
        LANG::C,
        SIZES_256_TO_1024,
        Operation::Collect,
        "grow text bytes; D=F=1, E=2, map segments=1",
    ),
    probe(
        "documentation/secondary/fanout-fixed-text",
        Fixture::Original(OriginalFixture::FanoutFixedText),
        LANG::C,
        SIZES_256_TO_1024,
        Operation::Collect,
        "grow slots/edges; D=F=1, text=6143, map segments=1",
    ),
    probe(
        "documentation/secondary/visible-declarator-depth",
        Fixture::Original(OriginalFixture::VisibleDeclaratorDepth),
        LANG::C,
        SIZES_256_TO_1024,
        Operation::Collect,
        "grow visible array-declarator depth; D=F=E=1; not hidden-only FFI cost",
    ),
    probe(
        "documentation/secondary/ruby-modifiers",
        Fixture::Original(OriginalFixture::RubyModifiers),
        LANG::Ruby,
        SIZES_256_TO_1024,
        Operation::Collect,
        "grow visible modifier depth and field requests; D=F=E=1",
    ),
    probe(
        "documentation/secondary/java-undocumented",
        Fixture::Original(OriginalFixture::JavaUndocumented),
        LANG::Java,
        SIZES_256_TO_1024,
        Operation::Collect,
        "grow lexical depth/owners; D=F=E=0",
    ),
    probe(
        "documentation/secondary/pending-scope",
        Fixture::Original(OriginalFixture::PendingScope),
        LANG::Rust,
        SIZES_256_TO_1024,
        Operation::Collect,
        "grow unrelated owners; one pending doc, three assessments",
    ),
    probe(
        "documentation/prepared/owner",
        Fixture::Additional(AdditionalFixture::Prepared),
        LANG::Rust,
        SIZES_256_TO_1024,
        Operation::Owner,
        "grow F/text/maps; one owner, query K=1",
    ),
    probe(
        "documentation/prepared/late-map",
        Fixture::Additional(AdditionalFixture::Prepared),
        LANG::Rust,
        SIZES_256_TO_1024,
        Operation::Map,
        "grow S=2n-1; one last-byte origin, K=1; normalize log2(S+1)",
    ),
    probe(
        "documentation/prepared/retained",
        Fixture::Additional(AdditionalFixture::Prepared),
        LANG::Rust,
        SIZES_256_TO_1024,
        Operation::Retained,
        "grow F/text/maps; one borrowed complete-text view, K=1",
    ),
    probe(
        "documentation/prepared/late-owner",
        Fixture::Original(OriginalFixture::Width),
        LANG::Rust,
        SIZES_256_TO_1024,
        Operation::Owner,
        "grow unrelated owners/docs; last owner K=1",
    ),
    probe(
        "documentation/ranges/cold",
        Fixture::Additional(AdditionalFixture::Ranges),
        LANG::Rust,
        SIZES_256_TO_1024,
        Operation::Collect,
        "grow R/D/F/E equally; one intersection per fragment, depth fixed",
    ),
    probe(
        "documentation/remediation/inline-spans",
        Fixture::Additional(AdditionalFixture::InlineSpans),
        LANG::Cpp,
        SIZES_1024_TO_4096,
        Operation::Collect,
        "grow inline spans/bytes/text; D=F=E=1",
    ),
    probe(
        "documentation/remediation/gathered-disposition",
        Fixture::Additional(AdditionalFixture::GatheredDisposition),
        LANG::Cpp,
        SIZES_1024_TO_4096,
        Operation::Collect,
        "grow gathered fragments and final block bytes; one file document",
    ),
    probe(
        "documentation/remediation/complex-signatures",
        Fixture::Additional(AdditionalFixture::ComplexSignatures),
        LANG::Cpp,
        SIZES_1024_TO_4096,
        Operation::Collect,
        "grow declaration depth=n/16; pending signatures, D=0",
    ),
    probe(
        "documentation/remediation/order-multiple-chunks",
        Fixture::Original(OriginalFixture::Width),
        LANG::Rust,
        SIZES_1024_TO_4096,
        Operation::Collect,
        "grow docs/F/E/text/maps through ordering chunk boundary",
    ),
    probe(
        "documentation/remediation/text-budget-boundary",
        Fixture::Additional(AdditionalFixture::TextBudgetBoundary),
        LANG::Rust,
        SIZES_1024_TO_4096,
        Operation::Collect,
        "grow text bytes=8n through copy-budget boundary; D=F=E=1",
    ),
    probe(
        "documentation/remediation/go-fold",
        Fixture::Additional(AdditionalFixture::GoFold),
        LANG::Go,
        SIZES_1024_TO_4096,
        Operation::Collect,
        "grow field depth=n/16; undocumented",
    ),
    probe(
        "documentation/remediation/ruby-fold",
        Fixture::Additional(AdditionalFixture::RubyFold),
        LANG::Ruby,
        SIZES_1024_TO_4096,
        Operation::Collect,
        "grow class depth=n/16; one inner documented function",
    ),
    probe(
        "documentation/remediation/multiline-adjacent-ranges",
        Fixture::Additional(AdditionalFixture::MultilineAdjacentRanges),
        LANG::Java,
        SIZES_1024_TO_4096,
        Operation::Collect,
        "grow rows/R/intersections/text/maps; D=F=E=1",
    ),
    // "No D*C diagonal" describes this ladder only: `qualifications/diagonal`
    // grows references and candidates together. The description string is
    // frozen by the digest in
    // `infrastructure_registry_preserves_every_original_cell_and_policy`.
    probe(
        "documentation/qualifications/candidates",
        Fixture::Additional(AdditionalFixture::QualifiedCandidates),
        LANG::Cpp,
        SIZES_256_TO_1024,
        Operation::Collect,
        "grow C with D=1: E=Q=C; no D*C diagonal",
    ),
    // Each candidate now has one qualification however many references
    // reach it, so Q = 2, not 2D. The description string is frozen by the
    // digest in `infrastructure_registry_preserves_every_original_cell_and_policy`.
    probe(
        "documentation/qualifications/references",
        Fixture::Additional(AdditionalFixture::QualifiedReferences),
        LANG::Cpp,
        SIZES_256_TO_1024,
        Operation::Collect,
        "grow D with C=2: E=2D,Q=2D; fixed candidate factor",
    ),
    probe(
        "documentation/qualifications/late-owner",
        Fixture::Additional(AdditionalFixture::QualifiedUnrelated),
        LANG::Cpp,
        SIZES_256_TO_1024,
        Operation::OwnerQualifications,
        "grow unrelated Q/docs/owners; last owner qualification K=1",
    ),
    // The fixture's qualifications are all candidate records, which a
    // document's list does not hold, so the last document's query yields no
    // record (K = 0); `qualifications/pair-document` measures K = 1. The
    // description string is frozen by the digest in
    // `infrastructure_registry_preserves_every_original_cell_and_policy`.
    probe(
        "documentation/qualifications/late-document",
        Fixture::Additional(AdditionalFixture::QualifiedUnrelated),
        LANG::Cpp,
        SIZES_256_TO_1024,
        Operation::DocumentQualifications,
        "grow unrelated Q/docs/owners; last document qualification K=1",
    ),
    SourceProbe {
        class: StatisticClass::Exponent,
        ..probe(
            "documentation/pending/ancestry",
            Fixture::Additional(AdditionalFixture::PendingAncestry),
            LANG::Rust,
            SIZES_256_TO_1024,
            Operation::Pending,
            "grow nonempty pending ancestry; K=2n, linear-output query",
        )
    },
    probe(
        "documentation/pending/late",
        Fixture::Additional(AdditionalFixture::PendingLate),
        LANG::Rust,
        SIZES_256_TO_1024,
        Operation::Pending,
        "grow unrelated owners and empty scopes; fixed pending K=2",
    ),
    probe(
        "documentation/structure/wide-depth",
        Fixture::Additional(AdditionalFixture::WideDepth),
        LANG::Rust,
        SIZES_256_TO_1024,
        Operation::Collect,
        "grow lexical depth; innermost width=32 documented siblings fixed",
    ),
    probe(
        "documentation/structure/recovery-depth",
        Fixture::Additional(AdditionalFixture::RecoveryDepth),
        LANG::C,
        SIZES_256_TO_1024,
        Operation::Collect,
        "grow enclosing struct depth; innermost recovered field-list has 32 documented siblings and one invalid token",
    ),
    probe(
        "documentation/structure/comment-run-depth",
        Fixture::Additional(AdditionalFixture::CommentRunDepth),
        LANG::Rust,
        SIZES_256_TO_1024,
        Operation::Collect,
        "grow depth and innermost F=n; one doc, bytes/text/maps linear",
    ),
    probe(
        "documentation/structure/conditional-depth",
        Fixture::Additional(AdditionalFixture::ConditionalDepth),
        LANG::Cpp,
        SIZES_256_TO_1024,
        Operation::Collect,
        "one conditional per struct depth; nodes/bytes grow, one leaf document",
    ),
    probe(
        "documentation/names/missing",
        Fixture::Additional(AdditionalFixture::NoMatchingTarget),
        LANG::Cpp,
        SIZES_256_TO_1024,
        Operation::Collect,
        "grow unrelated declarations with fixed-width names; one valid unresolved reference",
    ),
    probe(
        "documentation/evidence/rejected",
        Fixture::Additional(AdditionalFixture::Rejected),
        LANG::Java,
        SIZES_256_TO_1024,
        Operation::EvidencePair,
        "grow rejected blocks, evidence=n-1; timed off/on pair, one selected doc in both",
    ),
    probe(
        "documentation/evidence/directives",
        Fixture::Additional(AdditionalFixture::Directives),
        LANG::Go,
        SIZES_256_TO_1024,
        Operation::EvidencePair,
        "grow directive-only comments, evidence=n; timed off/on pair, no selected docs",
    ),
    probe(
        "documentation/render/bytes",
        Fixture::Original(OriginalFixture::TextFixedFanout),
        LANG::C,
        SIZES_4096_TO_16384,
        Operation::Render,
        "grow text bytes; D=F=1,E=2,S=1; fresh output, not retained access",
    ),
    probe(
        "documentation/render/fragments",
        Fixture::Additional(AdditionalFixture::Prepared),
        LANG::Rust,
        SIZES_256_TO_1024,
        Operation::Render,
        "grow F=n,S=2n-1,text=2n-1; one document/owner",
    ),
    probe(
        "documentation/rust-unit1/mixed-fragments",
        Fixture::Rust(RustFixture::Mixed),
        LANG::Rust,
        SIZES_256_TO_1024,
        Operation::Collect,
        "grow mixed F=2n+1,text=14n+5,S=6n+1; D=E=1, depth fixed",
    ),
    probe(
        "documentation/rust-unit1/cooked-large",
        Fixture::Rust(RustFixture::Cooked),
        LANG::Rust,
        SIZES_4096_TO_16384,
        Operation::Collect,
        "grow cooked escape bytes and cleanup; F=D=E=1,text=S=2n+1",
    ),
    probe(
        "documentation/rust-unit1/raw-large",
        Fixture::Rust(RustFixture::Raw),
        LANG::Rust,
        SIZES_4096_TO_16384,
        Operation::Collect,
        "grow raw physical CRLF bytes; F=D=E=1,text=6n+1,S=2n+1",
    ),
    probe(
        "documentation/rust-unit1/attribute-width",
        Fixture::Rust(RustFixture::AttributeWidth),
        LANG::Rust,
        SIZES_256_TO_1024,
        Operation::Collect,
        "grow attribute width w=n at d=0; F=n,text=S=2n-1,D=E=1",
    ),
    probe(
        "documentation/rust-unit1/attribute-depth",
        Fixture::Rust(RustFixture::AttributeDepth),
        LANG::Rust,
        SIZES_256_TO_1024,
        Operation::Collect,
        "grow module depth d=n at w=1; F=D=E=text=S=1",
    ),
    probe(
        "documentation/rust-unit1/attribute-depth-width",
        Fixture::Rust(RustFixture::AttributeDepthWidth),
        LANG::Rust,
        SIZES_256_TO_1024,
        Operation::Collect,
        "grow d=w=n; affine nodes/bytes/output, F=n,text=S=2n-1,D=E=1",
    ),
    probe(
        "documentation/rust-unit1/escapes-contiguous",
        Fixture::Rust(RustFixture::EscapesContiguous),
        LANG::Rust,
        SIZES_1024_TO_4096,
        Operation::Collect,
        "grow n escapes; text=S=n,F=D=E=R=1, one responsible piece/token",
    ),
    probe(
        "documentation/rust-unit1/escapes-split",
        Fixture::Rust(RustFixture::EscapesSplit),
        LANG::Rust,
        SIZES_1024_TO_4096,
        Operation::Collect,
        "grow n escapes; text=S=n,F=D=E=1,R=21+4n, four pieces/token",
    ),
    probe(
        "documentation/rust-unit1/mixed-retained",
        Fixture::Rust(RustFixture::Mixed),
        LANG::Rust,
        SIZES_256_TO_1024,
        Operation::Retained,
        "grow mixed F=2n+1,text=14n+5,S=6n+1; one borrowed text/map view K=1",
    ),
    probe(
        "documentation/rust-unit1/mixed-owner",
        Fixture::Rust(RustFixture::Mixed),
        LANG::Rust,
        SIZES_256_TO_1024,
        Operation::Owner,
        "grow mixed F=2n+1,text=14n+5,S=6n+1; canonical function association K=1",
    ),
    probe(
        "documentation/rust-unit1/split-late-map",
        Fixture::Rust(RustFixture::EscapesSplit),
        LANG::Rust,
        SIZES_1024_TO_4096,
        Operation::MapPieces,
        "grow S=n; query final byte, consume one origin and four borrowed pieces, normalize log2(S+1)",
    ),
    probe(
        "documentation/remediation/doxygen-trailing-enumerators",
        Fixture::Additional(AdditionalFixture::TrailingEnumerators),
        LANG::C,
        SIZES_1024_TO_4096,
        Operation::Collect,
        "grow enumerators/trailing ///< docs/D=E=n; one enum, depth fixed",
    ),
    probe(
        "documentation/qualifications/pair-document",
        Fixture::Additional(AdditionalFixture::QualifiedPairs),
        LANG::Cpp,
        SIZES_256_TO_1024,
        Operation::DocumentQualifications,
        "grow D=C=n pairs: Q=2n; last document's reference qualification K=1",
    ),
    // Each of these grows two factors together, so work or storage per
    // (reference, candidate) or per (wrapper, slot) grows as n * n. It fails
    // the bound only once it outweighs the linear work per element; the exact
    // cost tests in the AST crate guard a cheaper product term.
    probe(
        "documentation/qualifications/diagonal",
        Fixture::Additional(AdditionalFixture::ReferenceDiagonal),
        LANG::Cpp,
        SIZES_1024_TO_4096,
        Operation::Collect,
        "grow R=C=n: n references to n conditional candidates; E=n*n logical, lists and Q stay O(n)",
    ),
    probe(
        "documentation/structure/template-slots-diagonal",
        Fixture::Additional(AdditionalFixture::TemplateSlotsDiagonal),
        LANG::Cpp,
        SIZES_1024_TO_4096,
        Operation::Collect,
        "grow D=W=n: n template wrappers over n slots; one owner list",
    ),
    probe(
        "documentation/structure/modifier-slots-diagonal",
        Fixture::Additional(AdditionalFixture::ModifierSlotsDiagonal),
        LANG::Ruby,
        SIZES_1024_TO_4096,
        Operation::Collect,
        "grow D=W=n: n if-modifiers over n attr_reader slots; one owner list",
    ),
    probe(
        "documentation/remediation/doxygen-trailing-members",
        Fixture::Additional(AdditionalFixture::TrailingMembersAfterComma),
        LANG::C,
        SIZES_1024_TO_4096,
        Operation::Collect,
        "grow k trailing ///< members after one comma beside k comments; D=k, one enum",
    ),
];

impl SourceProbe {
    #[cfg(test)]
    pub(super) const fn key(&self) -> &'static str {
        self.fixture.as_str()
    }

    /// The explicit options used by both runners.
    #[must_use]
    pub fn options(&self) -> DocumentationOptions {
        DocumentationOptions::default()
            .with_unbound_evidence(self.fixture == Fixture::Additional(AdditionalFixture::Rejected))
            .with_directive_evidence(
                self.fixture == Fixture::Additional(AdditionalFixture::Directives),
            )
    }

    /// Generate the exact source for a positive size, without newline normalization.
    ///
    /// # Errors
    /// Rejects sizes outside 1..=2^20.
    #[allow(clippy::too_many_lines)] // One explicit spelling per registered fixture keeps byte preservation reviewable.
    pub fn source(&self, size: usize) -> Result<Vec<u8>, HarnessError> {
        use {AdditionalFixture as A, OriginalFixture as O, RustFixture as R};

        require(
            size > 0 && size <= MAX_FIXTURE_SIZE,
            "source fixture size must be in 1..=2^20",
        )?;
        let depth = size / 16;
        let source = match self.fixture {
            Fixture::Original(O::Depth) => format!(
                "{}///audit\nfn leaf() {{}}{}",
                "mod m {".repeat(size),
                "}".repeat(size)
            ),
            Fixture::Original(O::Width) | Fixture::Additional(A::Ranges) => WIDTH_UNIT.repeat(size),
            Fixture::Original(O::Fragments) => {
                format!("package p\n{}func F() {{}}", "// audit\n".repeat(size))
            }
            Fixture::Original(O::SingleLineLua) => format!(
                "module(\"m\")\n---{}\nfunction f() end",
                "audit ".repeat(size)
            ),
            Fixture::Original(O::SingleLineJsdoc) => {
                format!("/**{}*/\nfunction f() {{}}", "audit ".repeat(size))
            }
            Fixture::Original(O::CSlots) => format!("/**audit*/\nint {};", slots(size)),
            Fixture::Original(O::WideError) => {
                format!("/**audit*/\nstruct {{\n{}", "int x;\n".repeat(size))
            }
            Fixture::Original(O::Missing) => format!(
                "fn f() {{ {}0{}; }}",
                "(".repeat(size),
                ")".repeat(size - 1)
            ),
            Fixture::Original(O::Names) => (0..size).fold(String::new(), |mut source, at| {
                let _ = writeln!(source, "/** @fn void f{at}() */\nvoid f{at}() {{}}");
                source
            }),
            Fixture::Original(O::SingleLinePhp) => {
                format!("<?php\n/** {}*/\nfunction f() {{}}", "audit ".repeat(size))
            }
            Fixture::Original(O::SingleLineRuby) => {
                format!("# {}\ndef f\nend", "audit ".repeat(size))
            }
            Fixture::Original(O::SingleLineDoxygen) => {
                format!("/**{}*/\nvoid f() {{}}", "audit ".repeat(size))
            }
            Fixture::Original(O::TextFixedFanout) => {
                format!("/**{}*/\nint a,b;", "audit ".repeat(size))
            }
            Fixture::Original(O::FanoutFixedText) => format!(
                "/**{}*/\nint {};",
                "audit ".repeat(FANOUT_TEXT_WORDS),
                slots(size)
            ),
            Fixture::Original(O::VisibleDeclaratorDepth) => {
                format!("/**audit*/\nint a{};", "[1]".repeat(size))
            }
            Fixture::Original(O::RubyModifiers) => {
                format!("# audit\ndef f; end{}", " if true".repeat(size))
            }
            Fixture::Original(O::JavaUndocumented) => format!(
                "{}void f() {{}}{}",
                "class C {".repeat(size),
                "}".repeat(size)
            ),
            Fixture::Original(O::PendingScope) => {
                format!("#![doc(hidden)]\n{}", "fn f() {}\n".repeat(size))
            }
            Fixture::Additional(A::Prepared) => format!("{}fn f() {{}}", "///a\n".repeat(size)),
            Fixture::Additional(A::InlineSpans) => {
                format!("/**{}*/\nvoid f() {{}}", "`x` ".repeat(size))
            }
            Fixture::Additional(A::GatheredDisposition) => {
                format!("{}/**{}@file*/", "/**a*/\n".repeat(size), "x ".repeat(size))
            }
            Fixture::Additional(A::ComplexSignatures) => format!(
                "{}void leaf();{}",
                "void f(int x = [] { ".repeat(depth),
                " return 1; }());".repeat(depth)
            ),
            Fixture::Additional(A::TextBudgetBoundary) => {
                format!("///{}\nfn f() {{}}", "abcd".repeat(size * 2))
            }
            Fixture::Additional(A::GoFold) => format!(
                "package p\ntype S struct {{\n{}X int\n{} }}\n",
                "X struct {\n".repeat(depth),
                "}\n".repeat(depth)
            ),
            Fixture::Additional(A::RubyFold) => format!(
                "{}# audit\ndef f; end\n{}",
                "class C\n".repeat(depth),
                "end\n".repeat(depth)
            ),
            Fixture::Additional(A::MultilineAdjacentRanges) => {
                format!("/**\n{}*/\nclass C {{}}", " * audit\n".repeat(size))
            }
            Fixture::Additional(A::QualifiedCandidates) => format!(
                "#if FLAG\n{}#endif\n/**@fn f*/",
                "void f(void);\n".repeat(size)
            ),
            Fixture::Additional(A::QualifiedReferences) => format!(
                "#if FLAG\nvoid f(void);\nvoid f(void);\n#endif\n{}",
                "/**@fn f*/\nint separator;\n".repeat(size)
            ),
            Fixture::Additional(A::QualifiedUnrelated) => {
                (0..size).fold(String::new(), |mut source, at| {
                    let _ = writeln!(
                        source,
                        "#if FLAG\nvoid f{at:08}(void);\n#endif\n/**@fn f{at:08}*/\nint separator;"
                    );
                    source
                })
            }
            Fixture::Additional(A::QualifiedPairs) => {
                (0..size).fold(String::new(), |mut source, at| {
                    let _ = writeln!(
                        source,
                        "#if FLAG\nvoid f{at:08}(void);\n/**@fn f{at:08}*/\n#endif\nint separator;"
                    );
                    source
                })
            }
            Fixture::Additional(A::PendingAncestry) => format!(
                "{}fn leaf() {{}}{}",
                "mod m {\n#![doc(hidden)]\n".repeat(size),
                "}\n".repeat(size)
            ),
            Fixture::Additional(A::PendingLate) => format!(
                "#![doc(hidden)]\n{}{}fn leaf() {{}}{}",
                "fn f() {}\n".repeat(size),
                "mod m {".repeat(size),
                "}".repeat(size)
            ),
            Fixture::Additional(A::WideDepth) => format!(
                "{}{}{}",
                "mod m {".repeat(size),
                WIDTH_UNIT.repeat(INNER_WIDTH),
                "}".repeat(size)
            ),
            Fixture::Additional(A::RecoveryDepth) => format!(
                "{}@ {}{}",
                "struct S {\n".repeat(size),
                "/**audit*/\nint x;\n".repeat(INNER_WIDTH),
                "};\n".repeat(size)
            ),
            Fixture::Additional(A::CommentRunDepth) => format!(
                "{}{}fn f() {{}}{}",
                "mod m {".repeat(size),
                "///a\n".repeat(size),
                "}".repeat(size)
            ),
            Fixture::Additional(A::ConditionalDepth) => format!(
                "{}/**audit*/\nvoid f();\n{}",
                "struct S {\n#if FLAG\n".repeat(size),
                "#endif\n};\n".repeat(size)
            ),
            Fixture::Additional(A::NoMatchingTarget) => format!(
                "{}/**@fn absent*/",
                (0..size).fold(String::new(), |mut source, at| {
                    let _ = writeln!(source, "void f{at:08}(void);");
                    source
                })
            ),
            Fixture::Additional(A::Rejected) => {
                format!("{}class C {{}}", "/**audit*/\n".repeat(size))
            }
            Fixture::Additional(A::Directives) => format!(
                "package p\n{}func F() {{}}",
                "//go:generate command\n".repeat(size)
            ),
            Fixture::Rust(R::Mixed) => format!(
                "{}fn f() {{ //!inner\n}}",
                "/**\u{2003}* a\n * b*/\n#[doc = \"z\"]\n".repeat(size)
            ),
            Fixture::Rust(R::Cooked) => {
                format!("#[doc = \"\\n{}b\"] fn f() {{}}", "a\\r\\r\\n".repeat(size))
            }
            Fixture::Rust(R::Raw) => format!(
                "#[doc = r###\"{}b\"###] fn f() {{}}",
                "a\\x42\r\n".repeat(size)
            ),
            Fixture::Rust(R::AttributeWidth | R::AttributeDepth | R::AttributeDepthWidth) => {
                let (d, w) = match self.fixture {
                    Fixture::Rust(R::AttributeWidth) => (0, size),
                    Fixture::Rust(R::AttributeDepth) => (size, 1),
                    _ => (size, size),
                };
                format!(
                    "{}{}fn f() {{}}{}",
                    "mod m {".repeat(d),
                    "#[doc = \"a\"]\n".repeat(w),
                    "}".repeat(d)
                )
            }
            Fixture::Rust(R::EscapesContiguous | R::EscapesSplit) => {
                format!("#[doc = \"{}\"] fn f() {{}}", "\\x41".repeat(size))
            }
            Fixture::Additional(A::TrailingEnumerators) => {
                let mut source = String::from("enum E {\n");
                for at in 0..size {
                    let _ = writeln!(source, "A{at}, ///< audit");
                }
                source.push_str("};\n");
                source
            }
            Fixture::Additional(A::ReferenceDiagonal) => format!(
                "#if FLAG\n{}#endif\n{}",
                "void f(int a);\n".repeat(size),
                "/**@fn f*/\n".repeat(size)
            ),
            Fixture::Additional(A::TemplateSlotsDiagonal) => format!(
                "{}int {};",
                "template <typename T>\n".repeat(size),
                names("a", size)
            ),
            Fixture::Additional(A::ModifierSlotsDiagonal) => format!(
                "class C\n  attr_reader {}{}\nend\n",
                names(":a", size),
                " if x".repeat(size)
            ),
            Fixture::Additional(A::TrailingMembersAfterComma) => format!(
                "enum E {{ {}, X, {}A, {}B }};",
                names("P", 32),
                "/**/ ".repeat(size),
                "///<x\n".repeat(size)
            ),
        };
        Ok(source.into_bytes())
    }
}

fn slots(size: usize) -> String {
    (0..size)
        .map(|at| format!("v{at}"))
        .collect::<Vec<_>>()
        .join(",")
}

/// `{prefix}0, {prefix}1, …` up to `size` names.
fn names(prefix: &str, size: usize) -> String {
    (0..size)
        .map(|at| format!("{prefix}{at}"))
        .collect::<Vec<_>>()
        .join(", ")
}
