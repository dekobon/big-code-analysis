//! Interleaved measurement of the scaling probes, and the
//! complexity-class fit derived from it.
//!
//! # What is asserted, and why it is not a duration
//!
//! The useful property is "doubling the input roughly doubles the
//! cost", not "this finishes within N milliseconds". What "doubling"
//! means is the probe's own [`crate::shapes::Axis`] — nesting depth,
//! or one parent's child count. An absolute
//! budget is calibrated to one machine; the same assertion produced
//! four false failures during the #1052 / #1062 work — on
//! `windows-latest`, under `cargo llvm-cov`, and twice on a local host
//! running the rest of the validation gate alongside it.
//!
//! A ratio between two sizes is host-independent, but it is not
//! load-independent: the two measurements are sequential, so a load
//! spike between them skews the ratio by itself. Two things fix that
//! here.
//!
//! - **Interleaving.** Every (probe, size) cell is measured once per
//!   round, and the visit order is rotated each round. Contention that
//!   arrives mid-run lands on all cells rather than on whichever one
//!   happened to be running, so it inflates the readings without
//!   tilting the ratio between them.
//! - **Three points, not two.** Each probe is measured at `n`, `2n`
//!   and `4n`, and the reported figure is the slope of `ln(time)`
//!   against `ln(size)` — an exponent, near 1.0 for a linear walk and
//!   near 2.0 for a quadratic one. A single pair of timings cannot
//!   distinguish "twice as slow because quadratic" from "twice as slow
//!   because busy".
//!
//! Parsing is excluded: each cell parses once up front and the timed
//! region is the probe's [`Workload`] walk alone. This harness is about
//! the walks the crate runs over an already-parsed tree, and
//! `tree_sitter`'s own depth behaviour would otherwise be folded into
//! the exponent.
#![allow(
    // Every cast here is a measurement (`Duration` -> f64 nanoseconds,
    // byte counts -> f64) feeding a ratio or a logarithm. Precision
    // loss at f64 is irrelevant at these magnitudes and truncation is
    // impossible: the inputs are non-negative and bounded by the
    // measurement itself.
    clippy::cast_precision_loss
)]

use std::fmt;
use std::hint::black_box;
use std::time::{Duration, Instant};

use big_code_analysis::{Ast, MetricsError, MetricsOptions, Source};

use crate::shapes::{Probe, Workload};

/// Measurement rounds performed when the caller does not choose.
///
/// Odd, so the median is an observed sample rather than an average of
/// two. Seven is enough for the median to shed a couple of contended
/// rounds while keeping a full run of [`crate::shapes::PROBES`] inside
/// a handful of seconds.
pub const DEFAULT_ROUNDS: usize = 7;

// An even default would make every median the average of two samples,
// quietly reintroducing the sensitivity to a single slow round that
// the median is there to remove.
const _: () = assert!(DEFAULT_ROUNDS % 2 == 1);

/// The most measurement rounds a run accepts. Both the command line and
/// the source runner reject more, so a mistyped count cannot schedule an
/// effectively unbounded run.
pub const MAX_ROUNDS: usize = 1_023;

const _: () = assert!(MAX_ROUNDS % 2 == 1 && DEFAULT_ROUNDS <= MAX_ROUNDS);

/// Rounds discarded before measurement starts.
///
/// The first pass over a cell pays for cold instruction cache, lazy
/// page faults on the freshly parsed tree, and CPU frequency ramp. Two
/// throwaway rounds are cheap next to the cost of having them land in
/// the median.
pub const WARMUP_ROUNDS: usize = 2;

/// Floor applied to a measured duration before it is logged.
///
/// A cell that reads as zero nanoseconds would produce `ln(0)` and
/// poison the fit. One nanosecond is below the resolution of any
/// platform clock this runs on, so the floor can only ever replace a
/// reading that was already meaningless.
const MIN_MEASURABLE_NS: f64 = 1.0;

/// Duration a single timed sample aims for.
///
/// The cheapest cells run in a few hundred microseconds, where clock
/// resolution and scheduler granularity are a visible fraction of the
/// reading — the shallowest `tokens/nested-paren` cell swung 0.21 to
/// 0.49 ms across rounds before this existed. Repeating the walk
/// inside one timed region until it reaches a millisecond amortises
/// that away without changing what is being measured.
const TARGET_SAMPLE: Duration = Duration::from_millis(1);

