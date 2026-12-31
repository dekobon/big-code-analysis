//! Per-file dispatch for the `bca` walker.
//!
//! `act_on_file` is the entry point: it runs the shared pre-dispatch
//! filters (read + file-count bump, empty-file skip, generated-code skip,
//! language resolution) via `validate_and_resolve_file`, then forwards
//! to the per-action `dispatch_*` helper that implements one `Action`
//! variant. The helpers are intentionally one-screen each so a reader
//! can follow exactly the path a given subcommand takes without
//! scrolling past nine unrelated arms.
//!
//! The metrics / ops helpers analyze each file through the
//! explicit-name `Ast` seam (`parse_ast` → `Ast::metrics` / `Ast::ops`).
//! The display name is the file's UTF-8 path — `None` for a non-UTF-8 path,
//! rather than the lossy-mangled name the retired path-positional shims
//! emitted (#568) — while the `&Path` is still forwarded as the C++
//! preprocessor lookup key.

use std::io::Write;
use std::ops::Bound;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use big_code_analysis::{
    Ast, FuncSpace, LANG, MetricsError, MetricsOptions, PreprocResults, Source,
    dump_found_with_color, dump_function_spans_with_color, dump_node_with_color,
    dump_ops_with_color, dump_root_with_color, guess_language, is_generated, preprocess,
    read_file_with_eol_classified, write_file,
};

use crate::exemptions::FileMarkers;
use crate::formats::{Document, MetricsDispatch, emit_csv};
use crate::markdown_report::extract_summaries;
use crate::threshold_path::Admission;
use crate::{Action, Config, FileOutput, note, warn};

/// Analyze one already-read file via the explicit-name [`Source`] seam.
///
/// The display name carried into [`FuncSpace::name`] is the UTF-8 form
/// of `path` (`None` when the path is not valid UTF-8 — the
/// path-positional shims this replaced instead emitted a lossy-mangled
/// name). `path` is still forwarded as the C++ preprocessor lookup key.
fn analyze_file(
    language: LANG,
    source: Vec<u8>,
    path: &Path,
    pr: Option<Arc<PreprocResults>>,
    options: MetricsOptions,
) -> Result<FuncSpace, MetricsError> {
    parse_ast(language, source, path, pr)?.metrics(options)
}

/// Parse one already-read file into a reusable [`Ast`] via the
/// explicit-name [`Source`] seam, applying the same name / preprocessor
/// wiring as [`analyze_file`]. Backs the non-format dispatch paths that
/// need the parsed handle (dump, ops, comment-strip, function spans,
/// find, count).
fn parse_ast(
    language: LANG,
    source: Vec<u8>,
    path: &Path,
    pr: Option<Arc<PreprocResults>>,
) -> Result<Ast, MetricsError> {
    Ast::parse(
        Source::from_bytes(language, source)
            .with_name(path.to_str().map(str::to_owned))
            .with_preproc_path(Some(path))
            .with_preproc(pr),
    )
}

/// [`parse_ast`], with the library error mapped onto the `io::Result`
/// channel every dispatch helper already returns.
///
/// This replaces `.expect(FEATURES_PINNED)` at all eight dispatch call
/// sites (#1152). The feature pin does make [`MetricsError`]'s only
/// reachable variant, `LanguageDisabled`, unreachable here — but
/// `MetricsError` is `#[non_exhaustive]` and its own documentation
/// reserves the right to add variants in a *minor* release, so the
/// `expect` was a panic scheduled against a routine dependency bump
/// rather than an invariant. `ErrorKind::InvalidData` is the honest
/// classification: whatever a future variant turns out to mean, it
/// means this file's bytes did not yield a tree.
///
/// The failure is per-file. `act_on_file` returns this to the
/// concurrent runner, which prints a per-file error line and carries
/// on — so an unparseable file costs that file, where the `expect`
/// unwound a worker mid-walk and took the rest of the run with it.
fn parse_ast_io(
    language: LANG,
    source: Vec<u8>,
    path: &Path,
    pr: Option<Arc<PreprocResults>>,
) -> std::io::Result<Ast> {
    parse_ast(language, source, path, pr).map_err(parse_error_to_io)
}

/// Lifts a [`MetricsError`] into the `io::Error` channel.
///
/// Split out of [`parse_ast_io`] so the mapping is reachable from a
/// test: the CLI's feature pin makes every current `MetricsError`
/// variant unreachable through `parse_ast_io` itself, so the branch has
/// no end-to-end trigger and would otherwise ship uncovered.
fn parse_error_to_io(err: MetricsError) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, err)
}

