//! Rhombic strips in graded posets.
//!
//! A strip is a sequence of layers, one per dimension level of the lattice,
//! where layer `d+1` is obtained from layer `d` by inserting the bridges
//! between consecutive faces and distributing the remaining faces of level
//! `d+1` into the gaps.
//!
//! Entry points, all lazy where possible:
//! * [`strips`] / [`strips_parallel`] — all strips of a lattice
//! * [`count_strips`] — number of strips without storing them
//! * [`strip_exists`] / [`find_strip`] — existence check with early exit
//! * [`extensions`] — all completions of a partial strip
//! * [`next_layers`] — all valid successor layers of a single layer

use crate::lattice::{FaceId, Lattice};
use crate::layer_search::Successors;
// rayon needs OS threads, which wasm32-unknown-unknown lacks. The parallel
// entry points below are native-only; the browser uses the sequential
// `strips` iterator (rayon-free) driven by web::StripEnumerator.
#[cfg(not(target_arch = "wasm32"))]
use rayon::prelude::*;

/// One level of a strip: a sequence of face ids of equal dimension.
pub type Layer = Vec<FaceId>;
/// A strip: one layer per dimension, from dim 0 up.
pub type Strip = Vec<Layer>;

// ---------------------------------------------------------------------------
// Layer successors
// ---------------------------------------------------------------------------

/// Lazily enumerate all valid layers of dimension `d+1` following the given
/// layer of dimension `d`. If two faces have several common covers, each of
/// them is a different bridge, and layers are repeated once per choice.
pub fn next_layers<'a>(
    last_layer: &[FaceId],
    l: &'a Lattice,
    cyclic: bool,
) -> impl Iterator<Item = Layer> + Send + 'a {
    Successors::new(last_layer, l, cyclic, false, None)
}

// ---------------------------------------------------------------------------
// Strips
// ---------------------------------------------------------------------------

/// Lazily enumerate all completions of a partial strip up to dimension
/// `max_dim`. The strip must be non-empty; its last layer is extended.
pub fn extensions<'a>(
    strip: Strip,
    l: &'a Lattice,
    max_dim: usize,
    cyclic: bool,
) -> Box<dyn Iterator<Item = Strip> + Send + 'a> {
    if strip.len() == max_dim + 1 {
        return Box::new(std::iter::once(strip));
    }
    let last = strip.last().expect("extensions: empty strip");
    let look_ahead = strip.len() < max_dim;
    Box::new(Successors::new(last, l, cyclic, look_ahead, None).flat_map(move |layer| {
        let mut extended = strip.clone();
        extended.push(layer);
        extensions(extended, l, max_dim, cyclic)
    }))
}

/// Lazily enumerate all rhombic strips of the lattice, from dimension 0 up to
/// `l.dim()`. Sequential; supports early exit (`.next()`, `.take(k)`, ...).
pub fn strips(l: &Lattice, cyclic: bool) -> impl Iterator<Item = Strip> + '_ {
    let max_dim = l.dim();
    l.ham_paths(cyclic)
        .flat_map(move |path| extensions(vec![path], l, max_dim, cyclic))
}

/// How many independent search branches to split into: enough that rayon can
/// balance uneven subtrees across `threads` workers.
#[cfg(not(target_arch = "wasm32"))]
fn seed_target() -> usize {
    rayon::current_num_threads() * 16
}

/// All rhombic strips of the lattice, computed in parallel.
///
/// Parallelises over seeds of the hamiltonian-path DFS itself
/// (`Lattice::ham_path_seeds`): each worker owns an independent subtree of
/// the path search plus all its strip extensions. A `par_bridge()` over the
/// sequential `ham_paths` iterator would leave every core but one idle
/// whenever *finding* the paths dominates — which is the typical hard case.
#[cfg(not(target_arch = "wasm32"))]
pub fn strips_parallel(l: &Lattice, cyclic: bool) -> Vec<Strip> {
    let max_dim = l.dim();
    l.ham_path_seeds(cyclic, seed_target())
        .into_par_iter()
        .flat_map_iter(|paths| {
            paths.flat_map(move |path| {
                if max_dim == 0 {
                    itertools::Either::Left(std::iter::once(vec![path]))
                } else {
                    itertools::Either::Right(extensions(vec![path], l, max_dim, cyclic))
                }
            })
        })
        .collect()
}

/// Count all rhombic strips without storing them.
///
/// Native-only (parallel over DFS seeds, see [`strips_parallel`]). In the
/// browser, `web::StripEnumerator` counts by draining the sequential
/// [`strips`] iterator, so it needs no rayon.
#[cfg(not(target_arch = "wasm32"))]
pub fn count_strips(l: &Lattice, cyclic: bool) -> usize {
    let max_dim = l.dim();
    l.ham_path_seeds(cyclic, seed_target())
        .into_par_iter()
        .map(|paths| {
            paths
                .map(|path| {
                    if max_dim == 0 {
                        1
                    } else {
                        extensions(vec![path], l, max_dim, cyclic).count()
                    }
                })
                .sum::<usize>()
        })
        .sum()
}

/// Does the given layer of dimension `current_dim` extend to a full strip up
/// to `max_dim`? Sequential with early exit.
pub fn layer_extends(
    layer: &[FaceId],
    current_dim: usize,
    l: &Lattice,
    max_dim: usize,
    cyclic: bool,
) -> bool {
    if current_dim == max_dim {
        return true;
    }
    Successors::new(layer, l, cyclic, current_dim + 1 < max_dim, None)
        .any(|next| layer_extends(&next, current_dim + 1, l, max_dim, cyclic))
}

/// Does the lattice admit a rhombic strip at all?
///
/// Native-only, see [`find_strip`]. In the browser, `web::StripEnumerator` in
/// "exists" mode pulls a single item from the sequential [`strips`] iterator.
#[cfg(not(target_arch = "wasm32"))]
pub fn strip_exists(l: &Lattice, cyclic: bool) -> bool {
    find_strip(l, cyclic).is_some()
}

/// Some rhombic strip of the lattice, or `None` if there is none.
///
/// Runs several searches against each other until one of them has the answer;
/// see [`crate::race`]. Which strip is returned is unspecified.
#[cfg(not(target_arch = "wasm32"))]
pub fn find_strip(l: &Lattice, cyclic: bool) -> Option<Strip> {
    crate::race::find_strip(l, cyclic)
}
