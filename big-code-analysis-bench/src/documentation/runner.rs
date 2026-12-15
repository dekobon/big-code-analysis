//! Source-specific raw-batch calibration, validation and typed statistics.
#![allow(clippy::cast_precision_loss)]

use std::collections::HashSet;
use std::fmt;
use std::time::{Duration, Instant};

use super::fixtures::MAX_FIXTURE_SIZE;
use super::{HarnessError, Parsed, Prepared, SourceCounts, SourceProbe, StatisticClass, require};
use crate::cli::Mode;
use crate::scaling::{MAX_CELL_WALK, MAX_ROUNDS, SMOKE_SIZES, WARMUP_ROUNDS, schedule};

mod calibration;
#[cfg(test)]
pub(super) mod calibration_tests;
pub use calibration::{Calibration, CalibrationOutcome, CalibrationStage};
use calibration::{calibrate, write_calibration};

/// Exact-nanosecond report schema and premeasurement selection policy.
const SOURCE_CALIBRATION_POLICY: &str = "source-batches-v2/powers-of-two-median-three";

/// Target elapsed duration for source-only calibration; metric-walk and VCS calibration is unchanged.
const SOURCE_TARGET_SAMPLE: Duration = Duration::from_millis(2);
/// Maximum source repetitions in one batch.
pub const SOURCE_MAX_ITERATIONS: u32 = 1 << 20;
/// A full-size cell with a shorter measured median is unresolved, never a pass.
const MIN_SOURCE_SAMPLE: Duration = Duration::from_micros(200);

/// One actual scheduled batch, retained before any per-operation division.
#[derive(Clone, Debug)]
pub struct Batch {
    /// Measured-round ordinal, excluding warmup.
    pub round: usize,
    /// Actual elapsed duration of all repetitions.
    pub elapsed: Duration,
}

/// A complete validated cell with raw batches and fractional ns/operation.
#[derive(Clone, Debug)]
pub struct SourceCell {
    /// Input/output dimensions observed outside measurement.
    pub counts: SourceCounts,
    /// Declared size rung.
    pub size: usize,
    /// Actual held source bytes.
    pub bytes: usize,
    /// Map segments used by logarithmic normalization, zero when unavailable.
    pub segments: usize,
    /// Frozen repetitions for every warmup/measured round.
    pub iterations: u32,
    /// Ordered premeasurement evidence, separate from scheduled samples.
    pub calibration: Calibration,
    /// Actual post-completion per-operation budget used for this cell.
    pub budget: Duration,
    /// Complete samples in scheduled-round order.
    pub batches: Vec<Batch>,
    /// Shortest actual batch.
    pub batch_min: Duration,
    /// Median actual batch.
    pub batch_median: Duration,
    /// Longest actual batch.
    pub batch_max: Duration,
    /// Median batch divided in floating point, without a Duration floor.
    pub ns_per_operation: f64,
}

/// Class-specific result. A ratio is never stored in a metric-walk exponent field.
#[derive(Clone, Copy, Debug)]
pub struct Statistic {
    /// Which statistic `value` holds, from the probe's declared class.
    pub class: StatisticClass,
    /// The slope or ratio derived from raw batches.
    pub value: f64,
}

impl fmt::Display for Statistic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self.class {
            StatisticClass::Exponent => "exponent",
            StatisticClass::FixedOutputRatio => "fixed-K ratio",
            StatisticClass::LogMapRatio => "log-map ratio",
        };
        write!(f, "{name} {:.4}", self.value)
    }
}

/// A source ladder with a class-correct statistic and complete membership.
#[derive(Clone, Debug)]
pub struct SourceResult {
    /// Registry identity.
    pub id: &'static str,
    /// All declared rungs in declaration order.
    pub cells: Vec<SourceCell>,
    /// Statistic derived from raw batches.
    pub statistic: Statistic,
    /// Predeclared bound.
    pub bound: f64,
    /// Varied and fixed dimensions.
    pub dimensions: &'static str,
    /// Declared operation, preparation and destruction boundary.
    pub timing: &'static str,
    /// Source of the predeclared class/bound policy.
    pub policy: &'static str,
}

impl SourceResult {
    /// Whether the statistic and bound are finite and the statistic is within it.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.bound.is_finite()
            && self.statistic.value.is_finite()
            && self.statistic.value <= self.bound
    }
}

/// Validated source report, kept separate from the metric-walk and VCS result collection.
#[derive(Clone, Debug)]
pub struct SourceReport {
    /// Measured rounds per cell.
    pub rounds: usize,
    /// Run purpose. Smoke/report-only never carry a performance pass.
    pub mode: Mode,
    /// Complete registry membership.
    pub results: Vec<SourceResult>,
}

