//! Test posets: faces with their covers, for any size.
use rhombic_strips::lattice::{Face, FaceId, Lattice};
use std::collections::HashMap;
use std::hash::Hash;


fn build<F: Clone + Eq + Hash + Ord>(mut faces: Vec<(usize, F)>, ups: impl Fn(&F) -> Vec<F>) -> Lattice {
    faces.sort();
    let index: HashMap<&F, FaceId> = faces.iter().enumerate().map(|(i, f)| (&f.1, i)).collect();
    let up: Vec<Vec<FaceId>> = faces.iter().map(|f| ups(&f.1).iter().map(|u| index[u]).collect()).collect();
    let mut down = vec![vec![]; faces.len()];
    for (i, up) in up.iter().enumerate() {
        up.iter().for_each(|&u| down[u].push(i));
    }
    let faces = faces.iter().zip(up.into_iter().zip(down)).enumerate();
    Lattice::from_faces(faces.map(|(i, (f, (up, down)))| Face::new(i.to_string(), f.0, up, down)).collect())
}

/// A family with its parameter, or a lattice file.
pub fn lattice(name: &str) -> Lattice {
    let split = name.find(|c: char| c.is_ascii_digit()).unwrap_or(name.len());
    let n: usize = name[split..].parse().unwrap_or(0);
    match &name[..split] {
        "perm" => perm(n),
        "cube" => cube(n),
        "assoc" => assoc(n),
        "boolean" => build(
            (0..1u32 << n).map(|s| (s.count_ones() as usize, s)).collect(),
            |s| (0..n).filter(|i| s >> i & 1 == 0).map(|i| s | 1 << i).collect(),
        ),
        _ => Lattice::from_file(name).unwrap(),
    }
}

/// Permutahedron: ordered set partitions of [n].
fn perm(n: usize) -> Lattice {
    fn rec(rest: u32, cur: &mut Vec<u32>, n: usize, out: &mut Vec<(usize, Vec<u32>)>) {
        if rest == 0 { out.push((n - cur.len(), cur.clone())); return; }
        let mut s = rest;
        while s > 0 { cur.push(s); rec(rest & !s, cur, n, out); cur.pop(); s = (s - 1) & rest; }
    }
    let mut faces = vec![];
    rec((1 << n) - 1, &mut vec![], n, &mut faces);
    let ups = |f: &Vec<u32>| (1..f.len()).map(|i| { let mut g = f.clone(); let b = g.remove(i); g[i - 1] |= b; g }).collect();
    build(faces, ups)
}

/// Sign vectors.
fn cube(n: usize) -> Lattice {
    let mut faces = vec![];
    for mut c in 0..3usize.pow(n as u32) {
        let f: Vec<i8> = (0..n).map(|_| { let d = c % 3; c /= 3; d as i8 - 1 }).collect();
        faces.push((f.iter().filter(|&&x| x == 0).count(), f));
    }
    let ups = |f: &Vec<i8>| (0..f.len()).filter(|&i| f[i] != 0).map(|i| { let mut g = f.clone(); g[i] = 0; g }).collect();
    build(faces, ups)
}

/// Associahedron of dimension n: dissections of an (n+3)-gon.
fn assoc(n: usize) -> Lattice {
    let m = n + 3;
    let mut diags = vec![];
    for i in 0..m { for j in i + 2..m { if !(i == 0 && j == m - 1) { diags.push((i, j)); } } }
    let cross = |a: (usize, usize), b: (usize, usize)| (a.0 < b.0 && b.0 < a.1 && a.1 < b.1) || (b.0 < a.0 && a.0 < b.1 && b.1 < a.1);
    let mut faces = vec![];
    fn rec(i: usize, cur: &mut Vec<(usize, usize)>, diags: &[(usize, usize)], cross: &dyn Fn((usize, usize), (usize, usize)) -> bool, n: usize, out: &mut Vec<(usize, Vec<(usize, usize)>)>) {
        out.push((n - cur.len(), cur.clone()));
        for j in i..diags.len() { if cur.iter().all(|&d| !cross(d, diags[j])) { cur.push(diags[j]); rec(j + 1, cur, diags, cross, n, out); cur.pop(); } }
    }
    rec(0, &mut vec![], &diags, &cross, n, &mut faces);
    let ups = |f: &Vec<(usize, usize)>| (0..f.len()).map(|i| { let mut g = f.clone(); g.remove(i); g }).collect();
    build(faces, ups)
}
