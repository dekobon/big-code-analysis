//! Combined legacy and source class gate. Arguments and reductions are library-tested.

use std::process::ExitCode;

use big_code_analysis_bench::cli::{Action, HARNESS_ERROR, Mode, Scope, USAGE, parse_args};
use big_code_analysis_bench::documentation::{REGISTRY, combined::CombinedReport, runner};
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
    let optimized = !cfg!(debug_assertions);
    let mode = if optimized { args.mode } else { Mode::Smoke };
    eprintln!(
        "scope {:?}, mode {:?}; legacy {} workloads, source {} workloads",
        args.scope,
        mode,
        if args.scope == Scope::Source {
            0
        } else {
            PROBES.len() + VCS_PROBES.len()
        },
        if args.scope == Scope::Legacy {
            0
        } else {
            REGISTRY.len()
        }
    );
    let legacy = if args.scope == Scope::Source {
        None
    } else {
        let probes = if mode == Mode::Smoke {
            scaling::smoke_probes(PROBES)
        } else {
            PROBES.to_vec()
        };
        let ranking = if mode == Mode::Smoke {
            vcs::smoke_probes(VCS_PROBES)
        } else {
            VCS_PROBES.to_vec()
        };
        match scaling::run(&probes, args.rounds) {
            Ok(mut report) => {
                report.probes.extend(vcs::run(&ranking, args.rounds).probes);
                print!("{report}");
                Some(report)
            }
            Err(error) => return harness_error(&error.to_string(), None, mode),
        }
    };
    let (source, abandoned) = if args.scope == Scope::Legacy {
        (None, None)
    } else {
        match runner::run(REGISTRY, args.rounds, mode) {
            Ok(report) => {
                print!("{report}");
                (Some(report), None)
            }
            // Over budget is the regression a gate exists to catch, as it is for
            // a legacy walk; only a verdict-bearing run may count it as one.
            Err(error) if mode == Mode::Gate && optimized && error.is_abandoned_cell() => {
                eprintln!("{error}");
                (None, Some(error))
            }
            Err(error) => return harness_error(&error.to_string(), legacy, mode),
        }
    };
    let report = CombinedReport {
        legacy,
        source,
        abandoned,
    };
    let legacy_ids: Vec<_> = PROBES
        .iter()
        .map(|p| p.name)
        .chain(VCS_PROBES.iter().map(|p| p.name))
        .collect();
    let source_ids: Vec<_> = REGISTRY.iter().map(|p| p.id).collect();
    if let Err(error) = report.validate(args.scope, &legacy_ids, &source_ids) {
        return harness_error(&error.to_string(), report.legacy, mode);
    }
    print!("{}", report.final_summary(mode));
    ExitCode::from(report.exit_code(mode, optimized))
}

/// Exit for a harness that could not run, first printing any legacy verdict
/// already measured so a source failure cannot hide it.
fn harness_error(error: &str, legacy: Option<scaling::Report>, mode: Mode) -> ExitCode {
    if legacy.is_some() {
        let measured = CombinedReport {
            legacy,
            source: None,
            abandoned: None,
        };
        print!("{}", measured.final_summary(mode));
    }
    eprintln!("scaling harness could not run: {error}");
    ExitCode::from(HARNESS_ERROR)
}