impl SourceReport {
    pub(super) fn validate_data(&self) -> Result<(), HarnessError> {
        require(!self.results.is_empty(), "empty source report")?;
        validate_rounds(self.rounds)?;
        let mut ids = HashSet::new();
        for result in &self.results {
            require(ids.insert(result.id), "duplicate source result")?;
            require(
                result.cells.len() == 3 && result.bound.is_finite() && result.bound > 0.0,
                "invalid source result",
            )?;
            require(
                result.cells[0].size > 0
                    && result
                        .cells
                        .array_windows()
                        .all(|[a, b]| a.size.checked_mul(2) == Some(b.size)),
                "invalid source result ladder",
            )?;
            for cell in &result.cells {
                let verified = reduce_cell(
                    RawCell {
                        counts: cell.counts,
                        id: result.id,
                        size: cell.size,
                        bytes: cell.bytes,
                        segments: cell.segments,
                        iterations: cell.iterations,
                        calibration: cell.calibration.clone(),
                        budget: cell.budget,
                        batches: cell.batches.clone(),
                    },
                    self.rounds,
                    self.mode,
                )?;
                require(
                    verified.batch_min == cell.batch_min
                        && verified.batch_median == cell.batch_median
                        && verified.batch_max == cell.batch_max
                        && verified.ns_per_operation.to_bits() == cell.ns_per_operation.to_bits(),
                    "source cell summary differs from raw batches",
                )?;
            }
            require(
                statistic(result.statistic.class, &result.cells)?
                    .value
                    .to_bits()
                    == result.statistic.value.to_bits(),
                "source statistic differs from validated cells",
            )?;
        }
        Ok(())
    }

    /// Bound failures only; harness errors prevent report construction entirely.
    #[must_use]
    pub fn failures(&self) -> Vec<&SourceResult> {
        self.results.iter().filter(|r| !r.passed()).collect()
    }
}

