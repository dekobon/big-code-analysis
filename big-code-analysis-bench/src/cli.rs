//! Argument handling for the `scaling` bench target.
//!
//! Lives in the library, not in `benches/scaling.rs`, because a
//! `harness = false` bench target runs `main` instead of libtest: a
//! `#[cfg(test)] mod tests` in that file compiles and is never
//! executed. The parsing below decides whether the process gates or
//! not, which is worth more than a test that silently does nothing.

use crate::scaling::{DEFAULT_ROUNDS, MAX_ROUNDS};

/// Exit code for "a probe left its complexity class".
///
/// Distinct from [`HARNESS_ERROR`] because
/// `.github/workflows/benchmark.yml` reacts to the two differently: a
/// regression is re-measured and then filed as an issue, while a
/// harness that could not run is an infrastructure failure and must
/// not open one.
pub const GATE_FAILURE: u8 = 1;

/// Exit code for "the harness could not produce a measurement": bad
/// arguments, a language not compiled into this build, or a workload
/// whose setup or validation failed.
pub const HARNESS_ERROR: u8 = 2;

/// Usage text for `benches/scaling.rs`.
pub const USAGE: &str = "\
usage: cargo bench -p big-code-analysis-bench --bench scaling -- [options]

  --rounds N   measurement rounds per cell (default 7, odd in 1..=1023)
  --no-gate    full-size report, no performance verdict; harness failures still fail
  --smoke      small sizes, no verdict (the `cargo test` path)
  --scope S    all (default), metrics-and-vcs, or source
  --help       this message
";

/// What a run is for.
#[derive(PartialEq, Eq, Clone, Copy, Debug)]
pub enum Mode {
    /// Measure at the probes' declared sizes and fail on a probe that
    /// left its complexity class.
    Gate,
    /// Full-size measurements without a performance verdict; harness errors still fail.
    ReportOnly,
    /// Small sizes, no verdict: enough to prove the harness still
    /// runs, not enough to mean anything.
    Smoke,
}

/// The mode a run actually uses: an unoptimised build always smokes,
/// because its timings would mean nothing whatever was requested.
#[must_use]
pub fn effective_mode(requested: Mode, optimized: bool) -> Mode {
    if optimized { requested } else { Mode::Smoke }
}

/// A parsed invocation.
#[derive(PartialEq, Eq, Clone, Copy, Debug)]
pub struct Args {
    /// Measurement rounds per cell.
    pub rounds: usize,
    /// What the run is for.
    pub mode: Mode,
    /// Explicit registry selection; no positional filter is silently ignored.
    pub scope: Scope,
}

/// Selects metric-walk/VCS probes, source-documentation probes, or both.
#[derive(PartialEq, Eq, Clone, Copy, Debug)]
pub enum Scope {
    /// Run both benchmark sets.
    All,
    /// Run metric-walk and VCS-ranking probes.
    MetricsAndVcs,
    /// Run source-documentation probes.
    Source,
}

impl Scope {
    /// Whether the metric-walk and VCS ladders run.
    #[must_use]
    pub fn includes_metrics_and_vcs(self) -> bool {
        matches!(self, Self::All | Self::MetricsAndVcs)
    }

    /// Whether the source-documentation ladders run.
    #[must_use]
    pub fn includes_source(self) -> bool {
        matches!(self, Self::All | Self::Source)
    }
}

/// What the caller should do with a parsed command line.
#[derive(PartialEq, Eq, Clone, Copy, Debug)]
pub enum Action {
    /// Measure.
    Run(Args),
    /// Print [`USAGE`] and stop.
    Help,
}

