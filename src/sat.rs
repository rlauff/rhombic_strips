//! Strips via SAT: choose the rhombi.
//!
//! Every face is the middle of two chosen rhombi (one less for each end of a
//! level in the linear case) and every cover relation borders none or two.
//! What remains is that each level forms a single path or cycle. That is
//! enforced lazily: a level that falls apart yields, for every component, the
//! clause that some rhombus must leave it. Cycles of up to `SHORT_CYCLE` faces
//! are by far the most common flaw and are excluded from the start.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::{Duration, Instant};

use rustsat::instances::{BasicVarManager, ManageVars};
use rustsat::solvers::{ControlSignal, Solve, SolverResult, Terminate};
use rustsat::types::{Clause, Lit, TernaryVal};
use rustsat_cadical::{CaDiCaL, Config};

use crate::lattice::{FaceId, Lattice};
use crate::race::Finish;
use crate::sweep::{sweep_along, to_strip, Rng, Symmetries, Symmetry};

/// No new symmetric problem is started after this time.
const SYMMETRIC_TOTAL: Duration = Duration::from_secs(60);
/// How long to wait in all for symmetries to show up.
const MAX_IDLE: Duration = Duration::from_secs(1);
/// Time limit for one symmetric problem.
const SYMMETRIC_SHARE: Duration = Duration::from_secs(30);

/// Cycles of at most this many faces are excluded in advance, with at most
/// `MAX_CYCLE_CLAUSES` clauses.
const SHORT_CYCLE: usize = 4;
const MAX_CYCLE_CLAUSES: usize = 2_000_000;

/// Lower face, the two middle faces (smaller id first), upper face. The outer
/// faces are `None` below level 0 and above the top level.
type Rhombus = (Option<FaceId>, FaceId, FaceId, Option<FaceId>);

fn rhombus(below: Option<FaceId>, a: FaceId, b: FaceId, above: Option<FaceId>) -> Rhombus {
    (below, a.min(b), a.max(b), above)
}

/// With several bridges or a cyclic level of two faces, a rhombus may be used
/// in ways this encoding does not represent.
pub(crate) fn is_encodable(l: &Lattice, cyclic: bool) -> bool {
    l.has_unique_bridges() && !(cyclic && (0..=l.dim()).any(|d| l.level(d).len() == 2))
}

/// A face that is alone on its level needs no constraints.
fn alone(l: &Lattice, f: FaceId) -> bool {
    l.level(l.face(f).dim()).len() == 1
}

fn all_rhombi(l: &Lattice) -> Vec<Rhombus> {
    let top = l.dim();
    let mut out = HashSet::new();
    for (a, face) in l.faces().filter(|&(a, _)| !alone(l, a)) {
        if face.dim() == top {
            for &x in face.downset() {
                for &b in l.face(x).upset().iter().filter(|&&b| b > a) {
                    out.insert((Some(x), a, b, None));
                }
            }
            continue;
        }
        for &z in face.upset() {
            for &b in l.face(z).downset().iter().filter(|&&b| b > a) {
                if face.dim() == 0 {
                    out.insert((None, a, b, Some(z)));
                }
                for &x in face.downset() {
                    if l.face(b).downset().contains(&x) {
                        out.insert((Some(x), a, b, Some(z)));
                    }
                }
            }
        }
    }
    let mut out: Vec<_> = out.into_iter().collect();
    out.sort_unstable();
    out
}

#[derive(Default)]
struct Cnf {
    vars: BasicVarManager,
    clauses: Vec<Clause>,
}

