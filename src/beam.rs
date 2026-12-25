//! Strips by beam search over sweeps.
//!
//! This builds a [sweep](crate::sweep) move by move and keeps the best states
//! of every generation, where all states of one generation have made the same
//! number of moves. Moves that commute lead to the same state, so equal states
//! are merged.
//!
//! **Badness.** A face can only be entered through a rhombus none of whose
//! other faces is used up. A state is bad if faces still to come have few such
//! rhombi left; see [`Weights`].
//!
//! **Dead ends.** Most often the whole beam dies long after the fatal move. So
//! every so often [`Beam::viable`] looks at each level: the faces to come must
//! have a hamiltonian path of their own. After a dead end the search resumes
//! from an earlier generation, the further back the more often it fails, and
//! faces that caused dead ends weigh more.
//!
//! **No copies.** The beam is stored as a tree of moves. Walking around the
//! tree with do and undo visits all states with a single copy of the search
//! data, and all memory is allocated up front.
//!
//! On large posets, [growing and mending](grow) a single sweep goes further.

use std::time::{Duration, Instant};

use crate::lattice::{FaceId, Lattice};
use crate::rhombic::Strip;
use crate::sweep::{random_flag, to_strip, Flag, Rng, Symmetries, Symmetry, SymmetrySearch};

mod grow;
use grow::Grower;

const NONE: u32 = u32::MAX;

// ---------------------------------------------------------------------------
// The poset, compiled
// ---------------------------------------------------------------------------

/// Another middle face for a chain below < v < above, with its two edges.
#[derive(Clone, Copy)]
struct Swap {
    face: u32,
    /// edge from the face below / to the face above
    lower: u32,
    upper: u32,
}

/// Lists of varying length in one allocation.
struct Lists<T> {
    start: Vec<u32>,
    data: Vec<T>,
}

impl<T> Lists<T> {
    fn new(lists: impl IntoIterator<Item = Vec<T>>) -> Self {
        let mut start = vec![0];
        let mut data = vec![];
        for list in lists {
            data.extend(list);
            start.push(u32::try_from(data.len()).expect("poset too large"));
        }
        Lists { start, data }
    }
    #[inline]
    fn range(&self, i: u32) -> std::ops::Range<usize> {
        self.start[i as usize] as usize..self.start[i as usize + 1] as usize
    }
    #[inline]
    fn get(&self, i: u32) -> &[T] {
        &self.data[self.range(i)]
    }
}

/// The lattice with a bottom below level 0 and a top above the last level, so
/// that rank `r` is level `r - 1`. Edges are numbered in the order of `up`.
pub(crate) struct Board {
    num_faces: usize,
    ranks: usize,
    rank: Vec<u8>,
    /// faces of every rank
    levels: Vec<Vec<u32>>,
    /// covers of every face, ascending
    up: Lists<u32>,
    /// `swaps[chain_base[e] + k]`: ways to replace the middle face of the
    /// chain made of edge `e` and the `k`-th edge out of its upper end
    chain_base: Vec<u32>,
    swaps: Lists<Swap>,
}

/// Tokens hold a rank and the index of a [`Swap`] in this many bits.
const SWAP_BITS: u32 = 27;
const MAX_RANKS: usize = 1 << (32 - SWAP_BITS);

impl Board {
    /// The lattice must be [sweepable](crate::sweep::is_sweepable). `None` if
    /// it is too large for the encoding of moves.
    pub(crate) fn new(l: &Lattice) -> Option<Self> {
        let n = l.num_faces();
        let ranks = l.dim() + 3;
        // rank 31 would clash with the tokens `LEAF` and `UP`
        if ranks >= MAX_RANKS || n + 2 >= NONE as usize {
            return None;
        }
        let top = n as u32 + 1;
        let mut rank: Vec<u8> = l.faces().map(|(_, f)| f.dim() as u8 + 1).collect();
        rank.extend([0, ranks as u8 - 1]);
        let ids = |faces: &[FaceId]| {
            let mut ids: Vec<u32> = faces.iter().map(|&f| f as u32).collect();
            ids.sort_unstable();
            ids.dedup();
            ids
        };
        let up = Lists::new(
            l.faces()
                .map(|(_, f)| if f.dim() == l.dim() { vec![top] } else { ids(f.upset()) })
                .chain([ids(l.level(0)), vec![]]),
        );
        let mut down = vec![vec![]; n + 2];
        for v in 0..n as u32 + 2 {
            for &u in up.get(v) {
                down[u as usize].push(v);
            }
        }
        let edge = |a: u32, b: u32| {
            let range = up.range(a);
            up.data[range.clone()].binary_search(&b).ok().map(|i| (range.start + i) as u32)
        };
        let mut chain_base = Vec::with_capacity(up.data.len());
        let mut start = vec![0u32];
        let mut swaps = vec![];
        for x in 0..n as u32 + 2 {
            for &v in up.get(x) {
                chain_base.push(start.len() as u32 - 1);
                for &y in up.get(v) {
                    // go through the shorter of the two lists of neighbours
                    let below = &down[y as usize];
                    let candidates = if below.len() < up.get(x).len() { below } else { up.get(x) };
                    for &w in candidates.iter().filter(|&&w| w != v) {
                        if let (Some(lower), Some(upper)) = (edge(x, w), edge(w, y)) {
                            swaps.push(Swap { face: w, lower, upper });
                        }
                    }
                    if swaps.len() >= 1 << SWAP_BITS {
                        return None;
                    }
                    start.push(swaps.len() as u32);
                }
            }
        }
        let mut levels = vec![vec![]; ranks];
        (0..).zip(&rank).for_each(|(v, &r)| levels[r as usize].push(v));
        Some(Board {
            num_faces: n + 2,
            ranks,
            rank,
            levels,
            up,
            chain_base,
            swaps: Lists { start, data: swaps },
        })
    }

    fn edge(&self, a: u32, b: u32) -> u32 {
        let range = self.up.range(a);
        (range.start + self.up.data[range].binary_search(&b).expect("not a flag")) as u32
    }
}

// ---------------------------------------------------------------------------
// Orbits
// ---------------------------------------------------------------------------

/// The board modulo a symmetry; all data on progress is kept per orbit. An
/// orbit goes by the id of its smallest face.
pub(crate) struct Orbits {
    /// powers of the symmetry
    powers: Vec<Vec<u32>>,
    orbit: Vec<u32>,
    /// `face = powers[power[face]][orbit[face]]`
    power: Vec<u32>,
    /// number of orbits per rank
    size: Vec<usize>,
    /// the two middle faces of every rhombus, as orbits
    middles: Vec<[u32; 2]>,
    /// rhombi that contain the orbit
    rhombi_of: Lists<u32>,
    /// for an orbit in the middle of a rhombus: the other middle, the rhombus
    neighbours: Lists<(u32, u32)>,
    /// number of rhombi with the orbit in the middle
    degree: Vec<u32>,
}

