# Why the search results are correct

The search returns the same set of strips as the original implementation, each
once. Three things differ on purpose:

- The **order** of enumerated strips is different.
- An **existence** check may return any valid strip, and a different one on
  each run, as several searches race.
- If two faces have **several common covers** (here only the
  `int_partitions_ref_*` files, from 6 on), each is a different bridge and
  gives different strips. The original used only one of them, so its counts
  depended on how the faces were numbered.

## Layer search (`src/layer_search.rs`)

1. **Closed gaps.** Placed faces are distinct and never bridges, and the bridge
   sequence itself is valid. So a layer is invalid exactly when a nonempty gap
   splits a run of equal bridges; those gaps are closed from the start. A
   single run around the whole cycle may be split once, so there the search
   runs once per gap.
2. **Look-ahead.** A placement is dropped if two neighbours have no common
   cover, or if it splits a run of equal bridges one level up. The next layer
   would fail for the same reason. Off for the top level, and the run test is
   off if bridges are not unique.
3. **Urgent first.** A gap cannot be closed while a face is unplaced that fits
   into no later gap. Trying the faces with the earliest last gap first
   changes only the order.

## Existence (`src/race.rs`)

A strip found by the sweep search, local repair or the SAT solver is accepted only after
`sweep::to_strip` has checked it from scratch: every flag is a chain,
neighbouring flags differ in one face, and every face is visited in one
interval. "No strip" is reported only by the complete layer search, or by the
SAT solver on the full problem (not on the symmetric one).

## Differential evidence

`tests/support/rhombic_before.rs` is the original source, SHA-256:

```text
099284b0b885ae6ae02d5fe3e11a74789afeaf1f8dc919ae0c3a6baac3b31882
```

`tests/search_equivalence.rs` compares sorted strips, counts, existence and
partial completions with it wherever bridges are unique:

- two-level cover relations with up to three faces per level, including
  partial layers, and deeper posets with level sizes 1, a, b, 1;
- cube, simplex and grid families, tube posets of all 43 connected labeled
  graphs on two to four vertices, and small graph associahedra;
- every strip of representative repository inputs, including all 153,840
  linear and 20,640 cyclic Boolean-5 strips.

Where bridges are not unique, the linear counts are checked against a separate
brute-force count of flag sweeps, and all counts against renumbered copies of
the same poset.

Unit tests in `src/{sweep,repair,sat,race}.rs` compare each search with the full
enumeration, with all searches competing from the first step.

Run the tests with a runtime ceiling:

```sh
timeout 120s env RAYON_NUM_THREADS=8 cargo test --release --no-default-features --features sat \
  --lib --test search_equivalence -- --nocapture
```

`verify_worker.py` and its stored results compare exact worker output and date
from before the order changed; existence and enumeration output now differ.
