//! Flag sweeps: a strip read from left to right.
//!
//! A flag is a chain with one face per level. A sweep changes one face at a
//! time inside a rhombus and visits every face in one interval; the rhombi it
//! crosses form a strip. Searching for a sweep grows all levels together, so
//! conflicts between levels show up immediately. That is what the [beam
//! search](crate::beam) does; here are the parts it shares with others.
//!
//! In the cyclic case a fixed-point-free symmetry `g` of order `k` cuts the
//! problem to a sweep from a flag `F` to `g(F)` that visits every orbit once.

use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::lattice::{FaceId, Lattice};
use crate::rhombic::Strip;

pub(crate) type Flag = Vec<FaceId>;

/// xorshift64: fast, and reproducible without a dependency.
pub(crate) struct Rng(u64);

impl Rng {
    pub(crate) fn new(seed: u64) -> Self {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15u64.wrapping_mul(seed + 1) | 1);
        for _ in 0..8 {
            rng.next();
        }
        rng
    }
    pub(crate) fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    /// A number in 0..1.
    pub(crate) fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    pub(crate) fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// Sweeps need a properly graded poset: covers join neighbouring levels, and
/// every face lies on a chain through all levels.
pub(crate) fn is_sweepable(l: &Lattice) -> bool {
    let top = l.dim();
    top > 0
        && (0..=top).all(|d| !l.level(d).is_empty())
        && l.faces().all(|(id, f)| {
            (f.dim() == top || !f.upset().is_empty())
                && (f.dim() == 0 || !f.downset().is_empty())
                && f.upset().iter().all(|&u| {
                    l.face(u).dim() == f.dim() + 1 && l.face(u).downset().contains(&id)
                })
                && f.downset().iter().all(|&u| l.face(u).upset().contains(&id))
        })
}

pub(crate) fn random_flag(l: &Lattice, rng: &mut Rng) -> Flag {
    let mut flag = vec![l.level(0)[rng.below(l.level(0).len())]];
    while flag.len() <= l.dim() {
        let up = l.face(flag[flag.len() - 1]).upset();
        flag.push(up[rng.below(up.len())]);
    }
    flag
}

/// Faces that can replace `flag[r]`.
pub(crate) fn replacements<'a>(
    l: &'a Lattice,
    flag: &'a [FaceId],
    r: usize,
) -> impl Iterator<Item = FaceId> + 'a {
    let pool = match flag.get(r + 1) {
        Some(&up) => l.face(up).downset(),
        None => l.level(r),
    };
    pool.iter().copied().filter(move |&v| {
        v != flag[r] && (r == 0 || l.face(v).downset().contains(&flag[r - 1]))
    })
}

// ---------------------------------------------------------------------------
// Symmetries
// ---------------------------------------------------------------------------

/// A symmetry whose nontrivial powers fix no face, except faces that are
/// alone on their level.
#[derive(Clone)]
pub(crate) struct Symmetry {
    pub(crate) order: usize,
    pub(crate) map: Arc<Vec<FaceId>>,
}

impl Symmetry {
    /// Every face's representative in its orbit, the smallest member.
    pub(crate) fn orbits(&self) -> Vec<FaceId> {
        let mut orbit = vec![usize::MAX; self.map.len()];
        for i in 0..orbit.len() {
            let mut j = i;
            while orbit[j] == usize::MAX {
                orbit[j] = i;
                j = self.map[j];
            }
        }
        orbit
    }
}

