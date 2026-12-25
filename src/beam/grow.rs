//! Growing a sweep and mending it.
//!
//! On large posets a beam runs into dead ends again and again, and most of the
//! work in front of them is lost. Here a single sweep is kept instead:
//!
//! 1. **Extend** it by a beam that may strand a few faces, that is, use up all
//!    of their rhombi, but only when there is no other way.
//! 2. **Mend** it at once: take a window of the sweep next to a stranded face
//!    and search it again, between the same two flags. As long as there are
//!    faces to come all around, this nearly always saves all faces.
//! 3. If part of the poset is cut off, go back to before that happened.
//!
//! When few faces are left, the sweep is ended (and closed, in the cyclic
//! case) without them. Windows of it are searched again until it has all faces.

use super::*;

/// A flag with bottom and top.
type FullFlag = Vec<u32>;

/// Width of the beam that extends the sweep. After failures it is up to
/// `2^MAX_WIDENING` times as wide.
const WIDTH: usize = 1000;
const MAX_WIDENING: u32 = 5;
/// Faces that one extension may strand.
const MAX_STRANDED: usize = 5;
/// An extension has failed if it is shorter than `MIN_GAIN` or if more than
/// `MAX_CUT_OFF` additional faces are cut off.
const MIN_GAIN: usize = 20;
const MAX_CUT_OFF: usize = 10;
/// Start over after this many failures without progress.
const MAX_FAILURES: usize = 6;
/// Stop mending after this many windows without progress.
const PATIENCE: usize = 20;
/// Width of the beam for a window. Every other window is twice as wide, every
/// fourth four times, and so on, up to `2^MAX_WINDOW_WIDENING` times.
const WINDOW_WIDTH: usize = 20;
const MAX_WINDOW_WIDENING: u32 = 8;
/// Windows have `MIN_WINDOW << k` moves for random `k < WINDOW_LENGTHS`.
const MIN_WINDOW: usize = 20;
const WINDOW_LENGTHS: usize = 6;
/// A window may lose so many moves for every face that is no longer stranded.
const MOVES_FOR_STRANDED: usize = 10;
/// End the sweep if at most this share of the faces, or `MIN_REST`, is left.
const REST: f64 = 0.01;
const MIN_REST: usize = 10;
/// How much a window prefers to skip faces at the side of the target.
const PULL: f64 = 8.0;
/// See [`Grower::center`].
const CENTRAL: f64 = 1.0;
/// Ordinary weight of a face while growing, to allow for fractions.
const CENTRAL_UNIT: f64 = 64.0;
/// Windows for two skipped faces are at most about this long.
const MAX_PAIR_DISTANCE: usize = 1500;

pub(super) struct Grower<'a> {
    b: &'a Board,
    q: &'a Orbits,
    cyclic: bool,
    /// Between searches, exactly the faces of the sweep are used up, and when
    /// completing also the skipped ones. While growing in the cyclic case, the
    /// first flag is `Closing`.
    beam: Beam<'a>,
    memory: Memory,
    sweep: Vec<FullFlag>,
    /// No window may begin before this position: the first flag is left there.
    home: usize,
    phase: Phase,
    windows: u32,
    /// Faces that were cut off before the current extension.
    cut_off_before: usize,
    /// Per face of the sweep: about where it is. May be some moves off. `NONE`
    /// for skipped faces.
    places: Vec<u32>,
}

enum Phase {
    Start,
    Growing(Growth),
    Completing(Completion),
}

/// Progress of the growth.
#[derive(Default)]
struct Growth {
    failures: usize,
    longest: usize,
    cut_off: usize,
    time: Duration,
}

struct Completion {
    skipped: Vec<u32>,
    /// fewest skipped faces so far, and the time since then
    fewest: usize,
    idle: Duration,
    patience: Duration,
}

/// The part of the sweep to search again. Without `to` its end is free.
#[derive(Clone, Copy)]
struct Window {
    from: usize,
    to: Option<usize>,
    width: usize,
    /// maximal number of moves
    limit: usize,
}

/// The outcome of a search.
type Found = Option<Vec<FullFlag>>;

impl<'a> Grower<'a> {
    pub(super) fn new(b: &'a Board, q: &'a Orbits, cyclic: bool, rng: &mut Rng) -> Self {
        Grower {
            b,
            q,
            cyclic,
            beam: Beam::new(b, q, cyclic, rng),
            memory: Memory::new(WINDOW_WIDTH),
            sweep: vec![],
            home: 0,
            phase: Phase::Start,
            windows: 0,
            cut_off_before: 0,
            places: vec![0; b.num_faces],
        }
    }