impl Orbits {
    pub(crate) fn new(b: &Board, symmetry: Option<&Symmetry>) -> Self {
        let n = b.num_faces;
        let mut powers = vec![(0..n as u32).collect::<Vec<u32>>()];
        if let Some(s) = symmetry {
            for _ in 1..s.order {
                let last = &powers[powers.len() - 1];
                let image = |&x: &u32| s.map.get(x as usize).map_or(x, |&y| y as u32);
                powers.push(last.iter().map(image).collect());
            }
        }
        let mut orbit = vec![NONE; n];
        let mut power = vec![0; n];
        let mut size = vec![0; b.ranks];
        for v in 0..n {
            if orbit[v] == NONE {
                size[b.rank[v] as usize] += 1;
                for (i, map) in powers.iter().enumerate() {
                    orbit[map[v] as usize] = v as u32;
                    power[map[v] as usize] = i as u32;
                }
            }
        }

        let mut middles = vec![];
        let mut degree = vec![0; n];
        let mut rhombi_of = vec![vec![]; n];
        let mut neighbours = vec![vec![]; n];
        for x in 0..n as u32 {
            for (e, &v) in b.up.range(x).zip(b.up.get(x)) {
                for (k, &y) in b.up.get(v).iter().enumerate() {
                    for swap in b.swaps.get(b.chain_base[e] + k as u32) {
                        let w = swap.face;
                        if w < v {
                            continue;
                        }
                        // one rhombus per orbit of rhombi: the smallest
                        let image = |map: &Vec<u32>| {
                            let (a, c) = (map[v as usize], map[w as usize]);
                            (map[x as usize], a.min(c), a.max(c), map[y as usize])
                        };
                        if powers[1..].iter().any(|map| image(map) < (x, v, w, y)) {
                            continue;
                        }
                        let (a, c) = (orbit[v as usize], orbit[w as usize]);
                        if a == c && size[b.rank[v as usize] as usize] > 1 {
                            continue; // leads to a used face
                        }
                        let id = middles.len() as u32;
                        middles.push([a, c]);
                        degree[a as usize] += 1;
                        degree[c as usize] += 1;
                        if a != c {
                            neighbours[a as usize].push((c, id));
                            neighbours[c as usize].push((a, id));
                        }
                        for o in [orbit[x as usize], a, c, orbit[y as usize]] {
                            if size[b.rank[o as usize] as usize] > 1 {
                                rhombi_of[o as usize].push(id);
                            }
                        }
                    }
                }
            }
        }
        Orbits {
            powers,
            orbit,
            power,
            size,
            middles,
            rhombi_of: Lists::new(rhombi_of),
            neighbours: Lists::new(neighbours),
            degree,
        }
    }

    fn order(&self) -> u32 {
        self.powers.len() as u32
    }
}

// ---------------------------------------------------------------------------
// Badness
// ---------------------------------------------------------------------------

/// More than any sum of ordinary weights. Kept well below overflow.
const FATAL: i64 = 1 << 50;
const UNIT: f64 = 1e6;
/// The randomness in the ranking of states.
const NOISE: u64 = (0.3 * UNIT) as u64;
const MAX_WEIGHT: f64 = (1u64 << 40) as f64;
/// Badness of a skipped face, compared to one with a single rhombus left.
const PRICE: i64 = 8;
/// Factor for faces of a dead end, and the limit for its powers.
const BLAME_FACTOR: i64 = 2;
const MAX_BLAME: i64 = 64;

/// Badness of a face that had `full` rhombi at the start and has `d` left:
/// `(full / d)^3 / full^2 * 2^rank`. Found by experiment; functions of `d`
/// alone are far worse.
struct Weights {
    /// class of every face, by its rank and `full`
    class: Vec<u32>,
    by_class: Lists<i64>,
}

impl Weights {
    fn new(b: &Board, q: &Orbits) -> Self {
        let mut classes: Vec<(u8, u32)> = vec![];
        let mut index = std::collections::HashMap::new();
        let class = (0..b.num_faces)
            .map(|v| {
                let key = (b.rank[v], q.degree[v]);
                *index.entry(key).or_insert_with(|| {
                    classes.push(key);
                    classes.len() as u32 - 1
                })
            })
            .collect();
        let table = |&(rank, full): &(u8, u32)| {
            let scale = UNIT * 2f64.powi(i32::from(rank) - 1);
            let weight = |d: u32| (scale * f64::from(full) / f64::from(d).powi(3)).min(MAX_WEIGHT);
            (0..=full).map(|d| if d == 0 { FATAL } else { weight(d) as i64 }).collect()
        };
        Weights { by_class: Lists::new(classes.iter().map(table)), class }
    }
    #[inline]
    fn get(&self, face: u32, d: u32) -> i64 {
        self.by_class.data[(self.by_class.start[self.class[face as usize] as usize] + d) as usize]
    }
}

// ---------------------------------------------------------------------------
// Search state
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Visit {
    Unvisited,
    Current,
    Used,
    /// face of the first flag, to be entered once more to close the cycle
    Closing,
}

#[derive(Clone, Copy, PartialEq)]
enum Level {
    AtStart,
    Moving,
    Closed,
}

struct Undo {
    rank: u8,
    level: Level,
    face: u32,
    lower: u32,
    upper: u32,
    turn: u32,
}

/// Scratch for [`Beam::viable`]. Times up to `base` belong to earlier calls.
struct Dfs {
    clock: u32,
    entered: Vec<u32>,
    low: Vec<u32>,
    /// orbit, next neighbour, orbit and rhombus it was reached from
    stack: Vec<(u32, u32, u32, u32)>,
}

/// Tokens of a tour other than moves: a state, and the way back up.
const LEAF: u32 = u32::MAX;
const UP: u32 = u32::MAX - 1;

fn move_of(token: u32) -> (usize, usize) {
    ((token >> SWAP_BITS) as usize, (token & ((1 << SWAP_BITS) - 1)) as usize)
}

/// A move from one of the states of the beam.
#[derive(Clone, Copy)]
struct Candidate {
    key: i64,
    badness: i64,
    hash: u64,
    leaf: u32,
    token: u32,
}

/// An earlier generation to resume from.
#[derive(Default)]
struct Checkpoint {
    generation: usize,
    common_moves: usize,
    tour: Vec<u32>,
}

/// Generations between two checkpoints. If there are too many, every other one
/// is dropped except for the most recent ones.
const CHECKPOINT: usize = 50;
const MAX_CHECKPOINTS: usize = 64;
const RECENT_CHECKPOINTS: usize = 16;
/// Generations between two checks of all states, away from dead ends. A check
/// looks at all faces, a move only at its surroundings, so this grows with the
/// number of faces.
fn check_interval(num_faces: usize) -> usize {
    (num_faces / 50).max(32)
}
/// Check for the end of the search after this many states, or this many
/// checks of a state.
const STATES_PER_LOOK: u32 = 1024;
const CHECKS_PER_LOOK: u32 = 32;
/// Within `ERA` generations no state may produce more than this part of the
/// beam. Otherwise the beam soon consists of variants of one state.
const ERA: usize = 150;
const MAX_SHARE: usize = 5;
/// Give up after this many dead ends.
const MAX_DEAD_ENDS: usize = 100;

