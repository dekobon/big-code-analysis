//! The structured-output subcommands: `metrics` and `ops`.

use super::*;
use crate::operation::{FileOutput, History};

/// The command owns the receiving end. Drain it only after the walk drops
/// every worker's sender. The bounded diff collector drains during the walk.
struct AggregateOutput<T> {
    path: PathBuf,
    format: MetricsFormat,
    pretty: bool,
    receiver: crossbeam::channel::Receiver<AggregateItem<T>>,
}

impl<T> AggregateOutput<T> {
    fn write(self, batch: fn(Vec<AggregateItem<T>>) -> AggregateBatch) {
        write_aggregate(
            self.format,
            batch(self.receiver.into_iter().collect()),
            &self.path,
            self.pretty,
        );
    }
}

/// Validate the `--output` / `--output-dir` / `--format` combination for
/// `metrics` / `ops` and resolve the destination (#669).
///
/// `--output <FILE>` now means a single aggregate file everywhere;
/// `--output-dir <DIR>` carries the per-file-tree mode `--output` used to
/// imply. The guards enforced here:
///
/// - `--output` and `--output-dir` together → error (one destination
///   only).
/// - Either destination without a structured `--format` → error (#661):
///   the default `text` format streams a human-readable tree to stdout
///   and writes no files, so a destination under it would silently no-op.
/// - CBOR with no destination → error (binary cannot go to stdout).
/// - `--output` must be a writable file path (parent exists, not an
///   existing directory); `--output-dir` must not name an existing
///   non-directory.
///
/// `command` names the subcommand for the messages.
fn resolve_structured_output<T>(
    args: StructuredArgs,
    command: &str,
) -> (FileOutput<T>, Option<AggregateOutput<T>>) {
    let StructuredArgs {
        output,
        output_dir,
        output_format,
        pretty,
        ..
    } = args;
    if matches!(output_format, Some(MetricsFormat::Cbor))
        && output.is_none()
        && output_dir.is_none()
    {
        die(CBOR_STDOUT_ERROR);
    }
    if output.is_some() && output_dir.is_some() {
        die(format_args!(
            "`{command}`: --output (single file) and --output-dir (per-file \
             directory) are mutually exclusive; pass only one"
        ));
    }
    // #661: a destination without a structured format silently no-ops
    // under the default text stream. Error loudly so CI never consumes a
    // stale/missing artifact.
    let Some(format) = output_format else {
        if output.is_none() && output_dir.is_none() {
            return (FileOutput::Text, None);
        }
        die(format_args!(
            "`{command} --output`/`--output-dir` needs a structured format: \
             the default text format streams to stdout and writes no files. \
             Pass --format json|yaml|toml|cbor|csv."
        ));
    };
    if let Some(path) = output {
        validate_output_path(&path, command);
        let (sender, receiver) = crossbeam::channel::unbounded();
        return (
            FileOutput::Aggregate(sender),
            Some(AggregateOutput {
                path,
                format,
                pretty,
                receiver,
            }),
        );
    }
    if let Some(dir) = &output_dir
        && dir.exists()
        && !dir.is_dir()
    {
        die(format_args!(
            "--output-dir must be a directory for `{command}`"
        ));
    }
    (
        FileOutput::Document {
            format,
            pretty,
            directory: output_dir,
        },
        None,
    )
}

/// Resolve the `--metrics` selection (#691) into the library `Metric`
/// families to compute, or `None` (compute all metrics) when the flag is
/// absent. Every requested name resolves through the library's selector
/// rules (shared with the Python `metrics=`, #1614), so an unrecognized
/// name is a hard error (exit 1) with a did-you-mean hint rather than a
/// silently dropped selection.
pub(crate) fn resolve_selected_metrics(names: &[String]) -> Option<Vec<big_code_analysis::Metric>> {
    if names.is_empty() {
        return None;
    }
    let mut selected: Vec<big_code_analysis::Metric> = names
        .iter()
        .map(|name| crate::metric_alias::metric_for_name(name))
        .collect::<Result<_, _>>()
        .unwrap_or_else(|e| die(e));
    selected.sort_unstable();
    selected.dedup();
    Some(selected)
}