    /// Go on for about the given time. Returns the flags of a complete sweep.
    pub(super) fn run(
        &mut self,
        l: &Lattice,
        time: Duration,
        rng: &mut Rng,
        stop: &impl Fn() -> bool,
    ) -> Option<Vec<Flag>> {
        let start = Instant::now();
        while !stop() && start.elapsed() < time {
            let begin = Instant::now();
            self.phase = match std::mem::replace(&mut self.phase, Phase::Start) {
                Phase::Start => self.start(&random_flag(l, rng), rng, stop),
                Phase::Growing(mut growth) => {
                    if self.is_nearly_done() {
                        self.complete(growth.time, rng, stop)
                    } else if growth.failures > MAX_FAILURES {
                        Phase::Start
                    } else {
                        self.grow(&mut growth, rng, stop);
                        growth.time += begin.elapsed();
                        Phase::Growing(growth)
                    }
                }
                Phase::Completing(mut c) => {
                    if c.skipped.is_empty() {
                        return Some(self.whole());
                    }
                    self.mend_skipped(&mut c, rng, stop);
                    if c.skipped.len() < c.fewest {
                        c.fewest = c.skipped.len();
                        c.idle = Duration::ZERO;
                    } else {
                        c.idle += begin.elapsed();
                    }
                    if c.idle > c.patience { Phase::Start } else { Phase::Completing(c) }
                }
            };
        }
        None
    }

    /// Is it only a matter of a few skipped faces?
    pub(super) fn is_completing(&self) -> bool {
        matches!(self.phase, Phase::Completing(_))
    }

    fn is_nearly_done(&self) -> bool {
        let rest = (REST * self.size() as f64) as usize;
        self.beam.total <= rest.max(MIN_REST)
    }

    // ---- flags and faces ----

    /// Number of orbits.
    fn size(&self) -> usize {
        self.q.size.iter().sum()
    }

    fn orbit(&self, face: u32) -> u32 {
        self.q.orbit[face as usize]
    }

