use serde::{Deserialize, Serialize};
use std::ops::{Add, Mul, Sub};

pub const NM_PER_MM: i64 = 1_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
pub struct Nm(pub i64);

impl Nm {
    pub fn from_mm(mm: f64) -> Self {
        Self((mm * NM_PER_MM as f64).round() as i64)
    }

    pub fn to_mm(self) -> f64 {
        self.0 as f64 / NM_PER_MM as f64
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct V2 {
    pub x: f64,
    pub y: f64,
}

impl V2 {
    pub const ZERO: Self = Self { x: 0.0, y: 0.0 };

    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    pub fn to_nm_pair(self) -> (i64, i64) {
        (Nm::from_mm(self.x).0, Nm::from_mm(self.y).0)
    }

    pub fn grid_key(self, tol_mm: f64) -> (i64, i64) {
        let inv = if tol_mm > 1e-6 { 1.0 / tol_mm } else { 1000.0 };
        ((self.x * inv).round() as i64, (self.y * inv).round() as i64)
    }

    pub fn dist(self, other: Self) -> f64 {
        ((self.x - other.x).powi(2) + (self.y - other.y).powi(2)).sqrt()
    }

    pub fn dist_sq(self, other: Self) -> f64 {
        (self.x - other.x).powi(2) + (self.y - other.y).powi(2)
    }

    pub fn len(self) -> f64 {
        (self.x * self.x + self.y * self.y).sqrt()
    }

    pub fn normalized(self) -> Self {
        let l = self.len();
        if l < 1e-12 {
            Self::ZERO
        } else {
            Self::new(self.x / l, self.y / l)
        }
    }

    pub fn perp(self) -> Self {
        Self::new(-self.y, self.x)
    }

    pub fn dot(self, rhs: Self) -> f64 {
        self.x * rhs.x + self.y * rhs.y
    }

    pub fn cross(self, rhs: Self) -> f64 {
        self.x * rhs.y - self.y * rhs.x
    }

    pub fn rotate_deg(self, deg: f64) -> Self {
        let rad = deg.to_radians();
        let (s, c) = rad.sin_cos();
        Self::new(self.x * c - self.y * s, self.x * s + self.y * c)
    }

    pub fn snap_to_grid(self, step: f64) -> Self {
        if step <= 1e-9 {
            return self;
        }
        Self::new((self.x / step).round() * step, (self.y / step).round() * step)
    }
}

impl Add for V2 {
    type Output = Self;
    fn add(self, rhs: Self) -> Self {
        Self::new(self.x + rhs.x, self.y + rhs.y)
    }
}

impl Sub for V2 {
    type Output = Self;
    fn sub(self, rhs: Self) -> Self {
        Self::new(self.x - rhs.x, self.y - rhs.y)
    }
}

impl Mul<f64> for V2 {
    type Output = Self;
    fn mul(self, rhs: f64) -> Self {
        Self::new(self.x * rhs, self.y * rhs)
    }
}

/// Transforms a point from KiCad lib_symbol local space (+Y up) into Schematic sheet space (+Y down).
pub fn sym_local_to_sheet(local: V2, at: V2, rot_deg: f64, mirror_x: bool, mirror_y: bool) -> V2 {
    let mut lx = local.x;
    let mut ly = local.y;
    if mirror_y {
        lx = -lx;
    }
    if mirror_x {
        ly = -ly;
    }
    let rad = rot_deg.to_radians();
    let (s, c) = rad.sin_cos();
    let rx = lx * c - ly * s;
    let ry = lx * s + ly * c;
    V2::new(at.x + rx, at.y - ry)
}

/// Transforms a point from KiCad footprint local space (+Y down, CCW angle in KiCad PCB) into Board space (+Y down).
pub fn fp_local_to_board(local: V2, fp_at: V2, fp_rot_deg: f64, flipped_back: bool) -> V2 {
    let mut ly = local.y;
    if flipped_back {
        ly = -ly;
    }
    let rad = (-fp_rot_deg).to_radians();
    let (s, c) = rad.sin_cos();
    let rx = local.x * c - ly * s;
    let ry = local.x * s + ly * c;
    V2::new(fp_at.x + rx, fp_at.y + ry)
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BBox {
    pub min: V2,
    pub max: V2,
}

impl Default for BBox {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl BBox {
    pub const EMPTY: Self = Self {
        min: V2::new(f64::INFINITY, f64::INFINITY),
        max: V2::new(f64::NEG_INFINITY, f64::NEG_INFINITY),
    };

    pub fn from_point(p: V2) -> Self {
        Self { min: p, max: p }
    }

    pub fn from_points(a: V2, b: V2) -> Self {
        Self {
            min: V2::new(a.x.min(b.x), a.y.min(b.y)),
            max: V2::new(a.x.max(b.x), a.y.max(b.y)),
        }
    }

    pub fn is_valid(&self) -> bool {
        self.min.x <= self.max.x && self.min.y <= self.max.y && self.min.x.is_finite()
    }

    pub fn include(&mut self, p: V2) {
        self.min.x = self.min.x.min(p.x);
        self.min.y = self.min.y.min(p.y);
        self.max.x = self.max.x.max(p.x);
        self.max.y = self.max.y.max(p.y);
    }

    pub fn union(mut self, other: Self) -> Self {
        if !other.is_valid() {
            return self;
        }
        if !self.is_valid() {
            return other;
        }
        self.include(other.min);
        self.include(other.max);
        self
    }

    pub fn expand(self, margin: f64) -> Self {
        if !self.is_valid() {
            return self;
        }
        Self {
            min: V2::new(self.min.x - margin, self.min.y - margin),
            max: V2::new(self.max.x + margin, self.max.y + margin),
        }
    }

    pub fn width(&self) -> f64 {
        if self.is_valid() { self.max.x - self.min.x } else { 0.0 }
    }

    pub fn height(&self) -> f64 {
        if self.is_valid() { self.max.y - self.min.y } else { 0.0 }
    }

    pub fn center(&self) -> V2 {
        if self.is_valid() {
            V2::new((self.min.x + self.max.x) * 0.5, (self.min.y + self.max.y) * 0.5)
        } else {
            V2::ZERO
        }
    }

    pub fn contains(&self, p: V2) -> bool {
        self.is_valid()
            && p.x >= self.min.x
            && p.x <= self.max.x
            && p.y >= self.min.y
            && p.y <= self.max.y
    }

    pub fn intersects(&self, other: &Self) -> bool {
        self.is_valid()
            && other.is_valid()
            && self.min.x <= other.max.x
            && self.max.x >= other.min.x
            && self.min.y <= other.max.y
            && self.max.y >= other.min.y
    }
}

pub fn point_to_segment_dist(p: V2, a: V2, b: V2) -> f64 {
    let ab = b - a;
    let len_sq = ab.x * ab.x + ab.y * ab.y;
    if len_sq < 1e-12 {
        return p.dist(a);
    }
    let t = ((p - a).dot(ab) / len_sq).clamp(0.0, 1.0);
    let proj = a + ab * t;
    p.dist(proj)
}

pub fn point_on_segment(p: V2, a: V2, b: V2, tol: f64) -> bool {
    point_to_segment_dist(p, a, b) <= tol
}

pub fn segments_properly_cross(a1: V2, a2: V2, b1: V2, b2: V2) -> Option<V2> {
    let r = a2 - a1;
    let s = b2 - b1;
    let denom = r.cross(s);
    if denom.abs() < 1e-9 {
        return None;
    }
    let qp = b1 - a1;
    let t = qp.cross(s) / denom;
    let u = qp.cross(r) / denom;
    let eps = 1e-4;
    if t > eps && t < 1.0 - eps && u > eps && u < 1.0 - eps {
        Some(a1 + r * t)
    } else {
        None
    }
}

pub fn segment_to_segment_dist(a1: V2, a2: V2, b1: V2, b2: V2) -> f64 {
    if segments_properly_cross(a1, a2, b1, b2).is_some() {
        return 0.0;
    }
    let d1 = point_to_segment_dist(a1, b1, b2);
    let d2 = point_to_segment_dist(a2, b1, b2);
    let d3 = point_to_segment_dist(b1, a1, a2);
    let d4 = point_to_segment_dist(b2, a1, a2);
    d1.min(d2).min(d3).min(d4)
}

/// Ray-casting polygon containment test (used for Zone copper pours and KiCad 10 Lasso Selection).
pub fn point_in_polygon(pt: V2, poly: &[V2]) -> bool {
    if poly.len() < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let pi = poly[i];
        let pj = poly[j];
        let intersects = ((pi.y > pt.y) != (pj.y > pt.y))
            && (pt.x < (pj.x - pi.x) * (pt.y - pi.y) / (pj.y - pi.y + 1e-18) + pi.x);
        if intersects {
            inside = !inside;
        }
        j = i;
    }
    inside
}

pub fn polygon_area(poly: &[V2]) -> f64 {
    if poly.len() < 3 {
        return 0.0;
    }
    let mut sum = 0.0;
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        sum += a.cross(b);
    }
    0.5 * sum.abs()
}

pub fn polygon_signed_area(poly: &[V2]) -> f64 {
    if poly.len() < 3 {
        return 0.0;
    }
    let mut sum = 0.0;
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        sum += a.cross(b);
    }
    0.5 * sum
}

/// Ear-clipping triangulator for arbitrary non-convex simple polygons (copper zone pours, custom pads, Gerber G36/G37 regions).
/// Returns triangle vertex index triples `[i0, i1, i2]` indexing directly into `poly`.
pub fn triangulate_polygon(poly: &[V2]) -> Vec<[u32; 3]> {
    let n = poly.len();
    if n < 3 {
        return Vec::new();
    }
    if n == 3 {
        return vec![[0, 1, 2]];
    }

    // Build deduplicated active vertex index ring
    let mut idxs: Vec<usize> = Vec::with_capacity(n);
    for i in 0..n {
        if idxs.last().is_none_or(|&prev| poly[prev].dist_sq(poly[i]) > 1e-10) {
            idxs.push(i);
        }
    }
    if idxs.len() >= 2 && poly[idxs[0]].dist_sq(poly[*idxs.last().unwrap()]) <= 1e-10 {
        idxs.pop();
    }
    if idxs.len() < 3 {
        return Vec::new();
    }

    let mut signed = 0.0;
    for i in 0..idxs.len() {
        let a = poly[idxs[i]];
        let b = poly[idxs[(i + 1) % idxs.len()]];
        signed += a.cross(b);
    }
    if signed < 0.0 {
        idxs.reverse();
    }

    let mut tris = Vec::with_capacity(idxs.len().saturating_sub(2));
    let mut guard = idxs.len() * idxs.len() + 16;

    while idxs.len() > 3 && guard > 0 {
        guard -= 1;
        let m = idxs.len();
        let mut ear_found = false;

        for k in 0..m {
            let i_prev = idxs[(k + m - 1) % m];
            let i_curr = idxs[k];
            let i_next = idxs[(k + 1) % m];

            let a = poly[i_prev];
            let b = poly[i_curr];
            let c = poly[i_next];

            let cross = (b - a).cross(c - a);
            if cross <= 1e-11 {
                continue;
            }

            let tri_bb = BBox {
                min: V2::new(a.x.min(b.x).min(c.x), a.y.min(b.y).min(c.y)),
                max: V2::new(a.x.max(b.x).max(c.x), a.y.max(b.y).max(c.y)),
            };

            let mut contains_other = false;
            for &other_idx in &idxs {
                if other_idx == i_prev || other_idx == i_curr || other_idx == i_next {
                    continue;
                }
                let p = poly[other_idx];
                if !tri_bb.contains(p) {
                    continue;
                }
                // Keyhole copper-pour bridges reuse coincident vertex positions; do not reject valid ears at shared bridge endpoints!
                if p.dist_sq(a) <= 1e-8 || p.dist_sq(b) <= 1e-8 || p.dist_sq(c) <= 1e-8 {
                    continue;
                }
                if point_in_triangle(p, a, b, c) {
                    contains_other = true;
                    break;
                }
            }

            if !contains_other {
                // Also ensure no polygon boundary edge slices across the diagonal chord (a -> c)!
                for j in 0..m {
                    let e0_idx = idxs[j];
                    let e1_idx = idxs[(j + 1) % m];
                    let e0 = poly[e0_idx];
                    let e1 = poly[e1_idx];
                    if e0.dist_sq(a) <= 1e-8
                        || e0.dist_sq(c) <= 1e-8
                        || e1.dist_sq(a) <= 1e-8
                        || e1.dist_sq(c) <= 1e-8
                    {
                        continue;
                    }
                    if segments_properly_cross(e0, e1, a, c).is_some() {
                        contains_other = true;
                        break;
                    }
                }
            }

            if !contains_other {
                tris.push([i_prev as u32, i_curr as u32, i_next as u32]);
                idxs.remove(k);
                ear_found = true;
                break;
            }
        }

        if !ear_found {
            // Pick smallest positive convex ear so degenerate keyhole slits never span across the board
            let mut best_k: Option<usize> = None;
            let mut smallest_cross = f64::INFINITY;
            for k in 0..m {
                let a = poly[idxs[(k + m - 1) % m]];
                let b = poly[idxs[k]];
                let c = poly[idxs[(k + 1) % m]];
                let cr = (b - a).cross(c - a);
                if cr > 1e-11 && cr < smallest_cross {
                    smallest_cross = cr;
                    best_k = Some(k);
                }
            }
            if let Some(k) = best_k {
                let i_prev = idxs[(k + m - 1) % m];
                let i_curr = idxs[k];
                let i_next = idxs[(k + 1) % m];
                tris.push([i_prev as u32, i_curr as u32, i_next as u32]);
                idxs.remove(k);
            } else {
                idxs.remove(0);
            }
        }
    }

    if idxs.len() == 3 {
        tris.push([idxs[0] as u32, idxs[1] as u32, idxs[2] as u32]);
    }
    tris
}

/// Exact Overlap-Free Even-Odd Trapezoidal Scanline Decomposer for keyhole copper zone pours (`filled_polygon`)
/// and Gerber X2 `G36/G37` regions. Splits along exact polygon vertex Y-levels and emits 100% disjoint sloped
/// trapezoids (`(vertices, triangles)`): zero overlapping diagonal alpha streaks AND zero stair-stepping at any zoom!
pub fn triangulate_zone_even_odd(poly: &[V2]) -> (Vec<V2>, Vec<[u32; 3]>) {
    if poly.len() < 3 {
        return (Vec::new(), Vec::new());
    }
    let mut bb = BBox::EMPTY;
    let mut y_levels: Vec<f64> = Vec::with_capacity(poly.len());
    for &p in poly {
        bb.include(p);
        y_levels.push(p.y);
    }
    if !bb.is_valid() || bb.width() < 1e-4 || bb.height() < 1e-4 {
        return (Vec::new(), Vec::new());
    }

    y_levels.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mut unique_ys: Vec<f64> = Vec::with_capacity(y_levels.len());
    for y in y_levels {
        if unique_ys.last().is_none_or(|&last| (y - last).abs() > 1e-5) {
            unique_ys.push(y);
        }
    }
    if unique_ys.len() < 2 {
        return (Vec::new(), Vec::new());
    }

    let mut verts: Vec<V2> = Vec::with_capacity(unique_ys.len() * 8);
    let mut tris: Vec<[u32; 3]> = Vec::with_capacity(unique_ys.len() * 4);
    let mut slab_edges: Vec<(f64, f64, f64)> = Vec::with_capacity(32); // (x_mid, x_top, x_bot)

    for pair in unique_ys.windows(2) {
        let y0 = pair[0];
        let y1 = pair[1];
        if y1 - y0 <= 1e-5 {
            continue;
        }
        let ym = 0.5 * (y0 + y1);

        slab_edges.clear();
        for i in 0..poly.len() {
            let a = poly[i];
            let b = poly[(i + 1) % poly.len()];
            if (a.y <= ym && b.y > ym) || (b.y <= ym && a.y > ym) {
                let inv_dy = 1.0 / (b.y - a.y);
                let dx = b.x - a.x;
                let xt = a.x + (y0 - a.y) * inv_dy * dx;
                let xb = a.x + (y1 - a.y) * inv_dy * dx;
                let xm = 0.5 * (xt + xb);
                slab_edges.push((xm, xt, xb));
            }
        }
        if slab_edges.len() < 2 {
            continue;
        }
        slab_edges.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

        let mut k = 0;
        while k + 1 < slab_edges.len() {
            let (_, xt_l, xb_l) = slab_edges[k];
            let (_, xt_r, xb_r) = slab_edges[k + 1];
            let xt0 = xt_l.min(xt_r);
            let xt1 = xt_l.max(xt_r);
            let xb0 = xb_l.min(xb_r);
            let xb1 = xb_l.max(xb_r);
            if (xt1 - xt0) + (xb1 - xb0) > 1e-4 {
                let base = verts.len() as u32;
                verts.push(V2::new(xt0, y0));
                verts.push(V2::new(xt1, y0));
                verts.push(V2::new(xb1, y1));
                verts.push(V2::new(xb0, y1));
                tris.push([base, base + 1, base + 2]);
                tris.push([base, base + 2, base + 3]);
            }
            k += 2;
        }
    }

    (verts, tris)
}

#[inline]
fn point_in_triangle(p: V2, a: V2, b: V2, c: V2) -> bool {
    let c1 = (b - a).cross(p - a);
    let c2 = (c - b).cross(p - b);
    let c3 = (a - c).cross(p - c);
    c1 >= -1e-10 && c2 >= -1e-10 && c3 >= -1e-10
}

/// Evaluates a 3-point circular arc (`start -> mid -> end`) into `steps + 1` smooth polyline points.
pub fn sample_3pt_arc(start: V2, mid: V2, end: V2, steps: usize) -> Vec<V2> {
    let steps = steps.max(4);
    let d = 2.0 * (start.x * (mid.y - end.y) + mid.x * (end.y - start.y) + end.x * (start.y - mid.y));
    if d.abs() < 1e-8 {
        return vec![start, mid, end];
    }
    let s2 = start.x * start.x + start.y * start.y;
    let m2 = mid.x * mid.x + mid.y * mid.y;
    let e2 = end.x * end.x + end.y * end.y;
    let ux = (s2 * (mid.y - end.y) + m2 * (end.y - start.y) + e2 * (start.y - mid.y)) / d;
    let uy = (s2 * (end.x - mid.x) + m2 * (start.x - end.x) + e2 * (mid.x - start.x)) / d;
    let center = V2::new(ux, uy);
    let radius = center.dist(start);
    if !radius.is_finite() || radius > 1e5 {
        return vec![start, mid, end];
    }

    let a_start = (start.y - center.y).atan2(start.x - center.x);
    let a_mid = (mid.y - center.y).atan2(mid.x - center.x);
    let a_end = (end.y - center.y).atan2(end.x - center.x);

    let norm_pos = |mut a: f64| -> f64 {
        while a < 0.0 {
            a += std::f64::consts::TAU;
        }
        while a >= std::f64::consts::TAU {
            a -= std::f64::consts::TAU;
        }
        a
    };
    let ccw_end = norm_pos(a_end - a_start);
    let ccw_mid = norm_pos(a_mid - a_start);
    let sweep = if ccw_mid <= ccw_end {
        ccw_end
    } else {
        ccw_end - std::f64::consts::TAU
    };

    (0..=steps)
        .map(|i| {
            let t = i as f64 / steps as f64;
            let ang = a_start + sweep * t;
            V2::new(center.x + radius * ang.cos(), center.y + radius * ang.sin())
        })
        .collect()
}

/// Generates local contour vertices for a rounded rectangle (or sharp rectangle when `r <= 0`).
pub fn rounded_rect_local_pts(w: f64, h: f64, corner_r: f64) -> Vec<V2> {
    let hw = (w * 0.5).max(0.01);
    let hh = (h * 0.5).max(0.01);
    let r = corner_r.clamp(0.0, hw.min(hh));
    if r < 1e-4 {
        return vec![
            V2::new(-hw, -hh),
            V2::new(hw, -hh),
            V2::new(hw, hh),
            V2::new(-hw, hh),
        ];
    }
    let mut pts = Vec::with_capacity(20);
    let corners = [
        (hw - r, hh - r, 0.0_f64),
        (-hw + r, hh - r, std::f64::consts::FRAC_PI_2),
        (-hw + r, -hh + r, std::f64::consts::PI),
        (hw - r, -hh + r, 3.0 * std::f64::consts::FRAC_PI_2),
    ];
    for (cx, cy, a0) in corners {
        for s in 0..=4 {
            let ang = a0 + (s as f64 / 4.0) * std::f64::consts::FRAC_PI_2;
            pts.push(V2::new(cx + r * ang.cos(), cy + r * ang.sin()));
        }
    }
    pts
}

/// Generates local contour vertices for a stadium / oblong oval pad (`w × h`).
pub fn oval_capsule_local_pts(w: f64, h: f64) -> Vec<V2> {
    rounded_rect_local_pts(w, h, 0.5 * w.min(h))
}

/// Precision Hershey/Newstroke-style CAD vector stroke generator in world millimeters (`+Y` down).
/// Used for manufacturer-compliant Gerber X2 silkscreen/copper legends and zoomed CAD vector text.
pub fn cad_vector_text_segments(
    text: &str,
    origin: V2,
    height_mm: f64,
    angle_deg: f64,
    mirrored_x: bool,
    centered: bool,
) -> Vec<(V2, V2)> {
    let clean = text.replace("Âµ", "u").replace('µ', "u").replace('Ω', "R");
    let chars: Vec<char> = clean.chars().collect();
    if chars.is_empty() || height_mm <= 0.01 {
        return Vec::new();
    }
    let h = height_mm;
    let glyph_w = h * 0.68;
    let adv = h * 0.86;
    let total_w = (chars.len() as f64 - 1.0) * adv + glyph_w;
    let start_x = if centered { -0.5 * total_w } else { 0.0 };
    let start_y = if centered { -0.5 * h } else { -h };

    let rad = (-angle_deg).to_radians();
    let (sn, cs) = rad.sin_cos();
    let xform = |mut lx: f64, ly: f64| -> V2 {
        if mirrored_x {
            lx = -lx;
        }
        let rx = lx * cs - ly * sn;
        let ry = lx * sn + ly * cs;
        V2::new(origin.x + rx, origin.y + ry)
    };

    let mut out = Vec::with_capacity(chars.len() * 6);
    for (idx, ch) in chars.into_iter().enumerate() {
        let gx = start_x + idx as f64 * adv;
        for &(a, b) in cad_glyph_strokes(ch) {
            let p0 = xform(gx + a[0] as f64 * glyph_w, start_y + a[1] as f64 * h);
            let p1 = xform(gx + b[0] as f64 * glyph_w, start_y + b[1] as f64 * h);
            out.push((p0, p1));
        }
    }
    out
}

pub fn cad_glyph_strokes(ch: char) -> &'static [([f32; 2], [f32; 2])] {
    match ch {
        'a'..='z' => cad_glyph_strokes(ch.to_ascii_uppercase()),
        'A' => &[([0.08, 1.0], [0.5, 0.0]), ([0.5, 0.0], [0.92, 1.0]), ([0.22, 0.64], [0.78, 0.64])],
        'B' => &[
            ([0.12, 0.0], [0.12, 1.0]), ([0.12, 0.0], [0.68, 0.0]), ([0.68, 0.0], [0.86, 0.14]),
            ([0.86, 0.14], [0.86, 0.34]), ([0.86, 0.34], [0.68, 0.48]), ([0.12, 0.48], [0.72, 0.48]),
            ([0.72, 0.48], [0.9, 0.64]), ([0.9, 0.64], [0.9, 0.86]), ([0.9, 0.86], [0.7, 1.0]), ([0.7, 1.0], [0.12, 1.0]),
        ],
        'C' => &[
            ([0.88, 0.18], [0.7, 0.0]), ([0.7, 0.0], [0.3, 0.0]), ([0.3, 0.0], [0.1, 0.22]),
            ([0.1, 0.22], [0.1, 0.78]), ([0.1, 0.78], [0.3, 1.0]), ([0.3, 1.0], [0.7, 1.0]), ([0.7, 1.0], [0.88, 0.82]),
        ],
        'D' => &[
            ([0.12, 0.0], [0.12, 1.0]), ([0.12, 0.0], [0.64, 0.0]), ([0.64, 0.0], [0.88, 0.24]),
            ([0.88, 0.24], [0.88, 0.76]), ([0.88, 0.76], [0.64, 1.0]), ([0.64, 1.0], [0.12, 1.0]),
        ],
        'E' => &[([0.86, 0.0], [0.12, 0.0]), ([0.12, 0.0], [0.12, 1.0]), ([0.12, 0.48], [0.72, 0.48]), ([0.12, 1.0], [0.86, 1.0])],
        'F' => &[([0.86, 0.0], [0.12, 0.0]), ([0.12, 0.0], [0.12, 1.0]), ([0.12, 0.48], [0.72, 0.48])],
        'G' => &[
            ([0.88, 0.18], [0.7, 0.0]), ([0.7, 0.0], [0.3, 0.0]), ([0.3, 0.0], [0.1, 0.24]),
            ([0.1, 0.24], [0.1, 0.78]), ([0.1, 0.78], [0.3, 1.0]), ([0.3, 1.0], [0.86, 1.0]),
            ([0.86, 1.0], [0.86, 0.54]), ([0.54, 0.54], [0.88, 0.54]),
        ],
        'H' => &[([0.14, 0.0], [0.14, 1.0]), ([0.86, 0.0], [0.86, 1.0]), ([0.14, 0.48], [0.86, 0.48])],
        'I' => &[([0.28, 0.0], [0.72, 0.0]), ([0.5, 0.0], [0.5, 1.0]), ([0.28, 1.0], [0.72, 1.0])],
        'J' => &[([0.78, 0.0], [0.78, 0.78]), ([0.78, 0.78], [0.56, 1.0]), ([0.56, 1.0], [0.28, 1.0]), ([0.28, 1.0], [0.12, 0.8])],
        'K' => &[([0.14, 0.0], [0.14, 1.0]), ([0.86, 0.0], [0.14, 0.54]), ([0.36, 0.38], [0.88, 1.0])],
        'L' => &[([0.14, 0.0], [0.14, 1.0]), ([0.14, 1.0], [0.86, 1.0])],
        'M' => &[([0.1, 1.0], [0.1, 0.0]), ([0.1, 0.0], [0.5, 0.58]), ([0.5, 0.58], [0.9, 0.0]), ([0.9, 0.0], [0.9, 1.0])],
        'N' => &[([0.14, 1.0], [0.14, 0.0]), ([0.14, 0.0], [0.86, 1.0]), ([0.86, 1.0], [0.86, 0.0])],
        'O' => &[
            ([0.3, 0.0], [0.7, 0.0]), ([0.7, 0.0], [0.9, 0.24]), ([0.9, 0.24], [0.9, 0.76]),
            ([0.9, 0.76], [0.7, 1.0]), ([0.7, 1.0], [0.3, 1.0]), ([0.3, 1.0], [0.1, 0.76]),
            ([0.1, 0.76], [0.1, 0.24]), ([0.1, 0.24], [0.3, 0.0]),
        ],
        'P' => &[
            ([0.14, 1.0], [0.14, 0.0]), ([0.14, 0.0], [0.7, 0.0]), ([0.7, 0.0], [0.88, 0.16]),
            ([0.88, 0.16], [0.88, 0.36]), ([0.88, 0.36], [0.7, 0.52]), ([0.7, 0.52], [0.14, 0.52]),
        ],
        'Q' => &[
            ([0.3, 0.0], [0.7, 0.0]), ([0.7, 0.0], [0.9, 0.24]), ([0.9, 0.24], [0.9, 0.76]),
            ([0.9, 0.76], [0.7, 1.0]), ([0.7, 1.0], [0.3, 1.0]), ([0.3, 1.0], [0.1, 0.76]),
            ([0.1, 0.76], [0.1, 0.24]), ([0.1, 0.24], [0.3, 0.0]), ([0.56, 0.68], [0.94, 1.04]),
        ],
        'R' => &[
            ([0.14, 1.0], [0.14, 0.0]), ([0.14, 0.0], [0.7, 0.0]), ([0.7, 0.0], [0.88, 0.16]),
            ([0.88, 0.16], [0.88, 0.34]), ([0.88, 0.34], [0.7, 0.5]), ([0.7, 0.5], [0.14, 0.5]),
            ([0.52, 0.5], [0.88, 1.0]),
        ],
        'S' => &[
            ([0.86, 0.16], [0.68, 0.0]), ([0.68, 0.0], [0.28, 0.0]), ([0.28, 0.0], [0.12, 0.16]),
            ([0.12, 0.16], [0.12, 0.34]), ([0.12, 0.34], [0.28, 0.48]), ([0.28, 0.48], [0.72, 0.52]),
            ([0.72, 0.52], [0.88, 0.68]), ([0.88, 0.68], [0.88, 0.86]), ([0.88, 0.86], [0.7, 1.0]),
            ([0.7, 1.0], [0.28, 1.0]), ([0.28, 1.0], [0.12, 0.84]),
        ],
        'T' => &[([0.08, 0.0], [0.92, 0.0]), ([0.5, 0.0], [0.5, 1.0])],
        'U' => &[
            ([0.14, 0.0], [0.14, 0.78]), ([0.14, 0.78], [0.32, 1.0]), ([0.32, 1.0], [0.68, 1.0]),
            ([0.68, 1.0], [0.86, 0.78]), ([0.86, 0.78], [0.86, 0.0]),
        ],
        'V' => &[([0.1, 0.0], [0.5, 1.0]), ([0.5, 1.0], [0.9, 0.0])],
        'W' => &[([0.06, 0.0], [0.26, 1.0]), ([0.26, 1.0], [0.5, 0.42]), ([0.5, 0.42], [0.74, 1.0]), ([0.74, 1.0], [0.94, 0.0])],
        'X' => &[([0.12, 0.0], [0.88, 1.0]), ([0.88, 0.0], [0.12, 1.0])],
        'Y' => &[([0.12, 0.0], [0.5, 0.5]), ([0.88, 0.0], [0.5, 0.5]), ([0.5, 0.5], [0.5, 1.0])],
        'Z' => &[([0.12, 0.0], [0.88, 0.0]), ([0.88, 0.0], [0.12, 1.0]), ([0.12, 1.0], [0.88, 1.0])],
        '0' => &[
            ([0.3, 0.0], [0.7, 0.0]), ([0.7, 0.0], [0.88, 0.22]), ([0.88, 0.22], [0.88, 0.78]),
            ([0.88, 0.78], [0.7, 1.0]), ([0.7, 1.0], [0.3, 1.0]), ([0.3, 1.0], [0.12, 0.78]),
            ([0.12, 0.78], [0.12, 0.22]), ([0.12, 0.22], [0.3, 0.0]), ([0.22, 0.82], [0.78, 0.18]),
        ],
        '1' => &[([0.26, 0.22], [0.52, 0.0]), ([0.52, 0.0], [0.52, 1.0]), ([0.24, 1.0], [0.78, 1.0])],
        '2' => &[
            ([0.14, 0.22], [0.32, 0.0]), ([0.32, 0.0], [0.7, 0.0]), ([0.7, 0.0], [0.88, 0.18]),
            ([0.88, 0.18], [0.88, 0.38]), ([0.88, 0.38], [0.12, 1.0]), ([0.12, 1.0], [0.88, 1.0]),
        ],
        '3' => &[
            ([0.16, 0.14], [0.32, 0.0]), ([0.32, 0.0], [0.72, 0.0]), ([0.72, 0.0], [0.86, 0.18]),
            ([0.86, 0.18], [0.86, 0.34]), ([0.86, 0.34], [0.68, 0.48]), ([0.42, 0.48], [0.68, 0.48]),
            ([0.68, 0.48], [0.88, 0.66]), ([0.88, 0.66], [0.88, 0.84]), ([0.88, 0.84], [0.7, 1.0]),
            ([0.7, 1.0], [0.3, 1.0]), ([0.3, 1.0], [0.14, 0.84]),
        ],
        '4' => &[([0.72, 1.0], [0.72, 0.0]), ([0.72, 0.0], [0.1, 0.66]), ([0.1, 0.66], [0.92, 0.66])],
        '5' => &[
            ([0.84, 0.0], [0.18, 0.0]), ([0.18, 0.0], [0.14, 0.46]), ([0.14, 0.46], [0.68, 0.42]),
            ([0.68, 0.42], [0.88, 0.58]), ([0.88, 0.58], [0.88, 0.84]), ([0.88, 0.84], [0.68, 1.0]),
            ([0.68, 1.0], [0.28, 1.0]), ([0.28, 1.0], [0.12, 0.84]),
        ],
        '6' => &[
            ([0.8, 0.12], [0.64, 0.0]), ([0.64, 0.0], [0.32, 0.0]), ([0.32, 0.0], [0.12, 0.28]),
            ([0.12, 0.28], [0.12, 0.8]), ([0.12, 0.8], [0.3, 1.0]), ([0.3, 1.0], [0.7, 1.0]),
            ([0.7, 1.0], [0.88, 0.8]), ([0.88, 0.8], [0.88, 0.62]), ([0.88, 0.62], [0.68, 0.46]),
            ([0.68, 0.46], [0.12, 0.52]),
        ],
        '7' => &[([0.12, 0.0], [0.88, 0.0]), ([0.88, 0.0], [0.36, 1.0])],
        '8' => &[
            ([0.3, 0.0], [0.7, 0.0]), ([0.7, 0.0], [0.86, 0.16]), ([0.86, 0.16], [0.86, 0.34]),
            ([0.86, 0.34], [0.7, 0.48]), ([0.7, 0.48], [0.3, 0.48]), ([0.3, 0.48], [0.14, 0.34]),
            ([0.14, 0.34], [0.14, 0.16]), ([0.14, 0.16], [0.3, 0.0]), ([0.3, 0.48], [0.12, 0.64]),
            ([0.12, 0.64], [0.12, 0.84]), ([0.12, 0.84], [0.3, 1.0]), ([0.3, 1.0], [0.7, 1.0]),
            ([0.7, 1.0], [0.88, 0.84]), ([0.88, 0.84], [0.88, 0.64]), ([0.88, 0.64], [0.7, 0.48]),
        ],
        '9' => &[
            ([0.88, 0.46], [0.32, 0.52]), ([0.32, 0.52], [0.12, 0.36]), ([0.12, 0.36], [0.12, 0.18]),
            ([0.12, 0.18], [0.3, 0.0]), ([0.3, 0.0], [0.7, 0.0]), ([0.7, 0.0], [0.88, 0.2]),
            ([0.88, 0.2], [0.88, 0.76]), ([0.88, 0.76], [0.68, 1.0]), ([0.68, 1.0], [0.28, 1.0]),
        ],
        '-' => &[([0.18, 0.5], [0.82, 0.5])],
        '+' => &[([0.16, 0.5], [0.84, 0.5]), ([0.5, 0.18], [0.5, 0.82])],
        '_' => &[([0.08, 1.0], [0.92, 1.0])],
        '.' | ',' => &[([0.44, 0.88], [0.56, 0.88]), ([0.56, 0.88], [0.56, 1.0]), ([0.56, 1.0], [0.44, 1.0]), ([0.44, 1.0], [0.44, 0.88])],
        ':' => &[([0.45, 0.28], [0.55, 0.35]), ([0.45, 0.78], [0.55, 0.85])],
        '/' => &[([0.84, 0.0], [0.16, 1.0])],
        '(' => &[([0.66, 0.0], [0.36, 0.32]), ([0.36, 0.32], [0.36, 0.68]), ([0.36, 0.68], [0.66, 1.0])],
        ')' => &[([0.34, 0.0], [0.64, 0.32]), ([0.64, 0.32], [0.64, 0.68]), ([0.64, 0.68], [0.34, 1.0])],
        '~' => &[([0.12, 0.56], [0.36, 0.38]), ([0.36, 0.38], [0.64, 0.62]), ([0.64, 0.62], [0.88, 0.44])],
        '#' => &[([0.32, 0.1], [0.28, 0.9]), ([0.72, 0.1], [0.68, 0.9]), ([0.12, 0.36], [0.88, 0.36]), ([0.12, 0.64], [0.88, 0.64])],
        '*' => &[([0.2, 0.24], [0.8, 0.76]), ([0.8, 0.24], [0.2, 0.76]), ([0.5, 0.14], [0.5, 0.86])],
        _ => &[],
    }
}
