//! Strips by local repair.
//!
//! Like the [sweep search](crate::sweep) this looks for a path of flags that
//! enters every face once, but it keeps a whole path that enters some faces
//! too often or never, and improves it step by step (simulated annealing).
//! The main step: the flags that differ from a given one only on two
//! neighbouring levels form a cycle, so a piece of the path inside it can
//! take the other way round. For a polytope, these are facet-Hamiltonian
//! paths in the omnitruncation, rerouted around its 2-faces.

use std::collections::{HashMap, VecDeque};

use crate::lattice::{FaceId, Lattice};
use crate::rhombic::Strip;
use crate::sweep::{random_flag, replacements, to_strip, unroll, Flag, Rng, Symmetries, Symmetry};

const NONE: usize = usize::MAX;
/// Steps of one annealing run, some 25 s. Many short runs are far worse: with
/// 4 M steps the 5-cube is solved in 1 of 12 tries of two minutes, with 160 M in
/// all of them.
const RUN: u64 = 160 << 20;
const HOTTEST: f64 = 0.375;
const COLDEST: f64 = 0.125;
/// Do not look further than this for a path from a flag to its image.
const MAX_FLAGS: usize = 300_000;

/// There must be at most one way to replace a face of a flag.
pub(crate) fn is_repairable(l: &Lattice) -> bool {
    let top = l.dim();
    l.faces().all(|(_, f)| {
        (f.dim() != 1 || f.downset().len() <= 2)
            && (f.dim() + 1 != top || f.upset().len() <= 2)
            && {
                let mut above: Vec<FaceId> =
                    f.upset().iter().flat_map(|&u| l.face(u).upset()).copied().collect();
                above.sort_unstable();
                above.windows(3).all(|w| w[0] != w[2])
            }
    })
}

/// A path of flags as a doubly linked list.
#[derive(Default)]
struct Path {
    levels: usize,
    faces: Vec<FaceId>,
    prev: Vec<usize>,
    next: Vec<usize>,
    live: Vec<usize>,
    position: Vec<usize>,
    free: Vec<usize>,
    first: usize,
    last: usize,
}

impl Path {
    fn flag(&self, i: usize) -> &[FaceId] {
        &self.faces[i * self.levels..(i + 1) * self.levels]
    }
    fn add(&mut self) -> usize {
        let i = self.free.pop().unwrap_or_else(|| {
            self.faces.resize(self.faces.len() + self.levels, 0);
            self.prev.push(NONE);
            self.next.push(NONE);
            self.position.push(0);
            self.prev.len() - 1
        });
        self.position[i] = self.live.len();
        self.live.push(i);
        i
    }
    fn add_flag(&mut self, flag: &[FaceId]) -> usize {
        let i = self.add();
        self.faces[i * self.levels..(i + 1) * self.levels].copy_from_slice(flag);
        i
    }
    /// A copy of flag `i` with another face on level `r`.
    fn add_changed(&mut self, i: usize, (r, v): (usize, FaceId)) -> usize {
        let j = self.add();
        self.faces.copy_within(i * self.levels..(i + 1) * self.levels, j * self.levels);
        self.faces[j * self.levels + r] = v;
        j
    }
    fn remove(&mut self, i: usize) {
        let last = self.live.pop().unwrap();
        if last != i {
            self.live[self.position[i]] = last;
            self.position[last] = self.position[i];
        }
        self.free.push(i);
    }
    /// Make `j` follow `i`; `NONE` stands for the ends of the path.
    fn link(&mut self, i: usize, j: usize) {
        if i == NONE {
            self.first = j;
        } else {
            self.next[i] = j;
        }
        if j == NONE {
            self.last = i;
        } else {
            self.prev[j] = i;
        }
    }
    fn remove_between(&mut self, i: usize, j: usize) {
        let mut k = self.next[i];
        while k != j {
            let next = self.next[k];
            self.remove(k);
            k = next;
        }
        self.link(i, j);
    }
    /// Go from `i` to `j` by `moves`, where the last one arrives at `j`. If
    /// `i == j`, insert the closed walk.
    fn reroute(&mut self, i: usize, j: usize, moves: &[(usize, FaceId)]) {
        let (end, inner) = if i == j {
            (self.next[i], moves)
        } else {
            self.remove_between(i, j);
            (j, &moves[..moves.len() - 1])
        };
        let mut k = i;
        for &m in inner {
            let new = self.add_changed(k, m);
            self.link(k, new);
            k = new;
        }
        self.link(k, end);
    }
    /// The level on which flags `i` and `j` differ.
    fn changed_level(&self, i: usize, j: usize) -> usize {
        self.flag(i).iter().zip(self.flag(j)).position(|(a, b)| a != b).expect("repeated flag")
    }
}

