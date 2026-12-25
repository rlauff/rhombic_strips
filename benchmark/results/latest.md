# Native PGO Profile & Runtime (Optimized Build)

Run: 2026-12-16T14:39:35.601349+00:00

CPU: AMD Ryzen 7 260 w/ Radeon 780M Graphics. Toolchain: rustc 1.97.0 (2d8144b78 2026-07-07).

Search time excludes parsing, rayon startup, process startup, and worker progress-timer waits.

| Workload | Profile input? | Iterations | PGO ms |
|---|---|---:|---:|
| boolean_5/count/linear/1t | yes | 2 | 618.78 |
| boolean_5/count/linear/8t | yes | 2 | 629.65 |
| boolean_5/count/cyclic/1t | yes | 9 | 369.55 |
| boolean_5/count/cyclic/8t | yes | 9 | 366.25 |
| cube4d/exists/linear/1t | yes | 44 | 297.03 |
| cube4d/exists/linear/8t | yes | 3 | 394.70 |
| int_partitions_ref_10/count/cyclic/1t | yes | 25 | 335.44 |
| int_partitions_ref_10/count/cyclic/8t | yes | 26 | 347.87 |
| fence_distributed_7/count/cyclic/1t | held out | 2024 | 221.89 |
| fence_distributed_7/count/cyclic/8t | held out | 478 | 53.54 |

Production worker validation: **8/8** optimized responses match.

The optimized worker is target/pgo/optimized/<host>/release/strip_stream.
