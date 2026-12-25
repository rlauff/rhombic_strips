//! Differential checks against the unmodified search implementation.
#![cfg(not(target_arch = "wasm32"))]

#[allow(dead_code)]
#[path = "support/rhombic_before.rs"]
mod before;

use itertools::Itertools;
use rhombic_strips::lattice;
use rhombic_strips::{
    lattice::{Face, Lattice},
    rhombic as after,
    web::api,
};

fn sorted<T: Ord>(items: impl IntoIterator<Item = T>) -> Vec<T> {
    let mut items: Vec<T> = items.into_iter().collect();
    items.sort();
    items
}

/// Number of linear strips by brute force, independent of the layer search:
/// count flag sweeps, taking commuting moves in one fixed order. Every common
/// cover is tried, so this also covers posets with several bridges.
fn count_sweeps(l: &Lattice) -> usize {
    fn go(l: &Lattice, flag: &mut Vec<usize>, seen: &mut Vec<bool>, left: usize, last: usize) -> usize {
        if left == 0 {
            return 1;
        }
        let mut total = 0;
        for r in last.saturating_sub(1)..flag.len() {
            for v in 0..l.num_faces() {
                let fits = l.face(v).dim() == r
                    && !seen[v]
                    && (r == 0 || l.face(flag[r - 1]).upset().contains(&v))
                    && (r + 1 == flag.len() || l.face(v).upset().contains(&flag[r + 1]));
                if fits {
                    let old = std::mem::replace(&mut flag[r], v);
                    seen[v] = true;
                    total += go(l, flag, seen, left - 1, r);
                    seen[v] = false;
                    flag[r] = old;
                }
            }
        }
        total
    }
    fn flags(l: &Lattice, flag: &mut Vec<usize>, total: &mut usize) {
        if flag.len() == l.dim() + 1 {
            let mut seen = vec![false; l.num_faces()];
            flag.iter().for_each(|&f| seen[f] = true);
            *total += go(l, flag, &mut seen, l.num_faces() - flag.len(), 0);
            return;
        }
        for &f in l.level(flag.len()) {
            if flag.last().is_none_or(|&g| l.face(g).upset().contains(&f)) {
                flag.push(f);
                flags(l, flag, total);
                flag.pop();
            }
        }
    }
    let mut total = 0;
    flags(l, &mut vec![], &mut total);
    // a strip and its mirror image count once if level 0 tells them apart
    if l.level(0).len() > 1 { total / 2 } else { total }
}

fn compare(lattice: &Lattice) {
    for cyclic in [false, true] {
        let actual = sorted(after::strips(lattice, cyclic));
        assert_eq!(after::count_strips(lattice, cyclic), actual.len());
        assert_eq!(sorted(after::strips_parallel(lattice, cyclic)), actual);
        match after::find_strip(lattice, cyclic) {
            Some(strip) => assert!(actual.binary_search(&strip).is_ok(), "{strip:?} {lattice:?}"),
            None => assert!(actual.is_empty()),
        }
        for strip in actual.iter().take(8) {
            rhombic_strips::plotting::edges_strip(strip, lattice, cyclic);
        }
        if !lattice.has_unique_bridges() {
            continue; // the original ignores all but one common cover
        }
        // The order is not specified, but every strip and its multiplicity is.
        let expected = sorted(before::strips(lattice, cyclic));
        assert_eq!(actual, expected, "cyclic={cyclic}, {lattice:?}");
        // partial completions
        let large = expected.len() > 2048;
        for strip in expected.iter().take(if large { 1 } else { 4 }) {
            let first_length =
                if large { strip.len().saturating_sub(1).max(1) } else { 1 };
            for length in first_length..=strip.len() {
                let prefix = strip[..length].to_vec();
                assert_eq!(
                    sorted(after::extensions(prefix.clone(), lattice, lattice.dim(), cyclic)),
                    sorted(before::extensions(prefix, lattice, lattice.dim(), cyclic))
                );
            }
        }
    }
}

fn two_levels(lower: usize, upper: usize, mask: usize) -> Lattice {
    let mut faces = Vec::new();
    for i in 0..lower {
        let upset = (0..upper)
            .filter(|&j| mask & (1 << (i * upper + j)) != 0)
            .map(|j| lower + j)
            .collect();
        faces.push(Face::new(format!("lower{i}"), 0, upset, vec![]));
    }
    for j in 0..upper {
        let downset = (0..lower)
            .filter(|&i| mask & (1 << (i * upper + j)) != 0)
            .collect();
        faces.push(Face::new(format!("upper{j}"), 1, vec![], downset));
    }
    Lattice::from_faces(faces)
}

#[test]
fn exhaustive_small_cover_relations_and_successor_layers() {
    compare(&Lattice::from_faces(vec![]));
    let (mut cases, mut several) = (0, 0);
    for lower in 1..=3 {
        for upper in 0..=3 {
            for mask in 0..(1 << (lower * upper)) {
                let lattice = two_levels(lower, upper, mask);
                compare(&lattice);
                // with nothing above level 0, bridges are required but cannot exist
                if upper > 0 {
                    assert_eq!(after::count_strips(&lattice, false), count_sweeps(&lattice), "{lattice:?}");
                }
                if !lattice.has_unique_bridges() {
                    several += 1;
                    continue;
                }
                // Also check partial layers directly, including repeated
                // face ids and cyclic singleton/two-face special cases.
                for length in 1..=4 {
                    for layer in std::iter::repeat_n(0..lower, length).multi_cartesian_product() {
                        for cyclic in [false, true] {
                            assert_eq!(
                                sorted(after::next_layers(&layer, &lattice, cyclic)),
                                sorted(before::next_layers(&layer, &lattice, cyclic)),
                                "lower={lower}, upper={upper}, mask={mask}, layer={layer:?}, cyclic={cyclic}"
                            );
                        }
                    }
                }
                cases += 1;
            }
        }
    }
    assert!(several > 100);
    eprintln!("Compared {cases} small cover relations and {several} with several bridges");
}

