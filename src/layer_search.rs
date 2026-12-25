//! Successor search: all layers of dimension `d+1` that can follow a layer of
//! dimension `d`.
//!
//! The new layer is `g_0 b_0 g_1 b_1 ...`: the bridges `b_i` between
//! consecutive faces are given, and the remaining faces of level `d+1` are
//! distributed into the gaps `g_i`. It is built from left to right. With
//! look-ahead, every placement is checked one level up at once: neighbours
//! need a bridge there, and a run of equal bridges must not be split. Most
//! dead layers fail exactly this test.

use crate::lattice::{FaceId, Lattice};
use crate::rhombic::Layer;

/// Called once per search step; returning `true` aborts the search.
pub(crate) type Hook<'a> = &'a (dyn Fn() -> bool + Sync);

/// A layer is ok if, after collapsing runs of equal faces into groups, no
/// face appears in two different groups. In the cyclic case the sequence is
/// read cyclically, so a wrap-around run counts as one group.
pub(crate) fn layer_ok(layer: &[FaceId], cyclic: bool) -> bool {
    for i in 1..layer.len() {
        let face = layer[i];
        if face == layer[i - 1] {
            continue;
        }
        if cyclic && face == layer[0] {
            // A second run of the first face is allowed exactly when it
            // reaches the end and joins the initial run around the cycle.
            return layer[i..].iter().all(|&tail| tail == face);
        }
        if layer[..i].contains(&face) {
            return false;
        }
    }
    true
}

/// Number of bridges above a layer of `n` faces.
fn num_bridges(n: usize, cyclic: bool) -> usize {
    match (cyclic, n) {
        (true, 1) => 0,      // single face: nothing to bridge
        (true, 2) => 1,      // the one bridge already closes the cycle
        (true, _) => n,      // cyclic: as many bridges as faces
        (false, _) => n - 1, // linear: one less
    }
}

/// Enumerates the valid bridge sequences of a layer if some faces have
/// several common covers: each of them is a separate choice.
struct BridgeChoices<'a> {
    options: Vec<&'a [FaceId]>,
    cursor: Vec<usize>,
    chosen: Vec<FaceId>,
    cyclic: bool,
    done: bool,
}

impl<'a> BridgeChoices<'a> {
    fn new(last: &[FaceId], l: &'a Lattice, cyclic: bool) -> Self {
        let n = last.len();
        let options: Vec<&[FaceId]> = (0..num_bridges(n, cyclic))
            .map(|i| l.all_bridges(last[i], last[(i + 1) % n]))
            .collect();
        let done = options.iter().any(|o| o.is_empty());
        BridgeChoices { options, cursor: vec![0], chosen: vec![], cyclic, done }
    }
}

impl Iterator for BridgeChoices<'_> {
    type Item = Vec<FaceId>;

    fn next(&mut self) -> Option<Vec<FaceId>> {
        while !self.done {
            let depth = self.chosen.len();
            let found = (depth == self.options.len()).then(|| self.chosen.clone());
            let step = match &found {
                Some(_) => None,
                None => self.options[depth].get(self.cursor[depth]).copied(),
            };
            match step {
                Some(b) => {
                    self.cursor[depth] += 1;
                    self.chosen.push(b);
                    if layer_ok(&self.chosen, self.cyclic) {
                        self.cursor.push(0);
                    } else {
                        self.chosen.pop();
                    }
                }
                None => {
                    self.cursor.pop();
                    self.done = self.chosen.pop().is_none();
                }
            }
            if found.is_some() {
                return found;
            }
        }
        None
    }
}

/// One decision of the left-to-right construction.
struct Frame {
    gap: usize,
    /// next entry of `candidates` to try; the last option closes the gap
    cursor: usize,
    /// face placed by the decision that led here
    placed: Option<FaceId>,
    /// did that decision append to the layer?
    appended: bool,
}