/// The symmetry taking flag `a` to flag `b`, if there is one. Only for posets
/// where every `replacements` set has at most one element (e.g. polytopes):
/// there a symmetry is determined by the image of one flag, since the images of
/// `x < y < z` in consecutive levels determine that of the other face between
/// `x` and `z`. Takes time proportional to the number of such triples; the
/// number of flags can be astronomical.
fn symmetry_between(l: &Lattice, a: &Flag, b: &Flag) -> Option<Vec<FaceId>> {
    let n = l.num_faces();
    let top = a.len() - 1;
    let mut map = vec![usize::MAX; n];
    let mut todo = vec![];
    for (&u, &v) in a.iter().zip(b) {
        map[u] = v;
        todo.push(u);
    }
    // the mapped faces next to `u`; `None` stands for the end of the poset
    let mapped = |map: &[FaceId], u: FaceId, up: bool| -> Vec<Option<FaceId>> {
        let f = l.face(u);
        if f.dim() == if up { top } else { 0 } {
            return vec![None];
        }
        let next = if up { f.upset() } else { f.downset() };
        next.iter().filter(|&&v| map[v] != usize::MAX).map(|&v| Some(v)).collect()
    };
    let mut triples = vec![];
    while let Some(u) = todo.pop() {
        // all triples with `u`
        let (below, above) = (mapped(&map, u, false), mapped(&map, u, true));
        triples.clear();
        for &x in &below {
            triples.extend(above.iter().map(|&z| (x, u, z)));
        }
        for &y in above.iter().flatten() {
            triples.extend(mapped(&map, y, true).into_iter().map(|z| (Some(u), y, z)));
        }
        for &y in below.iter().flatten() {
            triples.extend(mapped(&map, y, false).into_iter().map(|x| (x, y, Some(u))));
        }
        for &(x, y, z) in &triples {
            let image = |f: Option<FaceId>| f.map(|f| map[f]);
            match (other_between(l, x, y, z)?, other_between(l, image(x), map[y], image(z))?) {
                (None, None) => {}
                (Some(v), Some(w)) if map[v] == usize::MAX => {
                    map[v] = w;
                    todo.push(v);
                }
                (Some(v), Some(w)) if map[v] == w => {}
                _ => return None,
            }
        }
    }
    // confirm that it is an automorphism
    let mut hit = vec![false; n];
    for &v in &map {
        if v == usize::MAX || std::mem::replace(&mut hit[v], true) {
            return None;
        }
    }
    let ok = l.faces().all(|(id, f)| {
        let image = l.face(map[id]);
        f.dim() == image.dim()
            && f.upset().len() == image.upset().len()
            && f.upset().iter().all(|&u| image.upset().contains(&map[u]))
    });
    ok.then_some(map)
}

/// The face other than `y` between `x` and `z`, if there is one. `None` if
/// there are several.
fn other_between(
    l: &Lattice,
    x: Option<FaceId>,
    y: FaceId,
    z: Option<FaceId>,
) -> Option<Option<FaceId>> {
    let pool = z.map_or_else(|| l.level(l.face(y).dim()), |z| l.face(z).downset());
    let is_above = |v: FaceId| x.is_none_or(|x| l.face(v).downset().contains(&x));
    let mut others = pool.iter().copied().filter(|&v| v != y && is_above(v));
    let other = others.next();
    others.next().is_none().then_some(other)
}

/// A 2-colouring of the graph of moves on every level where it is connected
/// and has one; `None` for the faces of other levels.
fn level_colours(l: &Lattice) -> Vec<Option<bool>> {
    let mut colours = vec![None; l.num_faces()];
    for d in 0..=l.dim() {
        let level = l.level(d);
        let Some(&root) = level.first() else { continue };
        colours[root] = Some(false);
        let mut todo = vec![root];
        let mut reached = 1;
        let mut proper = true;
        while let Some(f) = todo.pop() {
            let colour = colours[f].map(|c: bool| !c);
            let pools: Vec<&[FaceId]> = if d < l.dim() {
                l.face(f).upset().iter().map(|&u| l.face(u).downset()).collect()
            } else {
                l.face(f).downset().iter().map(|&x| l.face(x).upset()).collect()
            };
            for &v in pools.into_iter().flatten().filter(|&&v| v != f) {
                let below = l.face(v).downset();
                if 0 < d && d < l.dim() && !l.face(f).downset().iter().any(|x| below.contains(x)) {
                    continue;
                }
                if colours[v].is_none() {
                    colours[v] = colour;
                    todo.push(v);
                    reached += 1;
                } else if colours[v] != colour {
                    proper = false;
                }
            }
        }
        if !proper || reached < level.len() {
            level.iter().for_each(|&f| colours[f] = None);
        }
    }
    colours
}

/// Order of `g` if its nontrivial powers fix no face that has company.
fn free_order(l: &Lattice, g: &[FaceId]) -> Option<usize> {
    let mut power = g.to_vec();
    let mut order = 1;
    while power.iter().enumerate().any(|(i, &x)| i != x) {
        if power.iter().enumerate().any(|(i, &x)| i == x && l.level(l.face(i).dim()).len() > 1) {
            return None;
        }
        power.iter_mut().for_each(|x| *x = g[*x]);
        order += 1;
    }
    Some(order)
}

