//! Combined membership and exit semantics without changing the metric-walk and VCS report types.

use super::runner::SourceReport;
use super::{HarnessError, require};
use crate::cli::{GATE_FAILURE, Mode, Scope};
use crate::scaling;
use std::fmt::Write;

/// Independent result collections from the two scaling methods.
pub struct CombinedReport {
    /// Results from the metric-walk and VCS-ranking probes.
    /// These are exponents, which keep their library contract.
    pub metrics_and_vcs: Option<scaling::Report>,
    /// Typed source statistics, or the abandoned source run.
    pub source: Option<SourceOutcome>,
}

/// A source run that produced a verdict.
pub enum SourceOutcome {
    /// The run completed and holds its typed statistics.
    Measured(SourceReport),
    /// A source cell went over its work budget, which ends the source run
    /// before it has a report: one performance failure in a gate, like an
    /// abandoned metric-walk probe.
    Abandoned(HarnessError),
}

/// What a scaling gate makes of a source run: its report, an abandoned run that
/// counts as one performance failure, or a harness error. A cell over its work
/// budget is a verdict only in a gate run, as for a metric-walk probe; anywhere else
/// it stays a harness error, like every other source failure. Only an
/// optimized build runs a gate ([`crate::cli::effective_mode`]).
///
/// # Errors
/// Returns the run's error unless it is a gate's abandoned cell.
pub fn source_outcome(
    result: Result<SourceReport, HarnessError>,
    mode: Mode,
) -> Result<SourceOutcome, HarnessError> {
    match result {
        Ok(report) => Ok(SourceOutcome::Measured(report)),
        Err(error) if mode == Mode::Gate && error.is_abandoned_cell() => {
            Ok(SourceOutcome::Abandoned(error))
        }
        Err(error) => Err(error),
    }
}

impl CombinedReport {
    /// Validate selected registry membership and count both kinds of failures.
    ///
    /// # Errors
    /// Rejects absent, extra, duplicated or reordered results in either selected set.
    pub fn validate(
        &self,
        scope: Scope,
        metrics_and_vcs_ids: &[&str],
        source_ids: &[&str],
    ) -> Result<(), HarnessError> {
        require(
            self.metrics_and_vcs.is_some() == scope.includes_metrics_and_vcs(),
            "metrics-and-vcs report scope mismatch",
        )?;
        require(
            self.source.is_some() == scope.includes_source(),
            "source report scope mismatch",
        )?;
        if let Some(report) = &self.metrics_and_vcs {
            require(
                metrics_and_vcs_ids
                    .iter()
                    .copied()
                    .collect::<std::collections::HashSet<_>>()
                    .len()
                    == metrics_and_vcs_ids.len(),
                "duplicate expected metrics-and-vcs ID",
            )?;
            require(
                !report.probes.is_empty()
                    && report
                        .probes
                        .iter()
                        .map(|p| p.name)
                        .eq(metrics_and_vcs_ids.iter().copied()),
                "metrics-and-vcs result membership mismatch",
            )?;
        }
        if let Some(SourceOutcome::Measured(report)) = &self.source {
            report.validate_data()?;
            require(
                !report.results.is_empty()
                    && report
                        .results
                        .iter()
                        .map(|p| p.id)
                        .eq(source_ids.iter().copied()),
                "source result membership mismatch",
            )?;
        }
        Ok(())
    }

    /// Total performance failures across separate report collections.
    #[must_use]
    pub fn failures(&self) -> usize {
        self.metrics_and_vcs
            .as_ref()
            .map_or(0, |r| r.failures().len())
            + match &self.source {
                Some(SourceOutcome::Measured(report)) => report.failures().len(),
                Some(SourceOutcome::Abandoned(_)) => 1,
                None => 0,
            }
    }

    /// [`GATE_FAILURE`] for a performance failure in gate mode, otherwise 0.
    /// Harness errors are represented by failed construction/validation and use
    /// [`crate::cli::HARNESS_ERROR`] upstream.
    #[must_use]
    pub fn exit_code(&self, mode: Mode) -> u8 {
        if mode == Mode::Gate && self.failures() > 0 {
            GATE_FAILURE
        } else {
            0
        }
    }