/// Enumerates the layers for one fixed bridge sequence.
struct GapFiller<'a> {
    l: &'a Lattice,
    cyclic: bool,
    look_ahead: bool,
    check_runs: bool,
    bridges: Vec<FaceId>,
    /// `candidates[starts[i]..starts[i + 1]]` may be placed into gap `i`,
    /// most urgent (smallest last possible gap) first
    candidates: Vec<FaceId>,
    starts: Vec<usize>,
    /// by position in the level: the last gap a face fits into
    last_gap: Vec<usize>,
    /// per gap: unplaced faces for which it is the last possible one
    due: Vec<usize>,
    /// by position in the level; bridges count as used from the start
    used: Vec<bool>,
    layer: Layer,
    /// bridges one level up between neighbours in `layer`
    above: Vec<FaceId>,
    stack: Vec<Frame>,
}

impl<'a> GapFiller<'a> {
    /// Fill the `gaps`, given by the face below each (`None`: closed), with
    /// all faces of the level that are not bridges. `None` if a face does not
    /// fit anywhere.
    fn new(
        l: &'a Lattice,
        cyclic: bool,
        look_ahead: bool,
        bridges: Vec<FaceId>,
        level: &[FaceId],
        gaps: impl Iterator<Item = Option<FaceId>>,
    ) -> Option<Self> {
        let mut used = vec![false; level.len()];
        for &b in &bridges {
            used[l.position(b)] = true;
        }
        let mut last_gap = vec![usize::MAX; level.len()];
        let mut candidates = Vec::with_capacity(2 * level.len());
        let mut starts = Vec::with_capacity(bridges.len() + 2);
        starts.push(0);
        for (i, below) in gaps.enumerate() {
            for &f in below.map_or(&[][..], |below| l.face(below).upset()) {
                let pos = l.position(f);
                // a face listed twice in the upset must not be tried twice
                if !used[pos] && last_gap[pos] != i {
                    last_gap[pos] = i;
                    candidates.push(f);
                }
            }
            starts.push(candidates.len());
        }
        let mut due = vec![0; starts.len() - 1];
        for (&gap, _) in last_gap.iter().zip(&used).filter(|(_, &used)| !used) {
            *due.get_mut(gap)? += 1;
        }
        for w in starts.windows(2) {
            if w[1] - w[0] > 1 {
                candidates[w[0]..w[1]].sort_by_key(|&f| last_gap[l.position(f)]);
            }
        }
        let mut stack = Vec::with_capacity(level.len() + starts.len());
        stack.push(Frame { gap: 0, cursor: 0, placed: None, appended: false });
        Some(GapFiller {
            l,
            cyclic,
            look_ahead,
            check_runs: l.has_unique_bridges(),
            bridges,
            candidates,
            starts,
            last_gap,
            due,
            used,
            layer: Vec::with_capacity(level.len()),
            above: Vec::with_capacity(level.len()),
            stack,
        })
    }

    /// Append a face unless the look-ahead rules it out.
    fn append(&mut self, f: FaceId) -> bool {
        if self.look_ahead {
            if let Some(&prev) = self.layer.last() {
                let Some(b) = self.l.bridge(prev, f) else { return false };
                // with several possible bridges the run test proves nothing
                if self.check_runs
                    && self.above.last().is_some_and(|&a| a != b)
                    && self.above.contains(&b)
                    && !(self.cyclic && b == self.above[0])
                {
                    return false;
                }
                self.above.push(b);
            }
        }
        self.layer.push(f);
        true
    }

    fn undo(&mut self) {
        let Some(frame) = self.stack.pop() else { return };
        if frame.appended {
            self.layer.pop();
            if self.look_ahead && !self.layer.is_empty() {
                self.above.pop();
            }
        }
        if let Some(f) = frame.placed {
            let pos = self.l.position(f);
            self.used[pos] = false;
            self.due[self.last_gap[pos]] += 1;
        }
    }

    fn place(&mut self, gap: usize, f: FaceId) {
        if self.append(f) {
            let pos = self.l.position(f);
            self.used[pos] = true;
            self.due[self.last_gap[pos]] -= 1;
            self.stack.push(Frame { gap, cursor: 0, placed: Some(f), appended: true });
        }
    }