/// Ceiling on inner repetitions per sample.
///
/// Guards the total runtime: without it, a cell that got dramatically
/// faster would silently multiply its repetition count instead of
/// simply finishing sooner.
const MAX_ITERATIONS: u32 = 64;

/// Wall clock one walk may take before the harness stops enlarging a
/// probe's input.
///
/// The failure mode this exists for is the one the retired unit-test
/// budgets were guarding against: a reintroduced quadratic walk does
/// not fail, it *hangs*. The pre-#1052 `tokens` implementation took
/// over two minutes at depth 2000, so measuring the same probe at
/// 1000, 2000 and 4000 for nine rounds each would have run for hours
/// and tripped a CI timeout instead of reporting a regression.
///
/// Cells are built in increasing size order, so a probe that blows
/// past this at one size is abandoned before the larger ones are
/// attempted, and reported as over budget — which counts as a failure,
/// since a walk this slow is the regression. An abandoned probe
/// contributes *no* cells to the measurement schedule, not merely no
/// deeper ones: the verdict no longer depends on its exponent, so
/// measuring the shallower cells would multiply an input already known
/// to be pathological by `rounds + WARMUP_ROUNDS` for nothing.
///
/// Twenty seconds is chosen against the magnitudes on record rather
/// than as a round number: the pre-#1052 `tokens` walk cost ~19 s at
/// depth 1000 and over two minutes at 2000, so this abandons that
/// regression at its second cell. It does not bound the *first* walk
/// of a probe, which is unavoidable — the harness cannot know a walk
/// is slow until it finishes one.
pub const MAX_CELL_WALK: Duration = Duration::from_secs(20);

/// One (probe, size) cell, reduced across rounds.
#[derive(Debug, Clone)]
pub struct Cell {
    /// Value of the probe's swept parameter for this cell.
    pub size: usize,
    /// Size of the generated input. Reported so a reader can confirm
    /// the input grew linearly and check cost per byte directly.
    pub bytes: usize,
    /// Headline metric value the walk produced at this size.
    pub reading: u64,
    /// Walks performed inside one timed sample. Reported so a reader
    /// can tell an amortised measurement from a directly observed one.
    pub iterations: u32,
    /// Fastest round.
    pub min: Duration,
    /// Median round — the figure the fit uses.
    pub median: Duration,
    /// Slowest round. A wide min-max spread is the signal that the
    /// host was too busy for the run to mean anything.
    pub max: Duration,
}

/// Every cell for one probe, plus the exponent fitted across them.
#[derive(Debug, Clone)]
pub struct ProbeReport {
    /// The probe's stable identifier.
    pub name: &'static str,
    /// Cells in increasing size order.
    pub cells: Vec<Cell>,
    /// Fitted slope of `ln(median time)` against `ln(size)`, where
    /// "size" is the probe's swept parameter.
    pub exponent: f64,
    /// Bound the probe declared for that slope.
    pub max_exponent: f64,
    /// The probe's rationale, echoed into the report so a failure is
    /// self-explanatory without opening the source.
    pub rationale: &'static str,
    /// Set when a single walk exceeded [`MAX_CELL_WALK`], carrying the
    /// size it happened at and how long it took. An abandoned probe
    /// contributes no cells at all, so [`ProbeReport::cells`] is empty
    /// and [`ProbeReport::exponent`] is `0.0` — flattering, and not the
    /// verdict. This is.
    pub over_budget: Option<(usize, Duration)>,
}

impl ProbeReport {
    /// Whether the probe stayed within both its complexity bound and
    /// the per-walk time budget.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.over_budget.is_none() && self.exponent <= self.max_exponent
    }
}

/// A full run of the scaling probes.
#[derive(Debug, Clone)]
pub struct Report {
    /// Measurement rounds actually performed.
    pub rounds: usize,
    /// One entry per probe, in declaration order.
    pub probes: Vec<ProbeReport>,
}