/// Free symmetries found so far, shared by all workers.
///
/// A high order means a small search, but may admit no symmetric strip at all
/// (order 8 for the 4-cube), so all orders are kept.
#[derive(Default)]
pub(crate) struct Symmetries {
    pool: Mutex<Pool>,
    colours: OnceLock<Vec<Option<bool>>>,
}

#[derive(Default)]
struct Pool {
    by_order: BTreeMap<usize, Vec<Arc<Vec<FaceId>>>>,
    /// known to admit no symmetric strip
    useless: HashSet<Arc<Vec<FaceId>>>,
}

impl Symmetries {
    /// A random symmetry of a random order.
    pub(crate) fn pick(&self, rng: &mut Rng) -> Option<Symmetry> {
        let pool = self.pool.lock().unwrap();
        if pool.by_order.is_empty() {
            return None;
        }
        let (&order, maps) = pool.by_order.iter().nth(rng.below(pool.by_order.len()))?;
        Some(Symmetry { order, map: maps[rng.below(maps.len())].clone() })
    }

    #[cfg(feature = "sat")]
    pub(crate) fn discard(&self, symmetry: &Symmetry) {
        let mut pool = self.pool.lock().unwrap();
        if let Some(maps) = pool.by_order.get_mut(&symmetry.order) {
            maps.retain(|map| *map != symmetry.map);
            if maps.is_empty() {
                pool.by_order.remove(&symmetry.order);
            }
        }
        pool.useless.insert(symmetry.map.clone());
    }

    /// Is there no parity obstruction? If the graph of moves on some level has
    /// a 2-colouring, every move changes the colour, so the number of moves
    /// from a face to its image must fit their colours. This excludes, for
    /// example, all free symmetries of the 5-cube.
    fn parity_fits(&self, l: &Lattice, g: &[FaceId], order: usize) -> bool {
        let colours = self.colours.get_or_init(|| level_colours(l));
        (0..=l.dim()).filter(|&d| l.level(d).len() > 1).all(|d| {
            let odd = (l.level(d).len() / order) % 2 == 1;
            l.level(d).iter().all(|&f| match (colours[f], colours[g[f]]) {
                (Some(a), Some(b)) => (a != b) == odd,
                _ => true,
            })
        })
    }

    /// Add all free powers of `g`.
    fn offer(&self, l: &Lattice, g: &[FaceId]) {
        let mut power = g.to_vec();
        while power.iter().enumerate().any(|(i, &x)| i != x) {
            let order = free_order(l, &power).filter(|&k| self.parity_fits(l, &power, k));
            if let Some(order) = order {
                let mut pool = self.pool.lock().unwrap();
                let known = pool.by_order.get(&order).map_or(&[][..], |maps| maps);
                if known.len() < MAX_PER_ORDER
                    && !known.iter().any(|map| **map == power)
                    && !pool.useless.contains(&power)
                {
                    pool.by_order.entry(order).or_default().push(Arc::new(power.clone()));
                }
            }
            power.iter_mut().for_each(|x| *x = g[*x]);
        }
    }
}

#[cfg(test)]
impl Symmetries {
    #[cfg(feature = "sat")]
    pub(crate) fn only(symmetry: Symmetry) -> Self {
        let out = Symmetries::default();
        out.pool.lock().unwrap().by_order.insert(symmetry.order, vec![symmetry.map]);
        out
    }

    /// The free symmetries a short search finds.
    pub(crate) fn find(l: &Lattice) -> Self {
        let mut rng = Rng::new(0);
        let out = Symmetries::default();
        SymmetrySearch::new(l, &mut rng).run(l, &out, &mut rng, Duration::from_millis(300), &|| false);
        out
    }

    #[cfg(feature = "sat")]
    pub(crate) fn into_vec(self) -> Vec<Symmetry> {
        let pool = self.pool.into_inner().unwrap();
        pool.by_order
            .into_iter()
            .flat_map(|(order, maps)| maps.into_iter().map(move |map| Symmetry { order, map }))
            .collect()
    }
}

/// Finds symmetries. Comparing flags is slow and rarely hits a free symmetry
/// in a large group, so it only provides generators; random products of those
/// are cheap to form and to test.
pub(crate) struct SymmetrySearch {
    from: Flag,
    generators: Vec<Vec<FaceId>>,
    pub(crate) spent: Duration,
}

const MAX_GENERATORS: usize = 8;
const MAX_PER_ORDER: usize = 64;