impl fmt::Display for SourceReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "source documentation: {} workloads, {} cells, {} median-of-scheduled rounds; {:?}",
            self.results.len(),
            self.results.iter().map(|r| r.cells.len()).sum::<usize>(),
            self.rounds,
            self.mode
        )?;
        writeln!(f, "source-calibration-policy: {SOURCE_CALIBRATION_POLICY}")?;
        for result in &self.results {
            if self.mode == Mode::Smoke {
                writeln!(
                    f,
                    "{}: structural smoke; no timing-resolution or performance claim",
                    result.id
                )?;
            } else {
                writeln!(
                    f,
                    "{}: {} (bound {:.2}){}",
                    result.id,
                    result.statistic,
                    result.bound,
                    if self.mode == Mode::ReportOnly {
                        " report-only; no performance verdict"
                    } else if result.passed() {
                        " ok"
                    } else {
                        " OVER BOUND"
                    }
                )?;
            }
            writeln!(f, "  {}", result.dimensions)?;
            writeln!(f, "  timing: {}", result.timing)?;
            writeln!(f, "  policy: {}", result.policy)?;
            writeln!(
                f,
                "  size bytes segments iterations batch-min-us batch-median-us batch-max-us ns/operation"
            )?;
            for cell in &result.cells {
                writeln!(
                    f,
                    "  {} {} {} {} {:.3} {:.3} {:.3} {:.6}",
                    cell.size,
                    cell.bytes,
                    cell.segments,
                    cell.iterations,
                    cell.batch_min.as_secs_f64() * 1e6,
                    cell.batch_median.as_secs_f64() * 1e6,
                    cell.batch_max.as_secs_f64() * 1e6,
                    cell.ns_per_operation
                )?;
                write_batches(f, &cell.batches)?;
                write_calibration(f, &cell.calibration, cell.budget)?;
                writeln!(f, "    dimensions: {:?}", cell.counts)?;
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
struct RawCell {
    counts: SourceCounts,
    id: &'static str,
    size: usize,
    bytes: usize,
    segments: usize,
    iterations: u32,
    calibration: Calibration,
    budget: Duration,
    batches: Vec<Batch>,
}

/// Run the complete supplied source registry with source-specific calibration.
///
/// # Errors
/// Rejects invalid registry/rounds, shape/operation failures, over-budget work,
/// malformed samples and under-resolved full-size cells. There is no retry.
pub fn run(
    probes: &[SourceProbe],
    rounds: usize,
    mode: Mode,
) -> Result<SourceReport, HarnessError> {
    run_with_budget(probes, rounds, mode, MAX_CELL_WALK)
}

/// Run with an explicit post-operation budget, primarily to test abandonment.
/// This cannot interrupt the first operation; an external campaign deadline is separate.
///
/// # Errors
/// As [`run`], including every abandoned cell, which this returns as an error in
/// every mode; the scaling gate's [`super::combined::source_outcome`] then counts
/// it as a performance failure in an optimized gate run.
fn run_with_budget(
    probes: &[SourceProbe],
    rounds: usize,
    mode: Mode,
    budget: Duration,
) -> Result<SourceReport, HarnessError> {
    validate_registry(probes, rounds)?;
    let probes: Vec<_> = probes
        .iter()
        .map(|probe| {
            if mode == Mode::Smoke {
                SourceProbe {
                    sizes: SMOKE_SIZES,
                    ..*probe
                }
            } else {
                *probe
            }
        })
        .collect();
    let cells: Vec<(&SourceProbe, usize)> = probes
        .iter()
        .flat_map(|probe| probe.sizes.map(|size| (probe, size)))
        .collect();
    let parsed = cells
        .iter()
        .map(|&(probe, size)| Parsed::new(probe, size).map_err(|e| context(probe.id, size, e)))
        .collect::<Result<Vec<_>, _>>()?;
    let mut indexes = Vec::new();
    for (&(probe, size), parse) in cells.iter().zip(&parsed) {
        let started = Instant::now();
        indexes.push(
            parse
                .collect(probe)
                .map_err(|e| context(probe.id, size, e))?,
        );
        check_budget(probe.id, size, started.elapsed(), 1, budget)?;
    }
    let prepared = cells
        .iter()
        .zip(parsed.iter().zip(&indexes))
        .map(|(&(probe, size), (parse, index))| {
            Prepared::new(probe, size, parse, index).map_err(|e| context(probe.id, size, e))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut raw: Vec<_> = cells
        .iter()
        .zip(parsed.iter().zip(&prepared))
        .map(|(&(probe, size), (parse, operation))| RawCell {
            counts: operation.counts(),
            id: probe.id,
            size,
            bytes: parse.source().len(),
            segments: operation.segments(),
            iterations: 1,
            calibration: Calibration::new(mode),
            budget,
            batches: Vec::with_capacity(rounds),
        })
        .collect();
    calibrate_cells(&mut raw, |at, count| batch(&prepared[at], count))?;
    measure_schedule(&prepared, &mut raw, rounds, budget)?;
    reduce(&probes, rounds, mode, raw.clone()).map_err(|error| retained_error(error, &raw))
}

fn calibrate_cells(
    raw: &mut [RawCell],
    mut measure: impl FnMut(usize, u32) -> Result<Duration, HarnessError>,
) -> Result<(), HarnessError> {
    for at in 0..raw.len() {
        let cell = &mut raw[at];
        let result = calibrate(
            &mut cell.calibration,
            cell.id,
            cell.size,
            cell.budget,
            |count| measure(at, count),
        );
        raw[at].iterations = result.map_err(|error| retained_error(error, &raw[..=at]))?;
    }
    Ok(())
}

#[allow(clippy::needless_pass_by_value)] // map_err transfers the primary diagnostic.
fn retained_error(error: HarnessError, raw: &[RawCell]) -> HarnessError {
    use std::fmt::Write;

    let mut output = format!(
        "{error}\nsource-calibration-policy: {SOURCE_CALIBRATION_POLICY}\nretained source batches:\n"
    );
    for cell in raw {
        let _ = writeln!(
            output,
            "  {} size {} iterations {}",
            cell.id, cell.size, cell.iterations
        );
        let _ = writeln!(
            output,
            "    bytes {} segments {} dimensions: {:?}",
            cell.bytes, cell.segments, cell.counts
        );
        let _ = write_calibration(&mut output, &cell.calibration, cell.budget);
        let _ = write_batches(&mut output, &cell.batches);
    }
    HarnessError(output)
}

fn write_batches(f: &mut impl fmt::Write, batches: &[Batch]) -> fmt::Result {
    write!(f, "    raw-batches-ns:")?;
    for batch in batches {
        write!(f, " {}:{}", batch.round, batch.elapsed.as_nanos())?;
    }
    writeln!(f)
}

fn measure_schedule(
    prepared: &[Prepared<'_, '_>],
    raw: &mut [RawCell],
    rounds: usize,
    budget: Duration,
) -> Result<(), HarnessError> {
    require(
        prepared.len() == raw.len() && !raw.is_empty(),
        "invalid scheduled cell membership",
    )?;
    for (round, at) in schedule(raw.len(), rounds) {
        let cell = &raw[at];
        let elapsed = batch(&prepared[at], cell.iterations)
            .and_then(|elapsed| {
                check_budget(cell.id, cell.size, elapsed, cell.iterations, budget)?;
                require(
                    !elapsed.is_zero(),
                    format!(
                        "{} size {}: zero batch in round {round}",
                        cell.id, cell.size
                    ),
                )?;
                Ok(elapsed)
            })
            .map_err(|error| retained_error(context(cell.id, cell.size, error), raw))?;
        if round >= WARMUP_ROUNDS {
            raw[at].batches.push(Batch {
                round: round - WARMUP_ROUNDS,
                elapsed,
            });
        }
    }
    Ok(())
}

fn batch(operation: &Prepared<'_, '_>, iterations: u32) -> Result<Duration, HarnessError> {
    let start = Instant::now();
    for _ in 0..iterations {
        operation.execute()?;
    }
    Ok(start.elapsed())
}

#[allow(clippy::needless_pass_by_value)] // map_err transfers ownership of the original diagnostic.
fn context(id: &str, size: usize, error: HarnessError) -> HarnessError {
    HarnessError(format!("{id} size {size}: {error}"))
}

/// Marks a cell whose work exceeded its budget: the regression the gate exists
/// to catch, so [`HarnessError::is_abandoned_cell`] lets the gate count it as a
/// performance failure rather than a broken harness.
pub(super) const ABANDONED_CELL: &str = "AbandonedCell: ";

pub(super) fn check_budget(
    id: &str,
    size: usize,
    elapsed: Duration,
    iterations: u32,
    budget: Duration,
) -> Result<(), HarnessError> {
    require(
        elapsed.as_nanos() <= budget.as_nanos() * u128::from(iterations),
        format!(
            "{ABANDONED_CELL}{id} size {size}, {iterations} iterations, batch {elapsed:?}, per-operation budget {budget:?}"
        ),
    )
}

fn validate_registry(probes: &[SourceProbe], rounds: usize) -> Result<(), HarnessError> {
    validate_rounds(rounds)?;
    require(!probes.is_empty(), "empty source registry")?;
    let mut ids = HashSet::new();
    for probe in probes {
        require(!probe.id.is_empty(), "empty source identifier")?;
        require(
            ids.insert(probe.id),
            format!("duplicate source ID {}", probe.id),
        )?;
        require(
            probe.sizes[0] > 0
                && probe.sizes[2] <= MAX_FIXTURE_SIZE
                && probe
                    .sizes
                    .array_windows()
                    .all(|&[a, b]| a.checked_mul(2) == Some(b)),
            format!("{}: invalid size ladder", probe.id),
        )?;
        require(
            probe.bound.is_finite() && probe.bound > 0.0,
            format!("{}: invalid bound", probe.id),
        )?;
    }
    Ok(())
}

fn validate_rounds(rounds: usize) -> Result<(), HarnessError> {
    require(
        rounds % 2 == 1 && rounds <= MAX_ROUNDS,
        format!("source rounds must be odd in 1..={MAX_ROUNDS}"),
    )
}

fn reduce(
    probes: &[SourceProbe],
    rounds: usize,
    mode: Mode,
    raw: Vec<RawCell>,
) -> Result<SourceReport, HarnessError> {
    validate_registry(probes, rounds)?;
    require(
        raw.len() == probes.iter().map(|p| p.sizes.len()).sum::<usize>(),
        "missing/extra source cells",
    )?;
    let mut results = Vec::new();
    let mut raw = raw.into_iter();
    for probe in probes {
        let mut cells = Vec::new();
        for size in probe.sizes {
            let cell = raw.next().ok_or("missing source cell")?;
            require(
                cell.id == probe.id && cell.size == size,
                format!(
                    "wrong source cell membership: expected {} size {size}, got {} size {}",
                    probe.id, cell.id, cell.size
                ),
            )?;
            cells.push(reduce_cell(cell, rounds, mode)?);
        }
        let statistic = statistic(probe.class, &cells)?;
        results.push(SourceResult {
            id: probe.id,
            cells,
            statistic,
            bound: probe.bound,
            dimensions: probe.dimensions,
            timing: probe.timing,
            policy: probe.policy,
        });
    }
    Ok(SourceReport {
        rounds,
        mode,
        results,
    })
}

fn reduce_cell(raw: RawCell, rounds: usize, mode: Mode) -> Result<SourceCell, HarnessError> {
    require(
        raw.bytes > 0 && raw.iterations > 0 && raw.iterations <= SOURCE_MAX_ITERATIONS,
        format!("{}: invalid cell work/count", raw.id),
    )?;
    raw.calibration
        .validate(mode, raw.iterations, raw.budget)
        .map_err(|error| context(raw.id, raw.size, error))?;
    require(
        raw.batches.len() == rounds,
        format!("{} size {}: missing samples", raw.id, raw.size),
    )?;
    let mut times = Vec::new();
    for (round, batch) in raw.batches.iter().enumerate() {
        require(
            batch.round == round
                && !batch.elapsed.is_zero()
                && batch.elapsed.as_secs_f64().is_finite(),
            format!("{} size {}: invalid batch round {round}", raw.id, raw.size),
        )?;
        check_budget(raw.id, raw.size, batch.elapsed, raw.iterations, raw.budget)?;
        times.push(batch.elapsed);
    }
    times.sort_unstable();
    let median = times[rounds / 2];
    if mode != Mode::Smoke && median < MIN_SOURCE_SAMPLE {
        return Err(HarnessError(format!(
            "UnresolvedCell: {} size {}, iterations {}, actual median batch {median:?} < {MIN_SOURCE_SAMPLE:?}",
            raw.id, raw.size, raw.iterations
        )));
    }
    let ns = median.as_secs_f64() * 1e9 / f64::from(raw.iterations);
    require(
        ns.is_finite() && ns > 0.0,
        format!("{}: invalid per-operation median", raw.id),
    )?;
    Ok(SourceCell {
        counts: raw.counts,
        size: raw.size,
        bytes: raw.bytes,
        segments: raw.segments,
        iterations: raw.iterations,
        calibration: raw.calibration,
        budget: raw.budget,
        batches: raw.batches,
        batch_min: times[0],
        batch_median: median,
        batch_max: times[rounds - 1],
        ns_per_operation: ns,
    })
}

pub(super) fn statistic(
    class: StatisticClass,
    cells: &[SourceCell],
) -> Result<Statistic, HarnessError> {
    require(
        cells.len() == 3
            && cells
                .iter()
                .all(|c| c.ns_per_operation > 0.0 && c.ns_per_operation.is_finite()),
        "invalid source statistic inputs",
    )?;
    require(
        cells[0].size > 0 && cells.array_windows().all(|[a, b]| a.size < b.size),
        "degenerate source statistic ladder",
    )?;
    let mut values = Vec::new();
    for cell in cells {
        let divisor = if class == StatisticClass::LogMapRatio {
            require(cell.segments > 0, "map query has no segments")?;
            (cell.segments as f64 + 1.0).log2()
        } else {
            1.0
        };
        values.push(cell.ns_per_operation / divisor);
    }
    let value = if class == StatisticClass::Exponent {
        // The source fit intentionally has no metric-walk minimum-time floor.
        let x: Vec<_> = cells.iter().map(|c| (c.size as f64).ln()).collect();
        let y: Vec<_> = values.iter().map(|v| v.ln()).collect();
        let mx = x.iter().sum::<f64>() / 3.0;
        let my = y.iter().sum::<f64>() / 3.0;
        x.iter()
            .zip(&y)
            .map(|(x, y)| (x - mx) * (y - my))
            .sum::<f64>()
            / x.iter().map(|x| (x - mx).powi(2)).sum::<f64>()
    } else {
        values.iter().copied().fold(f64::NEG_INFINITY, f64::max)
            / values.iter().copied().fold(f64::INFINITY, f64::min)
    };
    require(value.is_finite(), "nonfinite source statistic")?;
    Ok(Statistic { class, value })
}

#[cfg(test)]
mod tests {
    use super::super::REGISTRY;
    use super::calibration_tests::target_trace;
    use super::*;

    fn raw(probe: &SourceProbe, ns: [u64; 3]) -> Vec<RawCell> {
        probe
            .sizes
            .into_iter()
            .zip(ns)
            .map(|(size, ns)| RawCell {
                counts: SourceCounts::default(),
                id: probe.id,
                size,
                bytes: size,
                segments: size,
                iterations: 1,
                calibration: target_trace(1),
                budget: MAX_CELL_WALK,
                batches: (0..3)
                    .map(|round| Batch {
                        round,
                        elapsed: Duration::from_nanos(ns),
                    })
                    .collect(),
            })
            .collect()
    }

    #[test]
    fn calibration_caps_zero_and_preserves_ceiling() {
        let mut evidence = Calibration::new(Mode::Gate);
        let mut counts = Vec::new();
        let error = calibrate(&mut evidence, "zero", 1, MAX_CELL_WALK, |count| {
            counts.push(count);
            Ok(Duration::ZERO)
        })
        .unwrap_err();
        assert!(error.0.contains("CalibrationUnresolved"));
        assert_eq!(counts.len(), 63);
        assert_eq!(counts.last(), Some(&(1 << 20)));
        assert_eq!(counts.iter().map(|&n| u64::from(n)).sum::<u64>(), 6_291_453);
        let Calibration::Batches { stages, outcome } = evidence else {
            panic!("expected ladder")
        };
        assert_eq!(outcome, CalibrationOutcome::Unresolved);
        assert_eq!(stages.len(), 21);
        assert!(stages.iter().all(|s| s.samples == [Duration::ZERO; 3]));
    }

    #[test]
    fn actual_batches_control_resolution_even_at_iteration_cap() {
        let probe = REGISTRY[18];
        let mut cells = raw(&probe, [199_999; 3]);
        for cell in &mut cells {
            cell.iterations = SOURCE_MAX_ITERATIONS;
            cell.calibration = target_trace(SOURCE_MAX_ITERATIONS);
        }
        let error = reduce(&[probe], 3, Mode::Gate, cells).unwrap_err();
        assert!(error.0.contains("UnresolvedCell"));
        assert!(error.0.contains("1048576"));
        assert!(reduce(&[probe], 3, Mode::ReportOnly, raw(&probe, [199_999; 3])).is_err());
        let mut smoke = raw(&probe, [1; 3]);
        for cell in &mut smoke {
            cell.calibration = Calibration::Smoke {
                elapsed: Some(Duration::ZERO),
            };
        }
        assert!(reduce(&[probe], 3, Mode::Smoke, smoke).is_ok());
    }

    #[test]
    fn malformed_membership_and_samples_fail_in_every_mode() {
        let probe = REGISTRY[18];
        let id = probe.id;
        // Each rejection is named by its message: a mutated ladder also fails the
        // statistic's own ladder check, which would mask a dropped membership guard.
        let membership =
            format!("wrong source cell membership: expected {id} size 256, got {id} size 512");
        let work = format!("{id}: invalid cell work/count");
        let round = format!("{id} size 256: invalid batch round 1");
        for mode in [Mode::Gate, Mode::ReportOnly, Mode::Smoke] {
            assert_eq!(
                reduce(&[], 3, mode, vec![]).unwrap_err().0,
                "empty source registry"
            );
            assert_eq!(
                reduce(&[probe, probe], 3, mode, vec![]).unwrap_err().0,
                format!("duplicate source ID {id}")
            );
            assert_eq!(
                reduce(&[probe], 3, mode, vec![]).unwrap_err().0,
                "missing/extra source cells"
            );
            for mutation in 0..10 {
                let mut cells = raw(&probe, [200_000; 3]);
                if mode == Mode::Smoke {
                    for cell in &mut cells {
                        cell.calibration = Calibration::Smoke {
                            elapsed: Some(Duration::ZERO),
                        };
                    }
                }
                let expected = match mutation {
                    0 => {
                        cells[0].id = "unknown";
                        format!(
                            "wrong source cell membership: expected {id} size 256, got unknown size 256"
                        )
                    }
                    1 => {
                        cells[0].size *= 2;
                        membership.clone()
                    }
                    2 => {
                        cells[0].batches.pop();
                        format!("{id} size 256: missing samples")
                    }
                    3 => {
                        cells[0].batches[1].round = 0;
                        round.clone()
                    }
                    4 => {
                        cells[0].batches[1].elapsed = Duration::ZERO;
                        round.clone()
                    }
                    5 => {
                        cells[0].iterations = 0;
                        work.clone()
                    }
                    6 => {
                        cells[0].iterations = SOURCE_MAX_ITERATIONS + 1;
                        work.clone()
                    }
                    7 => {
                        cells.push(cells[0].clone());
                        "missing/extra source cells".to_owned()
                    }
                    8 => {
                        cells[0].bytes = 0;
                        work.clone()
                    }
                    _ => {
                        cells.swap(0, 1);
                        membership.clone()
                    }
                };
                assert_eq!(
                    reduce(&[probe], 3, mode, cells).unwrap_err().0,
                    expected,
                    "mutation {mutation}, {mode:?}"
                );
            }
        }
    }

    #[test]
    fn ratios_keep_subnanosecond_values_and_report_performance_failure() {
        let probe = REGISTRY[18];
        let mut cells = raw(&probe, [200_000, 400_000, 800_000]);
        for cell in &mut cells {
            cell.iterations = SOURCE_MAX_ITERATIONS;
            cell.calibration = target_trace(SOURCE_MAX_ITERATIONS);
        }
        let report = reduce(&[probe], 3, Mode::Gate, cells).unwrap();
        assert!((report.results[0].statistic.value - 4.0).abs() < 1e-12);
        assert_eq!(report.failures().len(), 1);
        assert!(report.results[0].cells[0].ns_per_operation < 1.0);
        assert_eq!(
            report.results[0].cells[0].batch_median,
            Duration::from_micros(200)
        );
        assert!(report.to_string().contains("fixed-K ratio"));
    }

    #[test]
    fn report_rows_and_failures_share_one_pass_predicate() {
        let probe = REGISTRY[18];
        let mut report = reduce(&[probe], 3, Mode::Gate, raw(&probe, [200_000; 3])).unwrap();
        assert!(report.results[0].passed());
        assert!(report.to_string().contains(" ok\n"));
        report.results[0].bound = f64::INFINITY;
        assert!(!report.results[0].passed());
        assert_eq!(report.failures().len(), 1);
        assert!(!report.to_string().contains(" ok\n"));
        assert!(report.to_string().contains(" OVER BOUND\n"));
    }

    #[test]
    fn ratios_compare_per_operation_times_when_iterations_differ() {
        let probe = REGISTRY[18];
        for (batches, expected_ratio) in [([200_000, 400_000, 800_000], 1.0), ([200_000; 3], 4.0)] {
            let mut cells = raw(&probe, batches);
            for (cell, iterations) in cells.iter_mut().zip([1, 2, 4]) {
                cell.iterations = iterations;
                cell.calibration = target_trace(iterations);
            }
            let report = reduce(&[probe], 3, Mode::Gate, cells).unwrap();
            // Doubling both batch time and work keeps cost fixed; holding
            // batch time fixed while quadrupling work gives a fourfold ratio.
            assert!((report.results[0].statistic.value - expected_ratio).abs() < 1e-12);
            assert_eq!(report.failures().len(), usize::from(expected_ratio > 1.5));
            for (cell, iterations) in report.results[0].cells.iter().zip([1, 2, 4]) {
                assert_eq!(cell.iterations, iterations);
            }
        }
    }

    #[test]
    fn typed_statistics_reject_invalid_values_and_distinguish_growth() {
        let probe = REGISTRY[0];
        let report = reduce(
            &[probe],
            3,
            Mode::Gate,
            raw(&probe, [200_000, 400_000, 800_000]),
        )
        .unwrap();
        assert!((report.results[0].statistic.value - 1.0).abs() < 1e-12);
        for bad in [f64::NAN, f64::INFINITY, 0.0, -1.0] {
            let mut cells = report.results[0].cells.clone();
            cells[0].ns_per_operation = bad;
            assert!(statistic(StatisticClass::FixedOutputRatio, &cells).is_err());
        }
        let mut cells = report.results[0].cells.clone();
        for cell in &mut cells {
            cell.ns_per_operation = (cell.segments as f64 + 1.0).log2() * 0.125;
        }
        assert!(
            (statistic(StatisticClass::LogMapRatio, &cells)
                .unwrap()
                .value
                - 1.0)
                .abs()
                < 1e-12
        );
        assert!(check_budget("probe", 32, Duration::from_nanos(1), 1, Duration::ZERO).is_err());
    }

    /// The runner reports an abandoned cell as an error in every mode; whether
    /// the gate counts it as a verdict is `combined::source_outcome`'s decision.
    #[test]
    fn abandoned_source_operation_is_a_harness_error_in_all_modes() {
        let probe = SourceProbe {
            sizes: SMOKE_SIZES,
            ..REGISTRY[0]
        };
        for mode in [Mode::Gate, Mode::ReportOnly, Mode::Smoke] {
            let error = run_with_budget(&[probe], 1, mode, Duration::ZERO).unwrap_err();
            assert!(error.0.contains("AbandonedCell"), "{mode:?}: {error}");
        }
    }

    #[test]
    fn report_revalidates_batches_counts_and_statistic() {
        let probe = REGISTRY[18];
        let report = reduce(&[probe], 3, Mode::Gate, raw(&probe, [200_000; 3])).unwrap();
        assert!(report.validate_data().is_ok());
        let cell = format!("{} size 256", probe.id);
        // Each rejection is named by its message, so a dropped guard cannot hide
        // behind a later one that the same mutation also trips.
        let expected = [
            "source cell summary differs from raw batches".to_owned(),
            "source statistic differs from validated cells".to_owned(),
            "invalid source result".to_owned(),
            format!("{cell}: missing samples"),
            format!("{}: invalid cell work/count", probe.id),
            format!("{cell}: invalid calibration stage count"),
            format!("{cell}: calibration and scheduled counts differ"),
            format!(
                "{cell}: AbandonedCell: calibration size 0, 1 iterations, batch 2ms, per-operation budget 1.999999ms"
            ),
            "source cell summary differs from raw batches".to_owned(),
            "duplicate source result".to_owned(),
            "invalid source result ladder".to_owned(),
        ];
        for (mutation, expected) in expected.iter().enumerate() {
            let mut invalid = report.clone();
            match mutation {
                0 => invalid.results[0].cells[0].ns_per_operation = f64::NAN,
                1 => invalid.results[0].statistic.value = f64::INFINITY,
                2 => invalid.results[0].bound = f64::NAN,
                3 => invalid.results[0].cells[0].batches.clear(),
                4 => invalid.results[0].cells[0].iterations = SOURCE_MAX_ITERATIONS + 1,
                5 => invalid.results[0].cells[0].calibration = Calibration::new(Mode::Gate),
                6 => invalid.results[0].cells[0].calibration = target_trace(2),
                7 => invalid.results[0].cells[0].budget = Duration::from_nanos(1_999_999),
                8 => invalid.results[0].cells[0].batch_min = Duration::from_nanos(1),
                9 => invalid.results.push(invalid.results[0].clone()),
                _ => invalid.results[0].cells[1].size = 600,
            }
            assert_eq!(
                invalid.validate_data().unwrap_err().0,
                *expected,
                "mutation {mutation}"
            );
        }
    }

    #[test]
    fn source_round_and_size_configuration_is_bounded_before_work() {
        for rounds in [0, 2, 1025, usize::MAX] {
            assert!(validate_registry(&REGISTRY[..1], rounds).is_err());
        }
        assert!(REGISTRY[0].source(0).is_err());
        assert!(REGISTRY[0].source(usize::MAX).is_err());
        let duplicate = [REGISTRY[0], REGISTRY[0]];
        assert!(validate_registry(&duplicate, 3).is_err());
        let wrong_sizes = SourceProbe {
            sizes: [1, 1, 1],
            ..REGISTRY[0]
        };
        assert!(run(&[wrong_sizes], 1, Mode::Smoke).is_err());
    }

    #[test]
    fn median_uses_complete_scheduled_batches_without_rounding() {
        let probe = REGISTRY[18];
        let mut cells = raw(&probe, [200_001; 3]);
        for cell in &mut cells {
            cell.iterations = 4;
            cell.calibration = target_trace(4);
            cell.batches[0].elapsed = Duration::from_nanos(900_001);
            cell.batches[1].elapsed = Duration::from_nanos(200_002);
        }
        let report = reduce(&[probe], 3, Mode::Gate, cells).unwrap();
        let cell = &report.results[0].cells[0];
        assert_eq!(cell.batch_min, Duration::from_nanos(200_001));
        assert_eq!(cell.batch_median, Duration::from_nanos(200_002));
        assert_eq!(cell.batch_max, Duration::from_nanos(900_001));
        assert!((cell.ns_per_operation - 200_002.0 / 4.0).abs() < 1e-9);
        assert_eq!(cell.batches[0].elapsed, Duration::from_nanos(900_001));
        assert_eq!(
            cell.batches.iter().map(|b| b.round).collect::<Vec<_>>(),
            [0, 1, 2]
        );
    }

    #[test]
    fn source_smoke_exercises_every_registered_cell() {
        let report = run(super::super::REGISTRY, 1, Mode::Smoke).unwrap();
        // expected: 63 probes of three sizes each, 189 cells.
        assert_eq!(report.results.len(), 63);
        assert_eq!(
            report.results.iter().map(|r| r.cells.len()).sum::<usize>(),
            189
        );
        assert!(!report.to_string().contains(" ok"));
    }

    #[test]
    fn source_schedule_executes_calibration_warmup_and_measured_work() {
        let probe = REGISTRY
            .iter()
            .find(|p| p.id == "documentation/cold/width")
            .unwrap();
        let before = big_code_analysis_ast::documentation::observations();
        let budget = Duration::from_secs(30);
        let report = run_with_budget(&[*probe], 1, Mode::Smoke, budget).unwrap();
        let after = big_code_analysis_ast::documentation::observations();
        // Per rung: one initial index, one smoke preparation, two warmups and one
        // measured collection. Each collection renders one document per sibling.
        assert_eq!(
            after.renders - before.renders,
            5 * SMOKE_SIZES.iter().sum::<usize>()
        );
        assert_eq!(report.results[0].cells.len(), 3);
        report.validate_data().unwrap();
        assert!(
            report.results[0]
                .cells
                .iter()
                .all(|cell| cell.budget == budget)
        );
        assert!(
            report.to_string().contains(
                "source-calibration-policy: source-batches-v2/powers-of-two-median-three"
            )
        );
        assert!(
            report
                .to_string()
                .contains("per-operation-budget-ns: 30000000000")
        );
        assert!(
            report.results[0]
                .cells
                .iter()
                .all(|c| c.batches.len() == 1 && c.iterations == 1)
        );
    }

    #[test]
    fn batch_executes_every_requested_repetition() {
        let probe = &REGISTRY[1];
        let parsed = Parsed::new(probe, 4).unwrap();
        let index = parsed.collect(probe).unwrap();
        let prepared = Prepared::new(probe, 4, &parsed, &index).unwrap();
        for iterations in [1, 3, 5] {
            let before = big_code_analysis_ast::documentation::observations();
            let _elapsed = batch(&prepared, iterations).unwrap();
            let after = big_code_analysis_ast::documentation::observations();
            assert_eq!(after.renders - before.renders, 4 * iterations as usize);
            assert_eq!(
                after.visits - before.visits,
                parsed.nodes().len() * iterations as usize
            );
        }
    }

    #[test]
    fn scheduler_executes_and_records_unequal_frozen_counts() {
        let probe = &REGISTRY[1];
        let sizes = [2, 4, 8];
        let counts = [1, 2, 4];
        let parsed: Vec<_> = sizes
            .into_iter()
            .map(|size| Parsed::new(probe, size).unwrap())
            .collect();
        let indexes: Vec<_> = parsed.iter().map(|p| p.collect(probe).unwrap()).collect();
        let prepared: Vec<_> = parsed
            .iter()
            .zip(&indexes)
            .zip(sizes)
            .map(|((p, i), size)| Prepared::new(probe, size, p, i).unwrap())
            .collect();
        let before = big_code_analysis_ast::documentation::observations();
        let mut raw = Vec::new();
        for ((operation, size), iterations) in prepared.iter().zip(sizes).zip(counts) {
            let mut calibration = Calibration::new(Mode::Gate);
            let selected = calibrate(&mut calibration, probe.id, size, MAX_CELL_WALK, |count| {
                batch(operation, count)?;
                Ok(if count == iterations {
                    Duration::from_millis(2)
                } else {
                    Duration::ZERO
                })
            })
            .unwrap();
            assert_eq!(selected, iterations);
            raw.push(RawCell {
                counts: operation.counts(),
                id: probe.id,
                size,
                bytes: size,
                segments: 1,
                iterations,
                calibration,
                budget: MAX_CELL_WALK,
                batches: vec![],
            });
        }
        measure_schedule(&prepared, &mut raw, 3, MAX_CELL_WALK).unwrap();
        let after = big_code_analysis_ast::documentation::observations();
        // expected: calibration 3*(2*1+4*(1+2)+8*(1+2+4)) = 210;
        // two warmups and three measured rounds add 5*(2*1+4*2+8*4) = 210.
        assert_eq!(after.renders - before.renders, 420);
        for (cell, count) in raw.iter().zip(counts) {
            assert_eq!(cell.iterations, count);
            assert_eq!(
                cell.batches.iter().map(|b| b.round).collect::<Vec<_>>(),
                [0, 1, 2]
            );
        }
    }
}