impl Report {
    /// Probes that did not [`ProbeReport::passed`]: a fitted exponent
    /// over the declared bound, or a walk abandoned for exceeding
    /// [`MAX_CELL_WALK`] — the latter can carry a flattering exponent,
    /// so callers must report both reasons rather than only the bound.
    #[must_use]
    pub fn failures(&self) -> Vec<&ProbeReport> {
        self.probes.iter().filter(|p| !p.passed()).collect()
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "scaling probes ({} rounds)", self.rounds)?;
        for probe in &self.probes {
            writeln!(f)?;
            // An abandoned probe has no exponent worth printing: it is
            // fitted over the cells that finished, which for an
            // abandoned probe is none, so the header would read
            // `exponent 0.00 (bound 1.50) OVER BOUND` — a passing
            // number next to a failing verdict, for the worst
            // regression this gate can see.
            if let Some((size, elapsed)) = probe.over_budget {
                writeln!(
                    f,
                    "{name}  ABANDONED  one walk at size {size} took {elapsed:?}, \
                     over the {MAX_CELL_WALK:?} budget",
                    name = probe.name,
                )?;
                writeln!(f, "  {}", probe.rationale)?;
                continue;
            }
            writeln!(
                f,
                "{name}  exponent {exp:.2} (bound {bound:.2})  {verdict}",
                name = probe.name,
                exp = probe.exponent,
                bound = probe.max_exponent,
                verdict = if probe.passed() { "ok" } else { "OVER BOUND" },
            )?;
            writeln!(
                f,
                "  {:>7}  {:>9}  {:>10}  {:>10}  {:>10}  {:>9}  {:>5}  {:>12}",
                "size", "bytes", "median ms", "min ms", "max ms", "ns/byte", "iter", "reading",
            )?;
            for cell in &probe.cells {
                writeln!(
                    f,
                    "  {size:>7}  {bytes:>9}  {median:>10.3}  {min:>10.3}  \
                     {max:>10.3}  {per_byte:>9.2}  {iterations:>5}  {reading:>12}",
                    size = cell.size,
                    bytes = cell.bytes,
                    median = millis(cell.median),
                    min = millis(cell.min),
                    max = millis(cell.max),
                    per_byte = cell.median.as_nanos() as f64 / cell.bytes as f64,
                    iterations = cell.iterations,
                    reading = cell.reading,
                )?;
            }
            if !probe.passed() {
                writeln!(f, "  {}", probe.rationale)?;
            }
        }
        Ok(())
    }
}

fn millis(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1_000.0
}

/// A cell under measurement: the parsed input plus its accumulating
/// timings.
struct Pending {
    probe: usize,
    measured: Measured,
    ast: Ast,
    workload: Workload,
    options: MetricsOptions,
}

/// The input-independent half of a cell under measurement: what the
/// report shows about it, and the rounds it has accumulated. Shared
/// with the ranking runner in [`crate::vcs`], whose cells hold a
/// `Vec<Stats>` where [`Pending`] holds a tree.
pub(crate) struct Measured {
    /// Value of the probe's swept parameter for this cell.
    pub(crate) size: usize,
    /// Size of the generated input.
    pub(crate) bytes: usize,
    /// Headline value the one untimed run produced.
    pub(crate) reading: u64,
    /// Repetitions per timed sample, sized from that run.
    pub(crate) iterations: u32,
    /// Per-round timings, one per measurement round.
    pub(crate) timings: Vec<Duration>,
}

/// The measurement schedule: every cell once per round, for `rounds`
/// measured rounds after [`WARMUP_ROUNDS`] discarded ones, as `(round,
/// cell index)` pairs.
///
/// The visit order is rotated each round so no cell sits at a fixed
/// position in the schedule: drift or contention that arrives mid-run
/// lands on every cell rather than on whichever one always runs last.
/// An empty cell set — every probe abandoned over budget — yields
/// nothing, so the rotation's `% cell_count` is never evaluated at
/// zero; both runners share this so neither can reintroduce that
/// division on its own.
pub(crate) fn schedule(cell_count: usize, rounds: usize) -> impl Iterator<Item = (usize, usize)> {
    (0..rounds + WARMUP_ROUNDS).flat_map(move |round| {
        (0..cell_count).map(move |offset| (round, (offset + round) % cell_count))
    })
}