/// Parses the `scaling` bench target's arguments.
///
/// `cargo bench` passes `--bench` to every `harness = false` bench
/// target; `cargo test --benches` runs the same binary with **no**
/// arguments at all. That absence is the only signal distinguishing
/// the two, so it selects [`Mode::Smoke`] by default: measuring every
/// probe at production sizes in an unoptimised build would add tens
/// of seconds to `cargo test` and produce numbers nobody should read.
///
/// An explicit `--no-gate` / `--smoke` wins over `--bench` regardless
/// of order, because cargo appends `--bench` itself and the caller
/// does not control where it lands.
///
/// Positional filters are rejected: ignoring one would measure the wrong set.
///
/// # Errors
///
/// Returns a message suitable for printing above [`USAGE`] when an
/// option is unknown, or when `--rounds` is missing its value or given
/// something outside the odd integers in 1..=1023.
pub fn parse_args(argv: impl IntoIterator<Item = String>) -> Result<Action, String> {
    let mut rounds = DEFAULT_ROUNDS;
    let mut cargo_bench = false;
    let mut requested: Option<Mode> = None;
    let mut scope = Scope::All;
    let mut argv = argv.into_iter();

    while let Some(arg) = argv.next() {
        match arg.as_str() {
            "--bench" => cargo_bench = true,
            // `--test` is accepted as an alias because that is what a
            // libtest-harnessed bench target would receive. This one
            // gets nothing, but the alias costs nothing either.
            "--smoke" | "--test" => requested = Some(Mode::Smoke),
            "--no-gate" => requested = Some(Mode::ReportOnly),
            "--scope" => {
                scope = match argv.next().as_deref() {
                    Some("all") => Scope::All,
                    Some("metrics-and-vcs") => Scope::MetricsAndVcs,
                    Some("source") => Scope::Source,
                    Some(other) => {
                        return Err(format!(
                            "--scope requires all, metrics-and-vcs, or source; got {other}"
                        ));
                    }
                    None => return Err("--scope needs a value".to_owned()),
                };
            }
            "--rounds" => {
                let value = argv.next().ok_or("--rounds needs a value")?;
                rounds = value
                    .parse()
                    .map_err(|_| format!("--rounds: not a positive integer: {value}"))?;
                if rounds == 0 || rounds > MAX_ROUNDS {
                    return Err(format!("--rounds must be in 1..={MAX_ROUNDS}"));
                }
                // Same invariant the `DEFAULT_ROUNDS` const assert
                // holds: an even count makes every median the average
                // of its two middle samples, so one contended round
                // moves the fit — which is the sensitivity the median
                // is there to remove.
                if rounds.is_multiple_of(2) {
                    return Err(format!(
                        "--rounds must be odd so each median is an observed \
                         sample, not an average of two: {rounds}"
                    ));
                }
            }
            "--help" | "-h" => return Ok(Action::Help),
            other if other.starts_with('-') => {
                return Err(format!("unknown option: {other}"));
            }
            _ => return Err(format!("unsupported positional filter: {arg}; use --scope")),
        }
    }

    let default = if cargo_bench { Mode::Gate } else { Mode::Smoke };
    Ok(Action::Run(Args {
        rounds,
        mode: requested.unwrap_or(default),
        scope,
    }))
}

#[cfg(test)]
mod tests {
    use super::{Action, Args, Mode, Scope, parse_args};

    fn parse(args: &[&str]) -> Args {
        match parse_args(args.iter().map(|a| (*a).to_owned())) {
            Ok(Action::Run(args)) => args,
            other => panic!("expected a run, got {other:?}"),
        }
    }

    /// No arguments means `cargo test` ran the binary, not `cargo
    /// bench`. Gating there would fail the ordinary test suite on a
    /// measurement taken in an unoptimised build.
    #[test]
    fn bare_invocation_smokes() {
        assert_eq!(parse(&[]).mode, Mode::Smoke);
    }

    /// `--bench` is what `cargo bench` adds, and it is the only signal
    /// that a real measurement was asked for.
    #[test]
    fn cargo_bench_gates() {
        assert_eq!(parse(&["--bench"]).mode, Mode::Gate);
    }