    /// All orbits, by their ids.
    fn orbits(&self) -> impl Iterator<Item = u32> + 'a {
        let q = self.q;
        (0..self.b.num_faces as u32).filter(|&v| q.orbit[v as usize] == v)
    }

    /// The power of the symmetry that maps the first flag to the last one.
    fn turn(&self) -> usize {
        let (first, last) = (&self.sweep[0], &self.sweep[self.sweep.len() - 1]);
        let r = (1..self.b.ranks - 1).find(|&r| self.b.levels[r].len() > 1);
        let power = |f: &FullFlag, r: usize| self.q.power[f[r] as usize];
        let k = self.q.order();
        r.map_or(0, |r| (power(last, r) + k - power(first, r)) % k) as usize
    }

    /// Let a closed sweep begin in the middle.
    fn rotate(&mut self) {
        let map = &self.q.powers[self.turn()];
        let image = |f: &FullFlag| f.iter().map(|&v| map[v as usize]).collect::<FullFlag>();
        let middle = self.sweep.len() / 2;
        let begin = self.sweep[1..=middle].iter().map(image).collect::<Vec<_>>();
        self.sweep.drain(..middle);
        self.sweep.extend(begin);
        self.note_places(0);
    }

    /// The flags of a complete sweep; with a symmetry, all around the cycle.
    fn whole(&self) -> Vec<Flag> {
        let mut flags: Vec<Flag> = self.sweep.iter().map(|f| self.inner(f)).collect();
        if self.q.order() > 1 {
            let map = &self.q.powers[self.turn()];
            for i in 0..(flags.len() - 1) * (self.q.order() as usize - 1) {
                flags.push(flags[i + 1].iter().map(|&f| map[f] as FaceId).collect());
            }
        }
        flags
    }

    fn inner(&self, flag: &FullFlag) -> Flag {
        flag[1..self.b.ranks - 1].iter().map(|&f| f as FaceId).collect()
    }

    fn full(&self, flags: Vec<Flag>) -> Vec<FullFlag> {
        let bottom = self.b.num_faces as u32 - 2;
        let full = |f: Flag| {
            let faces = f.into_iter().map(|f| f as u32);
            std::iter::once(bottom).chain(faces).chain([bottom + 1]).collect()
        };
        flags.into_iter().map(full).collect()
    }

    /// The orbits of the first flag, then those entered by each move. An orbit
    /// alone on its level is not listed again when it is left for its image.
    fn faces_of(&self, sweep: &[FullFlag]) -> Vec<u32> {
        let mut orbits: Vec<u32> = sweep[0].iter().map(|&f| self.orbit(f)).collect();
        for w in sweep.windows(2) {
            let r = (0..self.b.ranks).find(|&r| w[0][r] != w[1][r]).expect("flags must differ");
            if self.q.size[r] > 1 {
                orbits.push(self.orbit(w[1][r]));
            }
        }
        orbits
    }

    /// Ranks with more than one orbit.
    fn open_ranks(&self) -> impl Iterator<Item = usize> + 'a {
        let q = self.q;
        (1..self.b.ranks - 1).filter(|&r| q.size[r] > 1)
    }

    fn mark(&mut self, v: u32, visit: Visit) {
        let r = self.b.rank[v as usize] as usize;
        let beam = &mut self.beam;
        let stranded = usize::from(beam.degree[v as usize] == 0);
        if beam.visit[v as usize] == Visit::Unvisited {
            beam.unvisited[r] -= 1;
            beam.total -= 1;
            beam.stranded[r] -= stranded;
        }
        beam.visit[v as usize] = visit;
        if visit == Visit::Unvisited {
            beam.unvisited[r] += 1;
            beam.total += 1;
            beam.stranded[r] += stranded;
        }
    }

    fn use_up(&mut self, v: u32) {
        self.mark(v, Visit::Used);
        self.beam.use_up_rhombi(v);
    }

    fn free(&mut self, v: u32) {
        self.beam.free_rhombi(v);
        self.mark(v, Visit::Unvisited);
    }

    fn stranded(&self) -> usize {
        self.beam.stranded.iter().sum()
    }

    /// Nothing is used up.
    fn clear(&mut self) {
        let first = self.inner(&self.sweep[0]);
        self.beam.reset(&first);
        for r in 0..self.b.ranks {
            let v = self.orbit(self.beam.flag[r]);
            // has never been counted
            self.beam.visit[v as usize] = Visit::Used;
            self.mark(v, Visit::Unvisited);
        }
        for v in self.orbits() {
            // those counted above are marked already
            let r = self.rank(v);
            if self.beam.degree[v as usize] == 0 && self.orbit(self.beam.first[r]) != v {
                self.beam.stranded[r] += 1;
            }
        }
    }

    fn rank(&self, v: u32) -> usize {
        self.b.rank[v as usize] as usize
    }

    // ---- searches ----

    /// The best sweep a beam finds from its current state on. If the levels
    /// can be closed, it has to close all of them; else any end will do.
    fn search(
        &mut self,
        window: Window,
        budget: usize,
        watched: &[u32],
        rng: &mut Rng,
        stop: &impl Fn() -> bool,
    ) -> Found {
        let growing = self.beam.mode == Mode::Growing;
        let to_close = self.beam.cyclic && !self.beam.keep_open;
        let check_interval = (self.size() / 150).max(10);
        let max_cut_off = self.cut_off_before + MAX_CUT_OFF;
        let base = self.beam.undo.len();
        let (beam, m) = (&mut self.beam, &mut self.memory);
        m.start(window.width);
        let mut common_moves = 0;
        // price, score and sweep
        let mut best: Option<(i64, i64, Vec<Flag>)> = None;
        let (mut work, mut stopped) = (0, false);
        for generation in 0.. {
            let check = !to_close && growing && generation % check_interval == check_interval - 1;
            m.candidates.clear();
            let mut leaf = 0;
            for &token in &m.tour {
                match token {
                    LEAF => {
                        work += if check { STATES_PER_LOOK / CHECKS_PER_LOOK } else { 1 };
                        if work >= STATES_PER_LOOK {
                            work = 0;
                            if stop() {
                                stopped = true;
                                break;
                            }
                        }
                        if to_close && beam.open_levels == 0 {
                            // Longer is better. While growing, a stranded face
                            // is worth some moves, else price decides ties.
                            let price = if growing { beam.lost() as i64 } else { beam.price_of(watched) };
                            let mut score = generation as i64;
                            if growing {
                                score -= MOVES_FOR_STRANDED as i64 * price;
                            }
                            let better = best.as_ref().is_none_or(|&(p, s, _)| {
                                score > s || score == s && price < p
                            });
                            if better && (!growing || price <= budget as i64) {
                                best = Some((price, score, beam.path_since(base)));
                            }
                        } else if beam.lost() <= budget
                            && !(check && beam.severed() > beam.lost() + max_cut_off)
                        {
                            beam.expand(leaf, m.badness[leaf as usize], rng, &mut m.candidates);
                        }
                        leaf += 1;
                    }
                    UP => beam.revert(),
                    _ => beam.make(token),
                }
            }
            if stopped || m.candidates.is_empty() || generation >= window.limit {
                break;
            }
            if (generation + 1) % ERA == 1 {
                m.new_families();
            }
            let share = window.width.div_ceil(MAX_SHARE);
            m.select(if generation + 1 < ERA { window.width } else { share });
            common_moves += beam.advance(m);
        }
        if stopped {
            // the tour was left halfway
            while beam.undo.len() > base {
                beam.revert();
            }
            return None;
        }
        if !to_close {
            let least = (0..m.badness.len()).min_by_key(|&i| m.badness[i]).expect("empty beam");
            let mut leaf = 0;
            let depth = beam.undo.len();
            for &token in &m.tour {
                match token {
                    LEAF if leaf == least => break,
                    LEAF => leaf += 1,
                    UP => beam.revert(),
                    _ => beam.make(token),
                }
            }
            best = Some((beam.lost() as i64, 0, beam.path_since(base)));
            while beam.undo.len() > depth {
                beam.revert();
            }
        }
        (0..common_moves).for_each(|_| beam.revert());
        best.map(|(.., flags)| self.full(flags))
    }

    /// Search a window of the sweep again. Its faces must have been freed. They
    /// are still free afterwards.
    fn search_window(
        &mut self,
        window: Window,
        budget: impl Fn(&Beam) -> usize,
        watched: &[u32],
        rng: &mut Rng,
        stop: &impl Fn() -> bool,
    ) -> Found {
        let end = window.to.unwrap_or(self.sweep.len() - 1);
        let (first, last) = (self.sweep[window.from].clone(), self.sweep[end].clone());
        let closing = window.to.is_some();
        for r in 0..self.b.ranks {
            let (a, z) = (self.orbit(first[r]), self.orbit(last[r]));
            self.mark(a, Visit::Current);
            self.beam.level[r] = if closing && first[r] == last[r] || !closing && self.q.size[r] == 1 {
                Level::Closed
            } else if closing && a == z {
                // an orbit alone on its level; one move leads to its image
                Level::AtStart
            } else {
                if closing {
                    self.mark(z, Visit::Closing);
                }
                Level::Moving
            };
        }
        let beam = &mut self.beam;
        for r in 1..self.b.ranks {
            beam.edge[r] = self.b.edge(first[r - 1], first[r]);
        }
        beam.open_levels = beam.level.iter().filter(|&&l| l != Level::Closed).count();
        beam.flag.clone_from(&first);
        beam.first.clone_from(&last);
        beam.undo.clear();
        beam.hash = 0;
        beam.turn = if closing { 0 } else { NONE };
        beam.cyclic = closing;
        beam.exact = closing;
        beam.keep_open = !closing;
        let budget = budget(beam);
        let found = self.search(window, budget, watched, rng, stop);
        self.beam.exact = false;
        self.beam.keep_open = false;
        for v in first.into_iter().chain(last).map(|f| self.q.orbit[f as usize]) {
            if self.beam.visit[v as usize] != Visit::Unvisited {
                self.mark(v, Visit::Unvisited);
            }
        }
        found
    }

    // ---- growing ----

    fn start(&mut self, flag: &Flag, rng: &mut Rng, stop: &impl Fn() -> bool) -> Phase {
        self.cut_off_before = 0;
        self.sweep = self.full(vec![flag.clone()]);
        self.home = 0;
        self.center(flag);
        if !self.cyclic {
            self.rest();
            return Phase::Growing(Growth::default());
        }
        // In the cyclic case, first get away from all faces of the first flag.
        for limit in [200, 1000, 5000] {
            self.beam.reset(flag);
            self.beam.cyclic = true;
            self.beam.mode = Mode::Growing;
            self.beam.keep_open = true;
            let window = Window { from: 0, to: None, width: WIDTH, limit };
            let found = self.search(window, usize::MAX, &[], rng, stop);
            self.beam.keep_open = false;
            let Some(sweep) = found else { return Phase::Start };
            let away = |f: &FullFlag| self.open_ranks().all(|r| self.orbit(f[r]) != self.orbit(sweep[0][r]));
            if let Some(home) = sweep.iter().position(away) {
                self.home = home;
                self.sweep = sweep;
                self.rest();
                for r in self.open_ranks() {
                    let v = self.orbit(self.sweep[0][r]);
                    self.free(v);
                    self.mark(v, Visit::Closing);
                }
                return Phase::Growing(Growth::default());
            }
        }
        Phase::Start
    }

    /// Let faces near `flag` weigh more, up to a factor `exp(CENTRAL)` overall, so
    /// that the sweep leaves no remote remains behind.
    fn center(&mut self, flag: &Flag) {
        let b = self.b;
        let mut distance = vec![f64::NAN; b.num_faces];
        let mut queue = vec![self.orbit(flag[0] as u32)];
        distance[queue[0] as usize] = 0.0;
        let mut head = 0;
        while let Some(&v) = queue.get(head) {
            head += 1;
            for &(w, _) in self.q.neighbours.get(v) {
                if distance[w as usize].is_nan() {
                    distance[w as usize] = distance[v as usize] + 1.0;
                    queue.push(w);
                }
            }
        }
        let max = distance[queue[queue.len() - 1] as usize].max(1.0);
        for r in 2..b.ranks - 1 {
            // the average over the faces below
            let mut sums = vec![(0.0, 0.0); b.num_faces];
            for &v in &b.levels[r - 1] {
                for &w in b.up.get(v) {
                    let sum = &mut sums[self.orbit(w) as usize];
                    sum.0 += distance[self.orbit(v) as usize];
                    sum.1 += 1.0;
                }
            }
            for v in self.orbits().filter(|&v| self.rank(v) == r) {
                distance[v as usize] = sums[v as usize].0 / sums[v as usize].1;
            }
        }
        for (heavy, d) in self.beam.heavy.iter_mut().zip(distance) {
            let factor = if d.is_nan() { 1.0 } else { (CENTRAL * (0.5 - d / max)).exp() };
            *heavy = (CENTRAL_UNIT * factor) as i64;
        }
        self.beam.noise = (CENTRAL_UNIT * NOISE as f64) as usize;
    }

    /// Use up exactly the faces of the sweep.
    fn rest(&mut self) {
        self.clear();
        for v in self.faces_of(&self.sweep) {
            // a closed sweep ends with the faces of its first flag
            if self.beam.visit[v as usize] != Visit::Used {
                self.use_up(v);
            }
        }
        self.beam.mode = Mode::Growing;
        self.note_places(0);
    }

    /// Extend the sweep and mend it, or go back.
    fn grow(&mut self, growth: &mut Growth, rng: &mut Rng, stop: &impl Fn() -> bool) {
        let before = self.sweep.len();
        let widening = match growth.failures {
            0 => 0,
            n => n.trailing_zeros().min(MAX_WIDENING),
        };
        let from = before - 1;
        let window = Window { from, to: None, width: WIDTH << widening, limit: usize::MAX };
        self.cut_off_before = growth.cut_off;
        self.search_growing(window, rng, stop);
        let mut idle = 0;
        let mut fewest = self.stranded();
        while fewest > 0 && idle < PATIENCE && !stop() {
            self.save_stranded(rng, stop);
            idle += 1;
            if self.stranded() < fewest {
                fewest = self.stranded();
                idle = 0;
            }
        }
        if stop() || self.is_nearly_done() {
            return;
        }
        // mending may have made the sweep shorter
        let gain = self.sweep.len().saturating_sub(before);
        let limit = growth.cut_off + MAX_CUT_OFF;
        let cut_off = self.cut_off();
        if gain >= MIN_GAIN && cut_off <= limit {
            growth.cut_off = cut_off;
            return;
        }
        if before > growth.longest + MIN_GAIN {
            growth.longest = before;
            growth.failures = 0;
        }
        growth.failures += 1;
        if cut_off > limit {
            let mut step = 10;
            while self.sweep.len() > self.home + 1 && self.cut_off() > limit {
                self.cut_back(step);
                step = step * 3 / 2;
            }
        }
        self.cut_back(5 * growth.failures * growth.failures);
        growth.cut_off = self.cut_off();
    }

    /// Search a window again, or extend the sweep. The new part may have any
    /// faces to come. No window may strand more faces than before, and it may
    /// only be shorter than before if it strands fewer.
    /// Faces of the first flag that can no longer be entered to close the cycle.
    fn blocked(&self) -> usize {
        if !self.cyclic {
            return 0;
        }
        let first = &self.sweep[0];
        self.open_ranks().filter(|&r| self.beam.degree[self.orbit(first[r]) as usize] == 0).count()
    }

    fn search_growing(&mut self, window: Window, rng: &mut Rng, stop: &impl Fn() -> bool) {
        let before = self.stranded();
        let blocked = self.blocked();
        let budget = before + if window.to.is_some() { 0 } else { MAX_STRANDED };
        let end = window.to.unwrap_or(self.sweep.len() - 1);
        let old = self.faces_of(&self.sweep[window.from..=end]);
        old.iter().for_each(|&v| self.free(v));
        let found = self.search_window(window, |_| budget, &[], rng, stop);
        let Some(new) = found else {
            old.iter().for_each(|&v| self.use_up(v));
            return;
        };
        let faces = self.faces_of(&new);
        faces.iter().for_each(|&v| self.use_up(v));
        // Only now it is known what the last flag strands.
        let stranded = self.stranded();
        let saved = before.saturating_sub(stranded);
        let long_enough = new.len() + MOVES_FOR_STRANDED * saved > end - window.from;
        // An extension is kept in any case: cutting it back costs less.
        let worse = stranded > before || !long_enough || self.blocked() > blocked;
        if window.to.is_some() && worse {
            faces.iter().for_each(|&v| self.free(v));
            old.iter().for_each(|&v| self.use_up(v));
            return;
        }
        self.splice(window, new);
    }

    /// Search one window next to a stranded face.
    fn save_stranded(&mut self, rng: &mut Rng, stop: &impl Fn() -> bool) {
        let beam = &self.beam;
        let is_stranded = |&v: &u32| {
            beam.degree[v as usize] == 0
                && beam.visit[v as usize] == Visit::Unvisited
                && !self.q.neighbours.get(v).is_empty()
        };
        let stranded: Vec<u32> = self.orbits().filter(is_stranded).collect();
        if stranded.is_empty() {
            return;
        }
        let v = stranded[rng.below(stranded.len())];
        let Some(place) = self.place_next_to(v, rng) else { return };
        let length = MIN_WINDOW << rng.below(WINDOW_LENGTHS);
        let from = place.saturating_sub(rng.below(length)).max(self.home);
        let to = (from + length).min(self.sweep.len() - 1);
        if from >= to {
            return;
        }
        let limit = (to - from) * 5 / 4 + 20;
        let window = Window { from, to: Some(to), width: self.next_width(MAX_WIDENING), limit };
        self.search_growing(window, rng, stop);
    }

    fn next_width(&mut self, max_widening: u32) -> usize {
        self.windows = self.windows.wrapping_add(1).max(1);
        WINDOW_WIDTH << self.windows.trailing_zeros().min(max_widening)
    }

    /// A position with a random neighbour of `v`, if that is in the sweep.
    fn place_next_to(&mut self, v: u32, rng: &mut Rng) -> Option<usize> {
        let near = self.q.neighbours.get(v);
        let (w, _) = *near.get(rng.below(near.len().max(1)))?;
        if self.beam.visit[w as usize] != Visit::Used || self.places[w as usize] == NONE {
            return None;
        }
        let r = self.rank(v);
        let n = self.sweep.len();
        // windows have moved it a bit
        let hint = (self.places[w as usize] as usize).min(n - 1);
        let is_there = |&p: &usize| self.orbit(self.sweep[p][r]) == w;
        let place = (0..n).find_map(|d| {
            let after = Some(hint + d).filter(|&p| p < n).filter(is_there);
            after.or_else(|| hint.checked_sub(d).filter(is_there))
        })?;
        self.places[w as usize] = place as u32;
        Some(place)
    }

    /// Set the places of all faces from this position of the sweep on.
    fn note_places(&mut self, from: usize) {
        for (i, flag) in self.sweep.iter().enumerate().skip(from) {
            for &v in flag {
                self.places[self.q.orbit[v as usize] as usize] = i as u32;
            }
        }
    }

    /// Put a new part into the sweep.
    fn splice(&mut self, window: Window, new: Vec<FullFlag>) {
        let end = window.to.unwrap_or(self.sweep.len() - 1);
        for (i, flag) in new.iter().enumerate() {
            for &v in flag {
                self.places[self.q.orbit[v as usize] as usize] = (window.from + i) as u32;
            }
        }
        self.sweep.splice(window.from..=end, new);
    }

    /// Drop the last moves.
    fn cut_back(&mut self, moves: usize) {
        let length = self.sweep.len().saturating_sub(moves).max(self.home + 1);
        let dropped = self.faces_of(&self.sweep[length - 1..]);
        dropped[self.b.ranks..].iter().for_each(|&v| self.free(v));
        self.sweep.truncate(length);
    }

    /// Number of faces to come that cannot be reached from the end of the sweep
    /// on their own level.
    fn cut_off(&mut self) -> usize {
        let last = self.sweep[self.sweep.len() - 1].clone();
        let orbits: Vec<u32> = last.iter().map(|&f| self.orbit(f)).collect();
        orbits.iter().for_each(|&v| self.free(v));
        orbits.iter().for_each(|&v| self.mark(v, Visit::Current));
        self.beam.flag.clone_from(&last);
        let cut_off = self.beam.severed();
        orbits.iter().for_each(|&v| self.use_up(v));
        cut_off
    }

    // ---- completing ----

    /// End the sweep without the faces that are left.
    fn complete(&mut self, time: Duration, rng: &mut Rng, stop: &impl Fn() -> bool) -> Phase {
        self.beam.heavy.fill(1);
        self.beam.noise = NOISE as usize;
        if self.cyclic {
            let Some(sweep) = self.close(rng, stop) else { return Phase::Start };
            self.sweep = sweep;
        }
        self.pick_up_skipped(time / 4)
    }

    fn pick_up_skipped(&mut self, patience: Duration) -> Phase {
        self.rest();
        self.beam.mode = Mode::Skipping;
        let to_come = |&v: &u32| self.beam.visit[v as usize] == Visit::Unvisited;
        let skipped: Vec<u32> = self.orbits().filter(to_come).collect();
        skipped.iter().for_each(|&v| self.use_up(v));
        skipped.iter().for_each(|&v| self.places[v as usize] = NONE);
        Phase::Completing(Completion {
            fewest: skipped.len(),
            skipped,
            idle: Duration::ZERO,
            patience: patience.max(Duration::from_millis(100)),
        })
    }

    /// The longest closed sweep from the first flag along most of the sweep.
    fn close(&mut self, rng: &mut Rng, stop: &impl Fn() -> bool) -> Option<Vec<FullFlag>> {
        let mut best: Option<Vec<FullFlag>> = None;
        for back in [0, 30, 100, 200, 400, 800, 1600, 3200] {
            if back + 2 > self.sweep.len() || stop() {
                break;
            }
            let first = self.inner(&self.sweep[0]);
            let beam = &mut self.beam;
            beam.reset(&first);
            beam.cyclic = true;
            beam.mode = Mode::Skipping;
            let kept = self.sweep.len() - back;
            for next in &self.sweep[1..kept] {
                beam.follow(next);
            }
            let window = Window { from: 0, to: None, width: WIDTH, limit: usize::MAX };
            if let Some(sweep) = self.search(window, usize::MAX, &[], rng, stop) {
                if best.as_ref().is_none_or(|b| b.len() < kept - 1 + sweep.len()) {
                    let mut whole = self.sweep[..kept - 1].to_vec();
                    whole.extend(sweep);
                    best = Some(whole);
                }
            }
        }
        best
    }

    /// Search one window next to a skipped face.
    fn mend_skipped(&mut self, c: &mut Completion, rng: &mut Rng, stop: &impl Fn() -> bool) {
        let n = self.sweep.len();
        let skipped = &c.skipped;
        let v = skipped[rng.below(skipped.len())];
        let place = self.place_next_to(v, rng).unwrap_or_else(|| rng.below(n));
        let mut length = MIN_WINDOW << rng.below(WINDOW_LENGTHS);
        if self.cyclic {
            length = length.min(n * 2 / 3);
        }
        let mut from = place.saturating_sub(rng.below(length.max(1)));
        let mut to = from + length;
        let mut target = None;
        // Between fixed ends, a level with a bipartite graph can only gain
        // faces in pairs. A free end does as well. So search a window with two
        // skipped faces, or bring this one closer to another.
        let random = rng.unit();
        if random < 0.65 {
            let other = self.closest(v, place, skipped, rng);
            let ahead = MIN_WINDOW << rng.below(WINDOW_LENGTHS);
            match other {
                Some(p) if random < 0.3 => {
                    if p.abs_diff(place) < MAX_PAIR_DISTANCE {
                        from = place.min(p).saturating_sub(1 + rng.below(100));
                        to = place.max(p) + 1 + rng.below(100);
                    }
                }
                Some(p) => {
                    target = Some(p);
                    let behind = 1 + rng.below(20);
                    let (left, right) = if p > place { (behind, ahead) } else { (ahead, behind) };
                    from = place.saturating_sub(left);
                    to = place + right;
                }
                None => {}
            }
        }
        // the ends of the sweep
        if self.cyclic && (from == 0 || to >= n - 1) {
            self.rotate();
            return;
        }
        if !self.cyclic && rng.below(if from == 0 { 2 } else { 50 }) == 0 {
            self.sweep.reverse();
            self.note_places(0);
            return;
        }
        let window = Window {
            from,
            to: (to < n - 1).then_some(to),
            width: self.next_width(MAX_WINDOW_WIDENING),
            limit: usize::MAX,
        };
        self.search_skipping(window, target, &mut c.skipped, rng, stop);
    }

    /// A position next to another skipped face of the same level or the end of
    /// a linear sweep, whichever is closest to `place` in a sample.
    fn closest(&mut self, v: u32, place: usize, skipped: &[u32], rng: &mut Rng) -> Option<usize> {
        let ends = if self.cyclic { vec![] } else { vec![0, self.sweep.len()] };
        let mut places = ends;
        for _ in 0..12 {
            let w = skipped[rng.below(skipped.len())];
            if w != v && self.rank(w) == self.rank(v) {
                places.extend(self.place_next_to(w, rng).filter(|&p| p != place));
            }
        }
        places.into_iter().min_by_key(|p| p.abs_diff(place))
    }

    /// Search a window again and keep the outcome if it has no fewer faces.
    /// With a target, skip faces rather on its side.
    fn search_skipping(
        &mut self,
        window: Window,
        target: Option<usize>,
        skipped: &mut Vec<u32>,
        rng: &mut Rng,
        stop: &impl Fn() -> bool,
    ) {
        let end = window.to.unwrap_or(self.sweep.len() - 1);
        let moves = end - window.from;
        let old = self.faces_of(&self.sweep[window.from..=end]);
        if self.cyclic {
            // Almost the whole cycle may contain a face at both ends.
            let mut orbits = old.clone();
            orbits.sort_unstable();
            if orbits.windows(2).any(|w| w[0] == w[1]) {
                return;
            }
        }
        old.iter().for_each(|&v| self.free(v));
        // all skipped faces within reach
        let mut free = old.clone();
        for _ in 0..3 {
            for &v in skipped.iter() {
                if self.beam.visit[v as usize] == Visit::Used && self.has_free_rhombus(v) {
                    self.free(v);
                    free.push(v);
                }
            }
        }
        if let Some(target) = target {
            free.iter().for_each(|&v| self.beam.heavy[v as usize] = 1 + PULL as i64);
            for (i, &v) in old.iter().enumerate() {
                let far = i.saturating_sub(self.b.ranks) as f64 / moves.max(1) as f64;
                let far = if target > window.from + i { 1.0 - far } else { far };
                self.beam.heavy[v as usize] = 1 + (PULL * far.clamp(0.0, 1.0)) as i64;
            }
        }
        // what would have to be skipped for as many moves as before
        let budget = |beam: &Beam| {
            let closing = if beam.cyclic { beam.open_levels } else { 0 };
            (beam.total + closing).saturating_sub(moves)
        };
        let watched = if target.is_some() { &free[..] } else { &[] };
        let found = self.search_window(window, budget, watched, rng, stop);
        free.iter().for_each(|&v| self.beam.heavy[v as usize] = 1);
        free.iter().for_each(|&v| self.use_up(v));
        if let Some(new) = found.filter(|new| new.len() > moves) {
            skipped.extend(&old);
            skipped.sort_unstable();
            let mut entered = self.faces_of(&new);
            entered.sort_unstable();
            skipped.retain(|v| entered.binary_search(v).is_err());
            self.splice(window, new);
            skipped.iter().for_each(|&v| self.places[v as usize] = NONE);
        }
    }

    /// Is there a rhombus around `v` with no other face used up?
    fn has_free_rhombus(&self, v: u32) -> bool {
        self.q.rhombi_of.get(v).iter().any(|&rhombus| {
            self.beam.used_faces[rhombus as usize] == 1
                && self.q.middles[rhombus as usize].contains(&v)
        })
    }
}

