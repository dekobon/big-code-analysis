//! Prepared per-file actions. Each action owns its required collectors until
//! the last worker finishes, so the command can then drain its receivers.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, atomic::AtomicUsize};

use big_code_analysis::{
    CountCollector, FuncSpace, Metric, Ops, PreprocResults, SuppressionPolicy,
};
use crossbeam::channel::Sender;

use crate::exemptions::FileMarkers;
use crate::formats::MetricsFormat;
use crate::markdown_report::FunctionSummary;
use crate::threshold_lang::LanguageThresholds;
use crate::thresholds::Violation;

#[derive(Debug)]
pub(crate) struct CheckOperation {
    pub(crate) thresholds: Arc<LanguageThresholds>,
    pub(crate) selected_metrics: Vec<Metric>,
    /// Same reanchored seeds used for post-walk exclusions.
    pub(crate) seeds: Arc<Vec<PathBuf>>,
    pub(crate) violations: Sender<Violation>,
    pub(crate) files_dispatched: Arc<AtomicUsize>,
    pub(crate) generated_skipped: Arc<AtomicUsize>,
    pub(crate) suppression_policy: SuppressionPolicy,
    pub(crate) report_suppressed: bool,
    pub(crate) fuzzy_baseline: bool,
}

#[derive(Debug)]
pub(crate) struct ReportOperation {
    pub(crate) summaries: Sender<FunctionSummary>,
    /// Only `report --vcs` joins absolute paths and complexity with churn.
    pub(crate) hotspots: Option<Sender<(PathBuf, Option<f64>)>>,
    pub(crate) strip_prefix: String,
}

/// Carry the emitted path separately: an `Ops` name can be a lossy
/// rendering. Keep large trees boxed while they travel through the channel.
pub(crate) struct AggregateItem<T>(pub(crate) Box<T>, pub(crate) PathBuf);

/// The only destination that must retain walk order is a document on stdout.
#[derive(Debug)]
pub(crate) enum FileOutput<T> {
    Text,
    Document {
        format: MetricsFormat,
        pretty: bool,
        directory: Option<PathBuf>,
    },
    Aggregate(Sender<AggregateItem<T>>),
}

#[derive(Debug)]
pub(crate) struct History {
    pub(crate) index: Arc<big_code_analysis::vcs::HistoryIndex>,
    pub(crate) blame: Option<Arc<big_code_analysis::vcs::PerFunctionBlame>>,
}

/// What `act_on_file` should do per file. Drives the inner dispatch and
/// replaces the prior cluster of mutually-exclusive bool flags.
#[derive(Debug)]
pub(crate) enum Action {
    Dump,
    Metrics {
        output: FileOutput<FuncSpace>,
        history: Option<History>,
        selected_metrics: Option<Vec<Metric>>,
    },
    Ops(FileOutput<Ops>),
    StripComments {
        in_place: bool,
        /// Single-file output sink. `None` streams to stdout; `Some`
        /// writes the stripped source to the given path. Mutually
        /// exclusive with `in_place` (enforced by clap).
        output: Option<PathBuf>,
    },
    Functions,
    Find(Arc<[String]>),
    Count {
        filters: Arc<[String]>,
        collector: CountCollector,
    },
    /// Same walk as `Metrics`, but taps each space tree to stream
    /// `FunctionSummary` records for the post-walk aggregator.
    Report(ReportOperation),
    /// Walks source to accumulate preprocessor data (no per-file output).
    PreprocProduce(Arc<Mutex<PreprocResults>>),
    /// Walks source and streams threshold violations to a channel.
    Check(CheckOperation),
    /// Walks source and streams in-source suppression markers (with
    /// their enclosing-function context) to a channel for the
    /// `bca exemptions` audit.
    Exemptions(Sender<FileMarkers>),
}

#[cfg(test)]
impl Action {
    pub(crate) fn test_check(files_dispatched: Arc<AtomicUsize>) -> Self {
        let global = crate::thresholds::ThresholdSet::build(&std::collections::BTreeMap::from([(
            "cyclomatic".to_owned(),
            1.0,
        )]))
        .unwrap();
        Self::Check(CheckOperation {
            selected_metrics: global.selected_metrics(),
            thresholds: Arc::new(LanguageThresholds::new(
                global,
                std::collections::BTreeMap::new(),
                None,
            )),
            seeds: Arc::default(),
            violations: crossbeam::channel::unbounded().0,
            files_dispatched,
            generated_skipped: Arc::default(),
            suppression_policy: SuppressionPolicy::Honor,
            report_suppressed: false,
            fuzzy_baseline: false,
        })
    }
}