    fn close(&mut self, gap: usize) {
        if self.due[gap] > 0 {
            return;
        }
        let mut appended = false;
        if let Some(&b) = self.bridges.get(gap) {
            // Equal consecutive bridges are one face, and a wrapped run of the
            // first bridge is already at the start of the layer.
            let present = self.layer.last() == Some(&b)
                || (self.cyclic && self.layer.first() == Some(&b));
            if !present {
                if !self.append(b) {
                    return;
                }
                appended = true;
            }
        }
        self.stack.push(Frame { gap: gap + 1, cursor: 0, placed: None, appended });
    }

    /// Look-ahead across the closing pair of a cyclic layer.
    fn closes_up(&self) -> bool {
        let n = self.layer.len();
        if !self.look_ahead || !self.cyclic || n < 3 {
            return true;
        }
        let Some(b) = self.l.bridge(self.layer[n - 1], self.layer[0]) else { return false };
        if !self.check_runs {
            return true;
        }
        let mut above = self.above.clone();
        above.push(b);
        layer_ok(&above, true)
    }

    fn next(&mut self, hook: Option<Hook>) -> Option<Layer> {
        while let Some(frame) = self.stack.last_mut() {
            if hook.is_some_and(|h| h()) {
                self.stack.clear();
                return None;
            }
            let gap = frame.gap;
            if gap == self.due.len() {
                let layer = self.closes_up().then(|| self.layer.clone());
                self.undo();
                if layer.is_some() {
                    return layer;
                }
                continue;
            }
            let candidates = &self.candidates[self.starts[gap]..self.starts[gap + 1]];
            while candidates.get(frame.cursor).is_some_and(|&f| self.used[self.l.position(f)]) {
                frame.cursor += 1;
            }
            let cursor = frame.cursor;
            frame.cursor += 1;
            match candidates.get(cursor) {
                Some(&f) => self.place(gap, f),
                None if cursor == candidates.len() => self.close(gap),
                None => self.undo(),
            }
        }
        None
    }
}

/// Where the next bridge sequences come from.
enum Source<'a> {
    /// at most one sequence, or nothing left to do
    Fixed(Option<Vec<FaceId>>),
    Choices(BridgeChoices<'a>),
}

/// Lazy iterator over the successors of one layer.
pub(crate) struct Successors<'a> {
    l: &'a Lattice,
    cyclic: bool,
    look_ahead: bool,
    hook: Option<Hook<'a>>,
    last: Layer,
    /// the only successor, if the next level has a single face
    only: Option<Layer>,
    source: Source<'a>,
    fillers: Vec<GapFiller<'a>>,
}

impl<'a> Successors<'a> {
    /// `look_ahead` additionally drops layers that have no successor of their
    /// own for a local reason. It must be off when the new layer is the top.
    pub(crate) fn new(
        last: &[FaceId],
        l: &'a Lattice,
        cyclic: bool,
        look_ahead: bool,
        hook: Option<Hook<'a>>,
    ) -> Self {
        debug_assert!(!last.is_empty(), "successors of an empty layer");
        let n = last.len();
        let (mut only, mut source) = (None, Source::Fixed(None));
        if let [f] = l.level(l.face(last[0]).dim() + 1) {
            // it has to be every bridge, or cover the only face there is
            let fits = match last {
                [x] => l.face(*x).upset().contains(f),
                _ => (0..num_bridges(n, cyclic))
                    .all(|i| l.bridge(last[i], last[(i + 1) % n]).is_some()),
            };
            only = fits.then(|| vec![*f]);
        } else if l.has_unique_bridges() {
            let bridges: Option<Vec<FaceId>> =
                (0..num_bridges(n, cyclic)).map(|i| l.bridge(last[i], last[(i + 1) % n])).collect();
            source = Source::Fixed(bridges.filter(|b| layer_ok(b, cyclic)));
        } else {
            source = Source::Choices(BridgeChoices::new(last, l, cyclic));
        }
        let last = if matches!(source, Source::Fixed(None)) { vec![] } else { last.to_vec() };
        Successors { l, cyclic, look_ahead, hook, last, only, source, fillers: vec![] }
    }