impl Beam<'_> {
    /// Number of faces that are skipped for sure.
    fn lost(&self) -> usize {
        let lost = |r: usize| match self.level[r] {
            Level::Closed if self.mode == Mode::Skipping => self.unvisited[r],
            _ => self.stranded[r],
        };
        (1..self.b.ranks - 1).map(lost).sum()
    }

    /// Total weight of those of the faces that are not visited.
    fn price_of(&self, faces: &[u32]) -> i64 {
        let skipped = faces.iter().filter(|&&v| self.visit[v as usize] == Visit::Unvisited);
        skipped.map(|&v| self.heavy[v as usize]).sum()
    }

    /// Number of faces to come that cannot be reached on their own level.
    fn severed(&mut self) -> usize {
        let (q, dfs) = (self.q, &mut self.dfs);
        if dfs.clock > u32::MAX / 2 {
            dfs.clock = 0;
            dfs.entered.fill(0);
        }
        dfs.clock += 1;
        dfs.stack.clear();
        for &f in &self.flag {
            let v = q.orbit[f as usize];
            dfs.entered[v as usize] = dfs.clock;
            dfs.stack.push((v, 0, NONE, NONE));
        }
        let mut reached = 0;
        while let Some((v, ..)) = dfs.stack.pop() {
            for &(w, rhombus) in q.neighbours.get(v) {
                if self.used_faces[rhombus as usize] == 0
                    && dfs.entered[w as usize] != dfs.clock
                    && self.visit[w as usize] == Visit::Unvisited
                {
                    dfs.entered[w as usize] = dfs.clock;
                    reached += 1;
                    dfs.stack.push((w, 0, NONE, NONE));
                }
            }
        }
        self.total - reached
    }

    /// Move to an adjacent flag.
    fn follow(&mut self, next: &FullFlag) {
        let r = (0..next.len()).find(|&r| next[r] != self.flag[r]).expect("flags must differ");
        let chain = self.b.chain_base[self.edge[r] as usize] + self.edge[r + 1]
            - self.b.up.start[self.flag[r] as usize];
        let swap = self.b.swaps.get(chain).iter().find(|s| s.face == next[r]);
        self.apply(r, *swap.expect("not a sweep"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sweep::tests::small_lattices;

    /// Growing finds strips where there are any, and only those.
    #[test]
    fn growing_finds_strips() {
        let no_stop = || false;
        for (name, l) in small_lattices() {
            let b = Board::new(&l).unwrap();
            let q = Orbits::new(&b, None);
            for cyclic in [false, true] {
                let exists = crate::rhombic::strips(&l, cyclic).next().is_some();
                let mut rng = Rng::new(3);
                let mut grower = Grower::new(&b, &q, cyclic, &mut rng);
                let mut found = 0;
                for _ in 0..30 {
                    let flags = grower.run(&l, Duration::from_millis(10), &mut rng, &no_stop);
                    if let Some(flags) = flags {
                        found += 1;
                        assert!(to_strip(&l, &flags, cyclic).is_some(), "{name} cyclic={cyclic}");
                    }
                }
                assert_eq!(found > 0, exists, "{name} cyclic={cyclic}");
            }
        }
    }

    #[test]
    fn growing_finds_symmetric_strips() {
        let l = Lattice::from_file("lattices/cube4d").unwrap();
        let b = Board::new(&l).unwrap();
        let mut rng = Rng::new(5);
        let symmetries = Symmetries::find(&l);
        let found = (0..100).any(|_| {
            let q = Orbits::new(&b, symmetries.pick(&mut rng).as_ref());
            assert!(q.order() > 1);
            let mut grower = Grower::new(&b, &q, true, &mut rng);
            let flags = grower.run(&l, Duration::from_millis(50), &mut rng, &|| false);
            flags.inspect(|flags| assert!(to_strip(&l, flags, true).is_some())).is_some()
        });
        assert!(found);
    }

    /// The bookkeeping between searches must match a fresh count.
    #[test]
    fn rest_is_consistent() {
        let l = Lattice::from_file("lattices/cube4d").unwrap();
        let b = Board::new(&l).unwrap();
        let mut rng = Rng::new(4);
        let symmetry = Symmetries::find(&l).pick(&mut rng);
        assert!(symmetry.is_some());
        for (cyclic, symmetry) in [(false, None), (true, None), (true, symmetry)] {
            let q = Orbits::new(&b, symmetry.as_ref());
            let mut grower = Grower::new(&b, &q, cyclic, &mut rng);
            for _ in 0..300 {
                grower.run(&l, Duration::from_micros(20), &mut rng, &|| false);
                if matches!(grower.phase, Phase::Start) {
                    continue;
                }
                let beam = &grower.beam;
                let orbits: Vec<u32> = grower.orbits().collect();
                let mut used_faces = vec![0; q.middles.len()];
                for &v in orbits.iter().filter(|&&v| beam.visit[v as usize] == Visit::Used) {
                    q.rhombi_of.get(v).iter().for_each(|&rhombus| used_faces[rhombus as usize] += 1);
                }
                assert_eq!(used_faces, beam.used_faces);
                for &v in &orbits {
                    let free = |m: &[u32; 2]| m.iter().filter(|&&m| m == v).count();
                    let rhombi = q.middles.iter().zip(&used_faces).filter(|(_, used)| **used == 0);
                    let degree: usize = rhombi.map(|(m, _)| free(m)).sum();
                    assert_eq!(beam.degree[v as usize] as usize, degree);
                }
                for r in 0..b.ranks {
                    let level = || orbits.iter().filter(|&&v| grower.rank(v) == r);
                    let to_come = |v: &&u32| beam.visit[**v as usize] == Visit::Unvisited;
                    let stranded = |v: &&u32| to_come(v) && beam.degree[**v as usize] == 0;
                    assert_eq!(beam.unvisited[r], level().filter(to_come).count());
                    assert_eq!(beam.stranded[r], level().filter(stranded).count());
                }
                assert_eq!(beam.total, beam.unvisited.iter().sum::<usize>());
            }
        }
    }
}
