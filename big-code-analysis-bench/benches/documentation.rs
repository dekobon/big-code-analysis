//! Criterion measurements over the same registry as the source scaling gate.

use big_code_analysis_bench::cli::HARNESS_ERROR;
use big_code_analysis_bench::documentation::{
    HarnessError, Parsed, Prepared, REGISTRY, SourceProbe,
};
use criterion::measurement::WallTime;
use criterion::{BenchmarkGroup, BenchmarkId, Criterion};

fn main() {
    let mut criterion = Criterion::default().configure_from_args();
    for probe in REGISTRY {
        let Some((group_name, name)) = probe.id.rsplit_once('/') else {
            die(format_args!(
                "invalid documentation benchmark ID: {}",
                probe.id
            ));
        };
        let mut group = criterion.benchmark_group(group_name);
        for size in probe.sizes {
            if let Err(error) = bench_cell(&mut group, name, probe, size) {
                die(format_args!("{} size {size}: {error}", probe.id));
            }
        }
        group.finish();
    }
    criterion.final_summary();
}

fn bench_cell(
    group: &mut BenchmarkGroup<'_, WallTime>,
    name: &str,
    probe: &SourceProbe,
    size: usize,
) -> Result<(), HarnessError> {
    let parsed = Parsed::new(probe, size)?;
    let index = parsed.collect(probe)?;
    let prepared = Prepared::new(probe, size, &parsed, &index)?;
    group.bench_function(BenchmarkId::new(name, size), |bencher| {
        bencher.iter(|| {
            if let Err(error) = prepared.execute() {
                die(format_args!("{} size {size}: {error}", probe.id));
            }
        });
    });
    Ok(())
}

fn die(message: impl std::fmt::Display) -> ! {
    eprintln!("{message}");
    std::process::exit(i32::from(HARNESS_ERROR))
}