pub(crate) fn run_command_metrics(
    globals: GlobalOpts,
    args: MetricsArgs,
    preproc: Option<Arc<PreprocResults>>,
) {
    let mut structured = args.structured;
    let selected_metrics = resolve_selected_metrics(&args.metrics);
    // `--format text` (issue #604) is a surface alias for the historical
    // no-`--format` default — the human-readable tree. Collapse it to
    // `None` here so every downstream guard and the dispatch see the
    // exact same shape as an omitted flag; the two paths are then
    // byte-identical by construction.
    structured.normalize_text_format();
    let (output, aggregate) = resolve_structured_output(structured, "metrics");
    // Build the change-history index once, before the per-file walk, so
    // the dispatch can attach a `vcs` block to each file (issue #328).
    // `--vcs` is additive: outside a repo `default_index` warns and
    // returns `None`, so the AST metrics still emit (vcs block omitted).
    //
    // Only the structured-output path renders the `vcs` block; the
    // human-readable dump (no `--format`) cannot show it. So skip the
    // (expensive) history walk entirely when no format is selected,
    // warning that `--vcs` had no effect rather than doing the walk and
    // silently discarding it.
    // `--vcs-per-function` (issue #329) implies `--vcs`: the file-level
    // block is still attached, plus a blame-derived block on every nested
    // function space. The blame engine is built once here and shared
    // read-only across workers.
    let want_vcs = args.vcs || args.vcs_per_function;
    let history = match (want_vcs, !matches!(output, FileOutput::Text)) {
        (true, true) => {
            let index = crate::vcs_command::default_index(&globals);
            let blame = if args.vcs_per_function {
                crate::vcs_command::default_blame(&globals)
            } else {
                None
            };
            index.map(|index| History { index, blame })
        }
        (true, false) => {
            warn(
                "--vcs / --vcs-per-function has no effect without --format: the \
                 human-readable metrics view does not render the vcs block",
            );
            None
        }
        (false, _) => None,
    };
    let action = Action::Metrics {
        output,
        history,
        selected_metrics,
    };
    // #663 counters: track analyzable output and explicitly-named files
    // skipped for unrecognized language, so a run that produced nothing
    // because every named file was unrecognized exits 1.
    let output_produced = Arc::new(AtomicUsize::new(0));
    let explicit_unrecognized = Arc::new(AtomicUsize::new(0));
    let cfg = Config {
        output_produced: Some(Arc::clone(&output_produced)),
        explicit_unrecognized: Some(Arc::clone(&explicit_unrecognized)),
        ..Config::new(action, &globals, preproc)
    };
    run_walk(globals, cfg);
    if let Some(aggregate) = aggregate {
        aggregate.write(AggregateBatch::Metrics);
    }
    enforce_explicit_unrecognized(&output_produced, &explicit_unrecognized);
}

/// Exit 1 when a `metrics` / `ops` run produced no analyzable output
/// *and* skipped at least one explicitly-named file for an unrecognized
/// language (#663) — the parallel to #596's nonexistent-explicit-path
/// error. A mixed run that analyzed at least one file still exits 0 (the
/// per-file warning already fired on stderr).
pub(crate) fn enforce_explicit_unrecognized(
    output_produced: &AtomicUsize,
    explicit_unrecognized: &AtomicUsize,
) {
    if output_produced.load(Ordering::Relaxed) == 0
        && explicit_unrecognized.load(Ordering::Relaxed) > 0
    {
        die("no output produced: every explicitly-named file had an \
             unrecognized language; pass --language to force a parser");
    }
}

/// Preserve the command even when the worker channel yields no results.
pub(crate) enum AggregateBatch {
    Metrics(Vec<AggregateItem<FuncSpace>>),
    Ops(Vec<AggregateItem<Ops>>),
}

/// Workers finish in arbitrary order. Sort on the original path before
/// discarding it, including for formats where the path is absent or lossy.
fn ordered_items<T>(mut items: Vec<AggregateItem<T>>) -> impl Iterator<Item = AggregateItem<T>> {
    items.sort_by(|a, b| a.1.cmp(&b.1));
    items.into_iter()
}

fn ordered_values<T>(items: Vec<AggregateItem<T>>) -> Vec<Box<T>> {
    ordered_items(items).map(|item| item.0).collect()
}

pub(crate) fn write_aggregate(fmt: MetricsFormat, batch: AggregateBatch, out: &Path, pretty: bool) {
    let result = match (batch, fmt.dispatch()) {
        (AggregateBatch::Metrics(items), MetricsDispatch::Csv) => {
            let rows: Vec<_> = ordered_items(items)
                .map(|AggregateItem(space, path)| (*space, path))
                .collect();
            crate::formats::dump_csv_aggregate(&rows, out)
        }
        (AggregateBatch::Metrics(items), MetricsDispatch::Generic(format)) => {
            crate::formats::dump_aggregate(format, &ordered_values(items), out, pretty)
        }
        (AggregateBatch::Ops(items), MetricsDispatch::Generic(format)) => {
            crate::formats::dump_aggregate(format, &ordered_values(items), out, pretty)
        }
        (AggregateBatch::Ops(_), MetricsDispatch::Csv) => die(OPS_CSV_ERROR),
    };
    if let Err(e) = result {
        die(format_args!(
            "failed to write aggregate output {}: {e}",
            out.display()
        ));
    }
}

const OPS_CSV_ERROR: &str = "CSV is not supported by `ops` because its column schema is metric-shaped; use `bca metrics --output-format <fmt>`";

pub(crate) fn run_command_ops(
    globals: GlobalOpts,
    args: StructuredArgs,
    preproc: Option<Arc<PreprocResults>>,
) {
    let mut args = args;
    // `--format text` collapses to the default human-readable tree, exactly
    // as an omitted `--format` does (issue #604).
    args.normalize_text_format();
    if let Some(MetricsDispatch::Csv) = args.output_format.map(MetricsFormat::dispatch) {
        die(OPS_CSV_ERROR);
    }
    let (output, aggregate) = resolve_structured_output(args, "ops");
    let action = Action::Ops(output);
    let output_produced = Arc::new(AtomicUsize::new(0));
    let explicit_unrecognized = Arc::new(AtomicUsize::new(0));
    let cfg = Config {
        output_produced: Some(Arc::clone(&output_produced)),
        explicit_unrecognized: Some(Arc::clone(&explicit_unrecognized)),
        ..Config::new(action, &globals, preproc)
    };
    run_walk(globals, cfg);
    if let Some(aggregate) = aggregate {
        aggregate.write(AggregateBatch::Ops);
    }
    enforce_explicit_unrecognized(&output_produced, &explicit_unrecognized);
}
