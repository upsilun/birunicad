use biruni_engine::geom::{BBox, V2, point_to_segment_dist};
use biruni_engine::pcb::{PcbBoard, RatsnestLine, TrackSegment, Via, ViaKind};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutorouteOptions {
    pub grid_step_mm: f64,
    pub track_width_mm: f64,
    pub clearance_mm: f64,
    pub via_diameter_mm: f64,
    pub via_drill_mm: f64,
    pub allow_vias: bool,
    pub only_nets: Option<Vec<String>>,
    pub max_nets: usize,
}

impl Default for AutorouteOptions {
    fn default() -> Self {
        Self {
            grid_step_mm: 0.5,
            track_width_mm: 0.25,
            clearance_mm: 0.2,
            via_diameter_mm: 0.6,
            via_drill_mm: 0.3,
            allow_vias: true,
            only_nets: None,
            max_nets: 250,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutorouteResult {
    pub routed_connections: usize,
    pub failed_connections: usize,
    pub failed_nets: Vec<String>,
    pub added_tracks: Vec<TrackSegment>,
    pub added_vias: Vec<Via>,
    pub total_routed_length_mm: f64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct AStarNode {
    f_cost: i64,
    g_cost: i64,
    idx: usize,
}

impl Ord for AStarNode {
    fn cmp(&self, other: &Self) -> Ordering {
        other.f_cost.cmp(&self.f_cost)
    }
}

impl PartialOrd for AStarNode {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Multi-layer octilinear (0°/45°/90°) A* batch autorouter with obstacle clearance halos & via insertion.
pub fn autoroute_board(pcb: &PcbBoard, opts: &AutorouteOptions) -> AutorouteResult {
    let mut airwires = pcb.compute_ratsnest();
    if let Some(filter) = &opts.only_nets {
        airwires.retain(|aw| filter.iter().any(|f| f == &aw.net_name));
    }

    // Prioritize short & high-speed/differential connections first so short local links don't get boxed out
    airwires.sort_by(|a, b| {
        let da = a.from.dist(a.to);
        let db = b.from.dist(b.to);
        da.partial_cmp(&db).unwrap_or(Ordering::Equal)
    });

    if airwires.is_empty() {
        return AutorouteResult {
            routed_connections: 0,
            failed_connections: 0,
            failed_nets: Vec::new(),
            added_tracks: Vec::new(),
            added_vias: Vec::new(),
            total_routed_length_mm: 0.0,
        };
    }

    let bb = pcb.outline_bbox().expand(2.0);
    let step = opts.grid_step_mm.max(0.25);
    let nx = ((bb.width() / step).ceil() as usize + 1).clamp(8, 320);
    let ny = ((bb.height() / step).ceil() as usize + 1).clamp(8, 320);
    let layers = pcb.copper_layers();
    let nl = if opts.allow_vias {
        layers.len().max(1)
    } else {
        1
    };

    // Grid cell stores 0 = free, or u32::MAX = multi-net boundary, or net_id owning the copper halo
    let total_cells = nl * ny * nx;
    let mut owner = vec![0u32; total_cells];
    let halo = 0.5 * opts.track_width_mm + opts.clearance_mm;

    let mark_disc = |owner: &mut [u32], li: usize, center: V2, rad: f64, nid: u32| {
        let min_gx = (((center.x - rad - bb.min.x) / step).floor() as isize).max(0) as usize;
        let max_gx = (((center.x + rad - bb.min.x) / step).ceil() as isize).min(nx as isize - 1).max(0) as usize;
        let min_gy = (((center.y - rad - bb.min.y) / step).floor() as isize).max(0) as usize;
        let max_gy = (((center.y + rad - bb.min.y) / step).ceil() as isize).min(ny as isize - 1).max(0) as usize;
        for gy in min_gy..=max_gy {
            let py = bb.min.y + gy as f64 * step;
            for gx in min_gx..=max_gx {
                let px = bb.min.x + gx as f64 * step;
                if V2::new(px, py).dist(center) <= rad {
                    let cell = (li * ny + gy) * nx + gx;
                    if owner[cell] == 0 || owner[cell] == nid {
                        owner[cell] = nid;
                    } else {
                        owner[cell] = u32::MAX;
                    }
                }
            }
        }
    };

    let mark_seg = |owner: &mut [u32], li: usize, a: V2, b: V2, rad: f64, nid: u32| {
        let sbb = BBox::from_points(a, b).expand(rad);
        let min_gx = (((sbb.min.x - bb.min.x) / step).floor() as isize).max(0) as usize;
        let max_gx = (((sbb.max.x - bb.min.x) / step).ceil() as isize).min(nx as isize - 1).max(0) as usize;
        let min_gy = (((sbb.min.y - bb.min.y) / step).floor() as isize).max(0) as usize;
        let max_gy = (((sbb.max.y - bb.min.y) / step).ceil() as isize).min(ny as isize - 1).max(0) as usize;
        for gy in min_gy..=max_gy {
            let py = bb.min.y + gy as f64 * step;
            for gx in min_gx..=max_gx {
                let px = bb.min.x + gx as f64 * step;
                if point_to_segment_dist(V2::new(px, py), a, b) <= rad {
                    let cell = (li * ny + gy) * nx + gx;
                    if owner[cell] == 0 || owner[cell] == nid {
                        owner[cell] = nid;
                    } else {
                        owner[cell] = u32::MAX;
                    }
                }
            }
        }
    };

    for fp in &pcb.footprints {
        if fp.dnp {
            continue;
        }
        for pad in &fp.pads {
            let ppos = fp.pad_board_pos(pad);
            let rad = 0.5 * pad.size.x.max(pad.size.y) + halo;
            let nid = if pad.net_id == 0 { u32::MAX } else { pad.net_id };
            for (li, lname) in layers.iter().take(nl).enumerate() {
                if pad.matches_copper_layer(lname, fp.is_back()) {
                    mark_disc(&mut owner, li, ppos, rad, nid);
                }
            }
        }
    }

    for t in &pcb.tracks {
        if let Some(li) = layers.iter().take(nl).position(|l| l == &t.layer) {
            let nid = if t.net_id == 0 { u32::MAX } else { t.net_id };
            mark_seg(&mut owner, li, t.start, t.end, 0.5 * t.width + halo, nid);
        }
    }

    for v in &pcb.vias {
        let nid = if v.net_id == 0 { u32::MAX } else { v.net_id };
        for li in 0..nl {
            mark_disc(&mut owner, li, v.at, 0.5 * v.size + halo, nid);
        }
    }

    let mut added_tracks = Vec::new();
    let mut added_vias = Vec::new();
    let mut routed_connections = 0usize;
    let mut failed_connections = 0usize;
    let mut failed_nets = Vec::new();
    let mut total_routed_length_mm = 0.0;

    for aw in airwires.iter().take(opts.max_nets) {
        if let Some((segs, vias)) = route_one_airwire(
            aw,
            &bb,
            step,
            nx,
            ny,
            nl,
            &layers,
            &owner,
            opts,
        ) {
            for s in &segs {
                total_routed_length_mm += s.start.dist(s.end);
                if let Some(li) = layers.iter().take(nl).position(|l| l == &s.layer) {
                    mark_seg(&mut owner, li, s.start, s.end, 0.5 * s.width + halo, s.net_id);
                }
            }
            for v in &vias {
                for li in 0..nl {
                    mark_disc(&mut owner, li, v.at, 0.5 * v.size + halo, v.net_id);
                }
            }
            added_tracks.extend(segs);
            added_vias.extend(vias);
            routed_connections += 1;
        } else {
            failed_connections += 1;
            if !failed_nets.contains(&aw.net_name) {
                failed_nets.push(aw.net_name.clone());
            }
        }
    }

    AutorouteResult {
        routed_connections,
        failed_connections,
        failed_nets,
        added_tracks,
        added_vias,
        total_routed_length_mm,
    }
}

#[allow(clippy::too_many_arguments)]
fn route_one_airwire(
    aw: &RatsnestLine,
    bb: &BBox,
    step: f64,
    nx: usize,
    ny: usize,
    nl: usize,
    layers: &[String],
    owner: &[u32],
    opts: &AutorouteOptions,
) -> Option<(Vec<TrackSegment>, Vec<Via>)> {
    let sx = (((aw.from.x - bb.min.x) / step).round() as isize).clamp(0, nx as isize - 1) as usize;
    let sy = (((aw.from.y - bb.min.y) / step).round() as isize).clamp(0, ny as isize - 1) as usize;
    let tx = (((aw.to.x - bb.min.x) / step).round() as isize).clamp(0, nx as isize - 1) as usize;
    let ty = (((aw.to.y - bb.min.y) / step).round() as isize).clamp(0, ny as isize - 1) as usize;

    let start_idx = sy * nx + sx; // start on layer 0 (or through-hole reaches any layer)
    let mut g_best: HashMap<usize, i64> = HashMap::new();
    let mut came_from: HashMap<usize, usize> = HashMap::new();
    let mut open = BinaryHeap::new();

    let heuristic = |gx: usize, gy: usize| -> i64 {
        let dx = gx.abs_diff(tx) as i64;
        let dy = gy.abs_diff(ty) as i64;
        let diag = dx.min(dy);
        let straight = dx.max(dy) - diag;
        diag * 141 + straight * 100
    };

    for li in 0..nl {
        let idx = (li * ny + sy) * nx + sx;
        if owner[idx] == 0 || owner[idx] == aw.net_id {
            g_best.insert(idx, 0);
            open.push(AStarNode {
                f_cost: heuristic(sx, sy),
                g_cost: 0,
                idx,
            });
        }
    }
    if open.is_empty() {
        g_best.insert(start_idx, 0);
        open.push(AStarNode {
            f_cost: heuristic(sx, sy),
            g_cost: 0,
            idx: start_idx,
        });
    }

    let dirs: [(isize, isize, i64); 8] = [
        (1, 0, 100),
        (-1, 0, 100),
        (0, 1, 100),
        (0, -1, 100),
        (1, 1, 141),
        (1, -1, 141),
        (-1, 1, 141),
        (-1, -1, 141),
    ];

    let mut goal_idx: Option<usize> = None;
    let mut expansions = 0usize;
    let max_expansions = 45_000usize;

    while let Some(cur) = open.pop() {
        expansions += 1;
        if expansions > max_expansions {
            break;
        }
        let li = cur.idx / (ny * nx);
        let rem = cur.idx % (ny * nx);
        let gy = rem / nx;
        let gx = rem % nx;

        if gx == tx && gy == ty {
            goal_idx = Some(cur.idx);
            break;
        }
        if cur.g_cost > *g_best.get(&cur.idx).unwrap_or(&i64::MAX) {
            continue;
        }

        for &(ox, oy, move_cost) in &dirs {
            let ngx = gx as isize + ox;
            let ngy = gy as isize + oy;
            if ngx < 0 || ngy < 0 || ngx >= nx as isize || ngy >= ny as isize {
                continue;
            }
            let (ugx, ugy) = (ngx as usize, ngy as usize);
            let nidx = (li * ny + ugy) * nx + ugx;
            let cell_owner = owner[nidx];
            let near_terminal = (ugx.abs_diff(sx) <= 1 && ugy.abs_diff(sy) <= 1)
                || (ugx.abs_diff(tx) <= 1 && ugy.abs_diff(ty) <= 1);
            if cell_owner != 0 && cell_owner != aw.net_id && !near_terminal {
                continue;
            }
            // Prefer H on layer 0, V on layer 1 softly for Manhattan/octilinear cleanliness
            let layer_bias = if (li % 2 == 0 && oy != 0 && ox == 0) || (li % 2 == 1 && ox != 0 && oy == 0) {
                8
            } else {
                0
            };
            let ng = cur.g_cost + move_cost + layer_bias;
            if ng < *g_best.get(&nidx).unwrap_or(&i64::MAX) {
                g_best.insert(nidx, ng);
                came_from.insert(nidx, cur.idx);
                open.push(AStarNode {
                    f_cost: ng + heuristic(ugx, ugy),
                    g_cost: ng,
                    idx: nidx,
                });
            }
        }

        // Via transitions to other copper layers
        if nl > 1 {
            for nli in 0..nl {
                if nli == li {
                    continue;
                }
                let nidx = (nli * ny + gy) * nx + gx;
                let cell_owner = owner[nidx];
                if cell_owner != 0 && cell_owner != aw.net_id {
                    continue;
                }
                let via_cost = 650;
                let ng = cur.g_cost + via_cost;
                if ng < *g_best.get(&nidx).unwrap_or(&i64::MAX) {
                    g_best.insert(nidx, ng);
                    came_from.insert(nidx, cur.idx);
                    open.push(AStarNode {
                        f_cost: ng + heuristic(gx, gy),
                        g_cost: ng,
                        idx: nidx,
                    });
                }
            }
        }
    }

    let end_idx = goal_idx?;
    let mut path_indices = vec![end_idx];
    let mut cur = end_idx;
    while let Some(&prev) = came_from.get(&cur) {
        path_indices.push(prev);
        cur = prev;
    }
    path_indices.reverse();

    // Reconstruct physical coordinates and collapse collinear grid steps
    let to_pt = |idx: usize| -> (usize, V2) {
        let li = idx / (ny * nx);
        let rem = idx % (ny * nx);
        let gy = rem / nx;
        let gx = rem % nx;
        (
            li,
            V2::new(bb.min.x + gx as f64 * step, bb.min.y + gy as f64 * step),
        )
    };

    let mut raw_pts: Vec<(usize, V2)> = path_indices.into_iter().map(to_pt).collect();
    if let Some(first) = raw_pts.first_mut() {
        first.1 = aw.from;
    }
    if let Some(last) = raw_pts.last_mut() {
        last.1 = aw.to;
    }

    let mut vias = Vec::new();
    let mut segments = Vec::new();
    let mut i = 0usize;
    while i + 1 < raw_pts.len() {
        let (l_cur, p_start) = raw_pts[i];
        let (l_next, _) = raw_pts[i + 1];
        if l_cur != l_next {
            vias.push(Via {
                uuid: Uuid::new_v4().to_string(),
                kind: ViaKind::Through,
                at: p_start,
                size: opts.via_diameter_mm,
                drill: opts.via_drill_mm,
                layers: (
                    layers.first().cloned().unwrap_or_else(|| "F.Cu".into()),
                    layers.last().cloned().unwrap_or_else(|| "B.Cu".into()),
                ),
                net_id: aw.net_id,
                raw_sexpr: None,
                dirty: true,
            });
            i += 1;
            continue;
        }
        let dir0 = (raw_pts[i + 1].1 - p_start).normalized();
        let mut j = i + 1;
        while j + 1 < raw_pts.len() && raw_pts[j + 1].0 == l_cur {
            let d_next = (raw_pts[j + 1].1 - raw_pts[j].1).normalized();
            if dir0.dot(d_next) > 0.999 {
                j += 1;
            } else {
                break;
            }
        }
        let p_end = raw_pts[j].1;
        if p_start.dist(p_end) > 1e-4 {
            segments.push(TrackSegment {
                uuid: Uuid::new_v4().to_string(),
                start: p_start,
                end: p_end,
                width: opts.track_width_mm,
                layer: layers[l_cur].clone(),
                net_id: aw.net_id,
                raw_sexpr: None,
                dirty: true,
            });
        }
        i = j;
    }

    Some((segments, vias))
}