/// Adapt a helper that writes its own output to the [`Document`]
/// channel: it produced nothing for the ordered stdout emitter.
fn no_document((): ()) -> Document {
    None
}

pub(crate) fn act_on_file(path: PathBuf, cfg: &Config) -> std::io::Result<()> {
    // Claim this file's place in the stdout emission order while the
    // path is still in hand — the dispatch consumes it — and release it
    // on *every* way out below. The drain advances only as slots are
    // released, so a path that returned without releasing one would hold
    // every later document behind it (#1303).
    let slot = cfg
        .ordered_stdout
        .as_ref()
        .map(|ordered| ordered.slot(&path));
    let document = match act_on_file_dispatch(path, cfg) {
        Ok(document) => document,
        Err(err) => {
            // The dispatch error is the one to return, but the release
            // is not free of consequence: it drains every document
            // queued behind this slot, and a stdout failure in that
            // drain is gone from the buffer for good — no later release
            // retries it — so it is tallied here like any other failed
            // write.
            if let Err(write_err) = release_slot(cfg, slot, None) {
                note_write_failure(cfg, &write_err);
            }
            return Err(err);
        }
    };
    release_slot(cfg, slot, document).inspect_err(|err| note_write_failure(cfg, err))
}

/// Read and filter one path, then tally analysis and output failures separately.
fn act_on_file_dispatch(path: PathBuf, cfg: &Config) -> std::io::Result<Document> {
    let Some((path, source, language)) = validate_and_resolve_file(path, cfg)? else {
        return Ok(None);
    };
    dispatch_action(language, source, path, cfg).inspect_err(|err| note_dispatch_failure(cfg, err))
}

// The runner's public I/O callback preserves the typed cause of a parse
// or metric failure. InvalidData alone could also come from a writer.
fn note_dispatch_failure(cfg: &Config, err: &std::io::Error) {
    if let Some(cause) = err.get_ref()
        && cause.is::<MetricsError>()
    {
        cfg.analysis_failures.fetch_add(1, Ordering::Relaxed);
    } else {
        note_write_failure(cfg, err);
    }
}

/// Count one failed output write, so a walk that could not emit what it
/// analyzed exits 1.
///
/// `BrokenPipe` is excluded for the same reason the runner's printer
/// swallows it — `bca metrics | head` closing the pipe is routine.
fn note_write_failure(cfg: &Config, err: &std::io::Error) {
    if err.kind() != std::io::ErrorKind::BrokenPipe {
        cfg.write_failures.fetch_add(1, Ordering::Relaxed);
    }
}

/// Hand `document` (or the "nothing to emit" marker) to the ordered
/// stdout emitter, writing it straight through when the run has no
/// emitter — the destinations that never produce one.
fn release_slot(
    cfg: &Config,
    slot: Option<crate::ordered_stdout::Slot>,
    document: Document,
) -> std::io::Result<()> {
    match (cfg.ordered_stdout.as_ref(), slot) {
        (Some(ordered), Some(slot)) => ordered.release(slot, document),
        _ => crate::ordered_stdout::write_unordered(document),
    }
}

/// Route one read, non-empty, language-resolved file to the helper that
/// implements `cfg.action`.
fn dispatch_action(
    language: LANG,
    source: Vec<u8>,
    path: PathBuf,
    cfg: &Config,
) -> std::io::Result<Document> {
    match &cfg.action {
        Action::Dump => dispatch_dump(language, source, path, cfg).map(no_document),
        Action::Metrics {
            output, history, ..
        } => dispatch_metrics(language, source, path, cfg, output, history.as_ref()),
        Action::Ops(output) => dispatch_ops(language, source, path, cfg, output),
        Action::StripComments { in_place, output } => dispatch_strip_comments(
            language,
            source,
            path,
            cfg.preproc.clone(),
            *in_place,
            output.as_deref(),
        )
        .map(no_document),
        Action::Functions => dispatch_functions(language, source, path, cfg).map(no_document),
        Action::Find(filters) => {
            dispatch_find(language, source, path, cfg, filters).map(no_document)
        }
        Action::Count { filters, collector } => dispatch_count(
            language,
            source,
            path,
            cfg.preproc.clone(),
            collector,
            filters,
        )
        .map(no_document),
        Action::Report(report) => {
            dispatch_report(language, source, path, cfg, report).map(no_document)
        }
        Action::Check(check) => {
            dispatch_check_file(language, source, path, cfg, check).map(no_document)
        }
        Action::Exemptions(tx) => {
            dispatch_exemptions(language, source, path, cfg, tx).map(no_document)
        }
        Action::PreprocProduce(lock) => {
            dispatch_preproc(source, path, cfg.warning, lock).map(no_document)
        }
    }
}

