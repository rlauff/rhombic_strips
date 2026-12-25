//! Existence check as a race between searches with different strengths:
//!
//! * the layer search with look-ahead, which is the only one of the first two
//!   that can prove that no strip exists,
//! * the [beam search](crate::beam), which finds strips of large posets far
//!   faster, and which on the largest ones [grows](crate::beam) a single sweep,
//! * [local repair](crate::repair) of almost-strips, which joins after a while
//!   and wins on some posets where the others struggle, and
//! * one thread with a SAT solver (feature `sat`), which can do both and is
//!   sometimes much faster than either, unpredictably.
//!
//! Easy instances are settled by the layer search before the others start.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::beam::{Board, Orbits, Seeker};
use crate::lattice::Lattice;
use crate::layer_search::{Hook, Successors};
use crate::repair::{is_repairable, Repairer};
use crate::rhombic::Strip;
use crate::sweep::{is_sweepable, Symmetries};

/// Layer-search steps before the other searches join.
const HEAD_START: usize = 1 << 16;
/// So long the layer search gets half of the time, later in every other worker
/// only a tenth.
const LAYER_SEARCH_FIRST: Duration = Duration::from_secs(4);
/// Layer-search steps before looking whether it is the beam's turn.
const STEPS_PER_LOOK: usize = 1000;
/// Local repair needs long runs to be of use, so it joins late, as one thread
/// on top of the others.
const REPAIR_DELAY: Duration = Duration::from_secs(2);

#[derive(Default)]
pub(crate) struct Finish {
    /// somebody has the answer
    pub(crate) done: AtomicBool,
    strip: Mutex<Option<Strip>>,
}

impl Finish {
    pub(crate) fn found(&self, strip: Strip) {
        let mut slot = self.strip.lock().unwrap();
        if !self.done.swap(true, Relaxed) {
            *slot = Some(strip);
        }
    }
    #[cfg(all(test, feature = "sat"))]
    pub(crate) fn into_strip(self) -> Option<Strip> {
        self.strip.into_inner().unwrap()
    }
    pub(crate) fn none_exists(&self) {
        self.done.store(true, Relaxed);
    }
    pub(crate) fn is_done(&self) -> bool {
        self.done.load(Relaxed)
    }
}

/// Extend `strip` to all levels. `false` if impossible or aborted.
fn extend(strip: &mut Strip, l: &Lattice, cyclic: bool, hook: Hook) -> bool {
    let dim = strip.len();
    if dim > l.dim() {
        return true;
    }
    for layer in Successors::new(&strip[dim - 1], l, cyclic, dim < l.dim(), Some(hook)) {
        strip.push(layer);
        if extend(strip, l, cyclic, hook) {
            return true;
        }
        strip.pop();
    }
    false
}

pub(crate) fn find_strip(l: &Lattice, cyclic: bool) -> Option<Strip> {
    race(l, cyclic, HEAD_START)
}