    /// Compact trailing diagnosis after both full tables. All failure rows are
    /// retained; tail-only excerpts can omit earlier rows and name the full log.
    #[must_use]
    pub fn final_summary(&self, mode: Mode) -> String {
        if mode != Mode::Gate {
            return format!("{mode:?}: no performance verdict\n");
        }
        let mut output = String::new();
        if let Some(report) = &self.metrics_and_vcs {
            for result in report.failures() {
                if let Some((size, elapsed)) = result.over_budget {
                    let _ = writeln!(
                        output,
                        "FAIL metrics-and-vcs {}: abandoned size {size}, duration {elapsed:?} > budget {:?}; {}",
                        result.name,
                        scaling::MAX_CELL_WALK,
                        result.rationale
                    );
                } else {
                    let _ = writeln!(
                        output,
                        "FAIL metrics-and-vcs {}: exponent {:.4} > bound {:.2}; {}",
                        result.name, result.exponent, result.max_exponent, result.rationale
                    );
                }
            }
        }
        match &self.source {
            Some(SourceOutcome::Measured(report)) => {
                for result in report.failures() {
                    let _ = writeln!(
                        output,
                        "FAIL source {}: {} > bound {:.2}; policy: {}",
                        result.id, result.statistic, result.bound, result.policy
                    );
                }
            }
            Some(SourceOutcome::Abandoned(error)) => {
                let cause = error.0.lines().next().unwrap_or_default();
                let _ = writeln!(output, "FAIL source run abandoned: {cause}");
            }
            None => {}
        }
        let count = self.failures();
        if count > 0 {
            let _ = writeln!(
                output,
                "Tail excerpts are truncated if fewer than {count} FAIL rows appear; full logs: metric-walk-benchmarks artifact, target/bench/scaling*.log."
            );
        }
        let _ = writeln!(output, "combined gate: {count} performance failures");
        output
    }
}

#[cfg(test)]
mod tests {
    use super::super::runner::calibration_tests::target_trace;
    use super::super::runner::{Batch, SourceCell, SourceResult, Statistic};
    use super::*;

    #[cfg(unix)]
    fn metrics_and_vcs_failure(name: &'static str) -> scaling::ProbeReport {
        scaling::ProbeReport {
            name,
            exponent: 2.0,
            max_exponent: 1.5,
            rationale: "walk growth",
            over_budget: None,
            cells: [256, 512, 1024]
                .into_iter()
                .zip([200, 800, 3200])
                .map(|(size, micros)| {
                    let elapsed = std::time::Duration::from_micros(micros);
                    scaling::Cell {
                        size,
                        bytes: size,
                        reading: 1,
                        iterations: 1,
                        min: elapsed,
                        median: elapsed,
                        max: elapsed,
                    }
                })
                .collect(),
        }
    }

    fn measured_mut(report: &mut CombinedReport) -> &mut SourceReport {
        let Some(SourceOutcome::Measured(source)) = &mut report.source else {
            panic!("expected a measured source report")
        };
        source
    }

    fn source_reports(failing: bool) -> SourceReport {
        let results = super::super::REGISTRY
            .iter()
            .enumerate()
            .map(|(at, probe)| {
                let times = if failing && matches!(at, 0 | 18 | 19) {
                    [200_000, 800_000, 3_200_000]
                } else {
                    [200_000; 3]
                };
                let cells: Vec<_> = [256, 512, 1024]
                    .into_iter()
                    .zip(times)
                    .map(|(size, ns)| {
                        let elapsed = std::time::Duration::from_nanos(ns);
                        SourceCell {
                            counts: super::super::SourceCounts::default(),
                            size,
                            bytes: size,
                            segments: 1,
                            iterations: 1,
                            calibration: target_trace(1),
                            budget: scaling::MAX_CELL_WALK,
                            batches: (0..3).map(|round| Batch { round, elapsed }).collect(),
                            batch_min: elapsed,
                            batch_median: elapsed,
                            batch_max: elapsed,
                            ns_per_operation: elapsed.as_secs_f64() * 1e9,
                        }
                    })
                    .collect();
                SourceResult {
                    id: probe.id,
                    bound: 1.5,
                    dimensions: probe.dimensions,
                    timing: probe.timing,
                    policy: probe.policy,
                    statistic: super::super::runner::statistic(probe.class, &cells).unwrap(),
                    cells,
                }
            })
            .collect();
        SourceReport {
            rounds: 3,
            mode: Mode::Gate,
            results,
        }
    }

