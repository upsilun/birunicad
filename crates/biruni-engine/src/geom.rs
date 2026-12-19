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