/// Bump one of the `Config`'s optional post-walk tallies. Each counter
/// is `None` for the flows that never read it, and every increment is
/// a Relaxed add from a worker thread.
fn bump_tally(counter: Option<&Arc<std::sync::atomic::AtomicUsize>>) {
    if let Some(counter) = counter {
        counter.fetch_add(1, Ordering::Relaxed);
    }
}

/// Generated lockfiles and assets would also fail language resolution, so
/// they do not count as code skipped by the threshold gate.
fn note_generated_skip(cfg: &Config, source: &[u8], path: &Path) {
    if let Action::Check(check) = &cfg.action
        && cfg
            .language
            .or_else(|| guess_language(source, path).0)
            .is_some()
    {
        check.generated_skipped.fetch_add(1, Ordering::Relaxed);
    }
}

/// Apply the three pre-dispatch filters every CLI subcommand shares:
/// read the file (bumping `files_dispatched` on success and
/// `read_failures` on failure), skip the files the reader declines —
/// empty, too small, non-UTF-8 or UTF-16, each named in its own
/// warning since #1287 — skip
/// generated files (unless we're producing preproc data — that
/// pipeline genuinely needs every C/C++ file walked), and resolve
/// the source language. Returns `Ok(None)` when the file should be
/// skipped (logging the per-`cfg.warning` reason inline). Returns
/// `Ok(Some((path, source, lang)))` to hand off to dispatch.
fn validate_and_resolve_file(
    path: PathBuf,
    cfg: &Config,
) -> std::io::Result<Option<(PathBuf, Vec<u8>, LANG)>> {
    // Read first, count second: a file we could not open was never
    // analysed, and counting it let the zero-files-matched guard in
    // `run_check` pass a gate run that read nothing at all (#1060). The
    // failure is tallied separately so the caller can distinguish
    // "nothing matched" from "everything was unreadable".
    let source = read_file_with_eol_classified(&path).inspect_err(|_| {
        cfg.read_failures.fetch_add(1, Ordering::Relaxed);
    })?;

    // Count every file we managed to read, including those skipped
    // below for empty content / unrecognized language. The user
    // pointed at these files and the runner walked them — they count
    // as "the input was non-empty" for the zero-files-matched check
    // in `run_check`.
    if let Action::Check(check) = &cfg.action {
        check.files_dispatched.fetch_add(1, Ordering::Relaxed);
    }

    let source = match source {
        Ok(source) => source,
        // Name the gate that fired. Every skip used to read "skipping
        // empty file", so a 4 KB binary and a one-byte source were both
        // reported as empty (#1287); `SkipReason` renders the noun
        // phrase and the severity prefix stays with `warn`.
        Err(reason) => {
            if cfg.warning {
                warn(format_args!("skipping {reason}: {}", path.display()));
            }
            return Ok(None);
        }
    };

    if cfg.skip_generated
        && !matches!(cfg.action, Action::PreprocProduce(_))
        && is_generated(&source)
    {
        note_generated_skip(cfg, &source, &path);
        if cfg.report_skipped || cfg.warning {
            note(format_args!("skipped (generated): {}", path.display()));
        }
        return Ok(None);
    }

    let Some(language) = cfg.language.or_else(|| guess_language(&source, &path).0) else {
        // An explicitly-named file (not a directory-walk product) whose
        // language is unrecognized is a user error, parallel to the #596
        // nonexistent-explicit-path rule: the user named one file and got
        // nothing back. Warn unconditionally (not gated behind `-w`) and
        // tally it so a run that produced no output at all can exit 1
        // (#663). A directory-expanded file stays silently skipped unless
        // `-w` is set — a tree of READMEs/configs must not be noisy.
        if cfg.explicit_seeds.contains(&path) {
            warn(format_args!(
                "skipping explicitly-named file with unrecognized \
                 language: {} (pass --language to force a parser)",
                path.display()
            ));
            bump_tally(cfg.explicit_unrecognized.as_ref());
        } else if cfg.warning {
            warn(format_args!(
                "skipping file with unrecognized language: {}",
                path.display()
            ));
        }
        return Ok(None);
    };

    // The file resolved to a recognized language and is about to be
    // dispatched: count it as analyzable output for the #663 zero-output
    // exit-1 check.
    bump_tally(cfg.output_produced.as_ref());

    Ok(Some((path, source, language)))
}