impl Cnf {
    fn var(&mut self) -> Lit {
        self.vars.new_var().pos_lit()
    }
    fn add(&mut self, lits: impl IntoIterator<Item = Lit>) {
        self.clauses.push(lits.into_iter().collect());
    }
    /// At most `k` (1 or 2) of `lits`, by a sequential counter. Repeated
    /// literals count with multiplicity.
    fn at_most(&mut self, lits: &[Lit], k: usize) {
        if lits.len() <= k {
            return;
        }
        let mut before: Option<Vec<Lit>> = None;
        for &x in lits {
            let count: Vec<Lit> = (0..k).map(|_| self.var()).collect();
            self.add([!x, count[0]]);
            if let Some(p) = &before {
                for j in 0..k {
                    self.add([!p[j], count[j]]);
                    if j + 1 < k {
                        self.add([!x, !p[j], count[j + 1]]);
                    }
                }
                self.add([!x, !p[k - 1]]);
            }
            before = Some(count);
        }
    }
    fn all_but(lits: &[Lit], i: usize) -> impl Iterator<Item = Lit> + '_ {
        lits.iter().enumerate().filter(move |&(j, _)| j != i).map(|(_, &x)| x)
    }
    fn exactly_one(&mut self, lits: &[Lit]) {
        self.add(lits.iter().copied());
        self.at_most(lits, 1);
    }
    fn exactly_two(&mut self, lits: &[Lit]) {
        self.at_most(lits, 2);
        if lits.is_empty() {
            self.add([]);
        }
        for i in 0..lits.len() {
            self.add(Self::all_but(lits, i));
        }
    }
    fn none_or_two(&mut self, lits: &[Lit]) {
        self.at_most(lits, 2);
        for i in 0..lits.len() {
            self.add(Self::all_but(lits, i).chain([!lits[i]]));
        }
    }
}

struct Encoding {
    rhombi: Vec<Rhombus>,
    index: HashMap<Rhombus, usize>,
    /// variable of each rhombus; shared within orbits of the symmetry
    lit: Vec<Lit>,
    /// rhombi with the given face in the middle
    around: Vec<Vec<usize>>,
    /// linear case: is this face on the left end of its level?
    left_end: Vec<Option<Lit>>,
}

fn encode(l: &Lattice, cyclic: bool, symmetry: Option<&Symmetry>, rng: &mut Rng) -> (Encoding, Cnf) {
    let rhombi = all_rhombi(l);
    let index: HashMap<Rhombus, usize> = rhombi.iter().enumerate().map(|(i, &q)| (q, i)).collect();
    let image = |i: usize| match symmetry {
        None => i,
        Some(s) => {
            let (x, a, b, z) = rhombi[i];
            index[&rhombus(x.map(|x| s.map[x]), s.map[a], s.map[b], z.map(|z| s.map[z]))]
        }
    };
    let mut cnf = Cnf::default();

    // Random variable order, so that repeated runs differ.
    let mut order: Vec<usize> = (0..rhombi.len()).collect();
    for i in (1..order.len()).rev() {
        order.swap(i, rng.below(i + 1));
    }
    let mut lits: Vec<Option<Lit>> = vec![None; rhombi.len()];
    for i in order {
        if lits[i].is_none() {
            let x = cnf.var();
            let mut j = i;
            while lits[j].is_none() {
                lits[j] = Some(x);
                j = image(j);
            }
        }
    }
    let lit: Vec<Lit> = lits.into_iter().flatten().collect();

    let n = l.num_faces();
    let mut around = vec![vec![]; n];
    let mut edges: HashMap<(FaceId, FaceId), Vec<Lit>> = HashMap::new();
    for (i, &(x, a, b, z)) in rhombi.iter().enumerate() {
        for m in [a, b] {
            around[m].push(i);
            if let Some(x) = x {
                edges.entry((x, m)).or_default().push(lit[i]);
            }
            if let Some(z) = z {
                edges.entry((m, z)).or_default().push(lit[i]);
            }
        }
    }

    // linear case: the two ends of the levels form chains
    let mut ends = [vec![None; n], vec![None; n]];
    if !cyclic {
        for end in &mut ends {
            for d in (0..=l.dim()).filter(|&d| l.level(d).len() > 1) {
                let level: Vec<Lit> = l.level(d).iter().map(|_| cnf.var()).collect();
                for (&f, &x) in l.level(d).iter().zip(&level) {
                    end[f] = Some(x);
                }
                cnf.exactly_one(&level);
            }
            for (id, f) in l.faces() {
                if let Some(x) = end[id] {
                    if f.dim() > 0 && l.level(f.dim() - 1).len() > 1 {
                        cnf.add(f.downset().iter().filter_map(|&u| end[u]).chain([!x]));
                    }
                }
            }
        }
    }

    for (id, f) in l.faces() {
        if !alone(l, id) {
            let lits: Vec<Lit> =
                around[id].iter().map(|&i| lit[i]).chain(ends.iter().filter_map(|e| e[id])).collect();
            cnf.exactly_two(&lits);
        }
        for &up in f.upset() {
            let mut lits = edges.remove(&(id, up)).unwrap_or_default();
            for end in ends.iter().filter(|_| !cyclic) {
                match (end[id], end[up]) {
                    (Some(a), Some(b)) => {
                        let both = cnf.var();
                        cnf.add([!both, a]);
                        cnf.add([!both, b]);
                        cnf.add([both, !a, !b]);
                        lits.push(both);
                    }
                    (Some(x), None) | (None, Some(x)) => lits.push(x),
                    (None, None) => {}
                }
            }
            cnf.none_or_two(&lits);
        }
    }
    exclude_short_cycles(l, &rhombi, &lit, &mut cnf);
    let [left_end, _] = ends;
    (Encoding { rhombi, index, lit, around, left_end }, cnf)
}