/// What a search may leave out.
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    /// nothing
    Strict,
    /// any face, at a price
    Skipping,
    /// The same, but faces that still have a rhombus are not lost: the sweep
    /// will go on elsewhere.
    Growing,
}

pub(crate) struct Beam<'a> {
    b: &'a Board,
    q: &'a Orbits,
    cyclic: bool,
    weights: Weights,
    mode: Mode,
    /// no level may be closed for now
    keep_open: bool,
    /// how much the choice between moves is left to chance
    noise: usize,
    /// levels may only be closed at the face of `first`, not at its images
    exact: bool,
    /// faces to come without a rhombus, per rank
    stranded: Vec<usize>,

    flag: Vec<u32>,
    /// `edge[r]` joins the faces of the flag on ranks `r - 1` and `r`
    edge: Vec<u32>,
    first: Vec<u32>,
    level: Vec<Level>,
    open_levels: usize,
    /// the power of the symmetry that maps the first flag to the last, once
    /// some level is closed
    turn: u32,
    visit: Vec<Visit>,
    /// how many faces of each rhombus are used up
    used_faces: Vec<u8>,
    /// usable rhombi with the orbit in the middle
    degree: Vec<u32>,
    unvisited: Vec<usize>,
    total: usize,
    hash: u64,
    undo: Vec<Undo>,

    /// from 1 up; larger for faces that caused dead ends
    heavy: Vec<i64>,
    blamed: Vec<bool>,
    hash_visited: Vec<u64>,
    hash_current: Vec<u64>,
    hash_closed: Vec<u64>,
    /// rhombi each face would lose, for those in `touched`
    loss: Vec<u32>,
    touched: Vec<u32>,
    /// faces that keep the current state from moving on
    in_the_way: Vec<u32>,
    dfs: Dfs,
}

impl<'a> Beam<'a> {
    /// `q` may only have a symmetry in the cyclic case.
    pub(crate) fn new(b: &'a Board, q: &'a Orbits, cyclic: bool, rng: &mut Rng) -> Self {
        assert!(cyclic || q.order() == 1);
        let n = b.num_faces;
        let mut hashes = |k: usize| (0..k).map(|_| rng.next()).collect::<Vec<u64>>();
        Beam {
            b,
            q,
            cyclic,
            weights: Weights::new(b, q),
            mode: Mode::Strict,
            keep_open: false,
            noise: NOISE as usize,
            exact: false,
            stranded: vec![0; b.ranks],
            flag: vec![0; b.ranks],
            edge: vec![0; b.ranks],
            first: vec![0; b.ranks],
            level: vec![Level::Closed; b.ranks],
            open_levels: 0,
            turn: NONE,
            visit: vec![Visit::Unvisited; n],
            used_faces: vec![0; q.middles.len()],
            degree: vec![0; n],
            unvisited: vec![0; b.ranks],
            total: 0,
            hash: 0,
            undo: Vec::with_capacity(n + b.ranks),
            heavy: vec![1; n],
            blamed: vec![false; n],
            hash_visited: hashes(n),
            hash_current: hashes(n),
            hash_closed: hashes(b.ranks),
            loss: vec![0; n],
            touched: Vec::with_capacity(n),
            in_the_way: Vec::with_capacity(n),
            dfs: Dfs {
                clock: 0,
                entered: vec![0; n],
                low: vec![0; n],
                stack: Vec::with_capacity(n),
            },
        }
    }

    fn reset(&mut self, flag: &[FaceId]) {
        let (b, q) = (self.b, self.q);
        let bottom = b.num_faces as u32 - 2;
        self.flag.clear();
        self.flag.push(bottom);
        self.flag.extend(flag.iter().map(|&f| f as u32));
        self.flag.push(bottom + 1);
        self.first.clone_from(&self.flag);
        for r in 1..b.ranks {
            self.edge[r] = b.edge(self.flag[r - 1], self.flag[r]);
        }
        for r in 0..b.ranks {
            self.level[r] = if b.levels[r].len() > 1 { Level::AtStart } else { Level::Closed };
        }
        self.open_levels = self.level.iter().filter(|&&l| l != Level::Closed).count();
        self.turn = NONE;
        self.visit.fill(Visit::Unvisited);
        self.used_faces.fill(0);
        self.degree.clone_from(&q.degree);
        self.unvisited.clone_from(&q.size);
        self.stranded.fill(0);
        self.undo.clear();
        self.hash = 0;
        for r in 0..b.ranks {
            self.visit[q.orbit[self.flag[r] as usize] as usize] = Visit::Current;
            self.unvisited[r] -= 1;
        }
        self.total = self.unvisited.iter().sum();
    }

    fn done(&self) -> bool {
        self.total == 0 && (!self.cyclic || self.open_levels == 0)
    }

    #[inline]
    fn is_to_come(&self, orbit: u32) -> bool {
        matches!(self.visit[orbit as usize], Visit::Unvisited | Visit::Closing)
    }

    /// The power of the symmetry that maps the first face of level `r` to `v`.
    fn turn_to(&self, r: usize, v: u32) -> u32 {
        let k = self.q.order();
        (self.q.power[v as usize] + k - self.q.power[self.first[r] as usize]) % k
    }

    /// Can level `r` end at `v`? All levels have to end with the same power
    /// of the symmetry, and going on like that must reach the whole orbit.
    fn may_close(&self, r: usize, v: u32) -> bool {
        if self.exact {
            return v == self.first[r];
        }
        let turn = self.turn_to(r, v);
        if (self.unvisited[r] > 0 && self.mode == Mode::Strict) || (self.turn != NONE && self.turn != turn) {
            return false;
        }
        let (mut a, mut b) = (self.q.order(), turn);
        while b > 0 {
            (a, b) = (b, a % b);
        }
        a == 1
    }

    fn may_enter(&self, r: usize, v: u32) -> bool {
        match self.visit[self.q.orbit[v as usize] as usize] {
            Visit::Unvisited => true,
            Visit::Used => false,
            Visit::Closing => !self.keep_open && self.may_close(r, v),
            // the level is a single orbit: its only move closes it
            Visit::Current => {
                self.cyclic
                    && !self.keep_open
                    && self.level[r] == Level::AtStart
                    && self.may_close(r, v)
            }
        }
    }

    #[inline]
    fn badness(&self, orbit: u32) -> i64 {
        self.weights.get(orbit, self.degree[orbit as usize]) * self.heavy[orbit as usize]
    }

    /// Badness for skipping `orbit`.
    fn price(&self, orbit: u32) -> i64 {
        PRICE * self.weights.get(orbit, 1) * self.heavy[orbit as usize]
    }

