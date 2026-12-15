//! Combined metric-walk, VCS and source class gate. Arguments and reductions are library-tested.

use std::process::ExitCode;

use big_code_analysis_bench::cli::{
    Action, HARNESS_ERROR, Mode, USAGE, effective_mode, parse_args,
};
use big_code_analysis_bench::documentation::{
    REGISTRY,
    combined::{CombinedReport, SourceOutcome, source_outcome},
    runner,
};
use big_code_analysis_bench::{
    scaling,
    shapes::PROBES,
    vcs::{self, VCS_PROBES},
};

fn main() -> ExitCode {
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(Action::Run(args)) => args,
        Ok(Action::Help) => {
            print!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(error) => {
            eprintln!("{error}\n{USAGE}");
            return ExitCode::from(HARNESS_ERROR);
        }
    };
    let mode = effective_mode(args.mode, !cfg!(debug_assertions));
    eprintln!(
        "scope {:?}, mode {:?}; metrics-and-vcs {} workloads, source {} workloads",
        args.scope,
        mode,
        if args.scope.includes_metrics_and_vcs() {
            PROBES.len() + VCS_PROBES.len()
        } else {
            0
        },
        if args.scope.includes_source() {
            REGISTRY.len()
        } else {
            0
        }
    );
    let metrics_and_vcs = if args.scope.includes_metrics_and_vcs() {
        let (probes, ranking) = if mode == Mode::Smoke {
            (scaling::smoke_probes(PROBES), vcs::smoke_probes(VCS_PROBES))
        } else {
            (PROBES.to_vec(), VCS_PROBES.to_vec())
        };
        match scaling::run(&probes, args.rounds) {
            Ok(mut report) => {
                report.probes.extend(vcs::run(&ranking, args.rounds).probes);
                print!("{report}");
                Some(report)
            }
            Err(error) => return harness_error(&error.to_string(), None, mode),
        }
    } else {
        None
    };
    let source = if args.scope.includes_source() {
        match source_outcome(runner::run(REGISTRY, args.rounds, mode), mode) {
            Ok(outcome) => {
                match &outcome {
                    SourceOutcome::Measured(report) => print!("{report}"),
                    SourceOutcome::Abandoned(abandoned) => eprintln!("{abandoned}"),
                }
                Some(outcome)
            }
            Err(error) => return harness_error(&error.to_string(), metrics_and_vcs, mode),
        }
    } else {
        None
    };
    let report = CombinedReport {
        metrics_and_vcs,
        source,
    };
    let metrics_and_vcs_ids: Vec<_> = PROBES
        .iter()
        .map(|p| p.name)
        .chain(VCS_PROBES.iter().map(|p| p.name))
        .collect();
    let source_ids: Vec<_> = REGISTRY.iter().map(|p| p.id).collect();
    if let Err(error) = report.validate(args.scope, &metrics_and_vcs_ids, &source_ids) {
        return harness_error(&error.to_string(), report.metrics_and_vcs, mode);
    }
    print!("{}", report.final_summary(mode));
    ExitCode::from(report.exit_code(mode))
}

/// Exit for a harness that could not run, first printing any metric-walk and VCS verdict
/// already measured so a source failure cannot hide it.
fn harness_error(error: &str, metrics_and_vcs: Option<scaling::Report>, mode: Mode) -> ExitCode {
    if metrics_and_vcs.is_some() {
        let measured = CombinedReport {
            metrics_and_vcs,
            source: None,
        };
        print!("{}", measured.final_summary(mode));
    }
    eprintln!("scaling harness could not run: {error}");
    ExitCode::from(HARNESS_ERROR)
}