fn wire_lattice(json: &str) -> Lattice {
    let graph = api::WireGraph::parse(json).unwrap();
    Lattice::from_faces(api::wire_to_faces(&graph).unwrap())
}

#[test]
fn generated_families_and_all_small_connected_graphs() {
    for dim in 1..=3 {
        compare(&wire_lattice(&api::gen_cube(dim).unwrap()));
        compare(&wire_lattice(&api::gen_simplex(dim).unwrap()));
    }
    for spec in ["11", "21", "22", "111", "211"] {
        compare(&wire_lattice(&api::gen_grid(spec).unwrap()));
    }
    let mut graphs = 0;
    for n in 2..=4 {
        let pairs: Vec<_> = (0..n).tuple_combinations().collect();
        for mask in 0..(1 << pairs.len()) {
            let graph = api::WireGraph {
                labels: (0..n).map(|i| i.to_string()).collect(),
                edges: pairs
                    .iter()
                    .enumerate()
                    .filter(|(bit, _)| mask & (1 << bit) != 0)
                    .map(|(_, &edge)| edge)
                    .collect(),
                ranks: None,
            }
            .to_json();
            if let Ok(tubes) = api::gen_tube_poset(&graph) {
                compare(&wire_lattice(&tubes));
                if n <= 3 {
                    compare(&wire_lattice(
                        &api::gen_graph_associahedron(&graph).unwrap(),
                    ));
                }
                graphs += 1;
            }
        }
    }
    eprintln!("Compared tube posets and associahedra of {graphs} connected labeled graphs");
}

#[test]
fn bounded_repository_examples_preserve_every_strip() {
    for name in [
        "boolean_5",
        "cube3d",
        "prod_of_claws_33",
        "grid_224",
        "fence_distributed_7",
    ] {
        compare(&Lattice::from_file(&format!("lattices/{name}")).unwrap());
    }
}

/// Level sizes 1, a, b, 1 with all cover relations between the middle levels:
/// three rhombi deep, so look-ahead and several bridges interact.
#[test]
fn brute_force_agrees_on_deeper_posets() {
    let (mut unique, mut several) = (0, 0);
    for (a, b) in [(2, 3), (3, 2), (3, 3), (2, 4)] {
        for mask in 0usize..1 << (a * b) {
            let up = |i: usize| (0..b).filter(move |j| mask >> (i * b + j) & 1 == 1);
            if (0..a).any(|i| up(i).next().is_none())
                || (0..b).any(|j| !(0..a).any(|i| up(i).any(|k| k == j)))
            {
                continue;
            }
            let top = 1 + a + b;
            let mut faces = vec![Face::new("0".into(), 0, (1..=a).collect(), vec![])];
            for i in 0..a {
                faces.push(Face::new(String::new(), 1, up(i).map(|j| 1 + a + j).collect(), vec![0]));
            }
            for j in 0..b {
                let down = (0..a).filter(|&i| up(i).any(|k| k == j)).map(|i| 1 + i).collect();
                faces.push(Face::new(String::new(), 2, vec![top], down));
            }
            faces.push(Face::new("1".into(), 3, vec![], (1 + a..top).collect()));
            let lattice = Lattice::from_faces(faces);
            compare(&lattice);
            assert_eq!(after::count_strips(&lattice, false), count_sweeps(&lattice), "{lattice:?}");
            *(if lattice.has_unique_bridges() { &mut unique } else { &mut several }) += 1;
        }
    }
    assert!(unique > 50 && several > 50, "{unique} {several}");
}

/// Renumbering the faces must not change the number of strips, even if two
/// faces have several common covers.
#[test]
fn counts_do_not_depend_on_labels() {
    for (name, brute_force) in
        [("int_partitions_ref_6", true), ("int_partitions_ref_7", true), ("int_partitions_ref_8", false)]
    {
        let lattice = Lattice::from_file(&format!("lattices/{name}")).unwrap();
        assert!(!lattice.has_unique_bridges());
        let counts = [false, true].map(|cyclic| after::count_strips(&lattice, cyclic));
        if brute_force {
            assert_eq!(counts[0], count_sweeps(&lattice), "{name}");
        }
        eprintln!("{name}: {counts:?} strips");
        let n = lattice.num_faces();
        for step in [1, 2, 3] {
            // reverse or interleave the ids
            let stride = [n - 1, 2, 3][step - 1];
            let mut order: Vec<usize> = (0..stride).flat_map(|s| (s..n).step_by(stride)).collect();
            order.reverse();
            let mut new_id = vec![0; n];
            order.iter().enumerate().for_each(|(new, &old)| new_id[old] = new);
            let map = |ids: &[usize]| ids.iter().map(|&i| new_id[i]).collect::<Vec<_>>();
            let faces = order
                .iter()
                .map(|&old| {
                    let f = lattice.face(old);
                    Face::new(f.label().into(), f.dim(), map(f.upset()), map(f.downset()))
                })
                .collect();
            let renamed = Lattice::from_faces(faces);
            assert_eq!([false, true].map(|cyclic| after::count_strips(&renamed, cyclic)), counts, "{name}");
        }
    }
}