struct Annealing {
    symmetry: Option<Symmetry>,
    path: Path,
    /// how often each face is entered, per orbit of the symmetry
    entered: Vec<i32>,
    /// sum of |entered - 1|
    cost: i32,
    step: u64,
    steps: u64,
}

pub(crate) struct Repairer<'a> {
    l: &'a Lattice,
    cyclic: bool,
    symmetries: &'a Symmetries,
    rng: Rng,
    runs: u64,
    run_length: u64,
    current: Option<Annealing>,
    /// levels with more than one face
    levels: Vec<usize>,
    orbit: Vec<FaceId>,
    removed: Vec<FaceId>,
    moves: Vec<(usize, FaceId)>,
}

impl<'a> Repairer<'a> {
    /// The lattice must be sweepable and [repairable](is_repairable).
    pub(crate) fn new(
        l: &'a Lattice,
        cyclic: bool,
        symmetries: &'a Symmetries,
        seed: u64,
    ) -> Self {
        Repairer {
            l,
            cyclic,
            symmetries,
            rng: Rng::new(seed),
            runs: 0,
            run_length: RUN,
            current: None,
            levels: (0..=l.dim()).filter(|&r| l.level(r).len() > 1).collect(),
            orbit: vec![],
            removed: vec![],
            moves: vec![],
        }
    }

    fn other(&self, flag: &[FaceId], r: usize) -> Option<FaceId> {
        replacements(self.l, flag, r).next()
    }

    /// Shortest path from `flag` to its image.
    fn path_to_image(&self, flag: &Flag, s: &Symmetry) -> Option<Vec<Flag>> {
        let goal: Flag = flag.iter().map(|&f| s.map[f]).collect();
        let mut before: HashMap<Flag, Flag> = HashMap::from([(flag.clone(), flag.clone())]);
        let mut queue = VecDeque::from([flag.clone()]);
        while let Some(x) = queue.pop_front() {
            if x == goal {
                let mut path = vec![x];
                while path[path.len() - 1] != *flag {
                    path.push(before[&path[path.len() - 1]].clone());
                }
                path.reverse();
                return Some(path);
            }
            if before.len() > MAX_FLAGS {
                return None;
            }
            for &r in &self.levels {
                if let Some(v) = self.other(&x, r) {
                    let mut y = x.clone();
                    y[r] = v;
                    if !before.contains_key(&y) {
                        before.insert(y.clone(), x.clone());
                        queue.push_back(y);
                    }
                }
            }
        }
        None
    }

    fn start(&mut self) -> Annealing {
        self.runs += 1;
        let flag = random_flag(self.l, &mut self.rng);
        let mut flags = vec![flag.clone()];
        // not every strip is symmetric
        let mut symmetry = None;
        if self.cyclic && self.runs % 2 == 0 {
            if let Some(s) = self.symmetries.pick(&mut self.rng) {
                if let Some(path) = self.path_to_image(&flag, &s) {
                    flags = path;
                    symmetry = Some(s);
                }
            }
        }
        let n = self.l.num_faces();
        self.orbit = symmetry.as_ref().map_or_else(|| (0..n).collect(), |s| s.orbits());
        let mut path = Path { levels: flag.len(), first: NONE, last: NONE, ..Path::default() };
        let mut entered = vec![0; n];
        if !self.cyclic {
            flag.iter().for_each(|&f| entered[f] = 1);
        }
        for f in &flags {
            let (last, new) = (path.last, path.add_flag(f));
            path.link(last, new);
            path.link(new, NONE);
            if last != NONE {
                entered[self.orbit[f[path.changed_level(last, new)]]] += 1;
            }
        }
        let counts = |&f: &FaceId| self.orbit[f] == f && self.l.level(self.l.face(f).dim()).len() > 1;
        let cost = (0..n).filter(counts).map(|f| (entered[f] - 1i32).abs()).sum();
        Annealing { symmetry, path, entered, cost, step: 0, steps: self.run_length }
    }

    /// Do `steps` steps. Continues where the previous call stopped.
    pub(crate) fn advance(&mut self, steps: usize) -> Option<Strip> {
        if self.levels.is_empty() {
            return None;
        }
        let mut run = match self.current.take() {
            Some(run) if run.step < run.steps => run,
            _ => self.start(),
        };
        for _ in 0..steps {
            if run.cost == 0 {
                let mut flags = vec![];
                let mut i = run.path.first;
                while i != NONE {
                    flags.push(run.path.flag(i).to_vec());
                    i = run.path.next[i];
                }
                return to_strip(self.l, &unroll(flags, run.symmetry.as_ref()), self.cyclic);
            }
            run.step += 1;
            self.step(&mut run);
        }
        self.current = Some(run);
        None
    }