/// No level may contain a cycle of 2 to `SHORT_CYCLE` faces, except for all of
/// its faces.
fn exclude_short_cycles(l: &Lattice, rhombi: &[Rhombus], lit: &[Lit], cnf: &mut Cnf) {
    let mut between: BTreeMap<(FaceId, FaceId), Vec<Lit>> = BTreeMap::new();
    for (&(_, a, b, _), &x) in rhombi.iter().zip(lit) {
        between.entry((a, b)).or_default().push(x);
    }
    // for every face its neighbours, with a variable for being adjacent
    let mut neighbours: Vec<Vec<(FaceId, Lit)>> = vec![vec![]; l.num_faces()];
    for ((a, b), lits) in between {
        let adjacent = cnf.var();
        neighbours[a].push((b, adjacent));
        neighbours[b].push((a, adjacent));
        for (i, &x) in lits.iter().enumerate() {
            cnf.add([!x, adjacent]);
            for &y in &lits[..i] {
                cnf.add([!x, !y]);
            }
        }
    }
    let limit = cnf.clauses.len() + MAX_CYCLE_CLAUSES;
    let mut path = vec![];
    for d in 0..=l.dim() {
        let longest = SHORT_CYCLE.min(l.level(d).len() - 1);
        for &first in l.level(d) {
            path.push((first, None));
            extend_cycle(&neighbours, longest, &mut path, cnf, limit);
            path.pop();
        }
    }
}

/// Exclude all cycles that begin with `path`. Every cycle is found once: from
/// its smallest face, in the direction of the smaller neighbour.
fn extend_cycle(
    neighbours: &[Vec<(FaceId, Lit)>],
    longest: usize,
    path: &mut Vec<(FaceId, Option<Lit>)>,
    cnf: &mut Cnf,
    limit: usize,
) {
    let (first, last) = (path[0].0, path[path.len() - 1].0);
    for &(next, adjacent) in &neighbours[last] {
        if cnf.clauses.len() >= limit {
            return;
        }
        if next == first && path.len() > 2 && path[1].0 < last {
            cnf.add(path.iter().filter_map(|p| p.1).chain([adjacent]).map(|x| !x));
        } else if next > first && path.len() < longest && path.iter().all(|p| p.0 != next) {
            path.push((next, Some(adjacent)));
            extend_cycle(neighbours, longest, path, cnf, limit);
            path.pop();
        }
    }
}