impl SymmetrySearch {
    pub(crate) fn new(l: &Lattice, rng: &mut Rng) -> Self {
        SymmetrySearch { from: random_flag(l, rng), generators: vec![], spent: Duration::ZERO }
    }

    /// Work for about `time`.
    pub(crate) fn run(
        &mut self,
        l: &Lattice,
        out: &Symmetries,
        rng: &mut Rng,
        time: Duration,
        stop: &impl Fn() -> bool,
    ) {
        let start = Instant::now();
        let is_over = || start.elapsed() >= time || stop();
        while !is_over() {
            if self.generators.len() < MAX_GENERATORS {
                if let Some(g) = symmetry_between(l, &self.from, &random_flag(l, rng)) {
                    if g.iter().enumerate().any(|(i, &x)| i != x) {
                        out.offer(l, &g);
                        self.generators.push(g);
                    }
                }
            }
            let n = self.generators.len();
            for k in 0..if n > 1 { 64 } else { 0 } {
                // one product at least, however long the comparison took
                if stop() || k > 0 && is_over() {
                    break;
                }
                let (i, j) = (rng.below(n), rng.below(n));
                if i != j {
                    let product = self.generators[i].iter().map(|&x| self.generators[j][x]).collect();
                    self.generators[i] = product;
                    out.offer(l, &self.generators[i]);
                }
            }
        }
        self.spent += start.elapsed();
    }
}

// ---------------------------------------------------------------------------
// Search state
// ---------------------------------------------------------------------------

#[cfg(feature = "sat")]
#[derive(Clone, Copy, PartialEq)]
enum Visit {
    Unvisited,
    Current,
    Retired,
    /// face of the first flag, to be entered once more to close the cycle
    Closing,
}

#[cfg(feature = "sat")]
#[derive(Clone, Copy, PartialEq)]
enum Level {
    AtStart,
    Moving,
    Closed,
}

#[cfg(feature = "sat")]
struct State<'a> {
    l: &'a Lattice,
    cyclic: bool,
    g: Option<&'a [FaceId]>,
    /// representative of each face's orbit; all per-face data is per orbit
    orbit: &'a [FaceId],
    visit: Vec<Visit>,
    /// covers below / above that are not retired
    live_below: Vec<u32>,
    live_above: Vec<u32>,
    unvisited: Vec<usize>,
    total: usize,
    first: Flag,
    flag: Flag,
    level: Vec<Level>,
}

#[cfg(feature = "sat")]
impl<'a> State<'a> {
    fn new(
        l: &'a Lattice,
        cyclic: bool,
        g: Option<&'a [FaceId]>,
        orbit: &'a [FaceId],
        flag: Flag,
    ) -> Self {
        let mut unvisited = vec![0; flag.len()];
        for (id, f) in l.faces() {
            unvisited[f.dim()] += usize::from(orbit[id] == id);
        }
        let mut visit = vec![Visit::Unvisited; l.num_faces()];
        for (r, &f) in flag.iter().enumerate() {
            visit[orbit[f]] = Visit::Current;
            unvisited[r] -= 1;
        }
        State {
            l,
            cyclic,
            g,
            orbit,
            visit,
            live_below: l.faces().map(|(_, f)| f.downset().len() as u32).collect(),
            live_above: l.faces().map(|(_, f)| f.upset().len() as u32).collect(),
            total: unvisited.iter().sum(),
            level: (0..flag.len())
                .map(|r| if l.level(r).len() == 1 { Level::Closed } else { Level::AtStart })
                .collect(),
            unvisited,
            first: flag.clone(),
            flag,
        }
    }

    fn done(&self) -> bool {
        self.total == 0 && (!self.cyclic || self.level.iter().all(|&x| x == Level::Closed))
    }

    fn may_enter(&self, r: usize, v: FaceId) -> bool {
        match self.visit[self.orbit[v]] {
            Visit::Unvisited => true,
            Visit::Closing => self.unvisited[r] == 0 && self.closes(r, v),
            // the level is a single orbit: its only move closes it
            Visit::Current => {
                self.cyclic
                    && self.unvisited[r] == 0
                    && self.level[r] == Level::AtStart
                    && self.closes(r, v)
            }
            Visit::Retired => false,
        }
    }

    /// Is `v` where the sweep has to end on level `r`?
    fn closes(&self, r: usize, v: FaceId) -> bool {
        v == self.g.map_or(self.first[r], |g| g[self.first[r]])
    }