    /// Account for entering the faces of `moves` instead of `removed`.
    fn accept(&mut self, run: &mut Annealing) -> bool {
        let change = |entered: &mut [i32], f: FaceId, by: i32| {
            let c = &mut entered[self.orbit[f]];
            let before = (*c - 1).abs();
            *c += by;
            (*c - 1).abs() - before
        };
        let mut delta = 0;
        for &f in &self.removed {
            delta += change(&mut run.entered, f, -1);
        }
        for &(_, f) in &self.moves {
            delta += change(&mut run.entered, f, 1);
        }
        let heat = HOTTEST + (COLDEST - HOTTEST) * run.step as f64 / run.steps as f64;
        if delta <= 0 || self.rng.unit() < (-f64::from(delta) / heat).exp() {
            run.cost += delta;
            return true;
        }
        for &f in &self.removed {
            run.entered[self.orbit[f]] += 1;
        }
        for &(_, f) in &self.moves {
            run.entered[self.orbit[f]] -= 1;
        }
        false
    }

    fn random_level(&mut self) -> usize {
        self.levels[self.rng.below(self.levels.len())]
    }

    fn step(&mut self, run: &mut Annealing) {
        self.removed.clear();
        self.moves.clear();
        let i = run.path.live[self.rng.below(run.path.live.len())];
        match self.rng.below(16) {
            0 if self.cyclic => self.shift(run),
            0 => self.change_end(run),
            1..=2 => self.change_spur(run, i),
            3..=7 => self.swap(&mut run.path, i),
            _ => self.go_other_way(run, i),
        }
    }

    /// Cut the closed path one flag later.
    fn shift(&mut self, run: &mut Annealing) {
        let (first, last) = (run.path.first, run.path.last);
        if first == last {
            return;
        }
        let second = run.path.next[first];
        let image: Flag = match &run.symmetry {
            None => run.path.flag(second).to_vec(),
            Some(s) => run.path.flag(second).iter().map(|&f| s.map[f]).collect(),
        };
        run.path.link(NONE, second);
        run.path.remove(first);
        let new = run.path.add_flag(&image);
        run.path.link(last, new);
        run.path.link(new, NONE);
    }

    /// Linear case: lengthen or shorten the path at one end.
    fn change_end(&mut self, run: &mut Annealing) {
        let front = self.rng.below(2) == 0;
        let end = if front { run.path.first } else { run.path.last };
        if self.rng.below(2) == 0 {
            let r = self.random_level();
            let Some(v) = self.other(run.path.flag(end), r) else { return };
            self.moves.push((r, v));
            if self.accept(run) {
                let new = run.path.add_changed(end, (r, v));
                if front {
                    run.path.link(new, end);
                    run.path.link(NONE, new);
                } else {
                    run.path.link(end, new);
                    run.path.link(new, NONE);
                }
            }
        } else if run.path.first != run.path.last {
            let inner = if front { run.path.next[end] } else { run.path.prev[end] };
            self.removed.push(run.path.flag(end)[run.path.changed_level(end, inner)]);
            if self.accept(run) {
                if front {
                    run.path.link(NONE, inner);
                } else {
                    run.path.link(inner, NONE);
                }
                run.path.remove(end);
            }
        }
    }

    /// Insert or remove a detour to a neighbour and back.
    fn change_spur(&mut self, run: &mut Annealing, i: usize) {
        if self.rng.below(2) == 0 {
            let r = self.random_level();
            let Some(v) = self.other(run.path.flag(i), r) else { return };
            self.moves.extend([(r, v), (r, run.path.flag(i)[r])]);
            if self.accept(run) {
                run.path.reroute(i, i, &self.moves);
            }
            return;
        }
        let j = run.path.next[i];
        if j == NONE || run.path.next[j] == NONE {
            return;
        }
        let k = run.path.next[j];
        if run.path.flag(i) == run.path.flag(k) {
            let r = run.path.changed_level(i, j);
            self.removed.extend([run.path.flag(j)[r], run.path.flag(i)[r]]);
            if self.accept(run) {
                let after = run.path.next[k];
                run.path.remove(j);
                run.path.remove(k);
                run.path.link(i, after);
            }
        }
    }

    /// Exchange two moves on levels that do not touch.
    fn swap(&mut self, path: &mut Path, i: usize) {
        let j = path.next[i];
        if j == NONE || path.next[j] == NONE {
            return;
        }
        let k = path.next[j];
        let (r, s) = (path.changed_level(i, j), path.changed_level(j, k));
        if r.abs_diff(s) > 1 {
            path.faces[j * path.levels + r] = path.flag(i)[r];
            path.faces[j * path.levels + s] = path.flag(k)[s];
        }
    }