impl Measured {
    /// Files one round's sample: the elapsed time of `iterations`
    /// repetitions, averaged per repetition, dropped for the warm-up
    /// rounds.
    pub(crate) fn record(&mut self, round: usize, elapsed: Duration) {
        if round >= WARMUP_ROUNDS {
            self.timings.push(elapsed / self.iterations);
        }
    }

    /// Reduces the accumulated rounds to the cell's summary, sorting
    /// `timings` in place.
    pub(crate) fn reduce(&mut self) -> Cell {
        self.timings.sort_unstable();
        Cell {
            size: self.size,
            bytes: self.bytes,
            reading: self.reading,
            iterations: self.iterations,
            min: self.timings.first().copied().unwrap_or_default(),
            median: median(&self.timings),
            max: self.timings.last().copied().unwrap_or_default(),
        }
    }
}

/// Repetitions a single timed sample needs to reach
/// [`TARGET_SAMPLE`], given one observed walk.
pub(crate) fn iterations_for(single_walk: Duration) -> u32 {
    let observed = single_walk.as_nanos().max(1);
    let needed = TARGET_SAMPLE.as_nanos().div_ceil(observed);
    // A walk so fast that `needed` overflows `u32` cannot happen at
    // these depths, but saturating at the cap is the right answer for
    // it either way.
    u32::try_from(needed)
        .unwrap_or(MAX_ITERATIONS)
        .clamp(1, MAX_ITERATIONS)
}

/// Sizes substituted into every probe for a smoke run.
///
/// Two orders of magnitude under the real ones. A smoke run answers
/// "does the harness still work", not "how does the walk scale", and
/// it happens in contexts (`cargo test`, an unoptimised build) where
/// the production sizes would cost tens of seconds and produce a
/// number nobody should read.
pub const SMOKE_SIZES: [usize; 3] = [32, 64, 128];

/// Copies `probes` with [`SMOKE_SIZES`] substituted.
#[must_use]
pub fn smoke_probes(probes: &[Probe]) -> Vec<Probe> {
    probes
        .iter()
        .map(|probe| Probe {
            sizes: SMOKE_SIZES,
            ..*probe
        })
        .collect()
}

/// Measures every probe at every size and fits a complexity exponent.
///
/// `rounds` measurement rounds are performed after
/// [`WARMUP_ROUNDS`] discarded ones. Every cell is visited once per
/// round, with the visit order rotated each round so no cell sits at a
/// fixed position in the schedule.
///
/// A probe whose walk exceeds [`MAX_CELL_WALK`] at one size is
/// reported as over budget, and neither that cell nor the larger ones
/// are measured.
///
/// # Errors
///
/// Returns the first [`MetricsError`] raised while parsing a generated
/// shape or walking it — in practice, a language feature disabled in
/// the build.
pub fn run(probes: &[Probe], rounds: usize) -> Result<Report, MetricsError> {
    run_with_budget(probes, rounds, MAX_CELL_WALK)
}