impl Encoding {
    /// For every component of a disconnected level: the rhombi leaving it.
    fn cuts(&self, l: &Lattice, chosen: &[bool]) -> Vec<Clause> {
        let mut component = vec![usize::MAX; l.num_faces()];
        let mut cuts = vec![];
        for d in 0..=l.dim() {
            let mut parts = vec![];
            for &f in l.level(d) {
                if component[f] != usize::MAX {
                    continue;
                }
                component[f] = f;
                let mut part = vec![f];
                let mut i = 0;
                while i < part.len() {
                    for &q in self.around[part[i]].iter().filter(|&&q| chosen[q]) {
                        let (_, a, b, _) = self.rhombi[q];
                        for m in [a, b] {
                            if component[m] == usize::MAX {
                                component[m] = f;
                                part.push(m);
                            }
                        }
                    }
                    i += 1;
                }
                parts.push(part);
            }
            if parts.len() > 1 {
                for part in parts {
                    let leaving: HashSet<Lit> = part
                        .iter()
                        .flat_map(|&f| &self.around[f])
                        .filter(|&&q| component[self.rhombi[q].1] != component[self.rhombi[q].2])
                        .map(|&q| self.lit[q])
                        .collect();
                    cuts.push(leaving.into_iter().collect());
                }
            }
        }
        cuts
    }

    /// A chain to start reading off the strip.
    fn first_flag(&self, l: &Lattice, cyclic: bool, chosen: &[bool], is_true: impl Fn(Lit) -> bool) -> Option<Vec<FaceId>> {
        if !cyclic {
            return (0..=l.dim())
                .map(|d| match l.level(d) {
                    [only] => Some(*only),
                    level => level.iter().copied().find(|&f| self.left_end[f].is_some_and(&is_true)),
                })
                .collect();
        }
        let mut used = HashSet::new();
        for (&(x, a, b, z), _) in self.rhombi.iter().zip(chosen).filter(|(_, &c)| c) {
            for m in [a, b] {
                used.extend(x.map(|x| (x, m)));
                used.extend(z.map(|z| (m, z)));
            }
        }
        let mut flag = vec![l.level(0)[0]];
        while flag.len() <= l.dim() {
            let last = flag[flag.len() - 1];
            let both_alone = |u: FaceId| alone(l, last) && alone(l, u);
            let up = l.face(last).upset().iter().copied();
            flag.push(up.into_iter().find(|&u| used.contains(&(last, u)) || both_alone(u))?);
        }
        Some(flag)
    }
}

enum Outcome {
    Found(Vec<Vec<FaceId>>),
    None,
    Unknown,
}

fn solve(
    l: &Lattice,
    cyclic: bool,
    symmetry: Option<&Symmetry>,
    rng: &mut Rng,
    finish: &Finish,
    deadline: Option<Instant>,
) -> Outcome {
    let (encoding, cnf) = encode(l, cyclic, symmetry, rng);
    let stopped =
        move || finish.is_done() || deadline.is_some_and(|deadline| Instant::now() > deadline);
    let mut solver = CaDiCaL::default();
    // Several times faster than the default. Refusal does no harm.
    let _ = solver.set_configuration(Config::Sat);
    let _ = solver.set_option("walk", 0);
    for (i, clause) in cnf.clauses.into_iter().enumerate() {
        if clause.is_empty() {
            return Outcome::None;
        }
        if (i % 4096 == 0 && stopped()) || solver.add_clause(clause).is_err() {
            return Outcome::Unknown;
        }
    }
    solver.attach_terminator(move || {
        if stopped() {
            ControlSignal::Terminate
        } else {
            ControlSignal::Continue
        }
    });
    loop {
        match solver.solve() {
            Ok(SolverResult::Sat) => {}
            Ok(SolverResult::Unsat) => return Outcome::None,
            _ => return Outcome::Unknown,
        }
        let is_true = |x: Lit| matches!(solver.lit_val(x), Ok(TernaryVal::True));
        let chosen: Vec<bool> = encoding.lit.iter().map(|&x| is_true(x)).collect();
        let cuts = encoding.cuts(l, &chosen);
        if cuts.is_empty() {
            let allowed = |flag: &Vec<FaceId>, r: usize, v: FaceId| {
                let below = r.checked_sub(1).map(|r| flag[r]);
                let q = rhombus(below, flag[r], v, flag.get(r + 1).copied());
                encoding.index.get(&q).is_some_and(|&i| chosen[i])
            };
            let flags = encoding
                .first_flag(l, cyclic, &chosen, is_true)
                .and_then(|flag| sweep_along(l, cyclic, flag, allowed));
            debug_assert!(flags.is_some(), "rhombi do not form a strip");
            return flags.map_or(Outcome::Unknown, Outcome::Found);
        }
        for cut in cuts {
            if cut.is_empty() {
                return Outcome::None; // the level cannot be connected at all
            }
            if solver.add_clause(cut).is_err() {
                return Outcome::Unknown;
            }
        }
    }
}