    /// Badness that `orbit` gains when it loses `loss[orbit]` rhombi.
    #[inline]
    fn gain(&self, orbit: u32) -> i64 {
        let o = orbit as usize;
        let left = self.degree[o] - self.loss[o];
        if left == 0 {
            let skip = self.mode != Mode::Strict && self.visit[o] == Visit::Unvisited;
            return if skip { self.price(orbit) - self.badness(orbit) } else { FATAL };
        }
        (self.weights.get(orbit, left) - self.weights.get(orbit, self.degree[o])) * self.heavy[o]
    }

    /// Badness gained by using up the current face of level `r`. Fills `loss`
    /// and `touched`.
    fn cost_of_leaving(&mut self, r: usize) -> i64 {
        if self.cyclic && self.level[r] == Level::AtStart {
            return 0; // it is needed again to close the cycle
        }
        let q = self.q;
        let leaving = q.orbit[self.flag[r] as usize];
        for &rhombus in q.rhombi_of.get(leaving) {
            if self.used_faces[rhombus as usize] > 0 {
                continue;
            }
            for m in q.middles[rhombus as usize] {
                if m != leaving && self.is_to_come(m) {
                    if self.loss[m as usize] == 0 {
                        self.touched.push(m);
                    }
                    self.loss[m as usize] += 1;
                }
            }
        }
        self.total_gain(NONE)
    }

    /// Sum of `gain` over `touched` without one orbit, capped at `FATAL`.
    fn total_gain(&self, without: u32) -> i64 {
        let others = self.touched.iter().filter(|&&m| m != without);
        others.fold(0, |sum, &m| (sum + self.gain(m)).min(FATAL))
    }

    fn use_up_rhombi(&mut self, face: u32) {
        let q = self.q;
        for &rhombus in q.rhombi_of.get(face) {
            let used = &mut self.used_faces[rhombus as usize];
            if *used == 0 {
                for m in q.middles[rhombus as usize] {
                    self.degree[m as usize] -= 1;
                    if self.degree[m as usize] == 0 && self.visit[m as usize] == Visit::Unvisited {
                        self.stranded[self.b.rank[m as usize] as usize] += 1;
                    }
                }
            }
            *used += 1;
        }
    }

    fn free_rhombi(&mut self, face: u32) {
        let q = self.q;
        for &rhombus in q.rhombi_of.get(face) {
            let used = &mut self.used_faces[rhombus as usize];
            *used -= 1;
            if *used == 0 {
                for m in q.middles[rhombus as usize] {
                    if self.degree[m as usize] == 0 && self.visit[m as usize] == Visit::Unvisited {
                        self.stranded[self.b.rank[m as usize] as usize] -= 1;
                    }
                    self.degree[m as usize] += 1;
                }
            }
        }
    }

    fn apply(&mut self, r: usize, swap: Swap) {
        let q = self.q;
        let old = std::mem::replace(&mut self.flag[r], swap.face);
        let before = self.level[r];
        self.undo.push(Undo {
            rank: r as u8,
            level: before,
            face: old,
            lower: self.edge[r],
            upper: self.edge[r + 1],
            turn: self.turn,
        });
        self.edge[r] = swap.lower;
        self.edge[r + 1] = swap.upper;
        self.hash ^= self.hash_current[old as usize] ^ self.hash_current[swap.face as usize];
        let (from, to) = (q.orbit[old as usize], q.orbit[swap.face as usize]);
        if self.visit[to as usize] == Visit::Unvisited {
            self.unvisited[r] -= 1;
            self.total -= 1;
            self.hash ^= self.hash_visited[to as usize];
        } else {
            self.level[r] = Level::Closed;
            self.open_levels -= 1;
            self.turn = self.turn_to(r, swap.face);
            self.hash ^= self.hash_closed[r];
            if from == to {
                return;
            }
        }
        self.visit[to as usize] = Visit::Current;
        if self.cyclic && before == Level::AtStart {
            self.level[r] = Level::Moving;
            self.visit[from as usize] = Visit::Closing;
            return;
        }
        self.visit[from as usize] = Visit::Used;
        self.use_up_rhombi(from);
    }

    fn revert(&mut self) {
        let q = self.q;
        let u = self.undo.pop().expect("nothing to undo");
        let r = u.rank as usize;
        let new = std::mem::replace(&mut self.flag[r], u.face);
        self.edge[r] = u.lower;
        self.edge[r + 1] = u.upper;
        self.hash ^= self.hash_current[u.face as usize] ^ self.hash_current[new as usize];
        let (from, to) = (q.orbit[u.face as usize], q.orbit[new as usize]);
        if self.visit[from as usize] == Visit::Used {
            self.free_rhombi(from);
        }
        if self.level[r] == Level::Closed {
            self.open_levels += 1;
            self.hash ^= self.hash_closed[r];
            self.visit[to as usize] = Visit::Closing;
        } else {
            self.unvisited[r] += 1;
            self.total += 1;
            self.hash ^= self.hash_visited[to as usize];
            self.visit[to as usize] = Visit::Unvisited;
        }
        self.visit[from as usize] = Visit::Current;
        self.level[r] = u.level;
        self.turn = u.turn;
    }

    /// Can every level be finished on its own? The faces to come must have a
    /// hamiltonian path that starts at the current face and, in the cyclic
    /// case, ends at the first one. So the blocks of their graph must form a
    /// chain between the two. Blames faces that are in the way.
    fn viable(&mut self) -> bool {
        (1..self.b.ranks - 1).all(|r| {
            self.level[r] == Level::Closed || self.unvisited[r] == 0 || self.viable_level(r)
        })
    }