/// [`run`], with the per-walk budget supplied by the caller.
///
/// Exists so the abandon path is testable: a budget of zero abandons
/// every probe at its shallowest depth in milliseconds, where
/// reproducing it through [`MAX_CELL_WALK`] would need a walk that
/// genuinely takes twenty seconds.
///
/// # Errors
///
/// As [`run`].
pub fn run_with_budget(
    probes: &[Probe],
    rounds: usize,
    max_cell_walk: Duration,
) -> Result<Report, MetricsError> {
    let mut pending = Vec::new();
    let mut over_budget: Vec<Option<(usize, Duration)>> = vec![None; probes.len()];
    for (index, probe) in probes.iter().enumerate() {
        // A probe's cells accumulate here and reach the measurement
        // schedule only if the probe finished. Abandoning it must drop
        // the cells it already built, not just stop it deepening:
        // `passed()` ignores the exponent once `over_budget` is set, so
        // measuring them changes no verdict and costs `rounds +
        // WARMUP_ROUNDS` walks of an input already known to be
        // pathological. Accumulating locally makes that structural
        // rather than a cleanup someone has to remember.
        let mut cells = Vec::new();
        // Ascending size, so an intractably slow walk is caught at the
        // cheapest size and the larger cells are never attempted.
        for size in probe.sizes {
            let source = (probe.render)(size);
            let ast = Ast::parse(Source::new(probe.lang, source.as_bytes()))?;
            let options = probe.workload.options();
            // One untimed walk serves three purposes: it proves the
            // workload works on this shape, it produces the reading the
            // report shows, and its duration sizes the inner repetition
            // count.
            let started = Instant::now();
            let reading = probe.workload.walk(&ast, options)?;
            let single_walk = started.elapsed();
            if single_walk > max_cell_walk {
                over_budget[index] = Some((size, single_walk));
                break;
            }
            cells.push(Pending {
                probe: index,
                measured: Measured {
                    size,
                    bytes: source.len(),
                    reading,
                    iterations: iterations_for(single_walk),
                    timings: Vec::with_capacity(rounds),
                },
                workload: probe.workload,
                ast,
                options,
            });
        }
        if over_budget[index].is_none() {
            pending.append(&mut cells);
        }
    }

    for (round, index) in schedule(pending.len(), rounds) {
        let cell = &mut pending[index];
        let started = Instant::now();
        for _ in 0..cell.measured.iterations {
            black_box(cell.workload.walk(&cell.ast, cell.options)?);
        }
        cell.measured.record(round, started.elapsed());
    }

    Ok(Report {
        rounds,
        probes: probes
            .iter()
            .enumerate()
            .map(|(index, probe)| {
                ProbeReport::reduce(
                    probe.name,
                    probe.max_exponent,
                    probe.rationale,
                    over_budget[index],
                    pending
                        .iter_mut()
                        .filter(|c| c.probe == index)
                        .map(|c| c.measured.reduce())
                        .collect(),
                )
            })
            .collect(),
    })
}

impl ProbeReport {
    /// Fits the exponent over reduced cells and assembles the entry.
    pub(crate) fn reduce(
        name: &'static str,
        max_exponent: f64,
        rationale: &'static str,
        over_budget: Option<(usize, Duration)>,
        cells: Vec<Cell>,
    ) -> Self {
        let points: Vec<(f64, f64)> = cells
            .iter()
            .map(|cell| {
                (
                    cell.size as f64,
                    (cell.median.as_nanos() as f64).max(MIN_MEASURABLE_NS),
                )
            })
            .collect();

        Self {
            name,
            exponent: fit_exponent(&points),
            max_exponent,
            rationale,
            over_budget,
            cells,
        }
    }
}

/// Median of an already-sorted slice of durations.
///
/// An even-length slice averages the two middle samples; an empty one
/// is zero, which only arises from a zero-round run.
#[must_use]
pub fn median(sorted: &[Duration]) -> Duration {
    match sorted.len() {
        0 => Duration::ZERO,
        len if len % 2 == 1 => sorted[len / 2],
        len => (sorted[len / 2 - 1] + sorted[len / 2]) / 2,
    }
}