    fn add_fillers(&mut self, bridges: Vec<FaceId>) {
        let (l, m) = (self.l, bridges.len());
        let level = l.level(l.face(self.last[0]).dim() + 1);

        // One bridge all around the cycle: its run may be split once, so all
        // remaining faces share a single gap.
        if self.cyclic && m > 1 && bridges.iter().all(|&b| b == bridges[0]) {
            let splits = if level.len() == 1 { 1 } else { self.last.len() };
            for i in (0..splits).rev() {
                let below = Some(self.last[i]);
                let gaps = if i == 0 { [below, None] } else { [None, below] };
                let bridge = vec![bridges[0]];
                self.fillers.extend(GapFiller::new(
                    l,
                    true,
                    self.look_ahead,
                    bridge,
                    level,
                    gaps.into_iter(),
                ));
            }
            return;
        }

        // Placed faces are distinct and never bridges, so a layer is invalid
        // only if a nonempty gap splits a run of equal bridges: close those.
        let open: Vec<Option<FaceId>> = (0..self.last.len())
            .map(|i| {
                let splits_run = if i > 0 {
                    i < m && bridges[i - 1] == bridges[i]
                } else {
                    self.cyclic && m > 1 && bridges[0] == bridges[m - 1]
                };
                (!splits_run).then_some(self.last[i])
            })
            .collect();
        self.fillers.extend(GapFiller::new(
            l,
            self.cyclic,
            self.look_ahead,
            bridges,
            level,
            open.into_iter(),
        ));
    }
}

impl Iterator for Successors<'_> {
    type Item = Layer;

    fn next(&mut self) -> Option<Layer> {
        if self.only.is_some() {
            return self.only.take();
        }
        loop {
            while let Some(filler) = self.fillers.last_mut() {
                if let Some(layer) = filler.next(self.hook) {
                    return Some(layer);
                }
                self.fillers.pop();
            }
            let bridges = match &mut self.source {
                Source::Fixed(bridges) => bridges.take(),
                Source::Choices(choices) => choices.next(),
            }?;
            self.add_fillers(bridges);
            if self.hook.is_some_and(|h| h()) {
                return None;
            }
        }
    }
}

/// The bridges a strip uses between consecutive faces of `last` (without the
/// cyclic closing one), recovered from the layer `next` above it.
pub(crate) fn bridges_used(last: &[FaceId], next: &[FaceId], l: &Lattice) -> Option<Vec<FaceId>> {
    if l.has_unique_bridges() {
        return last.windows(2).map(|w| l.bridge(w[0], w[1])).collect();
    }
    // next[..from] is already matched; faces up to the next bridge cover last[i]
    fn go(
        i: usize,
        from: usize,
        last: &[FaceId],
        next: &[FaceId],
        l: &Lattice,
        out: &mut Vec<FaceId>,
    ) -> bool {
        let covers = |f: &FaceId| l.face(last[i]).upset().contains(f);
        if i + 1 == last.len() {
            return next[from..].iter().all(covers);
        }
        let options = l.all_bridges(last[i], last[i + 1]);
        // the previous bridge may serve again, hence from - 1
        for pos in from.saturating_sub(1)..next.len() {
            if options.contains(&next[pos]) {
                out.push(next[pos]);
                if go(i + 1, pos + 1, last, next, l, out) {
                    return true;
                }
                out.pop();
            }
            if pos >= from && !covers(&next[pos]) {
                return false;
            }
        }
        // a cyclic run of the first bridge that wraps is listed only once
        if options.contains(&next[0]) && next[from..].iter().all(covers) {
            out.push(next[0]);
            if go(i + 1, next.len(), last, next, l, out) {
                return true;
            }
            out.pop();
        }
        false
    }
    let mut out = vec![];
    go(0, 0, last, next, l, &mut out).then_some(out)
}