    fn viable_level(&mut self, r: usize) -> bool {
        let q = self.q;
        let root = q.orbit[self.flag[r] as usize];
        let closing = self.cyclic && self.level[r] == Level::Moving;
        let end = q.orbit[self.first[r] as usize] as usize;
        let to_come = self.unvisited[r] + usize::from(closing);
        if self.dfs.clock > u32::MAX / 2 {
            self.dfs.clock = 0;
            self.dfs.entered.fill(0);
        }
        let base = self.dfs.clock;
        let dfs = &mut self.dfs;
        let enter = |dfs: &mut Dfs, v: u32, parent: u32, via: u32| {
            dfs.clock += 1;
            dfs.entered[v as usize] = dfs.clock;
            dfs.low[v as usize] = dfs.clock;
            dfs.stack.push((v, q.neighbours.start[v as usize], parent, via));
        };
        dfs.stack.clear();
        enter(dfs, root, NONE, NONE);
        let mut leaves_root = false;
        // when the innermost part behind a cut vertex was entered
        let mut inner = NONE;
        while let Some(&mut (v, ref mut next, parent, via)) = dfs.stack.last_mut() {
            if *next < q.neighbours.start[v as usize + 1] {
                let (w, rhombus) = q.neighbours.data[*next as usize];
                *next += 1;
                if rhombus == via || self.used_faces[rhombus as usize] > 0 {
                    continue;
                }
                let time = dfs.entered[w as usize];
                if time > base {
                    dfs.low[v as usize] = dfs.low[v as usize].min(time);
                } else if matches!(self.visit[w as usize], Visit::Unvisited | Visit::Closing) {
                    if v == root && std::mem::replace(&mut leaves_root, true) {
                        self.blamed[w as usize] = true;
                        return false;
                    }
                    enter(dfs, w, v, rhombus);
                }
                continue;
            }
            dfs.stack.pop();
            if parent == NONE || parent == root {
                continue;
            }
            let low = dfs.low[v as usize];
            dfs.low[parent as usize] = dfs.low[parent as usize].min(low);
            if low < dfs.entered[parent as usize] {
                continue;
            }
            // `parent` separates what was entered since `v` from the rest
            let time = dfs.entered[v as usize];
            let chain = if self.cyclic && !closing {
                false // needs a cycle
            } else if inner == NONE {
                !closing || dfs.entered[end] >= time
            } else {
                time <= inner
            };
            if !chain {
                self.blamed[v as usize] = true;
                self.blamed[parent as usize] = true;
                return false;
            }
            inner = time;
        }
        if (dfs.clock - base) as usize == to_come + 1 {
            return true;
        }
        for &v in &self.b.levels[r] {
            let missed = self.dfs.entered[v as usize] <= base && self.is_to_come(v);
            self.blamed[v as usize] |= missed && q.orbit[v as usize] == v;
        }
        false
    }

    /// Append all moves from the current state. If there are none, blame the
    /// faces that would be cut off.
    fn expand(&mut self, leaf: u32, badness: i64, rng: &mut Rng, out: &mut Vec<Candidate>) {
        let (b, q) = (self.b, self.q);
        let before = out.len();
        self.in_the_way.clear();
        for r in 1..b.ranks - 1 {
            if self.level[r] == Level::Closed {
                continue;
            }
            let face = self.flag[r];
            let chain =
                b.chain_base[self.edge[r] as usize] + self.edge[r + 1] - b.up.start[face as usize];
            let from = q.orbit[face as usize];
            let mut leaving = None;
            for i in b.swaps.range(chain) {
                let v = b.swaps.data[i].face;
                if !self.may_enter(r, v) {
                    continue;
                }
                let to = q.orbit[v as usize];
                let mut change = match leaving {
                    Some(cost) => cost,
                    None => *leaving.insert(self.cost_of_leaving(r)),
                };
                if to != from {
                    // `to` no longer counts, whatever it would lose
                    let gain = if self.loss[to as usize] > 0 { self.gain(to) } else { 0 };
                    change = if change < FATAL {
                        change - gain
                    } else {
                        // maybe only `to` would have no rhombus left
                        self.total_gain(to)
                    };
                    change -= self.badness(to);
                    if self.cyclic && self.level[r] == Level::AtStart {
                        change += self.badness(from);
                    }
                }
                if self.mode == Mode::Skipping && self.visit[to as usize] != Visit::Unvisited {
                    // the rest of the level is skipped
                    let skipped = (self.unvisited[r] - self.stranded[r]) as i64;
                    change += skipped.saturating_mul(self.price(to)).min(FATAL / 4);
                }
                if change >= FATAL / 2 {
                    if out.len() == before {
                        let lost = |&&m: &&u32| self.degree[m as usize] == self.loss[m as usize];
                        self.in_the_way.extend(self.touched.iter().filter(lost));
                    }
                    continue;
                }
                let mut hash = self.hash
                    ^ self.hash_current[face as usize]
                    ^ self.hash_current[v as usize];
                hash ^= match self.visit[to as usize] {
                    Visit::Unvisited => self.hash_visited[to as usize],
                    _ => self.hash_closed[r],
                };
                let badness = badness + change;
                let key = badness + rng.below(self.noise) as i64;
                let token = (r as u32) << SWAP_BITS | i as u32;
                out.push(Candidate { key, badness, hash, leaf, token });
            }
            for m in self.touched.drain(..) {
                self.loss[m as usize] = 0;
            }
        }
        if out.len() == before {
            self.in_the_way.iter().for_each(|&m| self.blamed[m as usize] = true);
        }
    }

    /// Search from one flag. Returns the flags of a sweep; with a symmetry,
    /// already continued around the whole cycle.
    pub(crate) fn run(
        &mut self,
        flag: &[FaceId],
        memory: &mut Memory,
        rng: &mut Rng,
        stop: impl Fn() -> bool,
    ) -> Option<Vec<Flag>> {
        self.reset(flag);
        self.heavy.fill(1);
        self.blamed.fill(false);
        let m = memory;
        let width = m.width;
        let mut common_moves = 0; // moves shared by the whole beam
        m.start(width);
        let mut generation = 0;
        let (mut best, mut failures, mut dead_ends) = (0, 0, 0);
        let mut careful = 0; // check every generation up to here
        let check_interval = check_interval(self.b.num_faces);
        for step in 1usize.. {
            if step % 16 == 0 && stop() {
                return None;
            }
            if generation % CHECKPOINT == 0
                && m.checkpoints.last().is_none_or(|c| c.generation < generation)
            {
                self.blamed.fill(false);
                m.save(generation, common_moves);
            }

            // all moves of all states
            let check = generation <= careful || step % check_interval == 0;
            m.candidates.clear();
            let mut unviable = false;
            let mut leaf = 0;
            let look = if check { CHECKS_PER_LOOK } else { STATES_PER_LOOK };
            for &token in &m.tour {
                match token {
                    LEAF => {
                        if leaf % look == look - 1 && stop() {
                            return None;
                        }
                        if self.done() {
                            return Some(self.flags());
                        }
                        if !check || self.viable() {
                            self.expand(leaf, m.badness[leaf as usize], rng, &mut m.candidates);
                        } else {
                            unviable = true;
                        }
                        leaf += 1;
                    }
                    UP => self.revert(),
                    _ => self.make(token),
                }
            }

            if m.candidates.is_empty() {
                dead_ends += 1;
                if generation > best + CHECKPOINT {
                    failures = 0;
                } else {
                    failures += 1;
                }
                best = best.max(generation);
                if unviable {
                    careful = careful.max(generation + CHECKPOINT);
                }
                for (heavy, blamed) in self.heavy.iter_mut().zip(&mut self.blamed) {
                    if std::mem::take(blamed) {
                        *heavy = (*heavy * BLAME_FACTOR).min(MAX_BLAME);
                    }
                }
                let back = CHECKPOINT + CHECKPOINT * failures * failures / 9;
                let target = generation.saturating_sub(back);
                while m.checkpoints.last().is_some_and(|c| c.generation > target) {
                    m.spare.extend(m.checkpoints.pop());
                }
                let Some(c) = m.checkpoints.last() else { return None };
                if c.generation == 0 || dead_ends > MAX_DEAD_ENDS {
                    return None;
                }
                while common_moves > c.common_moves {
                    self.revert();
                    common_moves -= 1;
                }
                generation = c.generation;
                m.tour.clone_from(&c.tour);
                self.recount(&m.tour, &mut m.badness);
                m.new_families();
                continue;
            }

            generation += 1;
            if generation % ERA == 1 {
                m.new_families();
            }
            // at first all states are of one family
            m.select(if generation < ERA { width } else { width.div_ceil(MAX_SHARE) });
            common_moves += self.advance(m);
        }
        unreachable!()
    }