fn dispatch_dump(
    language: LANG,
    source: Vec<u8>,
    path: PathBuf,
    cfg: &Config,
) -> std::io::Result<()> {
    // The CLI pins the library's `all-languages` feature, so
    // `LanguageDisabled` from `Ast::parse` is unreachable here; a future
    // variant surfaces as a per-file `io::Error` instead (#1152).
    let ast = parse_ast_io(language, source, &path, cfg.preproc.clone())?;
    // Per-file banner so a multi-file dump is attributable: the parallel
    // walk interleaves trees by worker scheduling, and without a header
    // which tree belongs to which file is unrecoverable (#690).
    //
    // The stdout lock is held across both writes so no other worker's
    // banner can land between this one and its tree. `dump_node_with_color`
    // now renders into memory before printing, which widens that window
    // from a few instructions to a whole tree walk; `Stdout::lock` is
    // reentrant, so the nested lock the print takes is fine.
    //
    // The banner is written through the guard rather than `println!`,
    // which panics on a write error instead of returning one (#1132):
    // going through `?` routes a full disk into the walk's
    // `write_failures` tally and leaves `| head` a swallowed `BrokenPipe`.
    let mut out = std::io::stdout().lock();
    writeln!(out, "== {} ==", path.display())?;
    dump_node_with_color(
        ast.source(),
        &ast.root_node(),
        -1,
        cfg.line_start,
        cfg.line_end,
        cfg.color,
    )
}

fn dispatch_metrics(
    language: LANG,
    source: Vec<u8>,
    path: PathBuf,
    cfg: &Config,
    output: &FileOutput<FuncSpace>,
    history: Option<&crate::operation::History>,
) -> std::io::Result<Document> {
    let mut space = analyze_file(
        language,
        source,
        &path,
        cfg.preproc.clone(),
        cfg.metrics_options(),
    )
    .map_err(parse_error_to_io)?;
    if let Some(history) = history {
        crate::vcs_command::inject(&mut space, &path, &history.index);
        if let Some(blame) = &history.blame {
            crate::vcs_command::inject_per_function(&mut space, &path, blame);
        }
    }
    match output {
        FileOutput::Text => dump_root_with_color(&space, cfg.color).map(no_document),
        FileOutput::Aggregate(tx) => {
            let _ = tx.send(crate::AggregateItem(Box::new(space), path));
            Ok(None)
        }
        FileOutput::Document {
            format,
            pretty,
            directory,
        } => match format.dispatch() {
            MetricsDispatch::Generic(g) => g.emit(space, &path, directory.as_ref(), *pretty),
            MetricsDispatch::Csv => emit_csv(&space, &path, directory.as_ref()),
        },
    }
}

fn dispatch_ops(
    language: LANG,
    source: Vec<u8>,
    path: PathBuf,
    cfg: &Config,
    output: &FileOutput<big_code_analysis::Ops>,
) -> std::io::Result<Document> {
    let ops = parse_ast_io(language, source, &path, cfg.preproc.clone())?
        .ops()
        .map_err(parse_error_to_io)?;
    match output {
        FileOutput::Text => dump_ops_with_color(&ops, cfg.color).map(no_document),
        FileOutput::Aggregate(tx) => {
            let _ = tx.send(crate::AggregateItem(Box::new(ops), path));
            Ok(None)
        }
        FileOutput::Document {
            format,
            pretty,
            directory,
        } => match format.dispatch() {
            MetricsDispatch::Generic(g) => g.emit(ops, &path, directory.as_ref(), *pretty),
            // The ops command rejects CSV before preparing the walk.
            MetricsDispatch::Csv => Ok(None),
        },
    }
}

fn dispatch_strip_comments(
    language: LANG,
    source: Vec<u8>,
    path: PathBuf,
    pr: Option<Arc<PreprocResults>>,
    in_place: bool,
    output: Option<&Path>,
) -> std::io::Result<()> {
    // C-family comment removal goes through the dedicated Ccomment
    // grammar for `C` (#721) and both C++ dialects (`Cpp` and the
    // Mozilla fork `Mozcpp`, #720).
    let lang = if matches!(language, LANG::C | LANG::Cpp | LANG::Mozcpp) {
        LANG::Ccomment
    } else {
        language
    };
    let ast = parse_ast_io(lang, source, &path, pr)?;
    if let Some(new_source) = ast.strip_comments() {
        if in_place {
            write_file(&path, &new_source)?;
        } else if let Some(output) = output {
            write_file(output, &new_source)?;
        } else {
            write_stripped_on_stdout(&new_source)?;
        }
    }
    Ok(())
}