/// Fits `time ~ size^k` by least squares on the log-log points and
/// returns `k`.
///
/// Returns `0.0` for fewer than two points, or when every point shares
/// one size — there is no slope to recover and reporting a fabricated
/// one would read as a pass.
#[must_use]
pub fn fit_exponent(points: &[(f64, f64)]) -> f64 {
    if points.len() < 2 {
        return 0.0;
    }
    let logs: Vec<(f64, f64)> = points
        .iter()
        .map(|&(x, y)| (x.max(1.0).ln(), y.max(MIN_MEASURABLE_NS).ln()))
        .collect();
    let n = logs.len() as f64;
    let mean_x = logs.iter().map(|p| p.0).sum::<f64>() / n;
    let mean_y = logs.iter().map(|p| p.1).sum::<f64>() / n;
    let covariance: f64 = logs.iter().map(|&(x, y)| (x - mean_x) * (y - mean_y)).sum();
    let variance: f64 = logs.iter().map(|&(x, _)| (x - mean_x).powi(2)).sum();
    if variance == 0.0 {
        return 0.0;
    }
    covariance / variance
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{
        ProbeReport, Report, SMOKE_SIZES, WARMUP_ROUNDS, fit_exponent, median, run,
        run_with_budget, schedule, smoke_probes,
    };
    use crate::shapes::PROBES;

    /// Every cell is visited exactly once per round, the visit order
    /// rotates by one each round, and an empty cell set yields no visits
    /// at all — the case where the rotation's modulus would be zero.
    #[test]
    fn schedule_rotates_every_cell_once_per_round_and_tolerates_no_cells() {
        // The exact sequence, not a per-round set: the visit order *is*
        // the contract, since it is what spreads contention evenly, so
        // a schedule that reversed the tail of each round must fail here.
        assert_eq!(
            WARMUP_ROUNDS, 2,
            "the expected sequence below assumes two warm-up rounds"
        );
        let visits: Vec<(usize, usize)> = schedule(3, 2).collect();
        assert_eq!(
            visits,
            [
                (0, 0),
                (0, 1),
                (0, 2),
                (1, 1),
                (1, 2),
                (1, 0),
                (2, 2),
                (2, 0),
                (2, 1),
                (3, 0),
                (3, 1),
                (3, 2),
            ]
        );
        assert_eq!(schedule(0, 5).count(), 0);
    }

    /// Perfectly linear data fits an exponent of 1.
    #[test]
    fn fit_recovers_linear() {
        let points = [(1_000.0, 1_000.0), (2_000.0, 2_000.0), (4_000.0, 4_000.0)];
        assert!((fit_exponent(&points) - 1.0).abs() < 1e-9);
    }

    /// Perfectly quadratic data fits an exponent of 2.
    #[test]
    fn fit_recovers_quadratic() {
        let points = [(1_000.0, 1_000.0), (2_000.0, 4_000.0), (4_000.0, 16_000.0)];
        assert!((fit_exponent(&points) - 2.0).abs() < 1e-9);
    }

    /// A constant-cost walk fits an exponent of 0 — the reading a
    /// probe would produce if its shape stopped nesting.
    #[test]
    fn fit_recovers_constant() {
        let points = [(1_000.0, 500.0), (2_000.0, 500.0), (4_000.0, 500.0)];
        assert!(fit_exponent(&points).abs() < 1e-9);
    }

    /// Degenerate inputs return 0 rather than a fabricated slope: too
    /// few points, and points that share a single size.
    ///
    /// Exact equality is the assertion: `fit_exponent` returns the
    /// literal `0.0` on these paths rather than computing a value that
    /// happens to be near zero, so a tolerance would let a genuine
    /// (tiny) fitted slope pass as the refusal.
    #[allow(clippy::float_cmp)]
    #[test]
    fn fit_refuses_degenerate_input() {
        assert_eq!(fit_exponent(&[]), 0.0);
        assert_eq!(fit_exponent(&[(1_000.0, 5.0)]), 0.0);
        assert_eq!(fit_exponent(&[(1_000.0, 5.0), (1_000.0, 50.0)]), 0.0);
    }

    /// The fit is scale-free: multiplying every timing by a constant
    /// (a slower host, an instrumented build) leaves the exponent
    /// untouched. This is the property that makes the gate portable
    /// where a wall-clock budget was not.
    #[test]
    fn fit_is_invariant_under_uniform_slowdown() {
        let base = [(1_000.0, 700.0), (2_000.0, 1_400.0), (4_000.0, 2_800.0)];
        let slowed: Vec<(f64, f64)> = base.iter().map(|&(x, y)| (x, y * 37.5)).collect();
        assert!((fit_exponent(&base) - fit_exponent(&slowed)).abs() < 1e-9);
    }

    /// A probe abandoned for exceeding the per-walk budget fails even
    /// though its truncated cell set fits a flattering exponent.
    ///
    /// This is the case that matters: the abandoned probe is the one
    /// whose walk got catastrophically slower, and fewer points make
    /// `fit_exponent` *more* likely to return something innocuous
    /// (`0.0` for a single cell). Without `over_budget` in the verdict,
    /// the worst possible regression would report as a pass.
    #[test]
    fn an_over_budget_probe_fails_regardless_of_its_exponent() {
        let mut report = ProbeReport {
            name: "probe",
            cells: Vec::new(),
            exponent: 0.0,
            max_exponent: 1.5,
            rationale: "",
            over_budget: None,
        };
        assert!(report.passed(), "a flat exponent under bound is a pass");

        report.over_budget = Some((1_000, Duration::from_secs(45)));
        assert!(!report.passed(), "an abandoned probe must never pass");

        let full = Report {
            rounds: 1,
            probes: vec![report],
        };
        assert_eq!(full.failures().len(), 1);
        let rendered = format!("{full}");
        assert!(
            rendered.contains("ABANDONED"),
            "the report must say the probe was abandoned:\n{rendered}",
        );
        // The exponent of an abandoned probe is fitted over the cells
        // that finished — none — so it reads `0.00`, under any bound.
        // Printing it beside the failing verdict produced
        // `exponent 0.00 (bound 1.50) OVER BOUND`: a passing number
        // next to a failing one, for the worst regression the gate can
        // see. It must not appear at all.
        assert!(
            !rendered.contains("exponent"),
            "an abandoned probe must not report a flattering exponent:\n{rendered}",
        );
    }

    /// An over-budget cell is dropped, not measured.
    ///
    /// The budget exists because a reintroduced quadratic walk hangs
    /// rather than fails; retaining the offending cell would walk it
    /// once per round and multiply the very cost being escaped. A
    /// zero budget abandons every probe at its smallest size, so
    /// the invariant is checked without a genuinely slow walk: no
    /// cells at all, and the run finishes fast enough to sit in the
    /// unit suite.
    #[test]
    fn an_over_budget_cell_is_never_measured() {
        let probes = smoke_probes(PROBES);
        let report = run_with_budget(&probes, 3, Duration::ZERO)
            .expect("every probe language is compiled in");
        assert_eq!(report.probes.len(), probes.len());
        for probe in &report.probes {
            assert!(
                probe.cells.is_empty(),
                "{}: abandoned at size {:?} but kept {} cell(s) to measure",
                probe.name,
                probe.over_budget.map(|(size, _)| size),
                probe.cells.len(),
            );
            assert!(
                probe.over_budget.is_some(),
                "{}: a zero budget must abandon the smallest cell",
                probe.name,
            );
            assert!(!probe.passed(), "{}: an abandoned probe fails", probe.name);
        }
    }

    #[test]
    fn median_picks_the_middle_sample() {
        let odd = [
            Duration::from_millis(1),
            Duration::from_millis(4),
            Duration::from_millis(90),
        ];
        assert_eq!(median(&odd), Duration::from_millis(4));

        let even = [
            Duration::from_millis(2),
            Duration::from_millis(4),
            Duration::from_millis(6),
            Duration::from_millis(100),
        ];
        assert_eq!(median(&even), Duration::from_millis(5));

        assert_eq!(median(&[]), Duration::ZERO);
    }

    /// A one-round run over the real probe set produces a complete,
    /// well-formed report.
    ///
    /// Runs at [`SMOKE_SIZES`]: the scheduling, reduction and
    /// reporting logic under test is size-independent, and the
    /// production sizes would add half a minute to every `cargo
    /// test`. The real sizes are exercised by `benches/scaling.rs`
    /// under the bench profile.
    ///
    /// Deliberately does **not** assert on the exponents: this runs
    /// inside the ordinary (unoptimised, possibly instrumented,
    /// possibly contended) test suite, which is precisely where a
    /// timing assertion has already produced four false failures. The
    /// gate lives in `benches/scaling.rs`.
    #[test]
    fn run_produces_a_cell_per_probe_size() {
        let probes = smoke_probes(PROBES);
        let report = run(&probes, 1).expect("every probe language is compiled in");
        assert_eq!(report.probes.len(), PROBES.len());
        for (result, probe) in report.probes.iter().zip(PROBES) {
            assert_eq!(result.name, probe.name);
            assert_eq!(result.cells.len(), SMOKE_SIZES.len());
            for (cell, size) in result.cells.iter().zip(SMOKE_SIZES) {
                assert_eq!(cell.size, size);
                assert!(cell.bytes > 0, "{}: empty input at size {size}", probe.name);
                assert!(
                    cell.reading > 0,
                    "{}: zero metric reading at size {size}",
                    probe.name,
                );
                assert!(cell.min <= cell.median && cell.median <= cell.max);
            }
        }
    }
}
