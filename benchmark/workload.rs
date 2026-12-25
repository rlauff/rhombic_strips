//! Headless workload for profiling and timing the shared strip-search core.
use std::hint::black_box;

use rhombic_strips::{lattice::Lattice, rhombic};

fn main() -> Result<(), String> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.len() != 4 {
        return Err(
            "usage: pgo_workload LATTICE count|sequential|exists linear|cyclic ITERATIONS".into(),
        );
    }
    let cyclic = match args[2].as_str() {
        "linear" => false,
        "cyclic" => true,
        _ => return Err("expected linear or cyclic".into()),
    };
    let iterations: usize = args[3].parse().map_err(|_| "invalid iteration count")?;
    if iterations == 0 {
        return Err("iterations must be positive".into());
    }
    let lattice = Lattice::from_file(&args[0])?;
    // Start rayon before timing, including when measuring sequential enumeration.
    rayon::ThreadPoolBuilder::new()
        .build_global()
        .map_err(|e| e.to_string())?;
    let start = std::time::Instant::now();
    let mut result = None;
    for _ in 0..iterations {
        let value = match args[1].as_str() {
            "count" => rhombic::count_strips(black_box(&lattice), cyclic),
            "sequential" => rhombic::strips(black_box(&lattice), cyclic).count(),
            "exists" => usize::from(rhombic::strip_exists(black_box(&lattice), cyclic)),
            _ => return Err("expected count, sequential or exists".into()),
        };
        if result.is_some_and(|previous| previous != value) {
            return Err("search result changed between iterations".into());
        }
        result = Some(black_box(value));
    }
    println!(
        "{}",
        serde_json::json!({
            "result": result.unwrap(),
            "iterations": iterations,
            "seconds": start.elapsed().as_secs_f64(),
        })
    );
    Ok(())
}