/// Run until the race is over or this solver has the answer.
pub(crate) fn search(l: &Lattice, cyclic: bool, symmetries: &Symmetries, finish: &Finish) {
    let mut rng = Rng::new(u64::MAX / 2);
    let report = |outcome: Outcome| match outcome {
        Outcome::Found(flags) => {
            if let Some(strip) = to_strip(l, &flags, cyclic) {
                finish.found(strip);
            }
        }
        Outcome::None => finish.none_exists(),
        Outcome::Unknown => {}
    };
    if cyclic {
        // the sweep workers look for symmetries
        let start = Instant::now();
        let mut idle = Duration::ZERO;
        while start.elapsed() < SYMMETRIC_TOTAL && idle < MAX_IDLE && !finish.is_done() {
            let Some(symmetry) = symmetries.pick(&mut rng) else {
                let nap = Duration::from_millis(5);
                std::thread::sleep(nap);
                idle += nap;
                continue;
            };
            let deadline = Instant::now() + SYMMETRIC_SHARE;
            match solve(l, cyclic, Some(&symmetry), &mut rng, finish, Some(deadline)) {
                // without this symmetry there may still be strips
                Outcome::None => symmetries.discard(&symmetry),
                outcome => report(outcome),
            }
        }
    }
    if !finish.is_done() {
        report(solve(l, cyclic, None, &mut rng, finish, None));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rhombic::strips;
    use crate::sweep::tests::small_lattices;

    #[test]
    fn agrees_with_the_layer_search() {
        let mut none = 0;
        for (name, l) in small_lattices() {
            for cyclic in [false, true].into_iter().filter(|&c| is_encodable(&l, c)) {
                let mut all: Vec<_> = strips(&l, cyclic).collect();
                all.sort();
                for seed in 0..10 {
                    let finish = Finish::default();
                    match solve(&l, cyclic, None, &mut Rng::new(seed), &finish, None) {
                        Outcome::Found(flags) => {
                            let strip = to_strip(&l, &flags, cyclic).unwrap();
                            assert!(all.binary_search(&strip).is_ok(), "{name} cyclic={cyclic}");
                        }
                        Outcome::None => {
                            assert!(all.is_empty(), "{name} cyclic={cyclic}");
                            none += 1;
                        }
                        Outcome::Unknown => panic!("{name} cyclic={cyclic}: no answer"),
                    }
                }
            }
        }
        assert!(none > 0, "no example without a strip");
    }

    /// Some symmetries admit no symmetric strip. That must not be taken for
    /// "no strip exists".
    #[test]
    fn missing_symmetric_strip_is_no_proof() {
        let (mut with, mut without) = (0, 0);
        for name in ["cube3d", "cube4d", "permutahedron_4"] {
            let l = Lattice::from_file(&format!("lattices/{name}")).unwrap();
            for s in Symmetries::find(&l).into_vec() {
                let finish = Finish::default();
                match solve(&l, true, Some(&s), &mut Rng::new(1), &finish, None) {
                    Outcome::Found(flags) => {
                        assert!(to_strip(&l, &flags, true).is_some());
                        with += 1;
                    }
                    Outcome::None => {
                        without += 1;
                        search(&l, true, &Symmetries::only(s), &finish);
                        assert!(finish.into_strip().is_some(), "{name}");
                    }
                    Outcome::Unknown => panic!("{name}: no answer"),
                }
            }
        }
        eprintln!("symmetric strips for {with} symmetries, none for {without}");
        assert!(with > 0 && without > 0);
    }
}