    /// Follow the path from `i` while only levels r and r+1 change, then
    /// replace that piece by the other way around the cycle.
    fn go_other_way(&mut self, run: &mut Annealing, i: usize) {
        let r = self.random_level();
        if !self.levels.contains(&(r + 1)) {
            return;
        }
        let path = &run.path;
        let mut j = i;
        let (mut first_level, mut last_level) = (NONE, NONE);
        for _ in 0..self.rng.below(12) {
            let k = path.next[j];
            if k == NONE {
                break;
            }
            let level = path.changed_level(j, k);
            if level < r || level > r + 1 || level == last_level || path.flag(k) == path.flag(i) {
                break;
            }
            if j == i {
                first_level = level;
            }
            self.removed.push(path.flag(k)[level]);
            last_level = level;
            j = k;
        }
        let mut level =
            if i == j { r + self.rng.below(2) } else { 2 * r + 1 - first_level };
        let (from, to) = (path.flag(i), path.flag(j));
        // faces below and above stay the same, so a window of levels will do
        let low = r.saturating_sub(1);
        let mut window = [0; 4];
        let high = (r + 3).min(path.levels);
        let window = &mut window[..high - low];
        window.copy_from_slice(&from[low..high]);
        loop {
            let Some(v) = self.other_in_window(window, low, level) else { return };
            window[level - low] = v;
            self.moves.push((level, v));
            level = 2 * r + 1 - level;
            if *window == to[low..high] {
                break;
            }
            if self.moves.len() > self.l.num_faces() {
                return;
            }
        }
        if self.accept(run) {
            run.path.reroute(i, j, &self.moves);
        }
    }

    /// `other` for a piece of a flag that starts at level `low`.
    fn other_in_window(&self, window: &[FaceId], low: usize, r: usize) -> Option<FaceId> {
        let at = |d: usize| window[d - low];
        let pool = if r < self.l.dim() { self.l.face(at(r + 1)).downset() } else { self.l.level(r) };
        pool.iter().copied().find(|&v| {
            v != at(r) && (r == 0 || self.l.face(v).downset().contains(&at(r - 1)))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rhombic::strips;
    use crate::sweep::is_sweepable;
    use crate::sweep::tests::small_lattices;

    #[test]
    fn repaired_paths_are_strips_of_the_layer_search() {
        let mut tested = 0;
        for (name, l) in small_lattices() {
            assert!(is_sweepable(&l));
            if !is_repairable(&l) {
                continue;
            }
            for cyclic in [false, true] {
                let mut all: Vec<Strip> = strips(&l, cyclic).collect();
                all.sort();
                let symmetries = Symmetries::default();
                let mut repairer = Repairer::new(&l, cyclic, &symmetries, 1);
                repairer.run_length = 1 << 18;
                let found: Vec<Strip> =
                    (0..200).filter_map(|_| repairer.advance(10_000)).collect();
                assert_eq!(found.is_empty(), all.is_empty(), "{name} cyclic={cyclic}");
                for strip in found {
                    assert!(all.binary_search(&strip).is_ok(), "{name} {strip:?}");
                }
                tested += 1;
            }
        }
        assert!(tested > 8, "{tested}");
    }

    /// The bookkeeping must match the path after any number of steps.
    #[test]
    fn counts_stay_consistent() {
        let l = Lattice::from_file("lattices/cube4d").unwrap();
        for (cyclic, symmetries) in [
            (false, Symmetries::default()),
            (true, Symmetries::default()),
            (true, Symmetries::find(&l)),
        ] {
            let mut repairer = Repairer::new(&l, cyclic, &symmetries, 3);
            repairer.run_length = 1 << 14;
            for _ in 0..300 {
                if repairer.advance(997).is_some() {
                    continue;
                }
                let run = repairer.current.as_ref().unwrap();
                let mut entered = vec![0; l.num_faces()];
                let mut i = run.path.first;
                if !cyclic {
                    run.path.flag(i).iter().for_each(|&f| entered[f] = 1);
                }
                let mut length = 1;
                while run.path.next[i] != NONE {
                    let j = run.path.next[i];
                    assert_eq!(run.path.prev[j], i);
                    let r = run.path.changed_level(i, j);
                    let f = run.path.flag(j)[r];
                    assert_eq!(repairer.other(run.path.flag(i), r), Some(f));
                    entered[repairer.orbit[f]] += 1;
                    (i, length) = (j, length + 1);
                }
                assert_eq!(i, run.path.last);
                assert_eq!(length, run.path.live.len());
                assert_eq!(entered, run.entered);
                if cyclic {
                    let first = run.path.flag(run.path.first).to_vec();
                    let image = match &run.symmetry {
                        Some(s) => first.iter().map(|&f| s.map[f]).collect(),
                        None => first,
                    };
                    assert_eq!(run.path.flag(i), image);
                }
            }
        }
    }
}
