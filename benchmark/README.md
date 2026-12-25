# Existence on large posets

What matters most is how soon a strip of a large poset is found. That is not
part of the profile-guided experiment below; its inputs are far too small.

```sh
cargo run --release --example existence -- perm6 linear 600
```

prints one JSON line with the time until a strip was found. The first argument
is a lattice file or a family with its size: `cube8`, `perm6` (permutations of
[6]), `assoc6`, `boolean9`, ... `RAYON_NUM_THREADS` sets the number of
threads. The searches are random and times vary by a factor of three or more,
so compare several runs.

A fourth argument names a file for the strip, as JSON: the faces of every level
in order. After the time limit the process ends with status 2.

# Native profile-guided optimization

Run from the repository root:

```sh
rustup component add llvm-tools-preview
python3 benchmark/pgo.py
```

Only the LLVM tools matching the active Rust toolchain and Python 3's standard
library are needed. The runner builds the existing release configuration,
calibrates the workloads, builds an instrumented version, collects and merges
profiles, builds with `-Cprofile-use`, and compares the two builds. It also
builds and trains the headless production `strip_stream` worker with the same
flags, then checks its count, existence, and capped-enumeration responses
against the baseline. Some cold functions may still produce missing-profile
warnings; those diagnostics are retained in the build log.

The Rust example lives in `benchmark/workload.rs`. It calls the existing search
functions without changing their algorithms. Parsing and rayon initialization
happen before its timer. This avoids the streaming worker's one-second ticker
join masking short searches. Results measure the shared native search core,
not browser/wasm execution or end-to-end network requests.

## Runtime budgets

`workloads.json` lists deliberately small inputs across several lattice
families, linear/cyclic searches, parallel counting, sequential enumeration,
and existence checks. `train: false` inputs are withheld from profile training.

Before training or repeated measurement, each workload is screened with a
single iteration and a hard subprocess timeout. Cases exceeding one quarter
of the timeout in a single search are rejected. The iteration count is then
calibrated and verified to target 0.35 seconds per sample. Each subsequent
process, including profile training, has a five-second wall-time limit. A
timeout aborts the experiment instead of allowing an unbounded run.

Initial screening showed `boolean_6`, `fence_distributed_9`, and
`fence_distributed_12` exceeding three seconds for a single search in both
linear and cyclic modes. They are intentionally excluded from repeated
benchmarks. See `screening.json` for the initial measurements.

The `pointed_*` lattices are pointed tube posets P_r(G) of graphs on 7 to 9
vertices (the name gives vertex count, graph number and root), and
`permutahedron_4` is the face lattice of the 3-dimensional permutahedron
without the empty face. They were chosen to take 0.1 to 0.5 s with closed
dead gaps, so speedups against older code on them are biased upwards.

The defaults use nine paired samples and both one and eight rayon threads.
The sequential workload is measured once, with the first thread setting.
Short cases repeat in-process so useful work dominates the measurement.
Search results must agree across baseline, instrumented, and optimized
builds. Measurement order is randomized within each pair after warm-ups.

To adjust the budget or thread count:

```sh
python3 benchmark/pgo.py --threads 1 8 --samples 9 --sample-seconds 0.35 --timeout 5
```

Machine load, scheduling, CPU boost, and power settings can still affect
results. The report includes all raw samples and paired bootstrap intervals.
An equal-weight aggregate describes this workload set, not an assumed
production workload distribution.

## Artifacts

- `benchmark/results/latest.md`: readable speed comparison.
- `benchmark/results/latest.json`: samples, counts, calibration, compiler
  versions, build durations, profile summary, and repository revision/status.
- `target/pgo/{baseline,instrumented,optimized}/`: separate Cargo builds.
- `target/pgo/*-build.log`: build logs, including PGO diagnostics.
- `target/pgo/profiles-*/`: unique raw and merged profiles for each run.

The optimized production worker is
`target/pgo/optimized/<host-triple>/release/strip_stream`. Release defaults are
preserved: this experiment adds neither LTO nor `target-cpu=native`, so the
comparison isolates PGO. Profiles depend on the source and compiler; rerun
the experiment after changes. The normal release build remains available.

To run a single workload manually:

```sh
RAYON_NUM_THREADS=1 cargo run --release --no-default-features \
  --example pgo_workload -- lattices/boolean_5 count linear 1
```

## Code optimization comparison and correctness

The pre-change report is preserved in `results/before-code.md` and JSON.
To compare code changes with PGO on both versions, save the old workload
binary before editing, then run:

```sh
python3 benchmark/pgo.py --reference target/pgo/before-code/pgo-workload
```

The saved binary must come from the same toolchain and machine settings. Its
SHA-256 is recorded in the new report. Both PGO versions and the new ordinary
release binary are measured together, with identical iteration counts and
randomized order. The new code always gets freshly collected profiles.

The behavior-preservation arguments and differential coverage are documented
in [`equivalence.md`](equivalence.md). To compare bounded worker responses:

```sh
python3 benchmark/verify_worker.py \
  --before target/pgo/before-code/pgo-strip_stream \
  --after target/pgo/optimized/x86_64-unknown-linux-gnu/release/strip_stream
```
