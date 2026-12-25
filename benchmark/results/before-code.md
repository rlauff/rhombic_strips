# Native PGO comparison

Run: 2026-10-11T10:36:36.384910+00:00

CPU: AMD Ryzen 7 260 w/ Radeon 780M Graphics. Toolchain: rustc 1.97.0 (2d8144b78 2026-07-07).

Search time excludes parsing, rayon startup, process startup, and worker progress-timer waits.
Both builds use the existing release settings; only PGO differs. No CPU-specific flags or LTO added.
Warm-ups precede randomized, paired measurements. Counts must match on every run.
Intervals are paired bootstrap 95% intervals for the ratio of medians; they do not include systematic machine noise.

| Workload | Profile input? | Iterations | Release ms | PGO ms | Speedup | 95% interval |
|---|---|---:|---:|---:|---:|---|
| boolean_5/count/linear/1t | yes | 1 | 517.55 | 453.61 | 1.141x | 1.129–1.150x |
| boolean_5/count/linear/8t | yes | 1 | 521.76 | 458.01 | 1.139x | 1.127–1.152x |
| boolean_5/count/cyclic/1t | yes | 6 | 397.71 | 346.60 | 1.147x | 1.137–1.157x |
| boolean_5/count/cyclic/8t | yes | 6 | 399.74 | 345.40 | 1.157x | 1.137–1.164x |
| cube3d/sequential/linear/1t | yes | 154 | 344.18 | 296.53 | 1.161x | 1.143–1.170x |
| cube3d/sequential/cyclic/1t | yes | 2735 | 351.90 | 296.92 | 1.185x | 1.156–1.203x |
| cube3d/exists/linear/1t | yes | 27043 | 341.53 | 327.47 | 1.043x | 1.020–1.077x |
| cube3d/exists/linear/8t | yes | 2507 | 473.17 | 396.86 | 1.192x | 0.942–1.192x |
| int_partitions_ref_10/count/linear/1t | yes | 2 | 602.40 | 540.98 | 1.114x | 1.107–1.138x |
| int_partitions_ref_10/count/linear/8t | yes | 2 | 598.99 | 539.76 | 1.110x | 1.090–1.127x |
| int_partitions_ref_10/count/cyclic/1t | yes | 13 | 347.23 | 313.03 | 1.109x | 1.101–1.126x |
| int_partitions_ref_10/count/cyclic/8t | yes | 13 | 347.53 | 313.53 | 1.108x | 1.075–1.115x |
| prod_of_claws_33/count/linear/1t | yes | 499 | 351.18 | 296.89 | 1.183x | 1.174–1.199x |
| prod_of_claws_33/count/linear/8t | yes | 469 | 339.51 | 281.21 | 1.207x | 1.183–1.224x |
| grid_224/count/linear/1t | held out | 118 | 350.86 | 309.14 | 1.135x | 1.128–1.163x |
| grid_224/count/linear/8t | held out | 118 | 353.49 | 312.75 | 1.130x | 1.115–1.149x |
| fence_distributed_7/count/linear/1t | held out | 291 | 355.02 | 304.07 | 1.168x | 1.135–1.178x |
| fence_distributed_7/count/linear/8t | held out | 290 | 356.75 | 305.49 | 1.168x | 1.144–1.174x |
| fence_distributed_7/count/cyclic/1t | held out | 2119 | 343.26 | 291.36 | 1.178x | 1.164–1.200x |
| fence_distributed_7/count/cyclic/8t | held out | 2157 | 354.02 | 301.31 | 1.175x | 1.160–1.235x |

Equal-weight geometric mean (1 threads): **1.141x**. This weights each workload equally, not by production frequency.

Equal-weight geometric mean (8 threads): **1.154x**. This weights each workload equally, not by production frequency.

Production worker validation: **8/8** optimized responses match baseline (count, existence, capped enumeration).

Calibration and rejected workloads are recorded in latest.json. Each subprocess has a timeout.
The optimized worker is target/pgo/optimized/<host>/release/strip_stream.
Profiles are local build artifacts; regenerate them when the toolchain or source changes.