    #[test]
    fn validation_rechecks_every_scheduled_batch_against_retained_budget() {
        use std::time::Duration;

        for mode in [Mode::Gate, Mode::ReportOnly] {
            let mut source = source_reports(false);
            source.mode = mode;
            source.validate_data().unwrap();
            let ids: Vec<_> = source.results.iter().map(|result| result.id).collect();
            let cell = &mut source.results[0].cells[0];
            assert_eq!(cell.iterations, 1);
            assert_eq!(cell.batch_median, Duration::from_micros(200));
            cell.budget = Duration::from_millis(2);
            cell.batches[0].elapsed = Duration::from_millis(2);
            cell.batch_max = Duration::from_millis(2);
            let mut report = CombinedReport {
                metrics_and_vcs: None,
                source: Some(SourceOutcome::Measured(source)),
            };
            report.validate(Scope::Source, &[], &ids).unwrap();

            let cell = &mut measured_mut(&mut report).results[0].cells[0];
            cell.batches[0].elapsed = Duration::from_nanos(2_000_001);
            cell.batch_max = Duration::from_nanos(2_000_001);
            assert_eq!(cell.batches[1].elapsed, Duration::from_micros(200));
            assert_eq!(cell.batches[2].elapsed, Duration::from_micros(200));
            assert_eq!(cell.batch_median, Duration::from_micros(200));
            let error = report.validate(Scope::Source, &[], &ids).unwrap_err();
            assert!(
                error
                    .0
                    .starts_with("AbandonedCell: documentation/cold/depth size 256, 1 iterations,"),
                "{error}"
            );
        }
    }

