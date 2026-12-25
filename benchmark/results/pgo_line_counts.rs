/home/robert/Code/Rhombic Strips/rhombic_strips/src/plotting.rs:
    1|       |use std::collections::HashMap;
    2|       |use std::f64::consts::PI;
    3|       |use std::fs::File;
    4|       |use std::io::Write;
    5|       |use std::process::Command;
    6|       |
    7|       |use crate::lattice::{FaceId, Lattice};
    8|       |use crate::rhombic::{Layer, Strip};
    9|       |
   10|       |/// Edges of a rhombic strip as pairs of face ids.
   11|       |/// Cyclic closing edges are returned separately, since they are drawn
   12|       |/// differently for better visualization.
   13|      0|pub fn edges_strip(
   14|      0|    layers: &[Layer],
   15|      0|    l: &Lattice,
   16|      0|    cyclic: bool,
   17|      0|) -> (Vec<(FaceId, FaceId)>, Vec<(FaceId, FaceId)>) {
   18|      0|    let mut edges = Vec::new();
   19|      0|    let mut cyclic_edges = Vec::new();
   20|       |
   21|      0|    for k in 0..layers.len().saturating_sub(1) {
   22|      0|        let layer = &layers[k];
   23|      0|        if layer.len() == 1 {
   24|      0|            for &x in &layers[k + 1] {
   25|      0|                edges.push((layer[0], x));
   26|      0|            }
   27|      0|        }
   28|      0|        let bridges: Vec<FaceId> = (0..layer.len().saturating_sub(1))
   29|      0|            .map(|x| {
   30|      0|                l.bridge(layer[x], layer[x + 1])
   31|      0|                    .expect("strip layer without bridge between consecutive faces")
   32|      0|            })
   33|      0|            .collect();
   34|       |
   35|       |        // the bridge at index i covers layer[i] and layer[i+1]
   36|      0|        for i in 0..bridges.len() {
   37|      0|            edges.push((layer[i], bridges[i]));
   38|      0|            edges.push((layer[i + 1], bridges[i]));
   39|      0|        }
   40|       |
   41|       |        // edges from the layer to the gap faces: walk the next layer and keep
   42|       |        // track of how many bridges we have passed; a non-bridge face sits in
   43|       |        // the gap above layer[bridges_seen]
   44|      0|        let mut bridges_seen = 0;
   45|      0|        for &face in &layers[k + 1] {
   46|      0|            if bridges.contains(&face) {
   47|      0|                bridges_seen += bridges.iter().filter(|&&x| x == face).count();
   48|      0|            } else {
   49|      0|                edges.push((layer[bridges_seen], face));
   50|      0|            }
   51|       |        }
   52|       |    }
   53|       |
   54|       |    // cyclic closing edges between the boundary columns
   55|      0|    if cyclic {
   56|      0|        for i in 0..layers.len().saturating_sub(1) {
   57|       |            // b    d
   58|       |            // |    |
   59|       |            // a    c
   60|       |            // either a--d or b--c exists in a valid cyclic strip
   61|      0|            let a = layers[i][0];
   62|      0|            let b = layers[i + 1][0];
   63|      0|            let c = *layers[i].last().unwrap();
   64|      0|            let d = *layers[i + 1].last().unwrap();
   65|      0|            if l.face(a).upset().contains(&d) {
   66|      0|                cyclic_edges.push((a, d));
   67|      0|            } else if l.face(b).downset().contains(&c) {
   68|      0|                cyclic_edges.push((b, c));
   69|      0|            } else {
   70|      0|                // print only, don't panic, so the strip is still shown for debugging
   71|      0|                println!("Invalid cyclic strip: edge missing between first and last layer");
   72|      0|            }
   73|       |        }
   74|      0|    }
   75|      0|    (edges, cyclic_edges)
   76|      0|}
   77|       |
   78|       |// takes a rhombic strip as layers and generates TikZ code to visualize it,
   79|       |// sized to fit a4 landscape with 10mm margins; the code is compiled with
   80|       |// pdflatex and the resulting PDF is opened with the default viewer
   81|       |
   82|      0|pub fn show_strip(layers: &Strip, l: &Lattice, cyclic: bool) {
   83|      0|    let (non_cyclic_edges, cyclic_edges) = edges_strip(layers, l, cyclic);
   84|      0|    let edges = [non_cyclic_edges, cyclic_edges].concat();
   85|       |
   86|       |    // 1. Calculate Layout (Coordinates)
   87|      0|    let mut coords: HashMap<FaceId, (f64, f64)> = HashMap::new();
   88|       |
   89|       |    // Bounds for viewport calculation
   90|      0|    let mut max_x: f64 = f64::NEG_INFINITY;
   91|      0|    let mut min_x: f64 = f64::INFINITY;
   92|      0|    let mut max_y: f64 = f64::NEG_INFINITY;
   93|      0|    let mut min_y: f64 = f64::INFINITY;
   94|       |
   95|       |    // Map face_idx -> layer_idx for quick lookup
   96|      0|    let mut face_to_layer_idx: HashMap<FaceId, usize> = HashMap::new();
   97|      0|    for (i, layer) in layers.iter().enumerate() {
   98|      0|        for &face in layer {
   99|      0|            face_to_layer_idx.insert(face, i);
  100|      0|        }
  101|       |    }
  102|       |
  103|       |    // Helper to normalize angle to (-PI, PI]
  104|      0|    let normalize_angle = |mut a: f64| -> f64 {
  105|      0|        while a <= -PI {
  106|      0|            a += 2.0 * PI;
  107|      0|        }
  108|      0|        while a > PI {
  109|      0|            a -= 2.0 * PI;
  110|      0|        }
  111|      0|        a
  112|      0|    };
  113|       |
  114|       |    // Store calculated angles (radians)
  115|      0|    let mut face_angles: HashMap<FaceId, f64> = HashMap::new();
  116|      0|    let mut layer_radii: Vec<f64> = Vec::with_capacity(layers.len());
  117|       |
  118|       |    // --- Iterative Layer Processing ---
  119|      0|    for (layer_idx, layer) in layers.iter().enumerate() {
  120|      0|        let count = layer.len() as f64;
  121|       |
  122|       |        // --- Step A: Determine Angles ---
  123|      0|        for (i, &face_idx) in layer.iter().enumerate() {
  124|       |            let angle: f64;
  125|       |
  126|      0|            if !cyclic {
  127|      0|                angle = 0.0;
  128|      0|            } else if layer_idx == 0 {
  129|      0|                if count == 1.0 {
  130|      0|                    angle = 0.0;
  131|      0|                } else {
  132|      0|                    angle = 2.0 * PI * (i as f64) / count;
  133|      0|                }
  134|       |            } else {
  135|       |                // Place face based on centroid of neighbors in PREVIOUS layer
  136|      0|                let prev_layer_idx = layer_idx - 1;
  137|      0|                let mut sum_x = 0.0;
  138|      0|                let mut sum_y = 0.0;
  139|      0|                let mut parent_count = 0;
  140|       |
  141|      0|                for (u, v) in &edges {
  142|      0|                    let neighbor = if *u == face_idx {
  143|      0|                        if face_to_layer_idx.get(v) == Some(&prev_layer_idx) {
  144|      0|                            Some(v)
  145|       |                        } else {
  146|      0|                            None
  147|       |                        }
  148|      0|                    } else if *v == face_idx {
  149|      0|                        if face_to_layer_idx.get(u) == Some(&prev_layer_idx) {
  150|      0|                            Some(u)
  151|       |                        } else {
  152|      0|                            None
  153|       |                        }
  154|       |                    } else {
  155|      0|                        None
  156|       |                    };
  157|       |
  158|      0|                    if let Some(n_idx) = neighbor {
  159|      0|                        if let Some(&theta) = face_angles.get(n_idx) {
  160|      0|                            sum_x += theta.cos();
  161|      0|                            sum_y += theta.sin();
  162|      0|                            parent_count += 1;
  163|      0|                        }
  164|      0|                    }
  165|       |                }
  166|       |
  167|      0|                if parent_count > 0 {
  168|      0|                    angle = sum_y.atan2(sum_x);
  169|      0|                } else {
  170|      0|                    angle = 2.0 * PI * (i as f64) / count;
  171|      0|                }
  172|       |            }
  173|       |
  174|      0|            face_angles.insert(face_idx, angle);
  175|       |        }
  176|       |
  177|       |        // --- Step B: Determine Radius ---
  178|       |        let radius: f64;
  179|       |
  180|      0|        if !cyclic {
  181|      0|            radius = layer_idx as f64;
  182|      0|        } else if layer_idx == 0 {
  183|      0|            if count == 1.0 {
  184|      0|                radius = 0.0;
  185|      0|            } else {
  186|      0|                let node_separation_arc = 1.2;
  187|      0|                radius = ((count * node_separation_arc) / (2.0 * PI)).max(1.0);
  188|      0|            }
  189|      0|        } else {
  190|      0|            let prev_radius = layer_radii[layer_idx - 1];
  191|      0|
  192|      0|            // 1. Geometric separation (Additive)
  193|      0|            let min_layer_dist = 2.0;
  194|      0|            let mut min_r = prev_radius + min_layer_dist;
  195|      0|
  196|      0|            // 2. Geometric separation (Multiplicative Growth)
  197|      0|            let growth_factor = 2.0;
  198|      0|            let min_r_factor = prev_radius * growth_factor;
  199|      0|            min_r = min_r.max(min_r_factor);
  200|      0|
  201|      0|            // 3. Arc separation (Circumference)
  202|      0|            let node_separation_arc = 1.2;
  203|      0|            let r_circ = (count * node_separation_arc) / (2.0 * PI);
  204|      0|
  205|      0|            radius = min_r.max(r_circ);
  206|      0|        }
  207|       |
  208|      0|        layer_radii.push(radius);
  209|       |
  210|       |        // --- Step C: Assign Final Coordinates ---
  211|      0|        for (i, &face_idx) in layer.iter().enumerate() {
  212|       |            let x: f64;
  213|       |            let y: f64;
  214|       |
  215|      0|            if cyclic {
  216|      0|                let theta = face_angles[&face_idx];
  217|      0|                x = radius * theta.cos();
  218|      0|                y = radius * theta.sin();
  219|      0|            } else {
  220|      0|                y = layer_idx as f64;
  221|      0|                x = (i as f64) - (count - 1.0) / 2.0;
  222|      0|            }
  223|       |
  224|      0|            coords.insert(face_idx, (x, y));
  225|       |
  226|      0|            if x > max_x {
  227|      0|                max_x = x;
  228|      0|            }
  229|      0|            if x < min_x {
  230|      0|                min_x = x;
  231|      0|            }
  232|      0|            if y > max_y {
  233|      0|                max_y = y;
  234|      0|            }
  235|      0|            if y < min_y {
  236|      0|                min_y = y;
  237|      0|            }
  238|       |        }
  239|       |    }
  240|       |
  241|       |    // Safety fallback
  242|      0|    if min_x == f64::INFINITY {
  243|      0|        min_x = -1.0;
  244|      0|        max_x = 1.0;
  245|      0|        min_y = -1.0;
  246|      0|        max_y = 1.0;
  247|      0|    }
  248|       |
  249|       |    // --- Prepare Edge Staggering (Cyclic Mode) ---
  250|       |    // Maps (source, target) -> (out_angle, in_angle) in degrees
  251|      0|    let mut edge_draw_angles: HashMap<(FaceId, FaceId), (f64, f64)> = HashMap::new();
  252|       |
  253|      0|    if cyclic {
  254|       |        // Build Adjacency Lists
  255|       |        // outgoing: u -> [v1, v2...] (where v is in next layer)
  256|       |        // incoming: v -> [u1, u2...] (where u is in prev layer)
  257|      0|        let mut outgoing: HashMap<FaceId, Vec<FaceId>> = HashMap::new();
  258|      0|        let mut incoming: HashMap<FaceId, Vec<FaceId>> = HashMap::new();
  259|       |
  260|      0|        for (u, v) in &edges {
  261|      0|            let u_layer = face_to_layer_idx[u];
  262|      0|            let v_layer = face_to_layer_idx[v];
  263|       |
  264|      0|            if u_layer + 1 == v_layer {
  265|      0|                outgoing.entry(*u).or_default().push(*v);
  266|      0|                incoming.entry(*v).or_default().push(*u);
  267|      0|            } else if v_layer + 1 == u_layer {
  268|      0|                outgoing.entry(*v).or_default().push(*u);
  269|      0|                incoming.entry(*u).or_default().push(*v);
  270|      0|            }
  271|       |        }
  272|       |
  273|       |        // 1. Calculate Outgoing Angles (Staggered)
  274|      0|        for (u, targets) in &outgoing {
  275|      0|            let u_angle = face_angles[u];
  276|      0|            let u_is_center = coords[u].0.abs() < 0.001 && coords[u].1.abs() < 0.001;
  277|       |
  278|       |            // Sort targets by relative angle to ensure lines don't cross locally
  279|      0|            let mut sorted_targets = targets.clone();
  280|      0|            sorted_targets.sort_by(|&a, &b| {
  281|      0|                let da = normalize_angle(face_angles[&a] - u_angle);
  282|      0|                let db = normalize_angle(face_angles[&b] - u_angle);
  283|      0|                da.partial_cmp(&db).unwrap()
  284|      0|            });
  285|       |
  286|      0|            let n = sorted_targets.len() as f64;
  287|      0|            let spread = 25.0; // Total spread in degrees
  288|      0|            let start_offset = if n > 1.0 { -spread / 2.0 } else { 0.0 };
  289|      0|            let step = if n > 1.0 { spread / (n - 1.0) } else { 0.0 };
  290|       |
  291|      0|            for (i, &v) in sorted_targets.iter().enumerate() {
  292|       |                let out_deg: f64;
  293|      0|                if u_is_center {
  294|      0|                    // Center node: Exit directly towards target
  295|      0|                    out_deg = face_angles[&v].to_degrees();
  296|      0|                } else {
  297|      0|                    // Radial out + stagger
  298|      0|                    let base_deg = u_angle.to_degrees();
  299|      0|                    out_deg = base_deg + start_offset + (i as f64 * step);
  300|      0|                }
  301|       |
  302|       |                // Store partially
  303|      0|                edge_draw_angles.insert((*u, v), (out_deg, 0.0));
  304|       |            }
  305|       |        }
  306|       |
  307|       |        // 2. Calculate Incoming Angles (Staggered)
  308|      0|        for (v, sources) in &incoming {
  309|      0|            let v_angle = face_angles[v];
  310|       |
  311|       |            // Sort sources by relative angle
  312|      0|            let mut sorted_sources = sources.clone();
  313|      0|            sorted_sources.sort_by(|&a, &b| {
  314|      0|                let da = normalize_angle(face_angles[&a] - v_angle);
  315|      0|                let db = normalize_angle(face_angles[&b] - v_angle);
  316|      0|                da.partial_cmp(&db).unwrap()
  317|      0|            });
  318|       |
  319|      0|            let n = sorted_sources.len() as f64;
  320|      0|            let spread = 25.0;
  321|      0|            let start_offset = if n > 1.0 { -spread / 2.0 } else { 0.0 };
  322|      0|            let step = if n > 1.0 { spread / (n - 1.0) } else { 0.0 };
  323|       |
  324|      0|            for (i, &u) in sorted_sources.iter().enumerate() {
  325|       |                // Radial IN (pointing to center) is angle + 180
  326|      0|                let base_deg = v_angle.to_degrees() + 180.0;
  327|      0|                let in_deg = base_deg + start_offset + (i as f64 * step);
  328|       |
  329|       |                // Update the tuple
  330|      0|                if let Some(entry) = edge_draw_angles.get_mut(&(u, *v)) {
  331|      0|                    entry.1 = in_deg;
  332|      0|                }
  333|       |            }
  334|       |        }
  335|      0|    }
  336|       |
  337|       |    // --- Standard Visualization Code ---
  338|       |
  339|       |    // Calculate max label length
  340|      0|    let mut max_label_len: usize = 0;
  341|      0|    for &face_idx in coords.keys() {
  342|      0|        max_label_len = max_label_len.max(l.face(face_idx).label().len());
  343|      0|    }
  344|       |
  345|       |    // Calculate Scaling
  346|      0|    let paper_w_cm = 27.7;
  347|      0|    let paper_h_cm = 17.0;
  348|       |
  349|      0|    let content_w = (max_x - min_x).max(1.0) + 2.0;
  350|      0|    let content_h = (max_y - min_y).max(1.0) + 2.0;
  351|       |
  352|      0|    let mut scale_x = paper_w_cm / content_w;
  353|      0|    let mut scale_y = paper_h_cm / content_h;
  354|       |
  355|      0|    if cyclic {
  356|      0|        let min_scale = scale_x.min(scale_y);
  357|      0|        scale_x = min_scale;
  358|      0|        scale_y = min_scale;
  359|      0|    }
  360|       |
  361|       |    // Calculate Font Size
  362|      0|    let char_width_cm = 0.22;
  363|      0|    let node_padding_cm = 0.4;
  364|      0|    let needed_width_cm = (max_label_len as f64 * char_width_cm) + node_padding_cm;
  365|      0|    let needed_height_cm = 0.8;
  366|       |
  367|      0|    let available_width_cm = scale_x;
  368|      0|    let available_height_cm = scale_y;
  369|      0|    let ratio_x = available_width_cm / needed_width_cm;
  370|      0|    let ratio_y = available_height_cm / needed_height_cm;
  371|       |
  372|      0|    let font_scale_factor = ratio_x.min(ratio_y).min(1.0);
  373|      0|    let font_size_pt = (10.0 * font_scale_factor).max(2.0);
  374|       |
  375|       |    // Generate LaTeX
  376|      0|    let mut tikz = String::new();
  377|      0|    tikz.push_str("\\documentclass{article}\n");
  378|      0|    tikz.push_str("\\usepackage{tikz}\n");
  379|      0|    tikz.push_str("\\usepackage[landscape, a4paper, margin=10mm]{geometry}\n");
  380|      0|    tikz.push_str("\\begin{document}\n");
  381|      0|    tikz.push_str("\\thispagestyle{empty}\n");
  382|       |
  383|      0|    tikz.push_str(&format!(
  384|      0|        "\\begin{{tikzpicture}}[xscale={:.4}, yscale={:.4}]\n",
  385|      0|        scale_x, scale_y
  386|      0|    ));
  387|       |
  388|      0|    let inner_sep = if font_size_pt < 4.0 { 1.0 } else { 2.5 };
  389|       |
  390|      0|    tikz.push_str(&format!(
  391|      0|        "  \\tikzset{{every node/.style={{draw, fill=white, inner sep={}pt, font=\\fontsize{{{}pt}}{{{}pt}}\\selectfont}}}}\n",
  392|      0|        inner_sep, font_size_pt, font_size_pt * 1.2
  393|      0|    ));
  394|       |
  395|       |    // Define Coordinates
  396|      0|    for (face_idx, (x, y)) in &coords {
  397|      0|        tikz.push_str(&format!(
  398|      0|            "  \\coordinate (n{}) at ({:.3},{:.3});\n",
  399|      0|            face_idx, x, y
  400|      0|        ));
  401|      0|    }
  402|       |
  403|       |    // Draw Edges
  404|      0|    if cyclic {
  405|       |        // Only draw processed edges, keyed (u, v) with u in layer k, v in k+1
  406|      0|        for ((u, v), (out_deg, in_deg)) in &edge_draw_angles {
  407|      0|            tikz.push_str(&format!(
  408|      0|                "  \\draw (n{}) to[out={:.1}, in={:.1}] (n{});\n",
  409|      0|                u, out_deg, in_deg, v
  410|      0|            ));
  411|      0|        }
  412|       |    } else {
  413|       |        // Non-cyclic: Straight lines
  414|      0|        let edge_list: Vec<String> = edges
  415|      0|            .iter()
  416|      0|            .map(|(a, b)| format!("n{}/n{}", a, b))
  417|      0|            .collect();
  418|       |
  419|      0|        if !edge_list.is_empty() {
  420|      0|            tikz.push_str(&format!(
  421|      0|                "  \\foreach \\u/\\v in {{{}}} {{\n",
  422|      0|                edge_list.join(",")
  423|      0|            ));
  424|      0|            tikz.push_str("    \\draw (\\u) -- (\\v);\n");
  425|      0|            tikz.push_str("  }\n");
  426|      0|        }
  427|       |    }
  428|       |
  429|       |    // Draw Nodes
  430|      0|    let mut node_defs = Vec::new();
  431|      0|    for &face_idx in coords.keys() {
  432|      0|        let safe_label = l.face(face_idx).label().replace('_', "\\_");
  433|      0|        node_defs.push(format!("n{}/{}", face_idx, safe_label));
  434|      0|    }
  435|       |
  436|      0|    if !node_defs.is_empty() {
  437|      0|        tikz.push_str(&format!(
  438|      0|            "  \\foreach \\ref/\\lbl in {{{}}} {{\n",
  439|      0|            node_defs.join(",")
  440|      0|        ));
  441|      0|        tikz.push_str("    \\node at (\\ref) {\\lbl};\n");
  442|      0|        tikz.push_str("  }\n");
  443|      0|    }
  444|       |
  445|      0|    tikz.push_str("\\end{tikzpicture}\n");
  446|      0|    tikz.push_str("\\end{document}\n");
  447|       |
  448|       |    // Output and Compile
  449|      0|    let filename = if cyclic {
  450|      0|        "strip_visualization_cyclic"
  451|       |    } else {
  452|      0|        "strip_visualization"
  453|       |    };
  454|      0|    let tex_filename = format!("{}.tex", filename);
  455|      0|    let _ = File::create(&tex_filename).and_then(|mut f| f.write_all(tikz.as_bytes()));
  456|       |
  457|      0|    let output = match Command::new("pdflatex")
  458|      0|        .arg("-interaction=nonstopmode")
  459|      0|        .arg(&tex_filename)
  460|      0|        .output()
  461|       |    {
  462|      0|        Ok(o) => o,
  463|      0|        Err(e) => {
  464|      0|            eprintln!(
  465|       |                "Could not run pdflatex ({}); TeX written to {}",
  466|       |                e, tex_filename
  467|       |            );
  468|      0|            return;
  469|       |        }
  470|       |    };
  471|       |
  472|      0|    if !output.status.success() {
  473|      0|        eprintln!("LaTeX error:\n{}", String::from_utf8_lossy(&output.stdout));
  474|      0|        return;
  475|      0|    }
  476|       |
  477|      0|    let pdf_filename = format!("{}.pdf", filename);
  478|       |
  479|       |    #[cfg(target_os = "macos")]
  480|       |    let open_cmd = "open";
  481|       |    #[cfg(target_os = "windows")]
  482|       |    let open_cmd = "cmd";
  483|       |    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
  484|      0|    let open_cmd = "xdg-open";
  485|       |
  486|      0|    let mut command = Command::new(open_cmd);
  487|       |    #[cfg(target_os = "windows")]
  488|       |    command.args(&["/C", "start", &pdf_filename]);
  489|       |    #[cfg(not(target_os = "windows"))]
  490|      0|    command.arg(&pdf_filename);
  491|       |
  492|      0|    let _ = command.spawn();
  493|      0|}