    /// Replace `flag[r]` by `v`. Returns false if an unvisited face lost its
    /// last live neighbour above or below and can no longer be reached.
    fn apply(&mut self, r: usize, v: FaceId) -> bool {
        let (old, new) = (self.orbit[self.flag[r]], self.orbit[v]);
        if old == new {
            self.flag[r] = v;
            self.level[r] = Level::Closed;
            return true;
        }
        if self.visit[new] == Visit::Closing {
            self.level[r] = Level::Closed;
        } else {
            self.unvisited[r] -= 1;
            self.total -= 1;
        }
        self.visit[new] = Visit::Current;
        let leaving = std::mem::replace(&mut self.flag[r], v);
        if self.cyclic && self.level[r] == Level::AtStart {
            self.level[r] = Level::Moving;
            self.visit[old] = Visit::Closing;
            return true;
        }
        self.visit[old] = Visit::Retired;
        let mut ok = true;
        for &u in self.l.face(leaving).upset() {
            let u = self.orbit[u];
            self.live_below[u] -= 1;
            ok &= self.live_below[u] > 0 || self.visit[u] != Visit::Unvisited;
        }
        for &u in self.l.face(leaving).downset() {
            let u = self.orbit[u];
            self.live_above[u] -= 1;
            ok &= self.live_above[u] > 0 || self.visit[u] != Visit::Unvisited;
        }
        ok
    }

    fn undo(&mut self, r: usize, old: FaceId) {
        let v = std::mem::replace(&mut self.flag[r], old);
        if self.orbit[v] == self.orbit[old] {
            self.level[r] = Level::AtStart;
            return;
        }
        if self.visit[self.orbit[old]] == Visit::Closing {
            self.level[r] = Level::AtStart;
        } else {
            for &u in self.l.face(old).upset() {
                self.live_below[self.orbit[u]] += 1;
            }
            for &u in self.l.face(old).downset() {
                self.live_above[self.orbit[u]] += 1;
            }
        }
        if self.level[r] == Level::Closed {
            self.level[r] = Level::Moving;
            self.visit[self.orbit[v]] = Visit::Closing;
        } else {
            self.unvisited[r] += 1;
            self.total += 1;
            self.visit[self.orbit[v]] = Visit::Unvisited;
        }
        self.visit[self.orbit[old]] = Visit::Current;
    }

    /// Possible moves, faces with the fewest live neighbours first, ties in
    /// random order. Moves on distant levels commute, so after a move on
    /// level `r` those below `r - 1` are skipped: they came before it.
    fn push_moves(&self, after: Option<usize>, rng: &mut Rng, out: &mut Vec<(u64, usize, FaceId)>) {
        let start = out.len();
        for r in after.map_or(0, |r| r.saturating_sub(1))..self.flag.len() {
            if self.level[r] == Level::Closed {
                continue;
            }
            for v in replacements(self.l, &self.flag, r) {
                if self.may_enter(r, v) {
                    let o = self.orbit[v];
                    let live = (self.live_below[o] + self.live_above[o]) as u64;
                    out.push((live << 32 | rng.next() >> 32, r, v));
                }
            }
        }
        // taken from the back
        out[start..].sort_unstable_by(|a, b| b.cmp(a));
    }
}

#[cfg(feature = "sat")]
/// The flags visited by `path`.
fn visited(mut state: State, path: Vec<(usize, FaceId)>) -> Vec<Flag> {
    let mut flags = vec![state.flag.clone()];
    for (r, old) in path.into_iter().rev() {
        state.undo(r, old);
        flags.push(state.flag.clone());
    }
    flags.reverse();
    flags
}

/// Continue a path from a flag to its image by the symmetry.
pub(crate) fn unroll(mut flags: Vec<Flag>, symmetry: Option<&Symmetry>) -> Vec<Flag> {
    if let Some(s) = symmetry {
        let steps = flags.len() - 1;
        for i in 0..steps * (s.order - 1) {
            let next = flags[i + 1].iter().map(|&f| s.map[f]).collect();
            flags.push(next);
        }
    }
    flags
}

// ---------------------------------------------------------------------------
// From sweeps to strips
// ---------------------------------------------------------------------------

/// Check a sweep and read off the order of the faces on every level. `None`
/// if it is not a sweep, which would be a bug in the search.
pub(crate) fn to_strip(l: &Lattice, flags: &[Flag], cyclic: bool) -> Option<Strip> {
    let strip = check(l, flags, cyclic);
    debug_assert!(strip.is_some(), "search produced an invalid sweep");
    strip
}