/// Emit comment-stripped `source` on stdout: one lock, a trailing
/// newline, then an explicit flush.
///
/// Fallible for the same reason as the `dump` banner (#1132): `println!`
/// would panic on a full disk rather than let the walk tally the failure
/// and exit 1. The non-UTF-8 branch used to be a bare
/// `stdout().write_all` — no newline, no flush — so on a `LineWriter`
/// stdout its bytes could sit in the buffer until the exit-time cleanup
/// flush, whose error nobody reads. Both branches now share the shape
/// the UTF-8 one had.
fn write_stripped_on_stdout(source: &[u8]) -> std::io::Result<()> {
    let mut out = std::io::stdout().lock();
    if let Ok(text) = std::str::from_utf8(source) {
        writeln!(out, "{text}")?;
    } else {
        out.write_all(source)?;
        out.write_all(b"\n")?;
    }
    out.flush()
}

fn dispatch_functions(
    language: LANG,
    source: Vec<u8>,
    path: PathBuf,
    cfg: &Config,
) -> std::io::Result<()> {
    let ast = parse_ast_io(language, source, &path, cfg.preproc.clone())?;
    dump_function_spans_with_color(ast.functions(), &path, cfg.color)
}

fn dispatch_find(
    language: LANG,
    source: Vec<u8>,
    path: PathBuf,
    cfg: &Config,
    filters: &[String],
) -> std::io::Result<()> {
    let ast = parse_ast_io(language, source, &path, cfg.preproc.clone())?;
    let found = ast.find(filters).map_err(parse_error_to_io)?;
    if !found.is_empty() {
        // Per-file banner, consistent with `dump` (#690), so interleaved
        // multi-file `find` output stays attributable. The stdout lock is
        // held across the banner, every match, and the trailing blank line
        // for the reason given in `dispatch_dump`.
        let mut out = std::io::stdout().lock();
        writeln!(out, "== {} ==", path.display())?;
        // One render for every match rather than a `dump_node_with_color`
        // per match: that asked each match for its parent, `O(depth)`
        // apiece, and printed each nested match's text again at every
        // level around it. Past 64 levels the render elides it (#1416).
        let lines = (
            cfg.line_start.map_or(Bound::Unbounded, Bound::Included),
            cfg.line_end.map_or(Bound::Unbounded, Bound::Included),
        );
        dump_found_with_color(&ast, &found, lines, cfg.color)?;
        writeln!(out)?;
    }
    Ok(())
}

fn dispatch_count(
    language: LANG,
    source: Vec<u8>,
    path: PathBuf,
    pr: Option<Arc<PreprocResults>>,
    stats: &big_code_analysis::CountCollector,
    filters: &[String],
) -> std::io::Result<()> {
    let (good, total) = parse_ast_io(language, source, &path, pr)?.count(filters);
    stats.add(good, total);
    Ok(())
}

fn dispatch_report(
    language: LANG,
    source: Vec<u8>,
    path: PathBuf,
    cfg: &Config,
    report: &crate::operation::ReportOperation,
) -> std::io::Result<()> {
    let space = analyze_file(
        language,
        source,
        &path,
        cfg.preproc.clone(),
        cfg.metrics_options(),
    )
    .map_err(parse_error_to_io)?;
    if !matches!(language, LANG::Preproc | LANG::Ccomment) {
        // Markdown reports are human-readable text and the downstream
        // `FunctionSummary::file: String` is rendered into the report
        // body, so non-UTF-8 paths cannot round-trip through this
        // pipeline regardless of how we carry them upstream. Skip with
        // a warning. The threshold pipeline (Action::Check) carries
        // `&Path` end-to-end because its JSON/SARIF outputs can
        // preserve raw bytes.
        let Some(file_str) = path.to_str() else {
            if cfg.warning {
                warn(format_args!(
                    "skipping non-UTF-8 path in report: {}",
                    path.display()
                ));
            }
            return Ok(());
        };
        let mut summaries = Vec::new();
        extract_summaries(
            &space,
            file_str,
            language,
            &report.strip_prefix,
            &mut summaries,
        );
        for s in summaries {
            let _ = report.summaries.send(s);
        }
        // `report --vcs` joins the file's hotspot score (complexity ×
        // recent churn) onto the change-history section, mirroring
        // `bca metrics --vcs`. Stream the file's complexity figure keyed
        // by the absolute walk path so the downstream join canonicalizes
        // and matches against the index work-tree exactly like
        // `vcs_command::inject` (issue #615). `file_complexity` owns
        // which figure that is and is `None` when cyclomatic was not
        // computed (#1742, #1743) — always `Some` today, since `report`
        // has no `--metrics` flag (`ReportArgs`), but a future one needs
        // no change here.
        if let Some(ref hotspot_tx) = report.hotspots {
            let complexity = big_code_analysis::vcs::attach::file_complexity(&space.metrics);
            let _ = hotspot_tx.send((path, complexity));
        }
    }
    Ok(())
}

