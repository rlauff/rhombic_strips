//! Time until a strip is found, for posets of any size. Prints one JSON line.
//!
//! `existence POSET linear|cyclic [SECONDS [FILE]]`: POSET is a lattice file or one of
//! `perm6`, `cube7`, `assoc5`, `boolean9`, ... (the number is n for permutations
//! of [n], else the dimension). The process ends with status 2 after SECONDS.
//! A strip that is found is written to FILE.
//! `RAYON_NUM_THREADS` sets the number of threads.
#[path = "families.rs"]
mod families;

use rhombic_strips::rhombic::find_strip;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The search or the time limit has ended, whichever was first.
static ENDED: AtomicBool = AtomicBool::new(false);

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [name, shape, rest @ ..] = &args[..] else {
        eprintln!("usage: existence POSET linear|cyclic [SECONDS [FILE]]");
        std::process::exit(1);
    };
    let cyclic = shape == "cyclic";
    let limit: f64 = rest.first().map_or(60.0, |s| s.parse().expect("invalid time limit"));
    let file = rest.get(1).cloned();
    let l = families::lattice(name);
    let start = Instant::now();
    let report = move |found: &str, faces: usize| {
        println!(
            "{}",
            serde_json::json!({"poset": args[0], "shape": args[1], "faces": faces, "found": found, "seconds": start.elapsed().as_secs_f64()})
        );
    };
    let faces = l.num_faces();
    let late = report.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs_f64(limit));
        if !ENDED.swap(true, Ordering::SeqCst) {
            late("timeout", faces);
            std::process::exit(2);
        }
    });
    let found = find_strip(&l, cyclic);
    if ENDED.swap(true, Ordering::SeqCst) {
        std::thread::park(); // the time limit is ending the process
    }
    match found {
        Some(strip) => {
            assert_eq!(strip.iter().map(Vec::len).sum::<usize>(), faces);
            report("yes", faces);
            if let Some(file) = file {
                let text = serde_json::to_string(&strip).expect("cannot serialize");
                if let Err(error) = std::fs::write(&file, &text) {
                    eprintln!("cannot write {file}: {error}\n{text}");
                    std::process::exit(3);
                }
            }
        }
        None => report("no", faces),
    }
}