fn check(l: &Lattice, flags: &[Flag], cyclic: bool) -> Option<Strip> {
    let top = l.dim();
    let is_flag = |f: &Flag| {
        f.len() == top + 1
            && f.iter().enumerate().all(|(d, &x)| l.face(x).dim() == d)
            && f.windows(2).all(|w| l.face(w[0]).upset().contains(&w[1]))
    };
    let one_change =
        |w: &[Flag]| w[0].iter().zip(&w[1]).filter(|(a, b)| a != b).count() == 1;
    if !flags.iter().all(is_flag) || !flags.windows(2).all(one_change) {
        return None;
    }
    if cyclic && flags.first() != flags.last() {
        return None;
    }
    let mut seen = vec![false; l.num_faces()];
    let mut strip: Strip = vec![];
    for d in 0..=top {
        let mut layer: Vec<FaceId> = flags.iter().map(|f| f[d]).collect();
        layer.dedup();
        if cyclic && layer.len() > 1 {
            layer.pop(); // back at the first face
        }
        if layer.len() != l.level(d).len()
            || layer.iter().any(|&f| std::mem::replace(&mut seen[f], true))
        {
            return None;
        }
        strip.push(layer);
    }
    // Same conventions as the layer search: a level-0 path runs from its
    // smaller end, a cycle starts at the first face ...
    if !cyclic {
        if strip[0].first() > strip[0].last() {
            strip.iter_mut().for_each(|layer| layer.reverse());
        }
        return Some(strip);
    }
    let start = strip[0].iter().position(|&f| f == l.level(0)[0])?;
    strip[0].rotate_left(start);
    // ... and every further layer with the gap above the first face below,
    // which comes right after the bridge closing the cycle.
    for d in 0..top {
        if strip[d].len() == 1 {
            continue;
        }
        let (n, m) = (strip[d].len(), strip[d + 1].len());
        let (x, before) = (strip[d][0], strip[d][n - 1]);
        let steps = flags.len() - 1;
        let enter = (0..steps).find(|&i| flags[i][d] == before && flags[i + 1][d] == x)?;
        let mut above: Vec<FaceId> =
            (0..steps).map(|i| &flags[(enter + 1 + i) % steps]).take_while(|f| f[d] == x).map(|f| f[d + 1]).collect();
        above.dedup();
        let first = if above.len() > 1 { above[1] } else { above[0] };
        let pos = strip[d + 1].iter().position(|&f| f == first)?;
        strip[d + 1].rotate_left(pos % m);
    }
    Some(strip)
}