/home/robert/Code/Rhombic Strips/rhombic_strips/src/lattice.rs:
    1|       |//! Face lattices of graded posets.
    2|       |//!
    3|       |//! Faces live in the `Lattice`, which acts as an arena; upsets, downsets,
    4|       |//! levels and bridges are stored as indices (`FaceId`) into that arena.
    5|       |//! A `Face` on its own is therefore meaningless.
    6|       |//!
    7|       |//! All internals are private. Access goes through the getter methods on
    8|       |//! `Lattice` and `Face`, so the representation (flat bridge matrix,
    9|       |//! per-level index lists, ...) can change without touching client code.
   10|       |
   11|       |use std::fmt;
   12|       |use std::fs::read_to_string;
   13|       |
   14|       |/// Index of a face in the arena of its `Lattice`.
   15|       |pub type FaceId = usize;
   16|       |
   17|       |// ---------------------------------------------------------------------------
   18|       |// Face
   19|       |// ---------------------------------------------------------------------------
   20|       |
   21|       |#[derive(Debug, Clone)]
   22|       |pub struct Face {
   23|       |    label: String,
   24|       |    dim: usize,
   25|       |    upset: Vec<FaceId>,   // faces covering this one
   26|       |    downset: Vec<FaceId>, // faces covered by this one
   27|       |}
   28|       |
   29|       |impl Face {
   30|    372|    pub fn new(label: String, dim: usize, upset: Vec<FaceId>, downset: Vec<FaceId>) -> Self {
   31|    372|        Face { label, dim, upset, downset }
   32|    372|    }
   33|       |
   34|      0|    pub fn label(&self) -> &str {
   35|      0|        &self.label
   36|      0|    }
   37|       |
   38|  2.91M|    pub fn dim(&self) -> usize {
   39|  2.91M|        self.dim
   40|  2.91M|    }
   41|       |
   42|       |    /// Faces covering this face (indices into the lattice arena).
   43|  10.6M|    pub fn upset(&self) -> &[FaceId] {
   44|  10.6M|        &self.upset
   45|  10.6M|    }
   46|       |
   47|       |    /// Faces covered by this face (indices into the lattice arena).
   48|      0|    pub fn downset(&self) -> &[FaceId] {
   49|      0|        &self.downset
   50|      0|    }
   51|       |}
   52|       |
   53|       |// ---------------------------------------------------------------------------
   54|       |// Lattice
   55|       |// ---------------------------------------------------------------------------
   56|       |
   57|       |pub struct Lattice {
   58|       |    faces: Vec<Face>,
   59|       |    /// `levels[d]` lists the ids of all faces of dimension `d`.
   60|       |    levels: Vec<Vec<FaceId>>,
   61|       |    /// Flat `n x n` matrix; `bridges[i * n + j]` is the common cover of
   62|       |    /// faces `i` and `j`, if any. Symmetric.
   63|       |    bridges: Vec<Option<FaceId>>,
   64|       |    dim: usize,
   65|       |}
   66|       |
   67|       |impl fmt::Debug for Lattice {
   68|      0|    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
   69|      0|        f.debug_struct("Lattice")
   70|      0|            .field("num_faces", &self.faces.len())
   71|      0|            .field("dim", &self.dim)
   72|      0|            .field("levels", &self.levels)
   73|      0|            .finish()
   74|      0|    }
   75|       |}
   76|       |
   77|       |impl Lattice {
   78|       |    // -- construction -------------------------------------------------------
   79|       |
   80|       |    /// Build a lattice from its faces; levels and bridges are derived.
   81|      8|    pub fn from_faces(faces: Vec<Face>) -> Self {
   82|      8|        let n = faces.len();
   83|      8|        let dim = faces.iter().map(|f| f.dim).max().unwrap_or(0);
   84|       |
   85|       |        // levels
   86|      8|        let mut levels = vec![Vec::new(); dim + 1];
   87|    372|        for (i, face) in faces.iter().enumerate() {
                                       ^8           ^8
   88|    372|            levels[face.dim].push(i);
   89|    372|        }
   90|       |
   91|       |        // bridges: a face b is a bridge between i and j iff {i, j} ⊆ downset(b).
   92|       |        // Instead of scanning all faces for every pair (O(n^2 * n)), walk the
   93|       |        // downset pairs of every face once (O(sum_b deg(b)^2)).
   94|       |        // Ties (several common covers) resolve to the smallest face id, as before.
   95|      8|        let mut bridges = vec![None; n * n];
   96|    372|        for (b, face) in faces.iter().enumerate() {
                                       ^8           ^8
   97|    964|            for (k, &i) in face.downset.iter().enumerate() {
                                         ^372                ^372
   98|  1.18k|                for &j in &face.downset[k + 1..] {
                                        ^964
   99|  1.18k|                    if bridges[i * n + j].is_none() {
  100|  1.09k|                        bridges[i * n + j] = Some(b);
  101|  1.09k|                        bridges[j * n + i] = Some(b);
  102|  1.09k|                    }
                                  ^84
  103|       |                }
  104|       |            }
  105|       |        }
  106|       |
  107|      8|        Lattice { faces, levels, bridges, dim }
  108|      8|    }
  109|       |
  110|       |    /// Parse a lattice file. One face per line:
  111|       |    /// `dim: label: {upset}, {downset}`, e.g. `0: 000: {16, 10, 8}, {}`.
  112|       |    /// Empty and malformed-header lines are skipped, matching the old parser.
  113|      8|    pub fn from_file(path: &str) -> Result<Self, String> {
  114|      8|        let content =
  115|      8|            read_to_string(path).map_err(|e| format!("reading {} failed: {}", path, e))?;
                                                           ^0                                        ^0
  116|      8|        Self::from_str_content(&content)
  117|      8|    }
  118|       |
  119|       |    /// Parse lattice data from a string (same format as `from_file`).
  120|      8|    pub fn from_str_content(content: &str) -> Result<Self, String> {
  121|    744|        fn parse_set(s: &str, line_no: usize) -> Result<Vec<FaceId>, String> {
  122|    744|            let s = s.trim().trim_start_matches('{').trim_end_matches('}').trim();
  123|    744|            if s.is_empty() {
  124|     60|                return Ok(vec![]);
  125|    684|            }
  126|    684|            s.split(',')
  127|    684|                .map(str::trim)
  128|  1.92k|                .filter(|t| !t.is_empty())
                               ^684
  129|  1.92k|                .map(|t| {
                               ^684
  130|  1.92k|                    t.parse::<FaceId>()
  131|  1.92k|                        .map_err(|_| format!("line {}: '{}' is not an integer", line_no, t))
                                                   ^0
  132|  1.92k|                })
  133|    684|                .collect()
  134|    744|        }
  135|       |
  136|      8|        let mut faces = Vec::new();
  137|    372|        for (line_no, line) in content.lines().enumerate() {
                                             ^8      ^8      ^8
  138|    372|            if line.trim().is_empty() {
  139|      0|                continue;
  140|    372|            }
  141|       |            // "dim: label: {upset}, {downset}" — limit to 3 so the sets stay intact
  142|    372|            let parts: Vec<&str> = line.splitn(3, ": ").collect();
  143|    372|            if parts.len() < 3 {
  144|      0|                continue;
  145|    372|            }
  146|       |
  147|    372|            let dim = parts[0]
  148|    372|                .trim()
  149|    372|                .parse::<usize>()
  150|    372|                .map_err(|_| format!("line {}: dimension is not an integer", line_no + 1))?;
                                           ^0                                              ^0           ^0
  151|    372|            let label = parts[1].trim().to_string();
  152|       |
  153|    372|            let sets: Vec<&str> = parts[2].split("}, {").collect();
  154|    372|            if sets.len() < 2 {
  155|      0|                return Err(format!(
  156|      0|                    "line {}: expected '{{upset}}, {{downset}}'",
  157|      0|                    line_no + 1
  158|      0|                ));
  159|    372|            }
  160|    372|            let upset = parse_set(sets[0], line_no + 1)?;
                                                                     ^0
  161|    372|            let downset = parse_set(sets[1], line_no + 1)?;
                                                                       ^0
  162|       |
  163|    372|            faces.push(Face::new(label, dim, upset, downset));
  164|       |        }
  165|       |
  166|      8|        Ok(Self::from_faces(faces))
  167|      8|    }
  168|       |
  169|       |    // -- getters -------------------------------------------------------------
  170|       |
  171|  1.38M|    pub fn num_faces(&self) -> usize {
  172|  1.38M|        self.faces.len()
  173|  1.38M|    }
  174|       |
  175|       |    /// Dimension of the lattice (maximal face dimension).
  176|     76|    pub fn dim(&self) -> usize {
  177|     76|        self.dim
  178|     76|    }
  179|       |
  180|  13.5M|    pub fn face(&self, id: FaceId) -> &Face {
  181|  13.5M|        &self.faces[id]
  182|  13.5M|    }
  183|       |
  184|      0|    pub fn faces(&self) -> impl Iterator<Item = (FaceId, &Face)> {
  185|      0|        self.faces.iter().enumerate()
  186|      0|    }
  187|       |
  188|       |    /// Ids of all faces of dimension `d` (empty slice if out of range).
  189|  1.38M|    pub fn level(&self, d: usize) -> &[FaceId] {
  190|  1.38M|        self.levels.get(d).map_or(&[], |v| v.as_slice())
  191|  1.38M|    }
  192|       |
  193|      0|    pub fn num_levels(&self) -> usize {
  194|      0|        self.levels.len()
  195|      0|    }
  196|       |
  197|       |    /// The bridge (common cover) of two faces, if it exists.
  198|  40.1M|    pub fn bridge(&self, f1: FaceId, f2: FaceId) -> Option<FaceId> {
  199|  40.1M|        self.bridges[f1 * self.faces.len() + f2]
  200|  40.1M|    }
  201|       |
  202|       |    // -- hamiltonian paths on a level -----------------------------------------
  203|       |
  204|       |    /// Lazily generate hamiltonian paths (or cycles) on the bridge graph of
  205|       |    /// level 0. Avoids materialising all paths at once and allows early exit.
  206|      0|    pub fn ham_paths(&self, cyclic: bool) -> HamiltonianIter {
  207|      0|        self.ham_paths_on_level(0, cyclic)
  208|      0|    }
  209|       |
  210|       |    /// Same as `ham_paths`, but on an arbitrary level: vertices are the faces
  211|       |    /// of dimension `d`, edges are pairs with a common cover (a bridge).
  212|      0|    pub fn ham_paths_on_level(&self, d: usize, cyclic: bool) -> HamiltonianIter {
  213|      0|        let (nodes, adj) = self.level_graph(d);
  214|      0|        if nodes.is_empty() {
  215|      0|            return HamiltonianIter::empty();
  216|      0|        }
  217|      0|        HamiltonianIter::new(nodes, adj, cyclic)
  218|      0|    }
  219|       |
  220|       |    /// Bridge graph of level `d`: its vertices and an adjacency list indexed
  221|       |    /// directly by FaceId.
  222|     76|    fn level_graph(&self, d: usize) -> (Vec<FaceId>, Vec<Vec<FaceId>>) {
  223|     76|        let nodes: Vec<FaceId> = self.level(d).to_vec();
  224|     76|        let mut adj: Vec<Vec<FaceId>> = vec![vec![]; self.num_faces()];
  225|    541|        for (i, &u) in nodes.iter().enumerate() {
                                     ^76          ^76
  226|  3.72k|            for &v in &nodes[i + 1..] {
                                    ^541
  227|  3.72k|                if self.bridge(u, v).is_some() {
  228|    992|                    adj[u].push(v);
  229|    992|                    adj[v].push(u);
  230|  2.72k|                }
  231|       |            }
  232|       |        }
  233|     76|        (nodes, adj)
  234|     76|    }
  235|       |
  236|       |    /// Split `ham_paths(cyclic)` into independent iterators whose outputs
  237|       |    /// partition the full set of hamiltonian paths — the unit of work for
  238|       |    /// parallel search. Aim for at least `target` seeds (fewer only if the
  239|       |    /// search tree is too small).
  240|       |    ///
  241|       |    /// Each seed owns the DFS subtree below one simple path of a fixed
  242|       |    /// length k (the same start-node scheme and symmetry breaking as the
  243|       |    /// sequential iterator, applied at yield time). Every hamiltonian path
  244|       |    /// has exactly one length-k prefix, so the union over the uniform-depth
  245|       |    /// prefix set is exact and duplicate-free. This parallelises the path
  246|       |    /// *search* itself — with a plain `par_bridge()` over `ham_paths` the
  247|       |    /// single sequential DFS producer is the bottleneck and all cores but
  248|       |    /// one sit idle whenever generating paths dominates.
  249|     76|    pub fn ham_path_seeds(&self, cyclic: bool, target: usize) -> Vec<HamiltonianIter> {
  250|     76|        let (nodes, adj) = self.level_graph(0);
  251|     76|        let n = nodes.len();
  252|     76|        if n == 0 {
  253|      0|            return vec![HamiltonianIter::empty()];
  254|     76|        }
  255|     76|        if n <= 3 || target <= 1 {
                                   ^31
  256|     45|            return vec![HamiltonianIter::new(nodes, adj, cyclic)];
  257|     31|        }
  258|       |
  259|       |        // Uniform-depth prefix expansion. Cycles are anchored at nodes[0]
  260|       |        // (every hamiltonian cycle is a rotation of one through it), paths
  261|       |        // may start anywhere; both exactly as in `push_start_node`.
  262|     31|        let mut prefixes: Vec<Vec<FaceId>> = if cyclic {
  263|      0|            vec![vec![nodes[0]]]
  264|       |        } else {
  265|    496|            nodes.iter().map(|&u| vec![u]).collect()
                          ^31          ^31               ^31
  266|       |        };
  267|     31|        let mut depth = 1;
  268|     33|        while prefixes.len() < target && depth < n - 1 {
                                                       ^2
  269|      2|            let mut next = Vec::with_capacity(prefixes.len() * 4);
  270|     80|            for p in &prefixes {
                                   ^2
  271|     80|                let last = *p.last().expect("prefix non-empty");
  272|    320|                for &v in &adj[last] {
                                        ^80
  273|    320|                    if !p.contains(&v) {
  274|    256|                        let mut q = p.clone();
  275|    256|                        q.push(v);
  276|    256|                        next.push(q);
  277|    256|                    }
                                  ^64
  278|       |                }
  279|       |            }
  280|      2|            if next.is_empty() {
  281|       |                // No simple path of length depth+1 <= n-1: no hamiltonian
  282|       |                // path exists at all.
  283|      0|                return vec![HamiltonianIter::empty()];
  284|      2|            }
  285|      2|            prefixes = next;
  286|      2|            depth += 1;
  287|       |        }
  288|       |
  289|     31|        let nodes = std::sync::Arc::new(nodes);
  290|     31|        let adj = std::sync::Arc::new(adj);
  291|     31|        prefixes
  292|     31|            .into_iter()
  293|    672|            .map(|p| HamiltonianIter::with_prefix(nodes.clone(), adj.clone(), cyclic, p))
                           ^31
  294|     31|            .collect()
  295|     76|    }
  296|       |}
  297|       |
  298|       |// ---------------------------------------------------------------------------
  299|       |// HamiltonianIter: iterative DFS over hamiltonian paths/cycles
  300|       |// ---------------------------------------------------------------------------
  301|       |
  302|       |pub struct HamiltonianIter {
  303|       |    nodes: std::sync::Arc<Vec<FaceId>>, // vertices of the level graph
  304|       |    adj: std::sync::Arc<Vec<Vec<FaceId>>>, // adjacency list, indexed by FaceId
  305|       |    cyclic: bool,
  306|       |
  307|       |    // DFS state
  308|       |    stack: Vec<(FaceId, usize)>, // (current node, next neighbour index to try)
  309|       |    path: Vec<FaceId>,
  310|       |    visited: Vec<bool>,
  311|       |
  312|       |    start_node_index: usize, // which entry of `nodes` we are starting from
  313|       |    prefix_mode: bool,       // seeded: exhaust one subtree, don't advance starts
  314|       |    finished: bool,
  315|       |}
  316|       |
  317|       |impl HamiltonianIter {
  318|     45|    fn new(nodes: Vec<FaceId>, adj: Vec<Vec<FaceId>>, cyclic: bool) -> Self {
  319|     45|        let n = nodes.len();
  320|     45|        let num_ids = adj.len();
  321|     45|        let mut iter = HamiltonianIter {
  322|     45|            nodes: std::sync::Arc::new(nodes),
  323|     45|            adj: std::sync::Arc::new(adj),
  324|     45|            cyclic,
  325|     45|            stack: Vec::with_capacity(n),
  326|     45|            path: Vec::with_capacity(n),
  327|     45|            visited: vec![false; num_ids],
  328|     45|            start_node_index: 0,
  329|     45|            prefix_mode: false,
  330|     45|            finished: false,
  331|     45|        };
  332|     45|        iter.push_start_node();
  333|     45|        iter
  334|     45|    }
  335|       |
  336|       |    /// Seeded iterator: exactly the hamiltonian paths whose first
  337|       |    /// `prefix.len()` vertices equal `prefix` (which must be a simple path in
  338|       |    /// the level graph). Frames above the deepest one get exhausted
  339|       |    /// neighbour cursors, so backtracking never explores the prefix's
  340|       |    /// siblings — those belong to other seeds.
  341|    672|    fn with_prefix(
  342|    672|        nodes: std::sync::Arc<Vec<FaceId>>,
  343|    672|        adj: std::sync::Arc<Vec<Vec<FaceId>>>,
  344|    672|        cyclic: bool,
  345|    672|        prefix: Vec<FaceId>,
  346|    672|    ) -> Self {
  347|    672|        let n = nodes.len();
  348|    672|        let num_ids = adj.len();
  349|    672|        let mut iter = HamiltonianIter {
  350|    672|            nodes,
  351|    672|            adj,
  352|    672|            cyclic,
  353|    672|            stack: Vec::with_capacity(n),
  354|    672|            path: Vec::with_capacity(n),
  355|    672|            visited: vec![false; num_ids],
  356|    672|            start_node_index: 0,
  357|    672|            prefix_mode: true,
  358|    672|            finished: false,
  359|    672|        };
  360|    672|        let deepest = prefix.len() - 1;
  361|  1.05k|        for (i, &u) in prefix.iter().enumerate() {
                                     ^672          ^672
  362|  1.05k|            iter.visited[u] = true;
  363|  1.05k|            iter.path.push(u);
  364|  1.05k|            let cursor = if i == deepest { 0 } else { iter.adj[u].len() };
                                                         ^672       ^384        ^384
  365|  1.05k|            iter.stack.push((u, cursor));
  366|       |        }
  367|    672|        iter
  368|    672|    }
  369|       |
  370|      0|    fn empty() -> Self {
  371|      0|        HamiltonianIter {
  372|      0|            nodes: std::sync::Arc::new(vec![]),
  373|      0|            adj: std::sync::Arc::new(vec![]),
  374|      0|            cyclic: false,
  375|      0|            stack: vec![],
  376|      0|            path: vec![],
  377|      0|            visited: vec![],
  378|      0|            start_node_index: 0,
  379|      0|            prefix_mode: false,
  380|      0|            finished: true,
  381|      0|        }
  382|      0|    }
  383|       |
  384|       |    /// Reset DFS state and start from the next start node.
  385|     45|    fn push_start_node(&mut self) {
  386|     45|        if self.start_node_index >= self.nodes.len() {
  387|      0|            self.finished = true;
  388|      0|            return;
  389|     45|        }
  390|       |        // For cycles only the first start node is needed: every hamiltonian
  391|       |        // cycle is a rotation of one through nodes[0].
  392|     45|        if self.cyclic && self.start_node_index > 0 {
                                        ^43
  393|      0|            self.finished = true;
  394|      0|            return;
  395|     45|        }
  396|       |
  397|     45|        let start = self.nodes[self.start_node_index];
  398|     45|        self.path.clear();
  399|     45|        self.stack.clear();
  400|     45|        self.visited.fill(false);
  401|       |
  402|     45|        self.visited[start] = true;
  403|     45|        self.path.push(start);
  404|     45|        self.stack.push((start, 0));
  405|     45|    }
  406|       |}
  407|       |
  408|       |impl Iterator for HamiltonianIter {
  409|       |    type Item = Vec<FaceId>;
  410|       |
  411|    128|    fn next(&mut self) -> Option<Self::Item> {
  412|    128|        if self.finished {
  413|     45|            return None;
  414|     83|        }
  415|       |
  416|       |        // trivial single-vertex level
  417|     83|        if self.nodes.len() == 1 {
  418|     45|            self.finished = true;
  419|     45|            return if self.path.len() == 1 {
  420|     45|                Some(std::mem::take(&mut self.path))
  421|       |            } else {
  422|      0|                None
  423|       |            };
  424|     38|        }
  425|       |
  426|       |        loop {
  427|       |            // exhausted current start node -> advance to next one
  428|       |            // (a seeded iterator owns exactly one subtree: it is done)
  429|  1.42k|            if self.stack.is_empty() {
  430|      0|                if self.prefix_mode {
  431|      0|                    self.finished = true;
  432|      0|                    return None;
  433|      0|                }
  434|      0|                self.start_node_index += 1;
  435|      0|                self.push_start_node();
  436|      0|                if self.finished {
  437|      0|                    return None;
  438|      0|                }
  439|      0|                continue;
  440|  1.42k|            }
  441|       |
  442|  1.42k|            let (u, neighbor_idx) = *self.stack.last().unwrap();
  443|       |
  444|       |            // all neighbours of u tried -> backtrack
  445|  1.42k|            if neighbor_idx >= self.adj[u].len() {
  446|      0|                self.stack.pop();
  447|      0|                self.path.pop();
  448|      0|                self.visited[u] = false;
  449|      0|                continue;
  450|  1.42k|            }
  451|       |
  452|       |            // advance neighbour cursor for next visit
  453|  1.42k|            self.stack.last_mut().unwrap().1 += 1;
  454|       |
  455|  1.42k|            let v = self.adj[u][neighbor_idx];
  456|  1.42k|            if self.visited[v] {
  457|    868|                continue;
  458|    554|            }
  459|       |
  460|    554|            self.visited[v] = true;
  461|    554|            self.path.push(v);
  462|    554|            self.stack.push((v, 0));
  463|       |
  464|    554|            if self.path.len() == self.nodes.len() {
  465|     38|                let result = if self.cyclic {
  466|       |                    // must close up to the start node
  467|      0|                    self.adj[v].contains(&self.path[0]).then(|| self.path.clone())
  468|       |                } else {
  469|       |                    // symmetry breaking for paths: start <= end
  470|     38|                    (self.path[0] <= *self.path.last().unwrap()).then(|| self.path.clone())
  471|       |                };
  472|       |
  473|       |                // backtrack immediately so the search can continue
  474|     38|                self.stack.pop();
  475|     38|                self.path.pop();
  476|     38|                self.visited[v] = false;
  477|       |
  478|     38|                if result.is_some() {
  479|     38|                    return result;
  480|      0|                }
  481|    516|            }
  482|       |        }
  483|    128|    }
  484|       |}