fn repair(l: &Lattice, cyclic: bool, symmetries: &Symmetries, finish: &Finish) {
    let start = Instant::now();
    while start.elapsed() < REPAIR_DELAY {
        if finish.is_done() {
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    let mut repairer = Repairer::new(l, cyclic, symmetries, 0);
    while !finish.is_done() {
        if let Some(strip) = repairer.advance(20_000) {
            finish.found(strip);
        }
    }
}

/// Microseconds of `time` for searches other than the layer search: half at
/// first, but in a long race almost all, except in every other worker.
fn seeking_share(time: Duration, worker: usize) -> u128 {
    if worker % 2 == 0 {
        return time.as_micros() / 2;
    }
    let first = time.min(LAYER_SEARCH_FIRST).as_micros();
    first / 2 + (time.as_micros() - first) * 9 / 10
}

fn race(l: &Lattice, cyclic: bool, head_start: usize) -> Option<Strip> {
    // Inside a rayon pool the other cores are already busy.
    let threads =
        if rayon::current_thread_index().is_some() { 1 } else { rayon::current_num_threads() };
    let finish = Finish::default();

    // head start: layer search alone
    let steps = AtomicUsize::new(0);
    let gave_up = || finish.is_done() || steps.fetch_add(1, Relaxed) >= head_start;
    let mut paths = l.ham_paths(cyclic);
    while let Some(path) = paths.next_unless(&gave_up) {
        let mut strip = vec![path];
        if extend(&mut strip, l, cyclic, &gave_up) {
            return Some(strip);
        }
    }
    if steps.load(Relaxed) < head_start {
        return None;
    }

    let sweepable = is_sweepable(l);
    let symmetries = Symmetries::default();
    let board = if sweepable { Board::new(l) } else { None };
    let orbits = board.as_ref().map(|b| Orbits::new(b, None));
    #[cfg(feature = "sat")]
    let sat = threads > 1 && sweepable && crate::sat::is_encodable(l, cyclic);
    #[cfg(not(feature = "sat"))]
    let sat = false;
    let workers = threads - usize::from(sat);

    let seeds = l.ham_path_seeds(cyclic, workers * 16);
    let open = AtomicUsize::new(seeds.len());
    let seeds = Mutex::new(seeds.into_iter());
    std::thread::scope(|scope| {
        #[cfg(feature = "sat")]
        if sat {
            scope.spawn(|| crate::sat::search(l, cyclic, &symmetries, &finish));
        }
        if threads > 1 && sweepable && is_repairable(l) {
            scope.spawn(|| repair(l, cyclic, &symmetries, &finish));
        }
        for id in 0..workers {
            let (seeds, open, finish, symmetries) = (&seeds, &open, &finish, &symmetries);
            let (board, orbits) = (&board, &orbits);
            let work = move || {
                let seeker = board.as_ref().zip(orbits.as_ref()).map(|(b, q)| {
                    Mutex::new(Seeker::new(l, b, q, cyclic, symmetries, id, workers))
                });
                let begin = Instant::now();
                let seeking = AtomicU64::new(0); // microseconds
                let seek = || {
                    let Some(seeker) = &seeker else { return };
                    let start = Instant::now();
                    if let Some(strip) = seeker.lock().unwrap().run(|| finish.is_done()) {
                        finish.found(strip);
                    }
                    seeking.fetch_add(start.elapsed().as_micros() as u64, Relaxed);
                };
                let steps = AtomicUsize::new(0);
                let hook = || {
                    if steps.fetch_add(1, Relaxed) % STEPS_PER_LOOK == STEPS_PER_LOOK - 1
                        && u128::from(seeking.load(Relaxed)) <= seeking_share(begin.elapsed(), id)
                    {
                        seek();
                    }
                    finish.is_done()
                };
                loop {
                    let next = seeds.lock().unwrap().next();
                    let Some(mut paths) = next else { break };
                    while let Some(path) = paths.next_unless(&hook) {
                        let mut strip = vec![path];
                        if extend(&mut strip, l, cyclic, &hook) {
                            finish.found(strip);
                        }
                    }
                    if finish.is_done() {
                        return; // the search may have been cut short
                    }
                    // all seeds exhausted: there is no strip
                    if open.fetch_sub(1, Relaxed) == 1 {
                        finish.none_exists();
                    }
                }
                // no layer search left for this worker
                while seeker.is_some() && !finish.is_done() {
                    seek();
                }
            };
            if id + 1 == workers {
                work(); // the calling thread takes part
            } else {
                scope.spawn(work);
            }
        }
    });
    finish.strip.into_inner().unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rhombic::strips;
    use crate::sweep::tests::small_lattices;

    /// Without a head start all searches compete, also where no strip exists.
    #[test]
    fn every_finisher_gives_the_right_answer() {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(4).build().unwrap();
        for (name, l) in small_lattices() {
            for cyclic in [false, true] {
                let mut all: Vec<Strip> = strips(&l, cyclic).collect();
                all.sort();
                for _ in 0..50 {
                    for threads in [1, 4] {
                        let found = if threads == 1 {
                            pool.install(|| race(&l, cyclic, 0))
                        } else {
                            race(&l, cyclic, 0)
                        };
                        match found {
                            Some(s) => assert!(all.binary_search(&s).is_ok(), "{name} {cyclic}"),
                            None => assert!(all.is_empty(), "{name} {cyclic}"),
                        }
                    }
                }
            }
        }
    }
}