/// Does restricting the moves to the given rhombi lead to a sweep? Used to
/// convert a set of rhombi into a strip.
#[cfg(feature = "sat")]
pub(crate) fn sweep_along(
    l: &Lattice,
    cyclic: bool,
    first: Flag,
    allowed: impl Fn(&Flag, usize, FaceId) -> bool,
) -> Option<Vec<Flag>> {
    let orbit: Vec<FaceId> = (0..l.num_faces()).collect();
    let mut state = State::new(l, cyclic, None, &orbit, first);
    let mut path: Vec<(usize, FaceId)> = vec![];
    let mut moves: Vec<(u64, usize, FaceId)> = vec![];
    let mut open = vec![0];
    let mut rng = Rng::new(0);
    let push = |state: &State, after, rng: &mut Rng, moves: &mut Vec<_>| {
        let start = moves.len();
        state.push_moves(after, rng, moves);
        let mut i = 0;
        moves.retain(|&(_, r, v)| {
            i += 1;
            i <= start || allowed(&state.flag, r, v)
        });
    };
    push(&state, None, &mut rng, &mut moves);
    // Only the direction around the cycle is a real choice.
    for _ in 0..1000 * l.num_faces() {
        if state.done() {
            return Some(visited(state, path));
        }
        while moves.len() == *open.last()? {
            open.pop();
            let (r, old) = path.pop()?;
            state.undo(r, old);
        }
        let (_, r, v) = moves.pop()?;
        let old = state.flag[r];
        if state.apply(r, v) {
            path.push((r, old));
            open.push(moves.len());
            push(&state, Some(r), &mut rng, &mut moves);
        } else {
            state.undo(r, old);
        }
    }
    None
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::beam::beam_flags;

    pub(crate) fn small_lattices() -> Vec<(String, Lattice)> {
        ["cube2d", "cube3d", "boolean_3", "boolean_4", "grid_222", "fence_distributed_5", "fence_distributed_6", "prod_of_claws_33"]
            .iter()
            .map(|name| (name.to_string(), Lattice::from_file(&format!("lattices/{name}")).unwrap()))
            .collect()
    }

    /// The map found by a walk through the flags.
    fn walk_all_flags(l: &Lattice, a: &Flag, b: &Flag) -> Option<Vec<FaceId>> {
        let n = l.num_faces();
        let mut map = vec![usize::MAX; n];
        let mut mapped = 0;
        let mut seen: HashSet<Flag> = HashSet::from([a.clone()]);
        let mut todo = vec![(a.clone(), b.clone())];
        while let Some((x, y)) = todo.pop() {
            for (&u, &v) in x.iter().zip(&y) {
                if map[u] == usize::MAX {
                    map[u] = v;
                    mapped += 1;
                } else if map[u] != v {
                    return None;
                }
            }
            if mapped == n {
                break;
            }
            for r in 0..x.len() {
                let (mut p, mut q) = (replacements(l, &x, r), replacements(l, &y, r));
                let (u, v) = (p.next(), q.next());
                if u.is_some() != v.is_some() || p.next().is_some() || q.next().is_some() {
                    return None;
                }
                if let (Some(u), Some(v)) = (u, v) {
                    let mut x2 = x.clone();
                    x2[r] = u;
                    if !seen.contains(&x2) {
                        let mut y2 = y.clone();
                        y2[r] = v;
                        seen.insert(x2.clone());
                        todo.push((x2, y2));
                    }
                }
            }
        }
        // the walk may stop early, so confirm that it is an automorphism
        let mut hit = vec![false; n];
        for &v in &map {
            if v == usize::MAX || std::mem::replace(&mut hit[v], true) {
                return None;
            }
        }
        let ok = l.faces().all(|(id, f)| {
            let image = l.face(map[id]);
            f.dim() == image.dim()
                && f.upset().len() == image.upset().len()
                && f.upset().iter().all(|&u| image.upset().contains(&map[u]))
        });
        ok.then_some(map)
    }

    #[test]
    fn symmetries_agree_with_a_walk_through_the_flags() {
        let mut rng = Rng::new(9);
        let mut found = 0;
        let cube = Lattice::from_file("lattices/cube4d").unwrap();
        let small = small_lattices().into_iter().map(|(_, l)| l).filter(is_sweepable);
        for l in &small.chain([cube]).collect::<Vec<_>>() {
            for _ in 0..40 {
                let (a, b) = (random_flag(l, &mut rng), random_flag(l, &mut rng));
                let map = symmetry_between(l, &a, &b);
                assert_eq!(map, walk_all_flags(l, &a, &b));
                found += usize::from(map.is_some_and(|map| map.iter().enumerate().any(|(i, &v)| i != v)));
            }
        }
        assert!(found > 100, "only {found} symmetries");
    }

    #[test]
    fn symmetric_sweep_of_the_cube() {
        let l = Lattice::from_file("lattices/cube4d").unwrap();
        let symmetries = Symmetries::find(&l);
        let mut rng = Rng::new(5);
        let flags = (0..500).find_map(|_| {
            let symmetry = symmetries.pick(&mut rng).unwrap();
            assert!(symmetry.order > 1);
            beam_flags(&l, true, Some(&symmetry), &mut rng)
        });
        let flags = flags.expect("the 4-cube has symmetric strips");
        // this file has no face above the facets, so every level is swept
        assert_eq!(flags.len() - 1, l.num_faces());
        assert!(check(&l, &flags, true).is_some());
    }

    #[test]
    fn the_check_rejects_broken_sweeps() {
        let l = Lattice::from_file("lattices/cube3d").unwrap();
        let mut rng = Rng::new(3);
        let flags = (0..500)
            .find_map(|_| beam_flags(&l, false, None, &mut rng))
            .unwrap();
        assert!(check(&l, &flags, false).is_some());
        assert!(check(&l, &flags, true).is_none(), "not closed");
        assert!(check(&l, &flags[..5], false).is_none(), "faces missing");
        let mut gap = flags.clone();
        gap.remove(7);
        assert!(check(&l, &gap, false).is_none(), "two changes at once");
    }
}