    #[test]
    fn validation_rejects_oversized_calibration_stages_and_samples() {
        use super::super::runner::{Calibration, CalibrationStage};
        use std::time::Duration;

        for length in [64, 4096] {
            let mut report = source_reports(false);
            let cell = &mut report.results[0].cells[0];
            let Calibration::Batches { stages, .. } = &mut cell.calibration else {
                panic!("expected calibration trace")
            };
            stages[0].samples = vec![Duration::from_millis(2); length];
            let error = report.validate_data().unwrap_err();
            assert!(
                error.0.contains("calibration stage requires 3 samples"),
                "{error}"
            );

            let mut report = source_reports(false);
            let cell = &mut report.results[0].cells[0];
            let Calibration::Batches { stages, .. } = &mut cell.calibration else {
                panic!("expected calibration trace")
            };
            *stages = vec![
                CalibrationStage {
                    iterations: 1,
                    samples: vec![]
                };
                length
            ];
            let error = report.validate_data().unwrap_err();
            assert!(
                error.0.contains("invalid calibration stage count"),
                "{error}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    #[allow(clippy::too_many_lines)] // One rendered log exercises mixed typed failures and the workflow's actual tail size.
    fn final_failure_tail_identifies_early_failures_and_each_statistic() {
        let source = source_reports(true);
        source.validate_data().unwrap();
        let metrics_and_vcs = scaling::Report {
            rounds: 3,
            probes: vec![
                metrics_and_vcs_failure("early-metrics-and-vcs"),
                scaling::ProbeReport {
                    name: "abandoned-metrics-and-vcs",
                    cells: vec![],
                    exponent: 0.0,
                    max_exponent: 1.5,
                    rationale: "walk budget",
                    over_budget: Some((256, std::time::Duration::from_secs(21))),
                },
            ],
        };
        let report = CombinedReport {
            metrics_and_vcs: Some(metrics_and_vcs),
            source: Some(SourceOutcome::Measured(source)),
        };
        let Some(SourceOutcome::Measured(source)) = &report.source else {
            panic!("expected a measured source report")
        };
        let full = format!(
            "{}{}{}",
            report.metrics_and_vcs.as_ref().unwrap(),
            source,
            report.final_summary(Mode::Gate)
        );
        let lines: Vec<_> = full.lines().collect();
        let excerpt = lines[lines
            .len()
            .saturating_sub(super::super::workflow_tests::issue_tail_lines())..]
            .join("\n");
        for needle in [
            "FAIL metrics-and-vcs early-metrics-and-vcs: exponent 2.0000 > bound 1.50; walk growth",
            "FAIL metrics-and-vcs abandoned-metrics-and-vcs: abandoned size 256, duration 21s > budget 20s",
            "documentation/cold/depth: exponent 2.0000",
            "documentation/prepared/owner: fixed-K ratio 16.0000",
            "documentation/prepared/late-map: log-map ratio 16.0000",
            "policy:",
            "combined gate: 5 performance failures",
        ] {
            assert!(excerpt.contains(needle), "missing {needle}: {excerpt}");
        }
        assert_eq!(
            full.lines()
                .filter(|line| line.starts_with("FAIL "))
                .count(),
            5
        );
        assert!(excerpt.contains("metric-walk-benchmarks artifact"));
        assert!(excerpt.ends_with("combined gate: 5 performance failures"));
    }

    #[test]
    fn final_summary_distinguishes_all_pass_and_non_gating_output() {
        let source = source_reports(false);
        source.validate_data().unwrap();
        let report = CombinedReport {
            metrics_and_vcs: None,
            source: Some(SourceOutcome::Measured(source)),
        };
        assert_eq!(
            report.final_summary(Mode::Gate),
            "combined gate: 0 performance failures\n"
        );
        for mode in [Mode::Smoke, Mode::ReportOnly] {
            let text = report.final_summary(mode);
            assert!(text.contains("no performance verdict"));
            assert!(!text.contains("combined gate"));
        }
    }

    #[cfg(unix)]
    #[test]
    fn failure_tail_reports_when_the_excerpt_omits_rows() {
        let limit = super::super::workflow_tests::issue_tail_lines();
        let count = limit + 3;
        let metrics_and_vcs = scaling::Report {
            rounds: 3,
            probes: crate::shapes::PROBES
                .iter()
                .take(count)
                .map(|probe| metrics_and_vcs_failure(probe.name))
                .collect(),
        };
        assert_eq!(
            metrics_and_vcs.probes.len(),
            count,
            "fixture needs more unique metrics-and-vcs IDs than the workflow tail"
        );
        let report = CombinedReport {
            metrics_and_vcs: Some(metrics_and_vcs),
            source: None,
        };
        let full = report.final_summary(Mode::Gate);
        assert_eq!(
            full.lines().filter(|l| l.starts_with("FAIL ")).count(),
            count
        );
        let lines: Vec<_> = full.lines().collect();
        let tail = lines[lines.len() - limit..].join("\n");
        assert!(tail.contains(&format!("truncated if fewer than {count} FAIL rows appear")));
        assert!(tail.contains("target/bench/scaling*.log"));
        assert!(tail.ends_with(&format!("combined gate: {count} performance failures")));
        assert!(tail.lines().filter(|l| l.starts_with("FAIL ")).count() < count);
    }

    /// expected: a source cell over its budget ends the source run with no
    /// report, yet in a gate it is one performance failure (exit 1) with a
    /// FAIL row beside the passing metric-walk and VCS verdict, not a harness error.
    #[test]
    fn abandoned_source_cell_is_a_gate_failure_beside_metrics_and_vcs() {
        use std::time::Duration;

        let metrics_and_vcs = scaling::Report {
            rounds: 3,
            probes: vec![scaling::ProbeReport {
                name: "metrics-and-vcs",
                cells: vec![],
                exponent: 1.0,
                max_exponent: 1.5,
                rationale: "",
                over_budget: None,
            }],
        };
        let abandoned = super::super::runner::check_budget(
            "probe",
            32,
            Duration::from_nanos(1),
            1,
            Duration::ZERO,
        )
        .unwrap_err();
        let abandoned = HarnessError(format!(
            "source probe size 32: {abandoned}\nretained source batches:"
        ));
        assert!(abandoned.is_abandoned_cell());
        assert!(!HarnessError("CalibrationUnresolved: probe".into()).is_abandoned_cell());
        let report = CombinedReport {
            metrics_and_vcs: Some(metrics_and_vcs),
            source: Some(SourceOutcome::Abandoned(abandoned)),
        };
        report
            .validate(Scope::All, &["metrics-and-vcs"], &["probe"])
            .unwrap();
        assert!(
            report
                .validate(Scope::MetricsAndVcs, &["metrics-and-vcs"], &[])
                .is_err()
        );
        assert_eq!(report.failures(), 1);
        assert_eq!(report.exit_code(Mode::Gate), GATE_FAILURE);
        let summary = report.final_summary(Mode::Gate);
        assert!(summary.contains(
            "FAIL source run abandoned: source probe size 32: AbandonedCell: probe size 32"
        ));
        assert!(summary.ends_with("combined gate: 1 performance failures\n"));
    }

    /// expected: only an optimized gate turns an abandoned cell into a
    /// verdict; smoke, report-only and debug runs, and any other source error,
    /// stay harness errors (exit 2).
    #[test]
    fn only_an_optimized_gate_counts_an_abandoned_cell() {
        use crate::cli::effective_mode;
        use std::time::Duration;

        let abandoned = || {
            super::super::runner::check_budget(
                "probe",
                32,
                Duration::from_nanos(1),
                1,
                Duration::ZERO,
            )
            .unwrap_err()
        };
        assert!(matches!(
            source_outcome(Err(abandoned()), effective_mode(Mode::Gate, true)),
            Ok(SourceOutcome::Abandoned(error)) if error.is_abandoned_cell()
        ));
        for (mode, optimized) in [
            (Mode::Gate, false),
            (Mode::ReportOnly, true),
            (Mode::Smoke, true),
        ] {
            assert!(
                matches!(source_outcome(Err(abandoned()), effective_mode(mode, optimized)), Err(error) if error.is_abandoned_cell()),
                "{mode:?} optimized={optimized}"
            );
        }
        let unresolved = HarnessError("CalibrationUnresolved: probe".into());
        assert!(matches!(
            source_outcome(Err(unresolved), Mode::Gate),
            Err(error) if !error.is_abandoned_cell()
        ));
    }

    #[test]
    #[allow(clippy::too_many_lines)] // One fixture report, with each validation guard named by its message.
    fn combined_membership_and_source_failure_cannot_hide_behind_metrics_and_vcs_pass() {
        let metrics_and_vcs = scaling::Report {
            rounds: 3,
            probes: vec![scaling::ProbeReport {
                name: "metrics-and-vcs",
                cells: vec![],
                exponent: 1.0,
                max_exponent: 1.5,
                rationale: "",
                over_budget: None,
            }],
        };
        let source = SourceReport {
            rounds: 3,
            mode: Mode::Gate,
            results: vec![SourceResult {
                id: "source",
                cells: [256, 512, 1024]
                    .into_iter()
                    .zip([200_000, 200_000, 400_000])
                    .map(|(size, ns)| {
                        let elapsed = std::time::Duration::from_nanos(ns);
                        SourceCell {
                            counts: super::super::SourceCounts::default(),
                            size,
                            bytes: size,
                            segments: 1,
                            iterations: 1,
                            calibration: target_trace(1),
                            budget: scaling::MAX_CELL_WALK,
                            batches: (0..3).map(|round| Batch { round, elapsed }).collect(),
                            batch_min: elapsed,
                            batch_median: elapsed,
                            batch_max: elapsed,
                            ns_per_operation: elapsed.as_secs_f64() * 1e9,
                        }
                    })
                    .collect(),
                statistic: Statistic {
                    class: super::super::StatisticClass::FixedOutputRatio,
                    value: 2.0,
                },
                bound: 1.5,
                dimensions: "",
                timing: "",
                policy: "",
            }],
        };
        let mut report = CombinedReport {
            metrics_and_vcs: Some(metrics_and_vcs),
            source: Some(SourceOutcome::Measured(source)),
        };
        assert!(
            report
                .validate(Scope::All, &["metrics-and-vcs"], &["source"])
                .is_ok()
        );
        assert_eq!(report.failures(), 1);
        assert_eq!(report.exit_code(Mode::Gate), 1);
        assert_eq!(report.exit_code(Mode::ReportOnly), 0);
        assert_eq!(report.exit_code(Mode::Smoke), 0);
        report.metrics_and_vcs.as_mut().unwrap().probes[0].over_budget =
            Some((256, std::time::Duration::from_secs(21)));
        assert_eq!(report.failures(), 2);
        assert_eq!(report.exit_code(Mode::Gate), 1);
        // Each guard is named by its message: an `is_err()` alone is satisfied by
        // whichever guard happens to fire first.
        let rejected =
            |report: &CombinedReport, scope, metrics_and_vcs: &[&str], source: &[&str]| {
                report
                    .validate(scope, metrics_and_vcs, source)
                    .unwrap_err()
                    .0
            };
        for (scope, metrics_and_vcs, source, message) in [
            (
                Scope::All,
                &["metrics-and-vcs"][..],
                &["different"][..],
                "source result membership mismatch",
            ),
            (
                Scope::All,
                &["other"],
                &["source"],
                "metrics-and-vcs result membership mismatch",
            ),
            (
                Scope::All,
                &["metrics-and-vcs", "metrics-and-vcs"],
                &["source"],
                "duplicate expected metrics-and-vcs ID",
            ),
            (
                Scope::MetricsAndVcs,
                &["metrics-and-vcs"],
                &[],
                "source report scope mismatch",
            ),
            (
                Scope::Source,
                &[],
                &["source"],
                "metrics-and-vcs report scope mismatch",
            ),
        ] {
            assert_eq!(
                rejected(&report, scope, metrics_and_vcs, source),
                message,
                "{scope:?}"
            );
        }
        measured_mut(&mut report).results[0].cells.clear();
        assert_eq!(
            rejected(&report, Scope::All, &["metrics-and-vcs"], &["source"]),
            "invalid source result"
        );
        let missing = CombinedReport {
            metrics_and_vcs: None,
            source: None,
        };
        assert_eq!(
            rejected(&missing, Scope::All, &[], &[]),
            "metrics-and-vcs report scope mismatch"
        );
        assert_eq!(
            rejected(&missing, Scope::Source, &[], &[]),
            "source report scope mismatch"
        );
    }
}
