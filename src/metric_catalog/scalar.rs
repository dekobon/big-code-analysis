//! Native and serialized views of each threshold measurement.

use crate::{CodeMetrics, Metric};

/// The two projections of a threshold metric. Resolve names through
/// [`super::resolve_threshold_metric`] before matching the canonical id.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct MetricExtractor {
    /// Canonical scalar identifier.
    pub name: &'static str,
    /// Family required to compute the value. This includes `tokens`, which
    /// can be gated even though suppression markers cannot silence it.
    pub metric: Metric,
    /// Read the measured value after computing the required family.
    pub extract: fn(&CodeMetrics) -> f64,
    /// Keys relative to the serialized `metrics` object. An omitted family
    /// has no value and must not be interpreted as zero.
    pub path: &'static [&'static str],
}

/// One projection pair per [`super::METRICS`] entry. In particular, `nargs`
/// counts parameters in the current space, including lambdas that open no
/// space of their own. `tokens` and `nexits` include descendants.
/// The `value` fields distinguish a space's
/// own measurement from the corresponding subtree aggregate.
#[allow(clippy::cast_precision_loss)] // Threshold comparisons use f64 for counts and ratios.
pub const EXTRACTORS: &[MetricExtractor] = &[
    MetricExtractor {
        name: "cognitive",
        metric: Metric::Cognitive,
        extract: |m| m.cognitive.cognitive() as f64,
        path: &["cognitive", "value"],
    },
    MetricExtractor {
        name: "cyclomatic",
        metric: Metric::Cyclomatic,
        extract: |m| m.cyclomatic.cyclomatic() as f64,
        path: &["cyclomatic", "value"],
    },
    MetricExtractor {
        name: "cyclomatic.modified",
        metric: Metric::Cyclomatic,
        extract: |m| m.cyclomatic.cyclomatic_modified() as f64,
        path: &["cyclomatic", "modified", "value"],
    },
    MetricExtractor {
        name: "abc",
        metric: Metric::Abc,
        extract: |m| m.abc.magnitude(),
        path: &["abc", "value"],
    },
    MetricExtractor {
        name: "nargs",
        metric: Metric::Nargs,
        extract: |m| m.nargs.own_args() as f64,
        path: &["nargs", "value"],
    },
    MetricExtractor {
        name: "halstead.volume",
        metric: Metric::Halstead,
        extract: |m| m.halstead.volume(),
        path: &["halstead", "volume"],
    },
    MetricExtractor {
        name: "halstead.difficulty",
        metric: Metric::Halstead,
        extract: |m| m.halstead.difficulty(),
        path: &["halstead", "difficulty"],
    },
    MetricExtractor {
        name: "halstead.effort",
        metric: Metric::Halstead,
        extract: |m| m.halstead.effort(),
        path: &["halstead", "effort"],
    },
    MetricExtractor {
        name: "halstead.time",
        metric: Metric::Halstead,
        extract: |m| m.halstead.time(),
        path: &["halstead", "time"],
    },
    MetricExtractor {
        name: "halstead.bugs",
        metric: Metric::Halstead,
        extract: |m| m.halstead.bugs(),
        path: &["halstead", "bugs"],
    },
    MetricExtractor {
        name: "loc.sloc",
        metric: Metric::Loc,
        extract: |m| m.loc.sloc() as f64,
        path: &["loc", "sloc"],
    },
    MetricExtractor {
        name: "loc.ploc",
        metric: Metric::Loc,
        extract: |m| m.loc.ploc() as f64,
        path: &["loc", "ploc"],
    },
    MetricExtractor {
        name: "loc.lloc",
        metric: Metric::Loc,
        extract: |m| m.loc.lloc() as f64,
        path: &["loc", "lloc"],
    },
    MetricExtractor {
        name: "loc.cloc",
        metric: Metric::Loc,
        extract: |m| m.loc.cloc() as f64,
        path: &["loc", "cloc"],
    },
    MetricExtractor {
        name: "loc.blank",
        metric: Metric::Loc,
        extract: |m| m.loc.blank() as f64,
        path: &["loc", "blank"],
    },
    MetricExtractor {
        name: "loc.dloc",
        metric: Metric::Loc,
        extract: |m| m.loc.dloc() as f64,
        path: &["loc", "dloc"],
    },
    MetricExtractor {
        name: "nom",
        metric: Metric::Nom,
        extract: |m| m.nom.total() as f64,
        path: &["nom", "total"],
    },
    MetricExtractor {
        name: "tokens",
        metric: Metric::Tokens,
        extract: |m| m.tokens.tokens_sum() as f64,
        path: &["tokens", "tokens"],
    },
    MetricExtractor {
        name: "nexits",
        metric: Metric::Nexits,
        extract: |m| m.nexits.nexits_sum() as f64,
        path: &["nexits", "sum"],
    },
    MetricExtractor {
        name: "mi.original",
        metric: Metric::Mi,
        extract: |m| m.mi.original(),
        path: &["mi", "original"],
    },
    MetricExtractor {
        name: "mi.sei",
        metric: Metric::Mi,
        extract: |m| m.mi.sei(),
        path: &["mi", "sei"],
    },
    MetricExtractor {
        name: "mi.visual_studio",
        metric: Metric::Mi,
        extract: |m| m.mi.visual_studio(),
        path: &["mi", "visual_studio"],
    },
    MetricExtractor {
        name: "wmc",
        metric: Metric::Wmc,
        extract: |m| m.wmc.total_wmc() as f64,
        path: &["wmc", "total"],
    },
    MetricExtractor {
        name: "npm",
        metric: Metric::Npm,
        extract: |m| m.npm.total_npm() as f64,
        path: &["npm", "total"],
    },
    MetricExtractor {
        name: "npa",
        metric: Metric::Npa,
        extract: |m| m.npa.total_npa() as f64,
        path: &["npa", "total"],
    },
];