    fn make(&mut self, token: u32) {
        let (r, i) = move_of(token);
        self.apply(r, self.b.swaps.data[i]);
    }

    /// Replace the beam by the selected candidates. Makes the moves shared by
    /// all of them and returns their number.
    fn advance(&mut self, m: &mut Memory) -> usize {
        m.grow_tour();
        for i in 0..m.shared {
            self.make(m.next_tour[i]);
        }
        m.tour.clear();
        m.tour.extend_from_slice(&m.next_tour[m.shared..m.next_tour.len() - m.shared]);
        m.shared
    }

    /// Badness of all states of a tour from scratch, since `heavy` changed.
    fn recount(&mut self, tour: &[u32], out: &mut Vec<i64>) {
        out.clear();
        for &token in tour {
            match token {
                LEAF => out.push(self.total_badness()),
                UP => self.revert(),
                _ => self.make(token),
            }
        }
    }

    fn total_badness(&self) -> i64 {
        let q = self.q;
        let to_come = |&v: &u32| q.orbit[v as usize] == v && self.is_to_come(v);
        (0..self.b.num_faces as u32).filter(to_come).map(|v| self.badness(v)).sum()
    }

    /// The flags of the whole sweep; with a symmetry, all around the cycle.
    fn flags(&self) -> Vec<Flag> {
        let mut flags = self.path();
        if self.q.order() > 1 {
            let map = &self.q.powers[self.turn as usize];
            let steps = flags.len() - 1;
            for i in 0..steps * (self.q.order() as usize - 1) {
                let next = flags[i + 1].iter().map(|&f| map[f] as FaceId).collect();
                flags.push(next);
            }
        }
        flags
    }

    /// The flags up to the current state, without bottom and top.
    fn path(&self) -> Vec<Flag> {
        self.path_since(0)
    }

    /// The same without the flags before the given number of moves.
    fn path_since(&self, moves: usize) -> Vec<Flag> {
        let last = self.flag.len() - 1;
        let face = |&f: &u32| f as FaceId;
        let mut flag: Flag = self.flag[1..last].iter().map(face).collect();
        let mut flags = vec![flag.clone()];
        for u in self.undo[moves..].iter().rev() {
            flag[u.rank as usize - 1] = u.face as FaceId;
            flags.push(flag.clone());
        }
        flags.reverse();
        flags
    }
}

/// Everything whose size depends on the width of the beam, for reuse.
pub(crate) struct Memory {
    width: usize,
    tour: Vec<u32>,
    next_tour: Vec<u32>,
    /// length of the path from the root that all states of `next_tour` share
    shared: usize,
    /// per state
    badness: Vec<i64>,
    /// per state: its ancestor at the beginning of the era
    family: Vec<u32>,
    next_family: Vec<u32>,
    family_size: Vec<u32>,
    candidates: Vec<Candidate>,
    /// hash set for one generation: entries count if they carry its stamp
    seen: Vec<(u64, u32)>,
    stamp: u32,
    checkpoints: Vec<Checkpoint>,
    /// checkpoints for reuse
    spare: Vec<Checkpoint>,
}

impl Memory {
    pub(crate) fn new(width: usize) -> Self {
        Memory {
            width,
            tour: Vec::with_capacity(4 * width),
            next_tour: Vec::with_capacity(4 * width),
            shared: 0,
            badness: Vec::with_capacity(width),
            family: Vec::with_capacity(width),
            next_family: Vec::with_capacity(width),
            family_size: Vec::with_capacity(width),
            candidates: Vec::with_capacity(8 * width),
            seen: vec![(0, 0); (4 * width).next_power_of_two()],
            stamp: 0,
            checkpoints: vec![],
            spare: vec![],
        }
    }

    fn set_width(&mut self, width: usize) {
        self.width = width;
        if self.seen.len() < 4 * width {
            self.seen = vec![(0, 0); (4 * width).next_power_of_two()];
            self.stamp = 0;
        }
    }

    fn save(&mut self, generation: usize, common_moves: usize) {
        if self.checkpoints.len() == MAX_CHECKPOINTS {
            let old = MAX_CHECKPOINTS - RECENT_CHECKPOINTS;
            for i in (1..old).step_by(2).rev() {
                self.spare.push(self.checkpoints.remove(i));
            }
        }
        let mut c = self.spare.pop().unwrap_or_default();
        c.generation = generation;
        c.common_moves = common_moves;
        c.tour.clone_from(&self.tour);
        self.checkpoints.push(c);
    }

    /// A beam of one state, the current one.
    fn start(&mut self, width: usize) {
        self.set_width(width);
        self.tour.clear();
        self.tour.push(LEAF);
        self.badness.clear();
        self.badness.push(0);
        self.new_families();
        self.spare.append(&mut self.checkpoints);
    }

    /// Every state starts a family of its own.
    fn new_families(&mut self) {
        self.family.clear();
        self.family.extend(0..self.badness.len() as u32);
    }

    /// Keep the best candidates: `width` at most, without repeated states, and
    /// at most `limit` from one family. Sorts them by leaf.
    fn select(&mut self, limit: usize) {
        let width = self.width;
        let c = &mut self.candidates;
        // most of the time some multiple of `width` is enough to choose from
        let pool = c.len().min(6 * width);
        if pool < c.len() {
            c.select_nth_unstable_by_key(pool - 1, |c| c.key);
        }
        c[..pool].sort_unstable_by_key(|c| c.key);
        self.family_size.clear();
        self.family_size.resize(self.family.iter().max().map_or(0, |&f| f as usize + 1), 0);
        self.stamp = self.stamp.checked_add(1).unwrap_or_else(|| {
            self.seen.fill((0, 0));
            1
        });
        let mask = self.seen.len() - 1;
        let mut kept = 0;
        for i in 0..pool {
            let x = c[i];
            let family = &mut self.family_size[self.family[x.leaf as usize] as usize];
            if *family as usize >= limit {
                continue;
            }
            let mut slot = x.hash as usize & mask;
            while self.seen[slot].1 == self.stamp && self.seen[slot].0 != x.hash {
                slot = (slot + 1) & mask;
            }
            if self.seen[slot].1 == self.stamp {
                continue;
            }
            self.seen[slot] = (x.hash, self.stamp);
            *family += 1;
            c[kept] = x;
            kept += 1;
            if kept == width {
                break;
            }
        }
        c.truncate(kept);
        c.sort_unstable_by_key(|c| (c.leaf, c.token));
        self.next_family.clear();
        self.next_family.extend(c.iter().map(|c| self.family[c.leaf as usize]));
        std::mem::swap(&mut self.family, &mut self.next_family);
        self.badness.clear();
        self.badness.extend(c.iter().map(|c| c.badness));
    }