/home/robert/Code/Rhombic Strips/rhombic_strips/src/rhombic.rs:
    1|       |//! Rhombic strips in graded posets.
    2|       |//!
    3|       |//! A strip is a sequence of layers, one per dimension level of the lattice,
    4|       |//! where layer `d+1` is obtained from layer `d` by inserting the bridges
    5|       |//! between consecutive faces and distributing the remaining faces of level
    6|       |//! `d+1` into the gaps.
    7|       |//!
    8|       |//! Entry points, all lazy where possible:
    9|       |//! * [`strips`] / [`strips_parallel`] — all strips of a lattice
   10|       |//! * [`count_strips`] — number of strips without storing them
   11|       |//! * [`strip_exists`] — existence check with early exit
   12|       |//! * [`extensions`] — all completions of a partial strip
   13|       |//! * [`next_layers`] — all valid successor layers of a single layer
   14|       |
   15|       |use crate::lattice::{FaceId, Lattice};
   16|       |// rayon needs OS threads, which wasm32-unknown-unknown lacks. The parallel
   17|       |// entry points below are native-only; the browser uses the sequential
   18|       |// `strips` iterator (rayon-free) driven by web::StripEnumerator.
   19|       |#[cfg(not(target_arch = "wasm32"))]
   20|       |use rayon::prelude::*;
   21|       |
   22|       |/// One level of a strip: a sequence of face ids of equal dimension.
   23|       |pub type Layer = Vec<FaceId>;
   24|       |/// A strip: one layer per dimension, from dim 0 up.
   25|       |pub type Strip = Vec<Layer>;
   26|       |
   27|       |// ---------------------------------------------------------------------------
   28|       |// Layer predicates and assembly
   29|       |// ---------------------------------------------------------------------------
   30|       |
   31|       |/// A layer is ok if, after collapsing runs of equal faces into groups, no
   32|       |/// face appears in two different groups. In the cyclic case the sequence is
   33|       |/// read cyclically, so a wrap-around run counts as one group.
   34|  12.0M|fn layer_ok(layer: &[FaceId], cyclic: bool) -> bool {
   35|  12.0M|    if layer.is_empty() {
   36|  17.8k|        return true;
   37|  12.0M|    }
   38|       |
   39|       |    // Only run starts can repeat a face in a separate group. Inspect them
   40|       |    // directly instead of allocating a vector of collapsed groups.
   41|   110M|    for i in 1..layer.len() {
                           ^12.0M
   42|   110M|        let face = layer[i];
   43|   110M|        if face == layer[i - 1] {
   44|  21.0M|            continue;
   45|  89.7M|        }
   46|  89.7M|        if cyclic && face == layer[0] {
                                   ^30.6M
   47|       |            // A second run of the first face is allowed exactly when it
   48|       |            // reaches the end and joins the initial run around the cycle.
   49|  1.99M|            return layer[i..].iter().all(|&tail| tail == face);
                                 ^1.12M            ^1.12M
   50|  88.6M|        }
   51|  88.6M|        if layer[..i].contains(&face) {
   52|  6.53M|            return false;
   53|  82.1M|        }
   54|       |    }
   55|  4.41M|    true
   56|  12.0M|}
   57|       |
   58|       |/// Interleave gap contents and bridges: g_0 b_0 g_1 b_1 ... (plus a trailing
   59|       |/// gap in the non-cyclic case, where there is one more gap than bridges).
   60|  9.17M|fn combine_to_layer(bridges: &[FaceId], gaps: &[Vec<FaceId>]) -> Layer {
   61|  9.17M|    let total_len = bridges.len() + gaps.iter().map(Vec::len).sum::<usize>();
   62|  9.17M|    let mut layer = Vec::with_capacity(total_len);
   63|       |
   64|  99.7M|    for (i, &b) in bridges.iter().enumerate() {
                                 ^9.17M  ^9.17M ^9.17M
   65|  99.7M|        layer.extend_from_slice(&gaps[i]);
   66|  99.7M|        layer.push(b);
   67|  99.7M|    }
   68|  9.17M|    if gaps.len() > bridges.len() {
   69|  4.28M|        layer.extend_from_slice(&gaps[gaps.len() - 1]);
   70|  4.89M|    }
   71|  9.17M|    layer
   72|  9.17M|}
   73|       |
   74|       |/// Collapse consecutive duplicates; additionally drop later occurrences of
   75|       |/// the first element (cyclic wrap-around duplicates).
   76|  3.44M|fn duplicates_removed(mut v: Layer) -> Layer {
   77|  3.44M|    if v.is_empty() {
   78|      0|        return vec![];
   79|  3.44M|    }
   80|  3.44M|    let first = v[0];
   81|  3.44M|    let mut write = 1;
   82|  3.44M|    let mut previous = first;
   83|  46.5M|    for read in 1..v.len() {
                              ^3.44M
   84|  46.5M|        let face = v[read];
   85|  46.5M|        if previous != face && face != first {
                                             ^39.3M
   86|  39.0M|            v[write] = face;
   87|  39.0M|            write += 1;
   88|  39.0M|        }
                      ^7.45M
   89|  46.5M|        previous = face;
   90|       |    }
   91|  3.44M|    v.truncate(write);
   92|  3.44M|    v
   93|  3.44M|}
   94|       |
   95|       |// ---------------------------------------------------------------------------
   96|       |// Gap assignments: distribute faces into gaps, in all orders
   97|       |// ---------------------------------------------------------------------------
   98|       |
   99|       |/// Lazily enumerate all ways to distribute `faces_to_place` into the given
  100|       |/// gaps (each face only into gaps that allow it), including all orderings
  101|       |/// within a gap. Explicit DFS stack instead of a cartesian-product iterator,
  102|       |/// so only O(depth) state is kept.
  103|       |///
  104|       |/// Invariants:
  105|       |/// * `stack[d] = (gap, slot)` is the placement of `faces_to_place[d]`.
  106|       |/// * `buckets` always reflects exactly the placements on the stack.
  107|       |/// * `search_cursor` is the next (gap, slot) to try at the current depth.
  108|       |pub struct GapAssignmentIterator {
  109|       |    faces_to_place: Vec<FaceId>,
  110|       |    /// For each face (by position in `faces_to_place`): the gap indices that
  111|       |    /// allow it. Precomputed inversion of the `gaps_allowed` input.
  112|       |    allowed_gaps_per_face: Vec<Vec<usize>>,
  113|       |
  114|       |    stack: Vec<(usize, usize)>,
  115|       |    buckets: Vec<Vec<FaceId>>,
  116|       |    search_cursor: (usize, usize),
  117|       |
  118|       |    is_done: bool,
  119|       |    has_yielded_initial: bool, // for the empty faces_to_place case
  120|       |}
  121|       |
  122|       |impl GapAssignmentIterator {
  123|  1.38M|    pub fn new(gaps_allowed: Vec<Vec<FaceId>>, faces_to_place: Vec<FaceId>) -> Self {
  124|  1.38M|        let n_gaps = gaps_allowed.len();
  125|  1.38M|        let allowed_gaps_per_face = faces_to_place
  126|  1.38M|            .iter()
  127|  1.38M|            .map(|&face| {
                                       ^725k
  128|   725k|                (0..n_gaps)
  129|  6.79M|                    .filter(|&i| gaps_allowed[i].contains(&face))
                                   ^725k
  130|   725k|                    .collect()
  131|   725k|            })
  132|  1.38M|            .collect();
  133|       |
  134|  1.38M|        Self {
  135|  1.38M|            faces_to_place,
  136|  1.38M|            allowed_gaps_per_face,
  137|  1.38M|            stack: Vec::with_capacity(n_gaps),
  138|  1.38M|            buckets: vec![vec![]; n_gaps],
  139|  1.38M|            search_cursor: (0, 0),
  140|  1.38M|            is_done: false,
  141|  1.38M|            has_yielded_initial: false,
  142|  1.38M|        }
  143|  1.38M|    }
  144|       |}
  145|       |
  146|       |impl GapAssignmentIterator {
  147|       |    /// Leave a complete assignment in `buckets` so internal consumers can
  148|       |    /// read it without copying every bucket. Yield order is unchanged.
  149|  10.5M|    fn advance(&mut self) -> bool {
  150|       |        // no faces: exactly one (empty) assignment
  151|  10.5M|        if self.faces_to_place.is_empty() {
  152|  2.03M|            if !self.has_yielded_initial {
  153|  1.01M|                self.has_yielded_initial = true;
  154|  1.01M|                return true;
  155|  1.01M|            }
  156|  1.01M|            return false;
  157|  8.53M|        }
  158|  8.53M|        if self.is_done {
  159|      0|            return false;
  160|  8.53M|        }
  161|       |
  162|       |        loop {
  163|  23.2M|            let depth = self.stack.len();
  164|       |
  165|       |            // 1. all faces placed: the consumer reads them before backtracking
  166|  23.2M|            if depth == self.faces_to_place.len() {
  167|  8.16M|                return true;
  168|  15.1M|            }
  169|       |
  170|       |            // 2. find the next valid move for the current face
  171|  15.1M|            let face = self.faces_to_place[depth];
  172|  15.1M|            let allowed_gaps = &self.allowed_gaps_per_face[depth];
  173|  15.1M|            let mut found_move = false;
  174|       |
  175|  15.1M|            let start = allowed_gaps
  176|  15.1M|                .iter()
  177|  25.6M|                .position(|&g| g >= self.search_cursor.0)
                               ^15.1M
  178|  15.1M|                .unwrap_or(allowed_gaps.len());
  179|       |
  180|  21.3M|            for &gap_idx in &allowed_gaps[start..] {
                                          ^15.1M
  181|  21.3M|                let bucket_len = self.buckets[gap_idx].len();
  182|       |                // resume at the cursor slot in the cursor gap, else at slot 0
  183|  21.3M|                let start_slot = if gap_idx == self.search_cursor.0 {
  184|  12.4M|                    self.search_cursor.1
  185|       |                } else {
  186|  8.82M|                    0
  187|       |                };
  188|       |
  189|       |                // insertion slots run from 0 to len inclusive
  190|  21.3M|                if start_slot <= bucket_len {
  191|  11.4M|                    self.buckets[gap_idx].insert(start_slot, face);
  192|  11.4M|                    self.stack.push((gap_idx, start_slot));
  193|  11.4M|                    self.search_cursor = (0, 0); // fresh cursor for next depth
  194|  11.4M|                    found_move = true;
  195|  11.4M|                    break;
  196|  9.86M|                }
  197|       |            }
  198|       |
  199|  15.1M|            if found_move {
  200|  11.4M|                continue;
  201|  3.65M|            }
  202|       |
  203|       |            // 3. no move at this depth: backtrack
  204|  3.65M|            if self.stack.is_empty() {
  205|   369k|                self.is_done = true;
  206|   369k|                return false;
  207|  3.28M|            }
  208|  3.28M|            let (prev_gap, prev_slot) = self.stack.pop().unwrap();
  209|  3.28M|            self.buckets[prev_gap].remove(prev_slot);
  210|  3.28M|            self.search_cursor = (prev_gap, prev_slot + 1);
  211|       |        }
  212|  10.5M|    }
  213|       |
  214|  9.17M|    fn backtrack_after_yield(&mut self) {
  215|  9.17M|        if let Some((gap, slot)) = self.stack.pop() {
                                   ^8.16M^8.16M
  216|  8.16M|            self.buckets[gap].remove(slot);
  217|  8.16M|            self.search_cursor = (gap, slot + 1);
  218|  8.16M|        }
                      ^1.01M
  219|  9.17M|    }
  220|       |
  221|  10.5M|    fn next_layer(&mut self, bridges: &[FaceId]) -> Option<Layer> {
  222|  10.5M|        if !self.advance() {
  223|  1.38M|            return None;
  224|  9.17M|        }
  225|  9.17M|        let layer = combine_to_layer(bridges, &self.buckets);
  226|  9.17M|        self.backtrack_after_yield();
  227|  9.17M|        Some(layer)
  228|  10.5M|    }
  229|       |}
  230|       |
  231|       |impl Iterator for GapAssignmentIterator {
  232|       |    type Item = Vec<Vec<FaceId>>;
  233|       |
  234|      0|    fn next(&mut self) -> Option<Self::Item> {
  235|      0|        if !self.advance() {
  236|      0|            return None;
  237|      0|        }
  238|      0|        let assignment = self.buckets.clone();
  239|      0|        self.backtrack_after_yield();
  240|      0|        Some(assignment)
  241|      0|    }
  242|       |}
  243|       |
  244|       |// ---------------------------------------------------------------------------
  245|       |// Layer successors
  246|       |// ---------------------------------------------------------------------------
  247|       |
  248|       |/// Lazily enumerate all valid layers of dimension `d+1` following the given
  249|       |/// layer of dimension `d`. The returned iterator owns all its data.
  250|  2.91M|pub fn next_layers(
  251|  2.91M|    last_layer: &[FaceId],
  252|  2.91M|    l: &Lattice,
  253|  2.91M|    cyclic: bool,
  254|  2.91M|) -> impl Iterator<Item = Layer> + Send {
  255|  2.91M|    debug_assert!(!last_layer.is_empty(), "next_layers: empty layer");
                                ^0
  256|       |
  257|  2.91M|    let dim = l.face(last_layer[0]).dim();
  258|  2.91M|    let n = last_layer.len();
  259|  2.91M|    let num_bridges = match (cyclic, n) {
  260|  17.8k|        (true, 1) => 0,      // single face: nothing to bridge
  261|  17.8k|        (true, 2) => 1,      // the one bridge already closes the cycle
  262|  1.00M|        (true, _) => n,      // cyclic: as many bridges as faces
  263|  1.87M|        (false, _) => n - 1, // linear: one less
  264|       |    };
  265|       |
  266|       |    // bridges between consecutive layer faces; all must exist
  267|  2.91M|    let bridges: Option<Vec<FaceId>> = (0..num_bridges)
  268|  40.0M|        .map(|x| l.bridge(last_layer[x], last_layer[(x + 1) % n]))
                       ^2.91M
  269|  2.91M|        .collect();
  270|       |
  271|  2.91M|    let bridges = match bridges {
                      ^1.38M
  272|  2.91M|        Some(b) if layer_ok(&b, cyclic) => b,
                           ^1.38M                   ^1.38M^1.38M
  273|  1.52M|        _ => return itertools::Either::Left(std::iter::empty()),
  274|       |    };
  275|       |
  276|       |    // membership mask for the bridges (avoids repeated linear scans)
  277|  1.38M|    let mut is_bridge = vec![false; l.num_faces()];
  278|  9.93M|    for &b in &bridges {
                            ^1.38M
  279|  9.93M|        is_bridge[b] = true;
  280|  9.93M|    }
  281|       |
  282|       |    // faces of level d+1 that are not bridges must be placed into gaps
  283|  1.38M|    let faces_left: Vec<FaceId> = l
  284|  1.38M|        .level(dim + 1)
  285|  1.38M|        .iter()
  286|  1.38M|        .copied()
  287|  5.90M|        .filter(|&x| !is_bridge[x])
                       ^1.38M
  288|  1.38M|        .collect();
  289|       |
  290|       |    // gap i may contain any non-bridge face covering last_layer[i]
  291|  1.38M|    let gaps: Vec<Vec<FaceId>> = last_layer
  292|  1.38M|        .iter()
  293|  10.6M|        .map(|&f| {
                       ^1.38M
  294|  10.6M|            l.face(f)
  295|  10.6M|                .upset()
  296|  10.6M|                .iter()
  297|  10.6M|                .copied()
  298|  21.6M|                .filter(|&x| !is_bridge[x])
                               ^10.6M
  299|  10.6M|                .collect()
  300|  10.6M|        })
  301|  1.38M|        .collect();
  302|       |
  303|  1.38M|    let mut assignments = GapAssignmentIterator::new(gaps, faces_left);
  304|  10.5M|    let iter = std::iter::from_fn(move || assignments.next_layer(&bridges))
                      ^1.38M ^1.38M
  305|  9.17M|        .filter(move |layer| layer_ok(layer, cyclic))
                       ^1.38M
  306|  1.38M|        .map(duplicates_removed);
  307|       |
  308|  1.38M|    itertools::Either::Right(iter)
  309|  2.91M|}
  310|       |
  311|       |// ---------------------------------------------------------------------------
  312|       |// Strips
  313|       |// ---------------------------------------------------------------------------
  314|       |
  315|       |/// Lazily enumerate all completions of a partial strip up to dimension
  316|       |/// `max_dim`. The strip must be non-empty; its last layer is extended.
  317|  2.66M|pub fn extensions<'a>(
  318|  2.66M|    strip: Strip,
  319|  2.66M|    l: &'a Lattice,
  320|  2.66M|    max_dim: usize,
  321|  2.66M|    cyclic: bool,
  322|  2.66M|) -> Box<dyn Iterator<Item = Strip> + Send + 'a> {
  323|  2.66M|    if strip.len() == max_dim + 1 {
  324|   531k|        return Box::new(std::iter::once(strip));
  325|  2.13M|    }
  326|  2.13M|    let last = strip.last().expect("extensions: empty strip");
  327|  2.66M|    Box::new(next_layers(last, l, cyclic).flat_map(move |layer| {
                  ^2.13M   ^2.13M      ^2.13M^2.13M^2.13M  ^2.13M
  328|  2.66M|        let mut extended = strip.clone();
  329|  2.66M|        extended.push(layer);
  330|  2.66M|        extensions(extended, l, max_dim, cyclic)
  331|  2.66M|    }))
  332|  2.66M|}
  333|       |
  334|       |/// Lazily enumerate all rhombic strips of the lattice, from dimension 0 up to
  335|       |/// `l.dim()`. Sequential; supports early exit (`.next()`, `.take(k)`, ...).
  336|      0|pub fn strips(l: &Lattice, cyclic: bool) -> impl Iterator<Item = Strip> + '_ {
  337|      0|    let max_dim = l.dim();
  338|      0|    l.ham_paths(cyclic)
  339|      0|        .flat_map(move |path| extensions(vec![path], l, max_dim, cyclic))
  ------------------
  | Unexecuted instantiation: rhombic_strips::rhombic::strips::{closure#0}
  ------------------
  | Unexecuted instantiation: rhombic_strips::rhombic::strips::{closure#0}
  ------------------
  340|      0|}
  341|       |
  342|       |/// How many independent search branches to split into: enough that rayon can
  343|       |/// balance uneven subtrees across `threads` workers.
  344|       |#[cfg(not(target_arch = "wasm32"))]
  345|     76|fn seed_target() -> usize {
  346|     76|    rayon::current_num_threads() * 16
  347|     76|}
  348|       |
  349|       |/// All rhombic strips of the lattice, computed in parallel.
  350|       |///
  351|       |/// Parallelises over seeds of the hamiltonian-path DFS itself
  352|       |/// (`Lattice::ham_path_seeds`): each worker owns an independent subtree of
  353|       |/// the path search plus all its strip extensions. A `par_bridge()` over the
  354|       |/// sequential `ham_paths` iterator would leave every core but one idle
  355|       |/// whenever *finding* the paths dominates — which is the typical hard case.
  356|       |#[cfg(not(target_arch = "wasm32"))]
  357|      0|pub fn strips_parallel(l: &Lattice, cyclic: bool) -> Vec<Strip> {
  358|      0|    let max_dim = l.dim();
  359|      0|    l.ham_path_seeds(cyclic, seed_target())
  360|      0|        .into_par_iter()
  361|      0|        .flat_map_iter(|paths| {
  362|      0|            paths.flat_map(move |path| {
  363|      0|                if max_dim == 0 {
  364|      0|                    itertools::Either::Left(std::iter::once(vec![path]))
  365|       |                } else {
  366|      0|                    itertools::Either::Right(extensions(vec![path], l, max_dim, cyclic))
  367|       |                }
  368|      0|            })
  369|      0|        })
  370|      0|        .collect()
  371|      0|}
  372|       |
  373|       |/// Count all rhombic strips without storing them.
  374|       |///
  375|       |/// Native-only (parallel over DFS seeds, see [`strips_parallel`]). In the
  376|       |/// browser, `web::StripEnumerator` counts by draining the sequential
  377|       |/// [`strips`] iterator, so it needs no rayon.
  378|       |#[cfg(not(target_arch = "wasm32"))]
  379|     45|pub fn count_strips(l: &Lattice, cyclic: bool) -> usize {
  380|     45|    let max_dim = l.dim();
  381|     45|    l.ham_path_seeds(cyclic, seed_target())
  382|     45|        .into_par_iter()
  383|     45|        .map(|paths| {
  384|     45|            paths
  385|     45|                .map(|path| {
  386|     45|                    if max_dim == 0 {
  387|      0|                        1
  388|       |                    } else {
  389|     45|                        extensions(vec![path], l, max_dim, cyclic).count()
  390|       |                    }
  391|     45|                })
  392|     45|                .sum::<usize>()
  393|     45|        })
  394|     45|        .sum()
  395|     45|}
  396|       |
  397|       |/// Does the given layer of dimension `current_dim` extend to a full strip up
  398|       |/// to `max_dim`? Sequential with early exit.
  399|   777k|pub fn layer_extends(
  400|   777k|    layer: &[FaceId],
  401|   777k|    current_dim: usize,
  402|   777k|    l: &Lattice,
  403|   777k|    max_dim: usize,
  404|   777k|    cyclic: bool,
  405|   777k|) -> bool {
  406|   777k|    if current_dim == max_dim {
  407|     38|        return true;
  408|   777k|    }
  409|   777k|    next_layers(layer, l, cyclic)
  410|   777k|        .any(|next| layer_extends(&next, current_dim + 1, l, max_dim, cyclic))
  411|   777k|}
  412|       |
  413|       |/// Does the lattice admit a rhombic strip at all? Parallel over seeds of the
  414|       |/// hamiltonian-path DFS, with a shared flag so all workers stop as soon as
  415|       |/// any of them finds a strip.
  416|       |///
  417|       |/// Native-only (parallel). In the browser, `web::StripEnumerator` in "exists"
  418|       |/// mode pulls a single item from the sequential [`strips`] iterator instead.
  419|       |#[cfg(not(target_arch = "wasm32"))]
  420|     31|pub fn strip_exists(l: &Lattice, cyclic: bool) -> bool {
  421|       |    use std::sync::atomic::{AtomicBool, Ordering};
  422|     31|    let max_dim = l.dim();
  423|     31|    let found = AtomicBool::new(false);
  424|     31|    l.ham_path_seeds(cyclic, seed_target())
  425|     31|        .into_par_iter()
  426|     38|        .any(|paths| {
                       ^31
  427|     38|            for path in paths {
  428|     38|                if found.load(Ordering::Relaxed) {
  429|      0|                    return false; // someone else already succeeded
  430|     38|                }
  431|     38|                if layer_extends(&path, 0, l, max_dim, cyclic) {
  432|     38|                    found.store(true, Ordering::Relaxed);
  433|     38|                    return true;
  434|      0|                }
  435|       |            }
  436|      0|            false
  437|     38|        })
  438|     31|}

/home/robert/Code/Rhombic Strips/rhombic_strips/src/scripts.rs:
    1|       |//! Batch "scripts" behind the browser's *Scripts* panel.
    2|       |//!
    3|       |//! Unlike everything else in the crate, these do not operate on the single
    4|       |//! drawn diagram but on *families* of objects:
    5|       |//!
    6|       |//! * [`GraphSurvey`] — every connected graph on up to `n` vertices (one per
    7|       |//!   isomorphism class), each with Hamilton path/cycle status and rhombic /
    8|       |//!   cyclic strip existence for its tube poset. This probes the conjecture
    9|       |//!   "Hamilton path ⇒ the tube poset admits a rhombic strip" (the cyclic
   10|       |//!   analogue is known to fail).
   11|       |//! * [`BoundaryEnumerator`] — every (linear) rhombic strip of one poset,
   12|       |//!   reduced to its pair of boundary chains, read bottom-to-top as
   13|       |//!   permutations and tallied.
   14|       |//!
   15|       |//! Architecture mirrors [`crate::web`]: the pure logic lives in [`api`]
   16|       |//! (plain Rust, unit-tested on the host), and the `#[wasm_bindgen]` steppers
   17|       |//! below expose it to `www/worker.js` with the same `step(budget_ms)`
   18|       |//! contract as `web::StripEnumerator`, so long runs stay sliceable,
   19|       |//! streamable and cancellable.
   20|       |
   21|       |use std::collections::HashMap;
   22|       |
   23|       |use serde::Serialize;
   24|       |use wasm_bindgen::prelude::*;
   25|       |
   26|       |use crate::lattice::Lattice;
   27|       |use crate::rhombic::{self, Strip};
   28|       |use crate::web::{api as webapi, now_ms};
   29|       |
   30|       |pub mod api {
   31|       |    //! Pure, host-testable implementations.
   32|       |
   33|       |    use std::collections::HashSet;
   34|       |
   35|       |    use serde::Serialize;
   36|       |
   37|       |    use crate::lattice::{Face, FaceId, Lattice};
   38|       |    use crate::rhombic;
   39|       |    use crate::web::now_ms;
   40|       |
   41|       |    /// Largest vertex count the survey accepts. Edge bit `i * n + j`
   42|       |    /// (for `i < j`) then tops out at `5 * 7 + 6 = 41 < 64`, and the
   43|       |    /// canonical-form search over all `n! = 5040` relabelings stays cheap.
   44|       |    pub const MAX_SURVEY_N: usize = 7;
   45|       |
   46|       |    // -----------------------------------------------------------------------
   47|       |    // Small graphs as edge bitmasks
   48|       |    // -----------------------------------------------------------------------
   49|       |
   50|      0|    fn edge_bit(n: usize, i: usize, j: usize) -> u64 {
   51|      0|        debug_assert!(i < j && j < n);
   52|      0|        1u64 << (i * n + j)
   53|      0|    }
   54|       |
   55|       |    /// Per-vertex neighbour masks (vertex subsets) of an edge mask.
   56|      0|    pub fn adjacency(n: usize, mask: u64) -> Vec<u64> {
   57|      0|        let mut adj = vec![0u64; n];
   58|      0|        for i in 0..n {
   59|      0|            for j in (i + 1)..n {
   60|      0|                if mask & edge_bit(n, i, j) != 0 {
   61|      0|                    adj[i] |= 1 << j;
   62|      0|                    adj[j] |= 1 << i;
   63|      0|                }
   64|       |            }
   65|       |        }
   66|      0|        adj
   67|      0|    }
   68|       |
   69|       |    /// Is the nonempty vertex subset `sub` connected under `adj`?
   70|      0|    pub fn subset_connected(sub: u64, adj: &[u64]) -> bool {
   71|      0|        if sub == 0 {
   72|      0|            return false;
   73|      0|        }
   74|      0|        let mut seen = 1u64 << sub.trailing_zeros();
   75|       |        loop {
   76|      0|            let mut grow = seen;
   77|      0|            let mut m = seen;
   78|      0|            while m != 0 {
   79|      0|                let v = m.trailing_zeros() as usize;
   80|      0|                m &= m - 1;
   81|      0|                grow |= adj[v] & sub;
   82|      0|            }
   83|      0|            if grow == seen {
   84|      0|                break;
   85|      0|            }
   86|      0|            seen = grow;
   87|       |        }
   88|      0|        seen == sub
   89|      0|    }
   90|       |
   91|      0|    pub fn graph_connected(n: usize, adj: &[u64]) -> bool {
   92|      0|        subset_connected((1u64 << n) - 1, adj)
   93|      0|    }
   94|       |
   95|       |    /// Does the graph have a Hamilton path? Plain backtracking; n ≤ 7.
   96|      0|    pub fn ham_path(n: usize, adj: &[u64]) -> bool {
   97|      0|        fn dfs(v: usize, visited: u64, n: usize, adj: &[u64]) -> bool {
   98|      0|            if visited.count_ones() as usize == n {
   99|      0|                return true;
  100|      0|            }
  101|      0|            let mut cand = adj[v] & !visited;
  102|      0|            while cand != 0 {
  103|      0|                let u = cand.trailing_zeros() as usize;
  104|      0|                cand &= cand - 1;
  105|      0|                if dfs(u, visited | (1 << u), n, adj) {
  106|      0|                    return true;
  107|      0|                }
  108|       |            }
  109|      0|            false
  110|      0|        }
  111|      0|        n == 1 || (0..n).any(|s| dfs(s, 1u64 << s, n, adj))
  112|      0|    }
  113|       |
  114|       |    /// Does the graph have a Hamilton cycle? (`false` for n < 3.)
  115|      0|    pub fn ham_cycle(n: usize, adj: &[u64]) -> bool {
  116|      0|        if n < 3 {
  117|      0|            return false;
  118|      0|        }
  119|      0|        fn dfs(v: usize, visited: u64, n: usize, adj: &[u64]) -> bool {
  120|      0|            if visited.count_ones() as usize == n {
  121|      0|                return adj[v] & 1 != 0; // close up to vertex 0
  122|      0|            }
  123|      0|            let mut cand = adj[v] & !visited;
  124|      0|            while cand != 0 {
  125|      0|                let u = cand.trailing_zeros() as usize;
  126|      0|                cand &= cand - 1;
  127|      0|                if dfs(u, visited | (1 << u), n, adj) {
  128|      0|                    return true;
  129|      0|                }
  130|       |            }
  131|      0|            false
  132|      0|        }
  133|       |        // every Hamilton cycle passes through vertex 0
  134|      0|        dfs(0, 1, n, adj)
  135|      0|    }
  136|       |
  137|      0|    fn permutations(n: usize) -> Vec<Vec<u8>> {
  138|      0|        let mut out = vec![vec![]];
  139|      0|        for k in 0..n as u8 {
  140|      0|            out = out
  141|      0|                .into_iter()
  142|      0|                .flat_map(|p| {
  143|      0|                    (0..=p.len()).map(move |i| {
  144|      0|                        let mut q = p.clone();
  145|      0|                        q.insert(i, k);
  146|      0|                        q
  147|      0|                    })
  148|      0|                })
  149|      0|                .collect();
  150|       |        }
  151|      0|        out
  152|      0|    }
  153|       |
  154|      0|    fn relabel(mask: u64, n: usize, p: &[u8]) -> u64 {
  155|      0|        let mut out = 0;
  156|      0|        for i in 0..n {
  157|      0|            for j in (i + 1)..n {
  158|      0|                if mask & edge_bit(n, i, j) != 0 {
  159|      0|                    let (a, b) = (p[i] as usize, p[j] as usize);
  160|      0|                    out |= if a < b { edge_bit(n, a, b) } else { edge_bit(n, b, a) };
  161|      0|                }
  162|       |            }
  163|       |        }
  164|      0|        out
  165|      0|    }
  166|       |
  167|       |    /// Canonical form: minimum edge mask over all vertex relabelings.
  168|      0|    pub fn canonical(mask: u64, n: usize, perms: &[Vec<u8>]) -> u64 {
  169|      0|        perms.iter().map(|p| relabel(mask, n, p)).min().unwrap_or(0)
  170|      0|    }
  171|       |
  172|       |    /// Re-index an edge mask from `from_n`-vertex to `to_n`-vertex layout.
  173|      0|    fn embed(mask: u64, from_n: usize, to_n: usize) -> u64 {
  174|      0|        let mut out = 0;
  175|      0|        for i in 0..from_n {
  176|      0|            for j in (i + 1)..from_n {
  177|      0|                if mask & edge_bit(from_n, i, j) != 0 {
  178|      0|                    out |= edge_bit(to_n, i, j);
  179|      0|                }
  180|       |            }
  181|       |        }
  182|      0|        out
  183|      0|    }
  184|       |
  185|      0|    pub fn edges_of(mask: u64, n: usize) -> Vec<(u8, u8)> {
  186|      0|        let mut out = vec![];
  187|      0|        for i in 0..n {
  188|      0|            for j in (i + 1)..n {
  189|      0|                if mask & edge_bit(n, i, j) != 0 {
  190|      0|                    out.push((i as u8, j as u8));
  191|      0|                }
  192|       |            }
  193|       |        }
  194|      0|        out
  195|      0|    }
  196|       |
  197|       |    // -----------------------------------------------------------------------
  198|       |    // Tube posets straight from masks
  199|       |    // -----------------------------------------------------------------------
  200|       |
  201|       |    /// The tube poset of the graph (connected vertex subsets under inclusion)
  202|       |    /// as a [`Lattice`]. Tubes are ranked by `|tube| - 1`, so the singletons
  203|       |    /// form level 0; covers add one neighbouring vertex. Face labels are the
  204|       |    /// vertex digits, matching `web::api::gen_tube_poset` for ≤ 10 vertices.
  205|      0|    pub fn tube_poset(n: usize, adj: &[u64]) -> Lattice {
  206|      0|        let full = (1u64 << n) - 1;
  207|      0|        let mut subs: Vec<u64> = (1..=full).filter(|&m| subset_connected(m, adj)).collect();
  208|      0|        subs.sort_by_key(|m| (m.count_ones(), *m));
  209|      0|        let idx: std::collections::HashMap<u64, FaceId> =
  210|      0|            subs.iter().enumerate().map(|(i, &m)| (m, i)).collect();
  211|       |
  212|      0|        let mut upsets: Vec<Vec<FaceId>> = vec![vec![]; subs.len()];
  213|      0|        let mut downsets: Vec<Vec<FaceId>> = vec![vec![]; subs.len()];
  214|      0|        for (i, &a) in subs.iter().enumerate() {
  215|       |            // covers of a tube: add one vertex adjacent to it (anything else
  216|       |            // disconnects); the result is connected again, hence a tube.
  217|      0|            let mut nb = 0u64;
  218|      0|            let mut m = a;
  219|      0|            while m != 0 {
  220|      0|                let v = m.trailing_zeros() as usize;
  221|      0|                m &= m - 1;
  222|      0|                nb |= adj[v];
  223|      0|            }
  224|      0|            let mut cand = nb & !a & full;
  225|      0|            while cand != 0 {
  226|      0|                let v = cand.trailing_zeros();
  227|      0|                cand &= cand - 1;
  228|      0|                let j = idx[&(a | (1u64 << v))];
  229|      0|                upsets[i].push(j);
  230|      0|                downsets[j].push(i);
  231|      0|            }
  232|       |        }
  233|       |
  234|      0|        let label = |m: u64| -> String {
  235|      0|            (0..n).filter(|&v| m & (1 << v) != 0).map(|v| v.to_string()).collect()
  236|      0|        };
  237|      0|        let faces = subs
  238|      0|            .iter()
  239|      0|            .enumerate()
  240|      0|            .map(|(i, &m)| {
  241|      0|                Face::new(
  242|      0|                    label(m),
  243|      0|                    m.count_ones() as usize - 1,
  244|      0|                    std::mem::take(&mut upsets[i]),
  245|      0|                    std::mem::take(&mut downsets[i]),
  246|       |                )
  247|      0|            })
  248|      0|            .collect();
  249|      0|        Lattice::from_faces(faces)
  250|      0|    }
  251|       |
  252|       |    // -----------------------------------------------------------------------
  253|       |    // Graph survey
  254|       |    // -----------------------------------------------------------------------
  255|       |
  256|       |    #[derive(Serialize, Clone)]
  257|       |    #[serde(rename_all = "camelCase")]
  258|       |    pub struct GraphResult {
  259|       |        pub n: usize,
  260|       |        pub edges: Vec<(u8, u8)>,
  261|       |        pub ham_path: bool,
  262|       |        pub ham_cycle: bool,
  263|       |        /// Tube poset admits a rhombic strip; absent if unchecked.
  264|       |        #[serde(skip_serializing_if = "Option::is_none")]
  265|       |        pub strip: Option<bool>,
  266|       |        /// Tube poset admits a cyclic rhombic strip; absent if unchecked.
  267|       |        #[serde(skip_serializing_if = "Option::is_none")]
  268|       |        pub cyclic_strip: Option<bool>,
  269|       |        pub tubes: usize,
  270|       |    }
  271|       |
  272|       |    #[derive(Serialize)]
  273|       |    #[serde(rename_all = "camelCase")]
  274|       |    pub struct SurveyStep {
  275|       |        /// Results that became available during this step only.
  276|       |        pub results: Vec<GraphResult>,
  277|       |        /// "generate" while enumerating isomorphism classes, then "check".
  278|       |        pub phase: &'static str,
  279|       |        /// Vertex count currently being generated (generate phase).
  280|       |        pub level: usize,
  281|       |        pub checked: usize,
  282|       |        /// Number of connected graphs to check; 0 until generation is done.
  283|       |        pub total: usize,
  284|       |        pub done: bool,
  285|       |    }
  286|       |
  287|       |    enum Phase {
  288|       |        /// Building `levels[gen_level]` by vertex augmentation.
  289|       |        Generate,
  290|       |        /// Working through `targets`.
  291|       |        Check,
  292|       |        Done,
  293|       |    }
  294|       |
  295|       |    /// Incremental survey over all connected graphs on 2..=max_n vertices,
  296|       |    /// one representative per isomorphism class.
  297|       |    ///
  298|       |    /// Graphs are generated by vertex augmentation: every graph on `k`
  299|       |    /// vertices arises from one on `k - 1` (delete any vertex), so extending
  300|       |    /// each (k-1)-class by a new vertex with every neighbour subset —
  301|       |    /// including the empty one, disconnected graphs are needed as parents —
  302|       |    /// and deduplicating canonical forms yields every class exactly once.
  303|       |    pub struct SurveyCore {
  304|       |        max_n: usize,
  305|       |        check_linear: bool,
  306|       |        check_cyclic: bool,
  307|       |
  308|       |        // generation state
  309|       |        levels: Vec<Vec<u64>>, // levels[k]: all k-vertex classes (incl. disconnected)
  310|       |        gen_level: usize,
  311|       |        gen_parent: usize,
  312|       |        gen_subset: u64,
  313|       |        perms: Vec<Vec<u8>>, // permutations of 0..gen_level
  314|       |        seen: HashSet<u64>,
  315|       |        next_level: Vec<u64>,
  316|       |
  317|       |        // check state
  318|       |        targets: Vec<(usize, u64)>, // (n, edge mask), connected only
  319|       |        next_target: usize,
  320|       |
  321|       |        phase: Phase,
  322|       |    }
  323|       |
  324|       |    impl SurveyCore {
  325|      0|        pub fn new(max_n: usize, check_linear: bool, check_cyclic: bool) -> Result<Self, String> {
  326|      0|            if !(2..=MAX_SURVEY_N).contains(&max_n) {
  327|      0|                return Err(format!("n must be between 2 and {}.", MAX_SURVEY_N));
  328|      0|            }
  329|      0|            Ok(SurveyCore {
  330|      0|                max_n,
  331|      0|                check_linear,
  332|      0|                check_cyclic,
  333|      0|                levels: vec![vec![], vec![0u64]], // the single 1-vertex graph
  334|      0|                gen_level: 2,
  335|      0|                gen_parent: 0,
  336|      0|                gen_subset: 0,
  337|      0|                perms: permutations(2),
  338|      0|                seen: HashSet::new(),
  339|      0|                next_level: vec![],
  340|      0|                targets: vec![],
  341|      0|                next_target: 0,
  342|      0|                phase: Phase::Generate,
  343|      0|            })
  344|      0|        }
  345|       |
  346|       |        /// Advance for at most `budget_ms`; the budget is checked between
  347|       |        /// candidates/graphs, so one very hard strip search can overshoot it
  348|       |        /// (cancellation still works — the worker is simply terminated).
  349|      0|        pub fn step(&mut self, budget_ms: f64) -> SurveyStep {
  350|      0|            let deadline = now_ms() + budget_ms;
  351|      0|            let mut fresh = vec![];
  352|       |
  353|       |            loop {
  354|      0|                match self.phase {
  355|      0|                    Phase::Generate => self.generate_one(),
  356|       |                    Phase::Check => {
  357|      0|                        if let Some(r) = self.check_one() {
  358|      0|                            fresh.push(r);
  359|      0|                        }
  360|       |                    }
  361|      0|                    Phase::Done => break,
  362|       |                }
  363|      0|                if now_ms() >= deadline {
  364|      0|                    break;
  365|      0|                }
  366|       |            }
  367|       |
  368|       |            SurveyStep {
  369|      0|                results: fresh,
  370|      0|                phase: match self.phase {
  371|      0|                    Phase::Generate => "generate",
  372|      0|                    _ => "check",
  373|       |                },
  374|      0|                level: self.gen_level.min(self.max_n),
  375|      0|                checked: self.next_target,
  376|      0|                total: self.targets.len(),
  377|      0|                done: matches!(self.phase, Phase::Done),
  378|       |            }
  379|      0|        }
  380|       |
  381|       |        /// Process one augmentation candidate, advancing the cursor; on level
  382|       |        /// completion, finalise it and either start the next level or switch
  383|       |        /// to the check phase.
  384|      0|        fn generate_one(&mut self) {
  385|      0|            let k = self.gen_level;
  386|      0|            let parent = self.levels[k - 1][self.gen_parent];
  387|      0|            let mut child = embed(parent, k - 1, k);
  388|      0|            let mut s = self.gen_subset;
  389|      0|            while s != 0 {
  390|      0|                let v = s.trailing_zeros() as usize;
  391|      0|                s &= s - 1;
  392|      0|                child |= edge_bit(k, v, k - 1);
  393|      0|            }
  394|      0|            let canon = canonical(child, k, &self.perms);
  395|      0|            if self.seen.insert(canon) {
  396|      0|                self.next_level.push(canon);
  397|      0|            }
  398|       |
  399|       |            // advance (subset-minor, parent-major)
  400|      0|            self.gen_subset += 1;
  401|      0|            if self.gen_subset == 1u64 << (k - 1) {
  402|      0|                self.gen_subset = 0;
  403|      0|                self.gen_parent += 1;
  404|      0|                if self.gen_parent == self.levels[k - 1].len() {
  405|       |                    // level complete
  406|      0|                    self.next_level.sort_unstable();
  407|      0|                    self.levels.push(std::mem::take(&mut self.next_level));
  408|      0|                    self.seen.clear();
  409|      0|                    self.gen_parent = 0;
  410|      0|                    self.gen_level += 1;
  411|      0|                    if self.gen_level > self.max_n {
  412|      0|                        self.collect_targets();
  413|      0|                        self.phase = Phase::Check;
  414|      0|                    } else {
  415|      0|                        self.perms = permutations(self.gen_level);
  416|      0|                    }
  417|      0|                }
  418|      0|            }
  419|      0|        }
  420|       |
  421|       |        /// Connected classes only, sparse graphs first — their tube posets
  422|       |        /// are small, so results stream in from easy to hard.
  423|      0|        fn collect_targets(&mut self) {
  424|      0|            for n in 2..=self.max_n {
  425|      0|                for &mask in &self.levels[n] {
  426|      0|                    if graph_connected(n, &adjacency(n, mask)) {
  427|      0|                        self.targets.push((n, mask));
  428|      0|                    }
  429|       |                }
  430|       |            }
  431|      0|            self.targets.sort_by_key(|&(n, mask)| (n, mask.count_ones()));
  432|      0|        }
  433|       |
  434|      0|        fn check_one(&mut self) -> Option<GraphResult> {
  435|      0|            if self.next_target == self.targets.len() {
  436|      0|                self.phase = Phase::Done;
  437|      0|                return None;
  438|      0|            }
  439|      0|            let (n, mask) = self.targets[self.next_target];
  440|      0|            self.next_target += 1;
  441|       |
  442|      0|            let adj = adjacency(n, mask);
  443|      0|            let lat = tube_poset(n, &adj);
  444|       |            Some(GraphResult {
  445|      0|                n,
  446|      0|                edges: edges_of(mask, n),
  447|      0|                ham_path: ham_path(n, &adj),
  448|      0|                ham_cycle: ham_cycle(n, &adj),
  449|      0|                strip: self
  450|      0|                    .check_linear
  451|      0|                    .then(|| rhombic::strips(&lat, false).next().is_some()),
  452|      0|                cyclic_strip: self
  453|      0|                    .check_cyclic
  454|      0|                    .then(|| rhombic::strips(&lat, true).next().is_some()),
  455|      0|                tubes: lat.num_faces(),
  456|       |            })
  457|      0|        }
  458|       |    }
  459|       |
  460|       |    // -----------------------------------------------------------------------
  461|       |    // Boundary chains → permutations
  462|       |    // -----------------------------------------------------------------------
  463|       |
  464|       |    /// Read a maximal chain (bottom to top) as a permutation, when the labels
  465|       |    /// support it: labels are tokenised (comma-split if any comma, else into
  466|       |    /// characters); if the bottom is a single token and every cover adds
  467|       |    /// exactly one token, the sequence of added tokens *is* the permutation
  468|       |    /// (e.g. tube posets: the order in which vertices join the tube).
  469|       |    /// Otherwise the chain of labels itself is returned, joined by " < ".
  470|      0|    pub fn chain_to_perm(labels: &[String]) -> String {
  471|       |        // Tokenisation is decided once per chain: if any label contains a
  472|       |        // comma, all labels are comma-separated token lists (a comma-free
  473|       |        // label is then a single token — e.g. a singleton tube "v1");
  474|       |        // otherwise every character is a token.
  475|      0|        let comma_mode = labels.iter().any(|l| l.contains(','));
  476|      0|        let tokens = |label: &str| -> Vec<String> {
  477|      0|            if comma_mode {
  478|      0|                label
  479|      0|                    .split(',')
  480|      0|                    .map(str::trim)
  481|      0|                    .filter(|s| !s.is_empty())
  482|      0|                    .map(String::from)
  483|      0|                    .collect()
  484|       |            } else {
  485|      0|                label.chars().map(String::from).collect()
  486|       |            }
  487|      0|        };
  488|       |
  489|      0|        let fallback = || labels.join(" < ");
  490|      0|        let Some(first) = labels.first() else {
  491|      0|            return String::new();
  492|       |        };
  493|      0|        let first = tokens(first);
  494|      0|        if first.len() != 1 {
  495|      0|            return fallback();
  496|      0|        }
  497|      0|        let mut seq = vec![first[0].clone()];
  498|      0|        for w in labels.windows(2) {
  499|      0|            let mut lower = tokens(&w[0]);
  500|      0|            let upper = tokens(&w[1]);
  501|      0|            if upper.len() != lower.len() + 1 {
  502|      0|                return fallback();
  503|      0|            }
  504|       |            // multiset difference upper \ lower; must be a single token
  505|      0|            let mut added: Option<String> = None;
  506|      0|            for t in upper {
  507|      0|                if let Some(pos) = lower.iter().position(|x| *x == t) {
  508|      0|                    lower.remove(pos);
  509|      0|                } else if added.is_none() {
  510|      0|                    added = Some(t);
  511|      0|                } else {
  512|      0|                    return fallback();
  513|       |                }
  514|       |            }
  515|      0|            if !lower.is_empty() {
  516|      0|                return fallback();
  517|      0|            }
  518|      0|            match added {
  519|      0|                Some(t) => seq.push(t),
  520|      0|                None => return fallback(),
  521|       |            }
  522|       |        }
  523|      0|        if seq.iter().all(|t| t.chars().count() == 1) {
  524|      0|            seq.concat()
  525|       |        } else {
  526|      0|            seq.join(",")
  527|       |        }
  528|      0|    }
  529|       |}
  530|       |
  531|       |// ===========================================================================
  532|       |// wasm-bindgen steppers (same step/budget contract as web::StripEnumerator)
  533|       |// ===========================================================================
  534|       |
  535|       |/// Sliceable survey over all connected graphs on ≤ n vertices.
  536|       |#[wasm_bindgen]
  537|       |pub struct GraphSurvey {
  538|       |    core: api::SurveyCore,
  539|       |}
  540|       |
  541|       |#[wasm_bindgen]
  542|       |impl GraphSurvey {
  543|       |    #[wasm_bindgen(constructor)]
  544|      0|    pub fn new(max_n: usize, check_linear: bool, check_cyclic: bool) -> Result<GraphSurvey, JsValue> {
  545|      0|        api::SurveyCore::new(max_n, check_linear, check_cyclic)
  546|      0|            .map(|core| GraphSurvey { core })
  547|      0|            .map_err(|e| JsValue::from_str(&e))
  548|      0|    }
  549|       |
  550|       |    /// Advance for about `budget_ms`. Returns JSON (see [`api::SurveyStep`]).
  551|      0|    pub fn step(&mut self, budget_ms: f64) -> String {
  552|      0|        serde_json::to_string(&self.core.step(budget_ms)).expect("SurveyStep serializes")
  553|      0|    }
  554|       |}
  555|       |
  556|       |#[derive(Serialize)]
  557|       |#[serde(rename_all = "camelCase")]
  558|       |struct PairOut {
  559|       |    left: String,
  560|       |    right: String,
  561|       |    count: usize,
  562|       |}
  563|       |
  564|       |#[derive(Serialize)]
  565|       |#[serde(rename_all = "camelCase")]
  566|       |struct BoundaryStep {
  567|       |    /// Full tally so far, sorted by count (desc), then lexicographically.
  568|       |    pairs: Vec<PairOut>,
  569|       |    /// Strips enumerated so far.
  570|       |    count: usize,
  571|       |    distinct: usize,
  572|       |    done: bool,
  573|       |}
  574|       |
  575|       |/// Enumerates all linear rhombic strips of one poset and tallies the pairs
  576|       |/// (left boundary, right boundary), each boundary chain read bottom-to-top
  577|       |/// as a permutation (see [`api::chain_to_perm`]).
  578|       |///
  579|       |/// Cyclic strips have no boundary, so this is inherently non-cyclic.
  580|       |/// Lattice ownership follows `web::StripEnumerator`: leaked so the borrowing
  581|       |/// iterator can live alongside, reclaimed in `Drop`.
  582|       |#[wasm_bindgen]
  583|       |pub struct BoundaryEnumerator {
  584|       |    lattice: *mut Lattice,
  585|       |    iter: Option<Box<dyn Iterator<Item = Strip>>>,
  586|       |    pairs: HashMap<(String, String), usize>,
  587|       |    count: usize,
  588|       |    done: bool,
  589|       |}
  590|       |
  591|       |#[wasm_bindgen]
  592|       |impl BoundaryEnumerator {
  593|       |    #[wasm_bindgen(constructor)]
  594|      0|    pub fn new(graph_json: &str) -> Result<BoundaryEnumerator, JsValue> {
  595|      0|        Self::create(graph_json).map_err(|e| JsValue::from_str(&e))
  596|      0|    }
  597|       |
  598|       |    /// Advance for about `budget_ms`. Returns JSON (see [`BoundaryStep`]).
  599|      0|    pub fn step(&mut self, budget_ms: f64) -> String {
  600|      0|        let deadline = now_ms() + budget_ms;
  601|      0|        if !self.done {
  602|       |            // SAFETY: see `create` — the lattice outlives every borrow here.
  603|      0|            let l: &Lattice = unsafe { &*self.lattice };
  604|      0|            let iter = self.iter.as_mut().expect("iterator present until done");
  605|       |            loop {
  606|      0|                match iter.next() {
  607|      0|                    Some(strip) => {
  608|      0|                        let chain = |pick: fn(&[usize]) -> usize| -> Vec<String> {
  609|      0|                            strip
  610|      0|                                .iter()
  611|      0|                                .map(|layer| l.face(pick(layer)).label().to_string())
  612|      0|                                .collect()
  613|      0|                        };
  614|      0|                        let left = api::chain_to_perm(&chain(|layer| layer[0]));
  615|      0|                        let right =
  616|      0|                            api::chain_to_perm(&chain(|layer| *layer.last().unwrap()));
  617|      0|                        *self.pairs.entry((left, right)).or_insert(0) += 1;
  618|      0|                        self.count += 1;
  619|       |                    }
  620|       |                    None => {
  621|      0|                        self.done = true;
  622|      0|                        self.iter = None; // release the borrow eagerly
  623|      0|                        break;
  624|       |                    }
  625|       |                }
  626|      0|                if now_ms() >= deadline {
  627|      0|                    break;
  628|      0|                }
  629|       |            }
  630|      0|        }
  631|       |
  632|      0|        let mut pairs: Vec<PairOut> = self
  633|      0|            .pairs
  634|      0|            .iter()
  635|      0|            .map(|((left, right), &count)| PairOut {
  636|      0|                left: left.clone(),
  637|      0|                right: right.clone(),
  638|      0|                count,
  639|      0|            })
  640|      0|            .collect();
  641|      0|        pairs.sort_by(|a, b| {
  642|      0|            b.count
  643|      0|                .cmp(&a.count)
  644|      0|                .then_with(|| a.left.cmp(&b.left))
  645|      0|                .then_with(|| a.right.cmp(&b.right))
  646|      0|        });
  647|      0|        let out = BoundaryStep {
  648|      0|            distinct: pairs.len(),
  649|      0|            pairs,
  650|      0|            count: self.count,
  651|      0|            done: self.done,
  652|      0|        };
  653|      0|        serde_json::to_string(&out).expect("BoundaryStep serializes")
  654|      0|    }
  655|       |}
  656|       |
  657|       |impl BoundaryEnumerator {
  658|      0|    fn create(graph_json: &str) -> Result<Self, String> {
  659|      0|        let g = webapi::WireGraph::parse(graph_json)?;
  660|      0|        let faces = webapi::wire_to_faces(&g)?;
  661|      0|        let lattice: *mut Lattice = Box::into_raw(Box::new(Lattice::from_faces(faces)));
  662|       |        // SAFETY: the iterator borrows the leaked lattice; it is dropped
  663|       |        // before the lattice in `Drop`, and `lattice` is never moved.
  664|      0|        let iter: Box<dyn Iterator<Item = Strip>> =
  665|      0|            Box::new(rhombic::strips(unsafe { &*lattice }, false));
  666|      0|        Ok(BoundaryEnumerator {
  667|      0|            lattice,
  668|      0|            iter: Some(iter),
  669|      0|            pairs: HashMap::new(),
  670|      0|            count: 0,
  671|      0|            done: false,
  672|      0|        })
  673|      0|    }
  674|       |}
  675|       |
  676|       |impl Drop for BoundaryEnumerator {
  677|      0|    fn drop(&mut self) {
  678|      0|        self.iter = None; // the borrower goes first
  679|      0|        if !self.lattice.is_null() {
  680|      0|            // SAFETY: allocated with Box::into_raw in `create`, dropped once.
  681|      0|            unsafe { drop(Box::from_raw(self.lattice)) };
  682|      0|            self.lattice = std::ptr::null_mut();
  683|      0|        }
  684|      0|    }
  685|       |}
  686|       |
  687|       |#[cfg(test)]
  688|       |mod tests {
  689|       |    use super::api::*;
  690|       |    use super::*;
  691|       |
  692|       |    fn run_survey(max_n: usize, linear: bool, cyclic: bool) -> Vec<GraphResult> {
  693|       |        let mut core = SurveyCore::new(max_n, linear, cyclic).expect("survey builds");
  694|       |        let mut results = vec![];
  695|       |        loop {
  696|       |            let step = core.step(f64::INFINITY);
  697|       |            results.extend(step.results);
  698|       |            if step.done {
  699|       |                assert_eq!(step.checked, step.total);
  700|       |                return results;
  701|       |            }
  702|       |        }
  703|       |    }
  704|       |
  705|       |    #[test]
  706|       |    fn survey_counts_match_oeis() {
  707|       |        // Connected graphs up to isomorphism (OEIS A001349): 1, 2, 6, 21, 112.
  708|       |        let results = run_survey(6, false, false);
  709|       |        let count = |n| results.iter().filter(|r| r.n == n).count();
  710|       |        assert_eq!(count(2), 1);
  711|       |        assert_eq!(count(3), 2);
  712|       |        assert_eq!(count(4), 6);
  713|       |        assert_eq!(count(5), 21);
  714|       |        assert_eq!(count(6), 112);
  715|       |    }
  716|       |
  717|       |    #[test]
  718|       |    fn hamiltonicity_spot_checks() {
  719|       |        // path P4: Hamilton path, no cycle
  720|       |        let p4 = adjacency(4, {
  721|       |            let e = edges_to_mask(4, &[(0, 1), (1, 2), (2, 3)]);
  722|       |            e
  723|       |        });
  724|       |        assert!(ham_path(4, &p4) && !ham_cycle(4, &p4));
  725|       |        // cycle C4: both
  726|       |        let c4 = adjacency(4, edges_to_mask(4, &[(0, 1), (1, 2), (2, 3), (0, 3)]));
  727|       |        assert!(ham_path(4, &c4) && ham_cycle(4, &c4));
  728|       |        // star K_{1,3}: neither
  729|       |        let star = adjacency(4, edges_to_mask(4, &[(0, 1), (0, 2), (0, 3)]));
  730|       |        assert!(!ham_path(4, &star) && !ham_cycle(4, &star));
  731|       |    }
  732|       |
  733|       |    fn edges_to_mask(n: usize, edges: &[(usize, usize)]) -> u64 {
  734|       |        let mut m = 0;
  735|       |        for &(a, b) in edges {
  736|       |            let (a, b) = if a < b { (a, b) } else { (b, a) };
  737|       |            m |= 1u64 << (a * n + b);
  738|       |        }
  739|       |        m
  740|       |    }
  741|       |
  742|       |    #[test]
  743|       |    fn tube_poset_of_p3_matches_web_generator() {
  744|       |        // Same graph through both code paths: scripts::api::tube_poset and
  745|       |        // web::api::gen_tube_poset must agree on faces per level.
  746|       |        let adj = adjacency(3, edges_to_mask(3, &[(0, 1), (1, 2)]));
  747|       |        let lat = tube_poset(3, &adj);
  748|       |        assert_eq!(lat.num_faces(), 6); // {0},{1},{2},{01},{12},{012}
  749|       |        assert_eq!(lat.level(0).len(), 3);
  750|       |        assert_eq!(lat.level(1).len(), 2);
  751|       |        assert_eq!(lat.level(2).len(), 1);
  752|       |
  753|       |        let via_web = crate::web::api::gen_tube_poset(
  754|       |            &crate::web::api::gen_graph("path", 3).unwrap(),
  755|       |        )
  756|       |        .unwrap();
  757|       |        let g = crate::web::api::WireGraph::parse(&via_web).unwrap();
  758|       |        assert_eq!(g.labels.len(), lat.num_faces());
  759|       |        assert_eq!(
  760|       |            g.edges.len(),
  761|       |            lat.faces().map(|(_, f)| f.upset().len()).sum::<usize>()
  762|       |        );
  763|       |    }
  764|       |
  765|       |    #[test]
  766|       |    fn survey_small_graphs_strip_results() {
  767|       |        let results = run_survey(3, true, true);
  768|       |        assert_eq!(results.len(), 3); // K2, P3, K3
  769|       |        for r in &results {
  770|       |            // Level 0 of the tube poset is the graph itself (singletons are
  771|       |            // bridged iff adjacent), so a strip forces a Hamilton path...
  772|       |            if r.strip == Some(true) {
  773|       |                assert!(r.ham_path);
  774|       |            }
  775|       |            // ...and on ≤ 3 vertices the conjectured converse holds too.
  776|       |            if r.ham_path {
  777|       |                assert_eq!(r.strip, Some(true));
  778|       |            }
  779|       |        }
  780|       |        // K3: Hamilton cycle and a cyclic strip.
  781|       |        let k3 = results.iter().find(|r| r.n == 3 && r.edges.len() == 3).unwrap();
  782|       |        assert!(k3.ham_cycle);
  783|       |        assert_eq!(k3.cyclic_strip, Some(true));
  784|       |    }
  785|       |
  786|       |    #[test]
  787|       |    fn chain_to_perm_tokenises_and_falls_back() {
  788|       |        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
  789|       |        // single-char tokens concatenate
  790|       |        assert_eq!(chain_to_perm(&s(&["0", "01", "012"])), "012");
  791|       |        assert_eq!(chain_to_perm(&s(&["2", "12", "012"])), "210");
  792|       |        // comma-mode chains with single-char tokens still concatenate
  793|       |        assert_eq!(chain_to_perm(&s(&["b", "a,b", "a,b,c"])), "bac");
  794|       |        // multi-char tokens join with commas
  795|       |        assert_eq!(chain_to_perm(&s(&["v1", "v1,v2", "v1,v2,v3"])), "v1,v2,v3");
  796|       |        // cube-style labels don't add tokens: fall back to the chain
  797|       |        assert_eq!(chain_to_perm(&s(&["00", "0*", "**"])), "00 < 0* < **");
  798|       |    }
  799|       |
  800|       |    #[test]
  801|       |    fn boundary_pairs_of_p3_tube_poset() {
  802|       |        // Tube poset of the path 0-1-2 has exactly one strip:
  803|       |        // [0,1,2] / [01,12] / [012]; boundaries 0<01<012 and 2<12<012.
  804|       |        let g = crate::web::api::gen_tube_poset(
  805|       |            &crate::web::api::gen_graph("path", 3).unwrap(),
  806|       |        )
  807|       |        .unwrap();
  808|       |        let mut en = BoundaryEnumerator::create(&g).expect("enumerator builds");
  809|       |        let out: serde_json::Value =
  810|       |            serde_json::from_str(&en.step(f64::INFINITY)).unwrap();
  811|       |        assert_eq!(out["done"], true);
  812|       |        assert_eq!(out["count"], 1);
  813|       |        assert_eq!(out["distinct"], 1);
  814|       |        assert_eq!(out["pairs"][0]["left"], "012");
  815|       |        assert_eq!(out["pairs"][0]["right"], "210");
  816|       |        assert_eq!(out["pairs"][0]["count"], 1);
  817|       |    }
  818|       |
  819|       |    #[test]
  820|       |    fn boundary_counts_sum_to_strip_count() {
  821|       |        // Boolean lattice B3 (simplex face lattice): pair counts must sum to
  822|       |        // the total number of strips reported by the sequential search.
  823|       |        let g = crate::web::api::gen_simplex(2).unwrap(); // subsets of {0,1,2}
  824|       |        let faces =
  825|       |            crate::web::api::wire_to_faces(&crate::web::api::WireGraph::parse(&g).unwrap())
  826|       |                .unwrap();
  827|       |        let lat = crate::lattice::Lattice::from_faces(faces);
  828|       |        let total = crate::rhombic::strips(&lat, false).count();
  829|       |        assert!(total > 0);
  830|       |
  831|       |        let mut en = BoundaryEnumerator::create(&g).expect("enumerator builds");
  832|       |        let out: serde_json::Value =
  833|       |            serde_json::from_str(&en.step(f64::INFINITY)).unwrap();
  834|       |        assert_eq!(out["count"], total as u64);
  835|       |        let sum: u64 = out["pairs"]
  836|       |            .as_array()
  837|       |            .unwrap()
  838|       |            .iter()
  839|       |            .map(|p| p["count"].as_u64().unwrap())
  840|       |            .sum();
  841|       |        assert_eq!(sum, total as u64);
  842|       |    }
  843|       |}

/home/robert/Code/Rhombic Strips/rhombic_strips/src/web.rs:
    1|       |//! WebAssembly bindings for the browser frontend (`www/`).
    2|       |//!
    3|       |//! This module is the wasm counterpart of `gui.rs`: it re-exposes the poset
    4|       |//! generators and the strip search without any egui dependency. The editor
    5|       |//! itself (canvas, dragging, undo, ...) lives in JavaScript; Rust only sees
    6|       |//! a *wire graph*: node labels plus index pairs.
    7|       |//!
    8|       |//! * Poset mode: `edges[k] = (lower, upper)` are cover relations.
    9|       |//! * Graph mode: `edges` are undirected.
   10|       |//!
   11|       |//! All functions exchange JSON strings, so the JS side needs no generated
   12|       |//! TypeScript. Errors surface as thrown JS strings. The pure logic lives in
   13|       |//! [`api`] (plain `Result<String, String>`, unit-testable on the host); the
   14|       |//! `#[wasm_bindgen]` wrappers below only translate errors to `JsValue`.
   15|       |//!
   16|       |//! Long-running work (existence / count / enumerate) goes through
   17|       |//! [`StripEnumerator`], which replaces the native worker thread: the browser
   18|       |//! calls `step(budget_ms, max_strips)` in a Web Worker loop, so the search is
   19|       |//! sliceable, streamable and cancellable — same contract as the bounded
   20|       |//! channel in `gui.rs`, with `postMessage` instead of `mpsc`.
   21|       |
   22|       |use serde::Serialize;
   23|       |use wasm_bindgen::prelude::*;
   24|       |
   25|       |use crate::lattice::{FaceId, Lattice};
   26|       |use crate::plotting;
   27|       |use crate::rhombic::{self, Strip};
   28|       |
   29|       |pub mod api {
   30|       |    //! Pure, host-testable implementations.
   31|       |
   32|       |    use std::collections::HashMap;
   33|       |
   34|       |    use serde::{Deserialize, Serialize};
   35|       |
   36|       |    use crate::lattice::{Face, FaceId, Lattice};
   37|       |
   38|       |    // -- wire format ---------------------------------------------------------
   39|       |
   40|       |    #[derive(Serialize, Deserialize, Default, Clone)]
   41|       |    pub struct WireGraph {
   42|       |        pub labels: Vec<String>,
   43|       |        /// Poset mode: cover relations `(lower, upper)`; graph mode: edges.
   44|       |        pub edges: Vec<(usize, usize)>,
   45|       |        /// Longest-path ranks (poset outputs only); minima have rank 0.
   46|       |        #[serde(default, skip_serializing_if = "Option::is_none")]
   47|       |        pub ranks: Option<Vec<usize>>,
   48|       |    }
   49|       |
   50|       |    impl WireGraph {
   51|      0|        pub fn parse(json: &str) -> Result<Self, String> {
   52|      0|            serde_json::from_str(json).map_err(|e| format!("bad graph JSON: {}", e))
   53|      0|        }
   54|       |
   55|      0|        pub fn to_json(&self) -> String {
   56|      0|            serde_json::to_string(self).expect("WireGraph serializes")
   57|      0|        }
   58|       |
   59|      0|        fn with_ranks(mut self) -> Result<Self, String> {
   60|      0|            self.ranks = Some(ranks(&self)?);
   61|      0|            Ok(self)
   62|      0|        }
   63|       |    }
   64|       |
   65|       |    /// Longest-path rank of every node (minimal elements have rank 0).
   66|       |    /// Errors if the relation is cyclic. Mirrors `PosetGraph::ranks`.
   67|      0|    pub fn ranks(g: &WireGraph) -> Result<Vec<usize>, String> {
   68|      0|        let n = g.labels.len();
   69|      0|        let mut succ: Vec<Vec<usize>> = vec![vec![]; n];
   70|      0|        let mut indeg = vec![0usize; n];
   71|      0|        for &(a, b) in &g.edges {
   72|      0|            if a >= n || b >= n {
   73|      0|                return Err(format!("edge ({}, {}) out of range", a, b));
   74|      0|            }
   75|      0|            succ[a].push(b);
   76|      0|            indeg[b] += 1;
   77|       |        }
   78|       |
   79|      0|        let mut rank = vec![0usize; n];
   80|      0|        let mut queue: Vec<usize> = (0..n).filter(|&i| indeg[i] == 0).collect();
   81|      0|        let mut processed = 0;
   82|      0|        while let Some(i) = queue.pop() {
   83|      0|            processed += 1;
   84|      0|            for &j in &succ[i] {
   85|      0|                rank[j] = rank[j].max(rank[i] + 1);
   86|      0|                indeg[j] -= 1;
   87|      0|                if indeg[j] == 0 {
   88|      0|                    queue.push(j);
   89|      0|                }
   90|       |            }
   91|       |        }
   92|      0|        if processed != n {
   93|      0|            return Err("Relation contains a cycle — not a poset.".to_string());
   94|      0|        }
   95|      0|        Ok(rank)
   96|      0|    }
   97|       |
   98|       |    /// Convert a wire poset to faces for `Lattice::from_faces`.
   99|       |    /// Faces are in node order, so FaceId == node index.
  100|      0|    pub fn wire_to_faces(g: &WireGraph) -> Result<Vec<Face>, String> {
  101|      0|        let rank = ranks(g)?;
  102|      0|        let n = g.labels.len();
  103|      0|        let mut upsets: Vec<Vec<FaceId>> = vec![vec![]; n];
  104|      0|        let mut downsets: Vec<Vec<FaceId>> = vec![vec![]; n];
  105|      0|        for &(a, b) in &g.edges {
  106|      0|            upsets[a].push(b);
  107|      0|            downsets[b].push(a);
  108|      0|        }
  109|      0|        Ok(g.labels
  110|      0|            .iter()
  111|      0|            .enumerate()
  112|      0|            .map(|(i, label)| {
  113|      0|                Face::new(
  114|      0|                    label.clone(),
  115|      0|                    rank[i],
  116|      0|                    std::mem::take(&mut upsets[i]),
  117|      0|                    std::mem::take(&mut downsets[i]),
  118|       |                )
  119|      0|            })
  120|      0|            .collect())
  121|      0|    }
  122|       |
  123|       |    /// Ranks as JSON `[r0, r1, ...]` (also validates acyclicity).
  124|      0|    pub fn poset_ranks(graph_json: &str) -> Result<String, String> {
  125|      0|        let g = WireGraph::parse(graph_json)?;
  126|      0|        Ok(serde_json::to_string(&ranks(&g)?).unwrap())
  127|      0|    }
  128|       |
  129|       |    // -- persistence: `dim: label: {upset}, {downset}` -------------------------
  130|       |
  131|      0|    pub fn to_lattice_file(graph_json: &str) -> Result<String, String> {
  132|      0|        let g = WireGraph::parse(graph_json)?;
  133|      0|        let faces = wire_to_faces(&g)?;
  134|      0|        let fmt_set =
  135|      0|            |s: &[FaceId]| s.iter().map(usize::to_string).collect::<Vec<_>>().join(", ");
  136|      0|        let mut out = String::new();
  137|      0|        for face in &faces {
  138|      0|            let label = face.label().replace(": ", "-"); // ": " is the field separator
  139|      0|            out.push_str(&format!(
  140|      0|                "{}: {}: {{{}}}, {{{}}}\n",
  141|      0|                face.dim(),
  142|      0|                label,
  143|      0|                fmt_set(face.upset()),
  144|      0|                fmt_set(face.downset())
  145|      0|            ));
  146|      0|        }
  147|      0|        Ok(out)
  148|      0|    }
  149|       |
  150|      0|    pub fn from_lattice_file(content: &str) -> Result<String, String> {
  151|      0|        let l = Lattice::from_str_content(content)?;
  152|      0|        let mut g = WireGraph::default();
  153|      0|        for (_, face) in l.faces() {
  154|      0|            g.labels.push(face.label().to_string());
  155|      0|        }
  156|      0|        for (id, face) in l.faces() {
  157|      0|            for &d in face.downset() {
  158|      0|                g.edges.push((d, id));
  159|      0|            }
  160|       |        }
  161|      0|        Ok(g.with_ranks()?.to_json())
  162|      0|    }
  163|       |
  164|       |    // -- poset generators (ports of the PosetGraph generators in gui.rs) -------
  165|       |
  166|       |    /// Product of chains. `"211"` gives C3 x C2 x C2 (per-digit); inputs with
  167|       |    /// separators like `"12,3"` allow multi-digit chain lengths.
  168|      0|    pub fn gen_grid(spec: &str) -> Result<String, String> {
  169|      0|        let dims: Vec<u32> = if spec.chars().all(|c| c.is_ascii_digit()) {
  170|      0|            spec.chars().filter_map(|c| c.to_digit(10)).collect()
  171|       |        } else {
  172|      0|            spec.split(|c: char| !c.is_ascii_digit())
  173|      0|                .filter(|t| !t.is_empty())
  174|      0|                .filter_map(|t| t.parse().ok())
  175|      0|                .collect()
  176|       |        };
  177|      0|        if dims.is_empty() {
  178|      0|            return Err("Enter chain lengths, e.g. 211 or 12,3.".to_string());
  179|      0|        }
  180|      0|        let size: u64 = dims.iter().map(|&d| d as u64 + 1).product();
  181|      0|        if size > 5_000 {
  182|      0|            return Err(format!("Grid too large ({} elements).", size));
  183|      0|        }
  184|       |
  185|      0|        let mut points: Vec<Vec<u32>> = vec![vec![]];
  186|      0|        for &d in &dims {
  187|      0|            points = points
  188|      0|                .into_iter()
  189|      0|                .flat_map(|p| {
  190|      0|                    (0..=d).map(move |i| {
  191|      0|                        let mut q = p.clone();
  192|      0|                        q.push(i);
  193|      0|                        q
  194|      0|                    })
  195|      0|                })
  196|      0|                .collect();
  197|       |        }
  198|       |
  199|      0|        let sep = if dims.iter().all(|&d| d <= 9) { "" } else { "," };
  200|      0|        let mut g = WireGraph::default();
  201|      0|        for p in &points {
  202|      0|            g.labels
  203|      0|                .push(p.iter().map(u32::to_string).collect::<Vec<_>>().join(sep));
  204|      0|        }
  205|      0|        for (i, p) in points.iter().enumerate() {
  206|      0|            for (j, q) in points.iter().enumerate() {
  207|      0|                let mut up_by_one = None;
  208|      0|                let mut ok = true;
  209|      0|                for k in 0..p.len() {
  210|      0|                    if p[k] != q[k] {
  211|      0|                        if up_by_one.is_none() && q[k] == p[k] + 1 {
  212|      0|                            up_by_one = Some(k);
  213|      0|                        } else {
  214|      0|                            ok = false;
  215|      0|                            break;
  216|       |                        }
  217|      0|                    }
  218|       |                }
  219|      0|                if ok && up_by_one.is_some() {
  220|      0|                    g.edges.push((i, j));
  221|      0|                }
  222|       |            }
  223|       |        }
  224|      0|        Ok(g.with_ranks()?.to_json())
  225|      0|    }
  226|       |
  227|       |    /// Face lattice of the d-cube (without the empty face): all words over
  228|       |    /// {0, 1, *}, covers replace one fixed coordinate by *.
  229|      0|    pub fn gen_cube(d: usize) -> Result<String, String> {
  230|      0|        if !(1..=5).contains(&d) {
  231|      0|            return Err("Cube dimension must be between 1 and 5.".to_string());
  232|      0|        }
  233|      0|        let mut faces: Vec<String> = (0..3usize.pow(d as u32))
  234|      0|            .map(|mut k| {
  235|      0|                (0..d)
  236|      0|                    .map(|_| {
  237|      0|                        let c = ['0', '1', '*'][k % 3];
  238|      0|                        k /= 3;
  239|      0|                        c
  240|      0|                    })
  241|      0|                    .collect()
  242|      0|            })
  243|      0|            .collect();
  244|      0|        faces.sort_by_key(|f: &String| (f.matches('*').count(), f.clone()));
  245|      0|        let idx: HashMap<String, usize> =
  246|      0|            faces.iter().enumerate().map(|(i, f)| (f.clone(), i)).collect();
  247|       |
  248|      0|        let mut g = WireGraph { labels: faces.clone(), ..Default::default() };
  249|      0|        for (i, f) in faces.iter().enumerate() {
  250|      0|            for (k, c) in f.chars().enumerate() {
  251|      0|                if c != '*' {
  252|      0|                    let mut upper: Vec<char> = f.chars().collect();
  253|      0|                    upper[k] = '*';
  254|      0|                    g.edges.push((i, idx[&upper.into_iter().collect::<String>()]));
  255|      0|                }
  256|       |            }
  257|       |        }
  258|      0|        Ok(g.with_ranks()?.to_json())
  259|      0|    }
  260|       |
  261|       |    /// Face lattice of the d-simplex (without the empty face): nonempty
  262|       |    /// subsets of {0, ..., d}, covers add one element.
  263|      0|    pub fn gen_simplex(d: usize) -> Result<String, String> {
  264|      0|        if !(1..=6).contains(&d) {
  265|      0|            return Err("Simplex dimension must be between 1 and 6.".to_string());
  266|      0|        }
  267|      0|        let n = d + 1;
  268|      0|        let mut masks: Vec<u64> = (1..(1u64 << n)).collect();
  269|      0|        masks.sort_by_key(|m| (m.count_ones(), *m));
  270|      0|        let idx: HashMap<u64, usize> =
  271|      0|            masks.iter().enumerate().map(|(i, &m)| (m, i)).collect();
  272|       |
  273|      0|        let label = |m: u64| -> String {
  274|      0|            (0..n).filter(|&v| (m >> v) & 1 == 1).map(|v| v.to_string()).collect()
  275|      0|        };
  276|      0|        let mut g = WireGraph::default();
  277|      0|        for &m in &masks {
  278|      0|            g.labels.push(label(m));
  279|      0|        }
  280|      0|        for (i, &m) in masks.iter().enumerate() {
  281|      0|            for v in 0..n {
  282|      0|                if (m >> v) & 1 == 0 {
  283|      0|                    g.edges.push((i, idx[&(m | (1 << v))]));
  284|      0|                }
  285|       |            }
  286|       |        }
  287|      0|        Ok(g.with_ranks()?.to_json())
  288|      0|    }
  289|       |
  290|       |    /// Infer cover relations from all-digit labels: same length, digit sums
  291|       |    /// differing by one, and exactly one differing position.
  292|       |    /// Returns `{"graph": ..., "added": n}`.
  293|      0|    pub fn infer_digit_relations(graph_json: &str) -> Result<String, String> {
  294|      0|        let mut g = WireGraph::parse(graph_json)?;
  295|      0|        let digit_sum = |s: &str| -> Option<i64> {
  296|      0|            s.chars().map(|c| c.to_digit(10).map(|d| d as i64)).sum::<Option<i64>>()
  297|      0|        };
  298|      0|        let mut added = 0usize;
  299|      0|        let n = g.labels.len();
  300|      0|        for i in 0..n {
  301|      0|            for j in 0..n {
  302|      0|                if i == j || g.labels[i].len() != g.labels[j].len() {
  303|      0|                    continue;
  304|      0|                }
  305|      0|                let (Some(sa), Some(sb)) =
  306|      0|                    (digit_sum(&g.labels[i]), digit_sum(&g.labels[j]))
  307|       |                else {
  308|      0|                    continue;
  309|       |                };
  310|      0|                if sb != sa + 1 {
  311|      0|                    continue;
  312|      0|                }
  313|      0|                let diff = g.labels[i]
  314|      0|                    .chars()
  315|      0|                    .zip(g.labels[j].chars())
  316|      0|                    .filter(|(x, y)| x != y)
  317|      0|                    .count();
  318|      0|                if diff == 1 && !g.edges.contains(&(i, j)) {
  319|      0|                    g.edges.push((i, j));
  320|      0|                    added += 1;
  321|      0|                }
  322|       |            }
  323|       |        }
  324|      0|        let g = g.with_ranks()?;
  325|      0|        Ok(format!("{{\"graph\":{},\"added\":{}}}", g.to_json(), added))
  326|      0|    }
  327|       |
  328|       |    /// The distributive lattice J(P) of order ideals of the given poset.
  329|      0|    pub fn gen_distributive(graph_json: &str) -> Result<String, String> {
  330|      0|        let g = WireGraph::parse(graph_json)?;
  331|      0|        ranks(&g)?; // must be acyclic
  332|      0|        let n = g.labels.len();
  333|      0|        if n > 20 {
  334|      0|            return Err(format!("Poset too large ({} > 20 elements) for J(P).", n));
  335|      0|        }
  336|      0|        let mut down_mask = vec![0u64; n];
  337|      0|        for &(a, b) in &g.edges {
  338|      0|            down_mask[b] |= 1 << a;
  339|      0|        }
  340|       |
  341|      0|        let mut ideals: Vec<u64> = Vec::new();
  342|      0|        for mask in 0u64..(1 << n) {
  343|      0|            let ok = (0..n)
  344|      0|                .all(|i| (mask >> i) & 1 == 0 || (mask & down_mask[i]) == down_mask[i]);
  345|      0|            if ok {
  346|      0|                ideals.push(mask);
  347|      0|            }
  348|       |        }
  349|       |
  350|      0|        let mut out = WireGraph::default();
  351|      0|        for &mask in &ideals {
  352|      0|            let mut labels: Vec<&str> = (0..n)
  353|      0|                .filter(|&i| (mask >> i) & 1 == 1)
  354|      0|                .map(|i| g.labels[i].as_str())
  355|      0|                .collect();
  356|      0|            labels.sort_unstable();
  357|      0|            out.labels.push(if labels.is_empty() {
  358|      0|                "0".to_string()
  359|       |            } else {
  360|      0|                format!("{{{}}}", labels.join(","))
  361|       |            });
  362|       |        }
  363|      0|        for (i, &ma) in ideals.iter().enumerate() {
  364|      0|            for (j, &mb) in ideals.iter().enumerate() {
  365|      0|                if mb.count_ones() == ma.count_ones() + 1 && (ma & mb) == ma {
  366|      0|                    out.edges.push((i, j));
  367|      0|                }
  368|       |            }
  369|       |        }
  370|      0|        Ok(out.with_ranks()?.to_json())
  371|      0|    }
  372|       |
  373|       |    // -- graph generators (graph mode) -----------------------------------------
  374|       |
  375|       |    /// `kind`: "path" | "cycle" | "complete" | "star", on n vertices.
  376|      0|    pub fn gen_graph(kind: &str, n: usize) -> Result<String, String> {
  377|      0|        if n == 0 || n > 32 {
  378|      0|            return Err("n must be between 1 and 32.".to_string());
  379|      0|        }
  380|      0|        let mut g = WireGraph::default();
  381|      0|        for i in 0..n {
  382|      0|            g.labels.push(i.to_string());
  383|      0|        }
  384|      0|        match kind {
  385|      0|            "path" => {
  386|      0|                for i in 0..n.saturating_sub(1) {
  387|      0|                    g.edges.push((i, i + 1));
  388|      0|                }
  389|       |            }
  390|      0|            "cycle" => {
  391|      0|                if n > 2 {
  392|      0|                    for i in 0..n {
  393|      0|                        g.edges.push((i, (i + 1) % n));
  394|      0|                    }
  395|      0|                } else if n == 2 {
  396|      0|                    g.edges.push((0, 1));
  397|      0|                }
  398|       |            }
  399|      0|            "complete" => {
  400|      0|                for i in 0..n {
  401|      0|                    for j in (i + 1)..n {
  402|      0|                        g.edges.push((i, j));
  403|      0|                    }
  404|       |                }
  405|       |            }
  406|      0|            "star" => {
  407|      0|                for i in 1..n {
  408|      0|                    g.edges.push((0, i));
  409|      0|                }
  410|       |            }
  411|      0|            _ => return Err(format!("unknown graph kind '{}'", kind)),
  412|       |        }
  413|      0|        Ok(g.to_json())
  414|      0|    }
  415|       |
  416|       |    // -- graph associahedra: tubes and tubings (Carr–Devadoss) ------------------
  417|       |
  418|       |    type Mask = u64;
  419|       |
  420|      0|    fn adjacency_masks(g: &WireGraph) -> Vec<Mask> {
  421|      0|        let mut adj = vec![0u64; g.labels.len()];
  422|      0|        for &(a, b) in &g.edges {
  423|      0|            if a != b && a < adj.len() && b < adj.len() {
  424|      0|                adj[a] |= 1 << b;
  425|      0|                adj[b] |= 1 << a;
  426|      0|            }
  427|       |        }
  428|      0|        adj
  429|      0|    }
  430|       |
  431|      0|    fn mask_connected(mask: Mask, adj: &[Mask]) -> bool {
  432|      0|        if mask == 0 {
  433|      0|            return false;
  434|      0|        }
  435|      0|        let mut seen = 1u64 << mask.trailing_zeros();
  436|       |        loop {
  437|      0|            let mut grow = seen;
  438|      0|            let mut m = seen;
  439|      0|            while m != 0 {
  440|      0|                let v = m.trailing_zeros() as usize;
  441|      0|                grow |= adj[v] & mask;
  442|      0|                m &= m - 1;
  443|      0|            }
  444|      0|            if grow == seen {
  445|      0|                break;
  446|      0|            }
  447|      0|            seen = grow;
  448|       |        }
  449|      0|        seen == mask
  450|      0|    }
  451|       |
  452|      0|    fn mask_neighbors(mask: Mask, adj: &[Mask]) -> Mask {
  453|      0|        let mut nb = 0;
  454|      0|        let mut m = mask;
  455|      0|        while m != 0 {
  456|      0|            let v = m.trailing_zeros() as usize;
  457|      0|            nb |= adj[v];
  458|      0|            m &= m - 1;
  459|      0|        }
  460|      0|        nb & !mask
  461|      0|    }
  462|       |
  463|      0|    fn tubes_compatible(a: Mask, b: Mask, adj: &[Mask]) -> bool {
  464|      0|        if a & b != 0 {
  465|      0|            let u = a | b;
  466|      0|            u == a || u == b
  467|       |        } else {
  468|      0|            mask_neighbors(a, adj) & b == 0
  469|       |        }
  470|      0|    }
  471|       |
  472|      0|    fn enumerate_tubings(
  473|      0|        tubes: &[Mask],
  474|      0|        adj: &[Mask],
  475|      0|        cap: usize,
  476|      0|    ) -> Result<Vec<Vec<usize>>, String> {
  477|      0|        let m = tubes.len();
  478|      0|        let words = m.div_ceil(64);
  479|      0|        let mut compat = vec![vec![0u64; words]; m];
  480|      0|        for i in 0..m {
  481|      0|            for j in (i + 1)..m {
  482|      0|                if tubes_compatible(tubes[i], tubes[j], adj) {
  483|      0|                    compat[i][j / 64] |= 1 << (j % 64);
  484|      0|                    compat[j][i / 64] |= 1 << (i % 64);
  485|      0|                }
  486|       |            }
  487|       |        }
  488|      0|        let is_compat = |i: usize, j: usize| compat[i][j / 64] >> (j % 64) & 1 == 1;
  489|       |
  490|      0|        fn rec(
  491|      0|            start: usize,
  492|      0|            current: &mut Vec<usize>,
  493|      0|            out: &mut Vec<Vec<usize>>,
  494|      0|            m: usize,
  495|      0|            cap: usize,
  496|      0|            is_compat: &dyn Fn(usize, usize) -> bool,
  497|      0|        ) -> Result<(), String> {
  498|      0|            out.push(current.clone());
  499|      0|            if out.len() > cap {
  500|      0|                return Err(format!("More than {} tubings — aborting.", cap));
  501|      0|            }
  502|      0|            for j in start..m {
  503|      0|                if current.iter().all(|&i| is_compat(i, j)) {
  504|      0|                    current.push(j);
  505|      0|                    rec(j + 1, current, out, m, cap, is_compat)?;
  506|      0|                    current.pop();
  507|      0|                }
  508|       |            }
  509|      0|            Ok(())
  510|      0|        }
  511|       |
  512|      0|        let mut out = Vec::new();
  513|      0|        rec(0, &mut Vec::new(), &mut out, m, cap, &is_compat)?;
  514|      0|        Ok(out)
  515|      0|    }
  516|       |
  517|      0|    fn tube_label(mask: Mask, vertex_labels: &[&str]) -> String {
  518|      0|        let single = vertex_labels.iter().all(|l| l.chars().count() == 1);
  519|      0|        let parts: Vec<&str> = (0..vertex_labels.len())
  520|      0|            .filter(|&v| (mask >> v) & 1 == 1)
  521|      0|            .map(|v| vertex_labels[v])
  522|      0|            .collect();
  523|      0|        parts.join(if single { "" } else { "," })
  524|      0|    }
  525|       |
  526|      0|    fn checked_graph(g: &WireGraph, max_n: usize) -> Result<(usize, Vec<Mask>, Mask), String> {
  527|      0|        let n = g.labels.len();
  528|      0|        if n < 2 {
  529|      0|            return Err("Draw a graph with at least 2 vertices first.".to_string());
  530|      0|        }
  531|      0|        if n > max_n {
  532|      0|            return Err(format!("Graph too large ({} > {} vertices).", n, max_n));
  533|      0|        }
  534|      0|        let adj = adjacency_masks(g);
  535|      0|        let full: Mask = (1 << n) - 1;
  536|      0|        if !mask_connected(full, &adj) {
  537|      0|            return Err("Graph must be connected.".to_string());
  538|      0|        }
  539|      0|        Ok((n, adj, full))
  540|      0|    }
  541|       |
  542|       |    /// The poset of tubes of the drawn graph under inclusion.
  543|      0|    pub fn gen_tube_poset(graph_json: &str) -> Result<String, String> {
  544|      0|        let g = WireGraph::parse(graph_json)?;
  545|      0|        let (_, adj, full) = checked_graph(&g, 10)?;
  546|      0|        let mut subs: Vec<Mask> = (1..=full).filter(|&m| mask_connected(m, &adj)).collect();
  547|      0|        subs.sort_by_key(|m| (m.count_ones(), *m));
  548|       |
  549|      0|        let vertex_labels: Vec<&str> = g.labels.iter().map(String::as_str).collect();
  550|      0|        let mut out = WireGraph::default();
  551|      0|        for &m in &subs {
  552|      0|            out.labels.push(tube_label(m, &vertex_labels));
  553|      0|        }
  554|      0|        for (i, &a) in subs.iter().enumerate() {
  555|      0|            for (j, &b) in subs.iter().enumerate() {
  556|      0|                if b.count_ones() == a.count_ones() + 1 && a & b == a {
  557|      0|                    out.edges.push((i, j));
  558|      0|                }
  559|       |            }
  560|       |        }
  561|      0|        Ok(out.with_ranks()?.to_json())
  562|      0|    }
  563|       |
  564|       |    /// The face lattice of the graph associahedron of the drawn graph.
  565|       |    /// Path -> associahedron, complete -> permutahedron, cycle -> cyclohedron,
  566|       |    /// star -> stellahedron.
  567|      0|    pub fn gen_graph_associahedron(graph_json: &str) -> Result<String, String> {
  568|      0|        let g = WireGraph::parse(graph_json)?;
  569|      0|        let (_, adj, full) = checked_graph(&g, 12)?;
  570|      0|        let tubes: Vec<Mask> = (1..full).filter(|&m| mask_connected(m, &adj)).collect();
  571|      0|        let tubings = enumerate_tubings(&tubes, &adj, 20_000)?;
  572|       |
  573|      0|        let vertex_labels: Vec<&str> = g.labels.iter().map(String::as_str).collect();
  574|      0|        let tubing_label = |t: &[usize]| -> String {
  575|      0|            if t.is_empty() {
  576|      0|                return "*".to_string();
  577|      0|            }
  578|      0|            let mut sorted = t.to_vec();
  579|      0|            sorted.sort_by_key(|&i| (tubes[i].count_ones(), tubes[i]));
  580|      0|            sorted
  581|      0|                .iter()
  582|      0|                .map(|&i| tube_label(tubes[i], &vertex_labels))
  583|      0|                .collect::<Vec<_>>()
  584|      0|                .join("|")
  585|      0|        };
  586|       |
  587|      0|        let mut out = WireGraph::default();
  588|      0|        let mut index: HashMap<Vec<usize>, usize> = HashMap::new();
  589|      0|        for (i, t) in tubings.iter().enumerate() {
  590|      0|            out.labels.push(tubing_label(t));
  591|      0|            index.insert(t.clone(), i);
  592|      0|        }
  593|       |        // face(T) is covered by face(T \ {t}): removing a tube goes one dim up
  594|      0|        for (i, t) in tubings.iter().enumerate() {
  595|      0|            for k in 0..t.len() {
  596|      0|                let mut sup = t.clone();
  597|      0|                sup.remove(k);
  598|      0|                out.edges.push((i, index[&sup]));
  599|      0|            }
  600|       |        }
  601|      0|        Ok(out.with_ranks()?.to_json())
  602|      0|    }
  603|       |}
  604|       |
  605|       |// ===========================================================================
  606|       |// wasm-bindgen wrappers
  607|       |// ===========================================================================
  608|       |
  609|       |macro_rules! js_api {
  610|       |    ($(fn $name:ident($($arg:ident : $ty:ty),*);)*) => {$(
  611|       |        #[wasm_bindgen]
  612|      0|        pub fn $name($($arg: $ty),*) -> Result<String, JsValue> {
  613|      0|            api::$name($($arg),*).map_err(|e| JsValue::from_str(&e))
  ------------------
  | Unexecuted instantiation: rhombic_strips::web::gen_simplex::{closure#0}
  ------------------
  | Unexecuted instantiation: rhombic_strips::web::poset_ranks::{closure#0}
  ------------------
  | Unexecuted instantiation: rhombic_strips::web::gen_tube_poset::{closure#0}
  ------------------
  | Unexecuted instantiation: rhombic_strips::web::to_lattice_file::{closure#0}
  ------------------
  | Unexecuted instantiation: rhombic_strips::web::gen_distributive::{closure#0}
  ------------------
  | Unexecuted instantiation: rhombic_strips::web::from_lattice_file::{closure#0}
  ------------------
  | Unexecuted instantiation: rhombic_strips::web::infer_digit_relations::{closure#0}
  ------------------
  | Unexecuted instantiation: rhombic_strips::web::gen_graph_associahedron::{closure#0}
  ------------------
  | Unexecuted instantiation: rhombic_strips::web::gen_cube::{closure#0}
  ------------------
  | Unexecuted instantiation: rhombic_strips::web::gen_grid::{closure#0}
  ------------------
  | Unexecuted instantiation: rhombic_strips::web::gen_graph::{closure#0}
  ------------------
  614|      0|        }
  ------------------
  | Unexecuted instantiation: rhombic_strips::web::gen_simplex
  ------------------
  | Unexecuted instantiation: rhombic_strips::web::poset_ranks
  ------------------
  | Unexecuted instantiation: rhombic_strips::web::gen_tube_poset
  ------------------
  | Unexecuted instantiation: rhombic_strips::web::to_lattice_file
  ------------------
  | Unexecuted instantiation: rhombic_strips::web::gen_distributive
  ------------------
  | Unexecuted instantiation: rhombic_strips::web::from_lattice_file
  ------------------
  | Unexecuted instantiation: rhombic_strips::web::infer_digit_relations
  ------------------
  | Unexecuted instantiation: rhombic_strips::web::gen_graph_associahedron
  ------------------
  | Unexecuted instantiation: rhombic_strips::web::gen_cube
  ------------------
  | Unexecuted instantiation: rhombic_strips::web::gen_grid
  ------------------
  | Unexecuted instantiation: rhombic_strips::web::gen_graph
  ------------------
  615|       |    )*};
  616|       |}
  617|       |
  618|       |js_api! {
  619|       |    fn poset_ranks(graph_json: &str);
  620|       |    fn to_lattice_file(graph_json: &str);
  621|       |    fn from_lattice_file(content: &str);
  622|       |    fn gen_grid(spec: &str);
  623|       |    fn gen_cube(d: usize);
  624|       |    fn gen_simplex(d: usize);
  625|       |    fn infer_digit_relations(graph_json: &str);
  626|       |    fn gen_distributive(graph_json: &str);
  627|       |    fn gen_graph(kind: &str, n: usize);
  628|       |    fn gen_tube_poset(graph_json: &str);
  629|       |    fn gen_graph_associahedron(graph_json: &str);
  630|       |}
  631|       |
  632|       |// ===========================================================================
  633|       |// StripEnumerator: sliceable, streamable strip search
  634|       |// ===========================================================================
  635|       |
  636|       |#[derive(Clone, Copy, PartialEq)]
  637|       |enum Mode {
  638|       |    Exists,
  639|       |    Count,
  640|       |    Enumerate,
  641|       |}
  642|       |
  643|       |#[derive(Serialize)]
  644|       |struct StripOut {
  645|       |    layers: Vec<Vec<FaceId>>,
  646|       |    edges: Vec<(FaceId, FaceId)>,
  647|       |    #[serde(rename = "cyclicEdges")]
  648|       |    cyclic_edges: Vec<(FaceId, FaceId)>,
  649|       |}
  650|       |
  651|       |#[derive(Serialize)]
  652|       |struct StepOut {
  653|       |    strips: Vec<StripOut>,
  654|       |    count: usize,
  655|       |    done: bool,
  656|       |}
  657|       |
  658|       |/// Owns a lattice and a lazy iterator over its rhombic strips.
  659|       |///
  660|       |/// The lattice is heap-allocated and leaked so the iterator (which borrows
  661|       |/// it) can live alongside; `Drop` reclaims it after the iterator is gone.
  662|       |/// FaceIds in the output are node indices of the graph passed to `new`
  663|       |/// (faces are built in node order).
  664|       |#[wasm_bindgen]
  665|       |pub struct StripEnumerator {
  666|       |    lattice: *mut Lattice,
  667|       |    iter: Option<Box<dyn Iterator<Item = Strip>>>,
  668|       |    cyclic: bool,
  669|       |    mode: Mode,
  670|       |    count: usize,
  671|       |    done: bool,
  672|       |}
  673|       |
  674|       |#[wasm_bindgen]
  675|       |impl StripEnumerator {
  676|       |    /// `mode`: "exists" | "count" | "enumerate".
  677|       |    #[wasm_bindgen(constructor)]
  678|      0|    pub fn new(graph_json: &str, cyclic: bool, mode: &str) -> Result<StripEnumerator, JsValue> {
  679|      0|        Self::create(graph_json, cyclic, mode).map_err(|e| JsValue::from_str(&e))
  680|      0|    }
  681|       |
  682|       |    /// Advance the search for at most `budget_ms` milliseconds, collecting at
  683|       |    /// most `max_strips` strips (ignored in count mode). Returns JSON:
  684|       |    /// `{"strips": [...], "count": n, "done": bool}`.
  685|      0|    pub fn step(&mut self, budget_ms: f64, max_strips: usize) -> String {
  686|      0|        let mut out = StepOut { strips: vec![], count: self.count, done: self.done };
  687|      0|        if self.done {
  688|      0|            return serde_json::to_string(&out).unwrap();
  689|      0|        }
  690|       |
  691|      0|        let start = now_ms();
  692|       |        // SAFETY: see `create` — the lattice outlives every borrow taken here.
  693|      0|        let l: &Lattice = unsafe { &*self.lattice };
  694|      0|        let iter = self.iter.as_mut().expect("iterator present until done");
  695|       |
  696|       |        loop {
  697|      0|            match iter.next() {
  698|      0|                Some(strip) => {
  699|      0|                    self.count += 1;
  700|      0|                    match self.mode {
  701|      0|                        Mode::Count => {}
  702|       |                        Mode::Exists | Mode::Enumerate => {
  703|      0|                            let (edges, cyclic_edges) =
  704|      0|                                plotting::edges_strip(&strip, l, self.cyclic);
  705|      0|                            out.strips.push(StripOut { layers: strip, edges, cyclic_edges });
  706|      0|                            if self.mode == Mode::Exists {
  707|      0|                                self.done = true;
  708|      0|                                break;
  709|      0|                            }
  710|      0|                            if out.strips.len() >= max_strips.max(1) {
  711|      0|                                break;
  712|      0|                            }
  713|       |                        }
  714|       |                    }
  715|       |                }
  716|       |                None => {
  717|      0|                    self.done = true;
  718|      0|                    break;
  719|       |                }
  720|       |            }
  721|       |            // In count mode check the budget only every few iterations;
  722|       |            // Date.now() is cheap but not free.
  723|      0|            if (self.mode != Mode::Count || self.count % 256 == 0)
  724|      0|                && now_ms() - start >= budget_ms
  725|       |            {
  726|      0|                break;
  727|      0|            }
  728|       |        }
  729|       |
  730|      0|        if self.done {
  731|      0|            self.iter = None; // release the borrow eagerly
  732|      0|        }
  733|      0|        out.count = self.count;
  734|      0|        out.done = self.done;
  735|      0|        serde_json::to_string(&out).unwrap()
  736|      0|    }
  737|       |}
  738|       |
  739|       |impl StripEnumerator {
  740|      0|    fn create(graph_json: &str, cyclic: bool, mode: &str) -> Result<Self, String> {
  741|      0|        let mode = match mode {
  742|      0|            "exists" => Mode::Exists,
  743|      0|            "count" => Mode::Count,
  744|      0|            "enumerate" => Mode::Enumerate,
  745|      0|            m => return Err(format!("unknown mode '{}'", m)),
  746|       |        };
  747|      0|        let g = api::WireGraph::parse(graph_json)?;
  748|      0|        let faces = api::wire_to_faces(&g)?;
  749|       |
  750|      0|        let lattice: *mut Lattice = Box::into_raw(Box::new(Lattice::from_faces(faces)));
  751|       |        // SAFETY: the iterator borrows the leaked lattice; it is dropped
  752|       |        // before the lattice in `Drop`, and `lattice` is never moved.
  753|      0|        let iter: Box<dyn Iterator<Item = Strip>> =
  754|      0|            Box::new(rhombic::strips(unsafe { &*lattice }, cyclic));
  755|       |
  756|      0|        Ok(StripEnumerator { lattice, iter: Some(iter), cyclic, mode, count: 0, done: false })
  757|      0|    }
  758|       |}
  759|       |
  760|       |impl Drop for StripEnumerator {
  761|      0|    fn drop(&mut self) {
  762|      0|        self.iter = None; // the borrower goes first
  763|      0|        if !self.lattice.is_null() {
  764|      0|            // SAFETY: allocated with Box::into_raw in `create`, dropped once.
  765|      0|            unsafe { drop(Box::from_raw(self.lattice)) };
  766|      0|            self.lattice = std::ptr::null_mut();
  767|      0|        }
  768|      0|    }
  769|       |}
  770|       |
  771|       |#[cfg(target_arch = "wasm32")]
  772|       |pub(crate) fn now_ms() -> f64 {
  773|       |    js_sys::Date::now()
  774|       |}
  775|       |
  776|       |#[cfg(not(target_arch = "wasm32"))]
  777|      0|pub(crate) fn now_ms() -> f64 {
  778|       |    use std::time::{SystemTime, UNIX_EPOCH};
  779|      0|    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs_f64() * 1000.0
  780|      0|}
  781|       |
  782|       |#[cfg(test)]
  783|       |mod tests {
  784|       |    use super::*;
  785|       |
  786|       |    // Drive the real search path (parse -> faces -> rhombic::strips ->
  787|       |    // plotting::edges_strip) the way the Web Worker does, and check we get a strip with a
  788|       |    // non-empty, well-formed rhombic skeleton.
  789|       |    fn run(gen_json: &str, cyclic: bool) -> serde_json::Value {
  790|       |        let mut en = StripEnumerator::create(gen_json, cyclic, "enumerate")
  791|       |            .expect("enumerator builds");
  792|       |        let out = en.step(5000.0, 4);
  793|       |        serde_json::from_str(&out).expect("step returns JSON")
  794|       |    }
  795|       |
  796|       |    fn check_strip(v: &serde_json::Value, n_nodes: usize) {
  797|       |        let strips = v["strips"].as_array().expect("strips array");
  798|       |        assert!(!strips.is_empty(), "expected at least one strip");
  799|       |        let s = &strips[0];
  800|       |        let layers = s["layers"].as_array().expect("layers");
  801|       |        assert!(!layers.is_empty(), "strip has layers");
  802|       |        // Edge *content* comes from plotting::edges_strip (real in your crate;
  803|       |        // an empty stub here), so we don't assert it's non-empty. We do check
  804|       |        // that whatever edges appear are well-formed node indices.
  805|       |        let edges = s["edges"].as_array().expect("edges");
  806|       |        for e in edges.iter().chain(s["cyclicEdges"].as_array().unwrap()) {
  807|       |            let a = e[0].as_u64().unwrap() as usize;
  808|       |            let b = e[1].as_u64().unwrap() as usize;
  809|       |            assert!(a < n_nodes && b < n_nodes, "edge endpoints in range");
  810|       |            assert_ne!(a, b, "no self-loops");
  811|       |        }
  812|       |    }
  813|       |
  814|       |    #[test]
  815|       |    fn cube2_enumerates_valid_strip() {
  816|       |        // square face lattice: 9 faces (4 verts, 4 edges, 1 face)
  817|       |        let g = api::gen_cube(2).expect("gen_cube");
  818|       |        let n = api::WireGraph::parse(&g).unwrap().labels.len();
  819|       |        assert_eq!(n, 9);
  820|       |        check_strip(&run(&g, false), n);
  821|       |    }
  822|       |
  823|       |    #[test]
  824|       |    fn simplex3_enumerates_valid_strip() {
  825|       |        let g = api::gen_simplex(3).expect("gen_simplex");
  826|       |        let n = api::WireGraph::parse(&g).unwrap().labels.len();
  827|       |        check_strip(&run(&g, false), n);
  828|       |    }
  829|       |
  830|       |    #[test]
  831|       |    fn count_mode_matches_native_count_strips() {
  832|       |        // The browser's "count" mode drains the sequential iterator; it must
  833|       |        // agree with the native parallel count_strips on the same lattice.
  834|       |        let g = api::gen_cube(2).expect("gen_cube");
  835|       |        let faces = api::wire_to_faces(&api::WireGraph::parse(&g).unwrap()).unwrap();
  836|       |        let lat = Lattice::from_faces(faces);
  837|       |        let native = rhombic::count_strips(&lat, false);
  838|       |
  839|       |        let mut en = StripEnumerator::create(&g, false, "count").unwrap();
  840|       |        let mut guard = 0;
  841|       |        loop {
  842|       |            let v: serde_json::Value =
  843|       |                serde_json::from_str(&en.step(5000.0, 0)).unwrap();
  844|       |            if v["done"].as_bool().unwrap() {
  845|       |                assert_eq!(v["count"].as_u64().unwrap() as usize, native);
  846|       |                break;
  847|       |            }
  848|       |            guard += 1;
  849|       |            assert!(guard < 1000, "count did not terminate");
  850|       |        }
  851|       |    }
  852|       |}