    /// Cargo appends `--bench` itself, so an explicit mode has to win
    /// from either side of it.
    #[test]
    fn explicit_mode_wins_regardless_of_order() {
        assert_eq!(parse(&["--no-gate", "--bench"]).mode, Mode::ReportOnly);
        assert_eq!(parse(&["--bench", "--no-gate"]).mode, Mode::ReportOnly);
        assert_eq!(parse(&["--smoke", "--bench"]).mode, Mode::Smoke);
    }

    #[test]
    fn scope_is_explicit_and_unknown_filters_fail_closed() {
        assert_eq!(parse(&[]).scope, Scope::All);
        assert_eq!(parse(&["--scope", "source"]).scope, Scope::Source);
        assert_eq!(
            parse(&["--scope", "metrics-and-vcs"]).scope,
            Scope::MetricsAndVcs
        );
        for argv in [
            vec!["cognitive"],
            vec!["--scope"],
            vec!["--scope", "soruce"],
            vec!["--scope", "legacy"],
        ] {
            assert!(parse_args(argv.into_iter().map(str::to_owned)).is_err());
        }
        for (argv, message) in [
            (vec!["--scope"], "--scope needs a value"),
            (
                vec!["--scope", "soruce"],
                "--scope requires all, metrics-and-vcs, or source; got soruce",
            ),
            (
                vec!["--scope", "legacy"],
                "--scope requires all, metrics-and-vcs, or source; got legacy",
            ),
        ] {
            assert_eq!(
                parse_args(argv.into_iter().map(str::to_owned)),
                Err(message.to_owned())
            );
        }
    }

    #[test]
    fn only_an_optimized_build_keeps_the_requested_mode() {
        use super::effective_mode;
        for mode in [Mode::Gate, Mode::ReportOnly, Mode::Smoke] {
            assert_eq!(effective_mode(mode, true), mode);
            assert_eq!(effective_mode(mode, false), Mode::Smoke);
        }
    }

    #[test]
    fn scope_selects_each_registry_set() {
        for (scope, metrics_and_vcs, source) in [
            (Scope::All, true, true),
            (Scope::MetricsAndVcs, true, false),
            (Scope::Source, false, true),
        ] {
            assert_eq!(
                scope.includes_metrics_and_vcs(),
                metrics_and_vcs,
                "{scope:?}"
            );
            assert_eq!(scope.includes_source(), source, "{scope:?}");
        }
    }

    /// The help text spells the bound by hand; the parser reads the constant.
    #[test]
    fn rounds_bound_is_the_documented_one() {
        use super::{MAX_ROUNDS, USAGE};
        assert!(USAGE.contains(&format!("1..={MAX_ROUNDS}")), "{USAGE}");
        assert_eq!(
            parse(&["--rounds", &MAX_ROUNDS.to_string()]).rounds,
            MAX_ROUNDS
        );
        let over = (MAX_ROUNDS + 2).to_string();
        assert!(parse_args(["--rounds", over.as_str()].map(str::to_owned)).is_err());
    }

    #[test]
    fn help_short_circuits() {
        for flag in ["--help", "-h"] {
            let parsed = parse_args([flag.to_owned()]);
            assert_eq!(parsed, Ok(Action::Help), "{flag} must request usage");
        }
    }

    #[test]
    fn rounds_is_parsed_and_validated() {
        assert_eq!(parse(&["--bench", "--rounds", "11"]).rounds, 11);
        for bad in [
            vec!["--rounds"],
            vec!["--rounds", "0"],
            // Even counts make every median an average of two samples,
            // which `USAGE` forbids and `DEFAULT_ROUNDS` asserts.
            vec!["--rounds", "10"],
            vec!["--rounds", "many"],
            vec!["--rounds", "1025"],
            vec!["--unknown"],
        ] {
            assert!(
                parse_args(bad.iter().map(|a| (*a).to_owned())).is_err(),
                "expected {bad:?} to be rejected",
            );
        }
    }
}