fn dispatch_check_file(
    language: LANG,
    source: Vec<u8>,
    path: PathBuf,
    cfg: &Config,
    check: &crate::operation::CheckOperation,
) -> std::io::Result<()> {
    // Retain the source bytes for body hashing only when fuzzy baseline
    // matching is active — the cost (one clone per file) is paid solely
    // by users who opted in via `--baseline-fuzzy-match`.
    let source_for_hash = check.fuzzy_baseline.then(|| source.clone());
    let space = analyze_file(
        language,
        source,
        &path,
        cfg.preproc.clone(),
        cfg.metrics_options(),
    )
    .map_err(parse_error_to_io)?;
    if !matches!(language, LANG::Preproc | LANG::Ccomment) {
        // Select this file's gate: the `[thresholds.lang.<slug>]` set
        // when one exists, the global set otherwise (#1141), with every
        // `[[thresholds.path]]` entry matching the file folded on. The
        // fallbacks are inside `for_file`, so a file nobody overrode
        // takes the same code path as one that was. The match form is
        // the one `[check] exclude` uses, so one glob names the same
        // files on both surfaces — and it is derived only once a path
        // entry exists to read it, so the common run pays nothing.
        let admission = if cfg.explicit_seeds.contains(&path) {
            Admission::Explicit
        } else {
            Admission::Walked
        };
        let set = check.thresholds.for_file(
            language,
            &path,
            |path| crate::commands::check_match_form(&check.seeds, path),
            admission,
        );
        // Pass the path through as `&Path` so non-UTF-8 bytes are
        // preserved on each emitted `Violation`. Display / offender
        // serialization decide their own lossy strategy at the output
        // boundary; the threshold pipeline itself stays byte-faithful.
        let mut violations = Vec::new();
        set.evaluate_with_policy(
            &path,
            &space,
            check.suppression_policy,
            check.report_suppressed,
            &mut violations,
        );
        if let Some(src) = &source_for_hash {
            // Stamp each offender with a normalised body digest so the
            // baseline can match a renamed-but-unchanged function. The
            // function's own (bare) name is elided from the digest so a
            // pure rename still matches.
            for v in &mut violations {
                let name = crate::baseline::bare_name(&v.function).to_owned();
                v.body_hash = Some(crate::baseline::hash_body(
                    src,
                    v.start_line,
                    v.end_line,
                    &name,
                ));
            }
        }
        // Receiver lives until `run_check` drains `rx`, which happens
        // only after `run_walk` joins all worker threads — so `send`
        // cannot fail here. Use `let _` rather than `expect` to avoid
        // panicking the worker pool on the (unreachable) drop path.
        for v in violations {
            let _ = check.violations.send(v);
        }
    }
    Ok(())
}

fn dispatch_exemptions(
    language: LANG,
    source: Vec<u8>,
    path: PathBuf,
    cfg: &Config,
    tx: &crossbeam::channel::Sender<FileMarkers>,
) -> std::io::Result<()> {
    // Auxiliary grammars (`Preproc`, `Ccomment`) carry no user-authored
    // suppression markers and have no function spaces to attribute them
    // to; skip them so the audit mirrors the set of files `bca check`
    // actually gates.
    if matches!(language, LANG::Preproc | LANG::Ccomment) {
        return Ok(());
    }
    // The marker report renders the path into human-readable text and a
    // JSON `path` field, so a non-UTF-8 path cannot round-trip; skip it
    // with a warning rather than lossily mangling the identifier.
    let Some(file_str) = path.to_str() else {
        if cfg.warning {
            warn(format_args!(
                "skipping non-UTF-8 path in exemptions audit: {}",
                path.display()
            ));
        }
        return Ok(());
    };
    let markers = parse_ast_io(language, source, &path, cfg.preproc.clone())?.suppressions();
    // Empty files are the dominant case (most source carries no
    // markers); skip the channel send and the per-file allocation when
    // there is nothing to report.
    if markers.is_empty() {
        return Ok(());
    }
    // Receiver lives until the post-walk aggregator drains `rx`, which
    // happens only after all worker threads join — so `send` cannot
    // fail. Use `let _` rather than `expect` to avoid panicking the
    // worker pool on the unreachable drop path.
    let _ = tx.send(FileMarkers {
        path: file_str.to_owned(),
        markers,
    });
    Ok(())
}