    /// Put the selected moves in place of the old states and drop branches
    /// that ended.
    fn grow_tour(&mut self) {
        let next = &mut self.next_tour;
        next.clear();
        let mut chosen = self.candidates.iter().peekable();
        let mut leaf = 0;
        for &token in &self.tour {
            match token {
                LEAF => {
                    while let Some(c) = chosen.next_if(|c| c.leaf == leaf) {
                        next.extend([c.token, LEAF, UP]);
                    }
                    leaf += 1;
                }
                // nothing below the last move?
                UP if next.last().is_some_and(|&t| t < UP) => {
                    next.pop();
                }
                _ => next.push(token),
            }
        }
        let mut depth = 0;
        let mut started = false;
        self.shared = usize::MAX;
        let last_leaf = next.iter().rposition(|&t| t == LEAF).expect("empty beam");
        for &token in &next[..=last_leaf] {
            match token {
                LEAF => started = true,
                UP => depth -= 1,
                _ => depth += 1,
            }
            if started {
                self.shared = self.shared.min(depth);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------

const MIN_WIDTH: usize = 8;
const MAX_WIDTH: usize = 1 << 16;
/// Beams before growing.
const RUNS_BEFORE_GROWING: u64 = 4;
/// Every other worker stops its beams after this time and only grows.
const BEAMS_FIRST: Duration = Duration::from_secs(4);
/// Growing with a symmetry goes on for half as long as all growing before, at
/// least this long, and longer while it is about to complete the sweep.
const MIN_SYMMETRIC_GROWING: Duration = Duration::from_secs(2);
/// Where a symmetry leaves fewer orbits, beams are better.
const MIN_ORBITS: usize = 2000;
/// On a level with fewer orbits, growing would shut itself in: the first flag
/// is not entered again before the end.
const MIN_ORBITS_PER_LEVEL: usize = 4;
const GROWING_SLICE: Duration = Duration::from_millis(50);
/// Runs before the first symmetric one.
const RUNS_BEFORE_SYMMETRY: u64 = 4;
/// Time for finding symmetries before each symmetric run, in all.
const SYMMETRY_SLICE: Duration = Duration::from_millis(20);
/// Limit for the runs of beams. Growing may take a tenth of all time.
const MAX_SYMMETRY_TIME: Duration = Duration::from_secs(20);

/// One worker's endless series of beam searches from random flags. Which
/// width is best is not known in advance, so all powers of two up to a slowly
/// growing limit get the same share of the time.
pub(crate) struct Seeker<'a> {
    l: &'a Lattice,
    b: &'a Board,
    cyclic: bool,
    symmetries: &'a Symmetries,
    symmetry_search: SymmetrySearch,
    rng: Rng,
    runs: u64,
    min_width: usize,
    beam: Beam<'a>,
    memory: Memory,
    grower: Grower<'a>,
    /// time for beams from random flags, and for growing
    searching: Duration,
    growing: Duration,
    /// no beams after `BEAMS_FIRST`
    only_first: bool,
    worker: usize,
    workers: usize,
    /// the part of `growing` with a symmetry
    symmetric: Duration,
}

impl<'a> Seeker<'a> {
    /// `q` are the orbits without a symmetry.
    pub(crate) fn new(
        l: &'a Lattice,
        b: &'a Board,
        q: &'a Orbits,
        cyclic: bool,
        symmetries: &'a Symmetries,
        worker: usize,
        workers: usize,
    ) -> Self {
        let mut rng = Rng::new(worker as u64);
        Seeker {
            l,
            b,
            cyclic,
            symmetries,
            symmetry_search: SymmetrySearch::new(l, &mut rng),
            runs: 0,
            // some workers start wide, for large posets
            min_width: MIN_WIDTH << (2 * ((worker + worker / 4) % 4)),
            beam: Beam::new(b, q, cyclic, &mut rng),
            memory: Memory::new(MIN_WIDTH),
            grower: Grower::new(b, q, cyclic, &mut rng),
            searching: Duration::ZERO,
            growing: Duration::ZERO,
            only_first: worker % 2 == 1,
            worker,
            workers,
            symmetric: Duration::ZERO,
            rng,
        }
    }

    /// Search for a while: one beam from a random flag, or go on growing.
    pub(crate) fn run(&mut self, stop: impl Fn() -> bool) -> Option<Strip> {
        let start = Instant::now();
        let left = BEAMS_FIRST.saturating_sub(self.searching);
        let slice = if !self.only_first {
            self.searching.saturating_sub(self.growing)
        } else if left.is_zero() {
            GROWING_SLICE
        } else {
            Duration::ZERO
        };
        if (self.runs >= RUNS_BEFORE_GROWING || left.is_zero()) && !slice.is_zero() {
            let symmetry = self.symmetry_to_grow(&stop);
            let is_symmetric = symmetry.is_some();
            let flags = match symmetry {
                Some(q) => {
                    let mut grower = Grower::new(self.b, &q, true, &mut self.rng);
                    let time = (self.growing / 2).max(MIN_SYMMETRIC_GROWING);
                    let mut flags = grower.run(self.l, time, &mut self.rng, &stop);
                    while flags.is_none() && grower.is_completing() && !stop() {
                        flags = grower.run(self.l, GROWING_SLICE, &mut self.rng, &stop);
                    }
                    flags
                }
                _ => self.grower.run(self.l, slice, &mut self.rng, &stop),
            };
            self.growing += start.elapsed();
            if is_symmetric {
                self.symmetric += start.elapsed();
            }
            return to_strip(self.l, &flags?, self.cyclic);
        }
        let only_first = self.only_first;
        let strip = self.search(|| stop() || only_first && start.elapsed() > left);
        self.searching += start.elapsed();
        strip
    }

    /// In the cyclic case, half of the workers that only grow use symmetries,
    /// and a worker on its own does so half of the time.
    fn symmetry_to_grow(&mut self, stop: &impl Fn() -> bool) -> Option<Orbits> {
        let is_due = self.symmetric < self.growing / 2;
        let mine = if self.workers == 1 { is_due } else { self.worker % 4 == 1 };
        if !self.cyclic || !mine {
            return None;
        }
        // on large posets, finding symmetries takes a while
        if self.symmetry_search.spent < (self.searching + self.growing) / 10 {
            let slice = SYMMETRY_SLICE;
            self.symmetry_search.run(self.l, self.symmetries, &mut self.rng, slice, stop);
        }
        let symmetry = self.symmetries.pick(&mut self.rng)?;
        if self.b.num_faces / symmetry.order < MIN_ORBITS {
            return None;
        }
        let q = Orbits::new(self.b, Some(&symmetry));
        let is_wide = |r: usize| self.b.levels[r].len() == 1 || q.size[r] >= MIN_ORBITS_PER_LEVEL;
        (1..self.b.ranks - 1).all(is_wide).then_some(q)
    }

    fn search(&mut self, stop: impl Fn() -> bool) -> Option<Strip> {
        self.runs += 1;
        // the SAT search waits only briefly for symmetries
        if cfg!(feature = "sat") && self.cyclic && self.runs == 1 {
            self.symmetry_search.run(
                    self.l,
                    self.symmetries,
                    &mut self.rng,
                    SYMMETRY_SLICE,
                    &stop,
                );
        }
        // 1, 2, 1, 4, 1, 2, 1, 8, ...
        let width = self.min_width << self.runs.trailing_zeros().min(16);
        self.memory.set_width(width.min(MAX_WIDTH));
        let flag = random_flag(self.l, &mut self.rng);
        let mut symmetry = None;
        // Not every strip is symmetric, so do every other round without.
        let round = self.runs >> self.runs.trailing_zeros();
        if self.cyclic && self.runs > RUNS_BEFORE_SYMMETRY && round % 4 == 1 {
            if self.symmetry_search.spent < MAX_SYMMETRY_TIME {
                self.symmetry_search.run(
                    self.l,
                    self.symmetries,
                    &mut self.rng,
                    SYMMETRY_SLICE,
                    &stop,
                );
            }
            symmetry = self.symmetries.pick(&mut self.rng);
        }
        let flags = match symmetry {
            None => self.beam.run(&flag, &mut self.memory, &mut self.rng, stop),
            Some(s) => {
                let q = Orbits::new(self.b, Some(&s));
                let mut beam = Beam::new(self.b, &q, true, &mut self.rng);
                beam.run(&flag, &mut self.memory, &mut self.rng, stop)
            }
        }?;
        to_strip(self.l, &flags, self.cyclic)
    }
}

/// The flags of one run from a random flag.
#[cfg(test)]
pub(crate) fn beam_flags(
    l: &Lattice,
    cyclic: bool,
    symmetry: Option<&Symmetry>,
    rng: &mut Rng,
) -> Option<Vec<Flag>> {
    let b = Board::new(l)?;
    let q = Orbits::new(&b, symmetry);
    let flag = random_flag(l, rng);
    Beam::new(&b, &q, cyclic, rng).run(&flag, &mut Memory::new(64), rng, || false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rhombic::strips;
    use crate::sweep::tests::small_lattices;

    fn seek(l: &Lattice, cyclic: bool, symmetries: &Symmetries, runs: usize) -> Vec<Strip> {
        let b = Board::new(l).unwrap();
        let q = Orbits::new(&b, None);
        let mut seeker = Seeker::new(l, &b, &q, cyclic, symmetries, 0, 1);
        (0..runs).filter_map(|_| seeker.run(|| false)).collect()
    }

    #[test]
    fn beams_find_strips_of_the_layer_search() {
        for (name, l) in small_lattices() {
            for cyclic in [false, true] {
                let mut all: Vec<Strip> = strips(&l, cyclic).collect();
                all.sort();
                let found = seek(&l, cyclic, &Symmetries::default(), 200);
                assert_eq!(found.is_empty(), all.is_empty(), "{name} cyclic={cyclic}");
                for strip in found {
                    assert!(all.binary_search(&strip).is_ok(), "{name} cyclic={cyclic} {strip:?}");
                }
            }
        }
    }

    /// Everything kept up to date along the way must match a fresh count, and
    /// undoing all moves must lead back to the start.
    #[test]
    fn bookkeeping_is_consistent() {
        let l = Lattice::from_file("lattices/cube4d").unwrap();
        let b = Board::new(&l).unwrap();
        let mut rng = Rng::new(1);
        let mut choices = vec![None];
        choices.extend(Symmetries::find(&l).pick(&mut rng).map(Some));
        assert_eq!(choices.len(), 2);
        for symmetry in choices {
            let q = Orbits::new(&b, symmetry.as_ref());
            for cyclic in [false, true] {
                if symmetry.is_some() && !cyclic {
                    continue;
                }
                let mut beam = Beam::new(&b, &q, cyclic, &mut rng);
                for _ in 0..200 {
                    beam.reset(&random_flag(&l, &mut rng));
                    beam.heavy.iter_mut().for_each(|h| *h = 1 + rng.below(3) as i64);
                    let mut badness = 0;
                    let mut moves = 0;
                    loop {
                        let sum = |beam: &Beam| -> i64 {
                            let mut faces: Vec<u32> = q.orbit.clone();
                            faces.sort_unstable();
                            faces.dedup();
                            faces.retain(|&f| beam.is_to_come(f));
                            faces.iter().map(|&f| beam.badness(f)).sum()
                        };
                        let mut degree = vec![0; b.num_faces];
                        for (m, used) in q.middles.iter().zip(&beam.used_faces) {
                            if *used == 0 {
                                m.iter().for_each(|&m| degree[m as usize] += 1);
                            }
                        }
                        assert_eq!(degree, beam.degree);
                        if moves == 0 {
                            badness = sum(&beam);
                        }
                        assert_eq!(badness, sum(&beam));
                        assert_eq!(badness, beam.total_badness());
                        let mut out = vec![];
                        beam.expand(0, badness, &mut rng, &mut out);
                        assert!(beam.loss.iter().all(|&x| x == 0));
                        if out.is_empty() {
                            break;
                        }
                        let c = out[rng.below(out.len())];
                        let (r, i) = move_of(c.token);
                        beam.apply(r, b.swaps.data[i]);
                        assert_eq!(beam.hash, c.hash);
                        badness = c.badness;
                        moves += 1;
                    }
                    (0..moves).for_each(|_| beam.revert());
                    assert_eq!(beam.hash, 0);
                    assert_eq!(beam.flag, beam.first);
                    assert_eq!(beam.degree, q.degree);
                    assert!(beam.used_faces.iter().all(|&x| x == 0));
                }
            }
        }
    }

    /// A state with a completion must never be called dead.
    #[test]
    fn sweeps_stay_viable() {
        for (name, l) in small_lattices() {
            let b = Board::new(&l).unwrap();
            let q = Orbits::new(&b, None);
            let mut rng = Rng::new(2);
            let mut memory = Memory::new(64);
            for cyclic in [false, true] {
                let mut beam = Beam::new(&b, &q, cyclic, &mut rng);
                for _ in 0..50 {
                    let flag = random_flag(&l, &mut rng);
                    if beam.run(&flag, &mut memory, &mut rng, || false).is_some() {
                        while !beam.undo.is_empty() {
                            assert!(beam.viable(), "{name} cyclic={cyclic}");
                            beam.revert();
                        }
                    }
                }
            }
        }
    }
}