// Returns Result<()> for dispatch-table uniformity; never produces
// an `Err` itself.
#[allow(clippy::unnecessary_wraps)]
fn dispatch_preproc(
    source: Vec<u8>,
    path: PathBuf,
    warning: bool,
    preproc_lock: &std::sync::Mutex<PreprocResults>,
) -> std::io::Result<()> {
    if let Some(language) = guess_language(&source, &path).0
        && matches!(language, LANG::C | LANG::Cpp | LANG::Mozcpp)
    {
        let Ok(mut results) = preproc_lock.lock() else {
            if warning {
                warn(format_args!(
                    "skipping {}: preproc results lock poisoned",
                    path.display()
                ));
            }
            return Ok(());
        };
        preprocess(source, &path, &mut results);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::sync::atomic::AtomicUsize;

    /// The dispatch helpers propagate a library parse failure instead of
    /// panicking through `expect(FEATURES_PINNED)` (#1152).
    ///
    /// Unreachable end-to-end by construction: the CLI pins
    /// `all-languages`, so `LanguageDisabled` cannot be produced here,
    /// and `MetricsError` is `#[non_exhaustive]` precisely so that a
    /// *future* variant can be. That is the whole reason the `expect`
    /// was wrong, and it is why this asserts on the mapping directly
    /// rather than through a `bca` invocation.
    ///
    /// `InvalidData` is load-bearing: `act_on_file`'s caller reports the
    /// per-file line and continues, and `BrokenPipe` is the one kind it
    /// treats specially, so a mapping that reached for that would
    /// silently swallow the failure.
    #[test]
    fn a_library_parse_error_becomes_an_invalid_data_io_error() {
        let err = parse_error_to_io(MetricsError::LanguageDisabled(LANG::Rust));
        let cfg = test_config(Action::Functions);
        note_dispatch_failure(&cfg, &err);
        assert_eq!(cfg.analysis_failures.load(Ordering::Relaxed), 1);
        assert_eq!(cfg.write_failures.load(Ordering::Relaxed), 0);
        note_dispatch_failure(&cfg, &std::io::ErrorKind::InvalidData.into());
        assert_eq!(cfg.write_failures.load(Ordering::Relaxed), 1);
        assert_eq!(cfg.analysis_failures.load(Ordering::Relaxed), 1);

        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
        // The cause survives the lift rather than being flattened to a
        // generic string, so the per-file line names the language.
        assert!(
            err.to_string().contains("rust"),
            "the io::Error must carry the library message, got {err}"
        );
        assert!(
            err.get_ref()
                .and_then(|inner| inner.downcast_ref::<MetricsError>())
                .is_some(),
            "the MetricsError must be retrievable, not stringified"
        );
    }

    // Minimal `Config` for exercising `dispatch_preproc` in isolation.
    fn test_config(action: Action) -> Config {
        Config {
            action,
            ordered_stdout: None,
            language: None,
            line_start: None,
            line_end: None,
            preproc: None,
            read_failures: Arc::new(AtomicUsize::new(0)),
            write_failures: Arc::new(AtomicUsize::new(0)),
            analysis_failures: Arc::new(AtomicUsize::new(0)),
            explicit_seeds: Arc::new(std::collections::HashSet::new()),
            explicit_unrecognized: None,
            output_produced: None,
            warning: false,
            skip_generated: true,
            report_skipped: false,
            exclude_tests: false,
            no_cyclomatic_try: false,
            mi_charges_docs: false,
            color: big_code_analysis::ColorMode::Never,
        }
    }

    // The two post-walk counters the pre-dispatch filters feed, owned
    // together with the `Config` that carries them. Named fields rather
    // than a pair of `Arc<AtomicUsize>` arguments: transposing them at a
    // call site would invert the very distinction these tests exist to
    // pin.
    struct Counters {
        dispatched: Arc<AtomicUsize>,
        failures: Arc<AtomicUsize>,
    }

    impl Counters {
        fn new() -> Self {
            Self {
                dispatched: Arc::new(AtomicUsize::new(0)),
                failures: Arc::new(AtomicUsize::new(0)),
            }
        }

        fn config(&self) -> Config {
            Config {
                action: Action::test_check(Arc::clone(&self.dispatched)),
                read_failures: Arc::clone(&self.failures),
                ..test_config(Action::Functions)
            }
        }

        fn dispatched(&self) -> usize {
            self.dispatched.load(Ordering::Relaxed)
        }

        fn failures(&self) -> usize {
            self.failures.load(Ordering::Relaxed)
        }
    }

    // Regression test for issue #1060: a file the runner cannot read
    // was never analysed, so it must not bump `files_dispatched` — that
    // counter is what turns "no input files matched" into a tool error
    // in `run_check`, and counting an unreadable file made `bca check`
    // exit 0 on a run that analysed nothing. A missing path stands in
    // for the reported permission-denied case: both surface as an
    // `Err` from `read_file_with_eol`, and this form also runs where
    // POSIX modes do not (Windows, and as root).
    #[test]
    fn unreadable_file_counts_as_read_failure_not_dispatched() {
        let dir = tempfile::tempdir().expect("tempdir");
        let counters = Counters::new();
        let cfg = counters.config();

        let err = validate_and_resolve_file(dir.path().join("missing.py"), &cfg)
            .expect_err("a nonexistent path must surface the read error");

        assert_eq!(err.kind(), std::io::ErrorKind::NotFound);
        assert_eq!(counters.dispatched(), 0);
        assert_eq!(counters.failures(), 1);
    }

    // The counterpart to the test above: a file that reads cleanly is
    // dispatched and leaves the failure tally untouched.
    #[test]
    fn readable_file_counts_as_dispatched() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("ok.py");
        std::fs::write(&path, "def f():\n    return 1\n").expect("write fixture");
        let counters = Counters::new();
        let cfg = counters.config();

        let (_, source, language) = validate_and_resolve_file(path, &cfg)
            .expect("readable file")
            .expect("a Python file must resolve a language");

        assert_eq!(language, LANG::Python);
        assert_eq!(source, b"def f():\n    return 1\n");
        assert_eq!(counters.dispatched(), 1);
        assert_eq!(counters.failures(), 0);
    }

    // The #1060 reorder moved the `files_dispatched` bump below the
    // read, which must not narrow it to files that produce metrics: an
    // empty file is skipped for analysis but still counts as "the user
    // pointed at something", the semantics `run_check`'s zero-files
    // guard is written against.
    #[test]
    fn empty_file_still_counts_as_dispatched() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("empty.py");
        std::fs::write(&path, "").expect("write fixture");
        let counters = Counters::new();
        let cfg = counters.config();

        let resolved = validate_and_resolve_file(path, &cfg).expect("readable file");

        assert!(resolved.is_none(), "an empty file is skipped for analysis");
        assert_eq!(counters.dispatched(), 1);
        assert_eq!(counters.failures(), 0);
    }

    // The walker never hands a directory to the reader, so this pins
    // the tally for the one way one could still arrive (a path replaced
    // between the walk and the read): it is a read failure, never a
    // dispatched "empty file". Before #1762 the reader declined a
    // directory whose `st_size` is three or less — every one on NTFS,
    // an empty one on btrfs — as `Empty`, and this counted it as
    // dispatched.
    #[test]
    fn directory_counts_as_read_failure_not_dispatched() {
        #[cfg(unix)]
        const DIRECTORY_READ_KIND: std::io::ErrorKind = std::io::ErrorKind::IsADirectory;
        #[cfg(windows)]
        const DIRECTORY_READ_KIND: std::io::ErrorKind = std::io::ErrorKind::PermissionDenied;

        let dir = tempfile::tempdir().expect("tempdir");
        let counters = Counters::new();
        let cfg = counters.config();

        let err = validate_and_resolve_file(dir.path().to_path_buf(), &cfg)
            .expect_err("a directory must surface the platform's read error");

        assert_eq!(err.kind(), DIRECTORY_READ_KIND);
        assert_eq!(counters.dispatched(), 0);
        assert_eq!(counters.failures(), 1);
    }

    // Regression test for issue #425: a poisoned `preproc_lock` must
    // degrade like the sibling worker dispatchers (warn + `Ok(())`)
    // rather than panic and cascade across the pool. Verified by
    // revert: replacing the `let-else` with `.expect("...")` makes
    // this test panic instead of returning `Ok`, so it pins the
    // changed line rather than an unrelated path.
    #[test]
    fn dispatch_preproc_degrades_on_poisoned_lock() {
        let lock = Arc::new(Mutex::new(PreprocResults::default()));

        // Poison the mutex: a thread that panics while holding the
        // guard leaves the lock in the poisoned state, exactly the
        // hazard a faulting preproc worker creates for its peers.
        let poisoner = lock.clone();
        let _ = std::thread::spawn(move || {
            let _guard = poisoner.lock().expect("fresh mutex is unpoisoned");
            panic!("intentional panic to poison the preproc lock");
        })
        .join();
        assert!(lock.is_poisoned(), "test setup failed to poison the lock");

        // C++ source so `guess_language` resolves to `LANG::Cpp` and the
        // dispatcher reaches the lock acquisition under test.
        let source = b"#define FOO 1\nint main() { return FOO; }\n".to_vec();
        let result = dispatch_preproc(source, PathBuf::from("poisoned.cpp"), false, &lock);

        assert!(
            result.is_ok(),
            "poisoned preproc lock should degrade to Ok(()), not panic"
        );
    }
}
