//! Plushy RForge icons: filled, rounded, soft glyphs drawn with epaint —
//! the counterpoint to the Tabler outline set (assets/tabler), with the
//! same footprint ([`paint`] takes the same arguments) so call sites swap
//! one for the other without thinking. Two tones per glyph: the caller's
//! tint for the body, a white-lit shade for the top-left highlight — works
//! on light and dark chrome alike. Anything not in this set falls back to
//! the Tabler set untouched, so nothing breaks mid-migration.
//!
//! Coordinates below are authored on a 0..1 square; [`Cv`] maps them into
//! the destination rect.

use egui::{Color32, CornerRadius, Pos2, Rect, Shape, Stroke, Vec2};

/// Mix two colours (t=0 → a, t=1 → b).
fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}

/// The lit shade of a body (top-left highlight).
fn lit(c: Color32) -> Color32 {
    mix(c, Color32::WHITE, 0.34)
}

/// The shade of a body (inner detail, keyhole, …).
fn shaded(c: Color32) -> Color32 {
    mix(c, Color32::BLACK, 0.38)
}

/// A white highlight at low alpha, always reads as "lit plastic".
fn glow(alpha: u8) -> Color32 {
    Color32::from_white_alpha(alpha)
}

struct Cv {
    r: Rect,
}

impl Cv {
    fn pt(&self, x: f32, y: f32) -> Pos2 {
        Pos2::new(self.r.min.x + x * self.r.width(), self.r.min.y + y * self.r.height())
    }
    fn rect(&self, x0: f32, y0: f32, x1: f32, y1: f32, rad: f32) -> (Rect, CornerRadius) {
        let r = Rect::from_min_max(self.pt(x0, y0), self.pt(x1, y1));
        // The `rad` figures below are authored on a ~100px canvas: scale them
        // into the icon's pixels so 22px icons don't degenerate into stadiums.
        let side = self.r.width().min(self.r.height());
        (r, CornerRadius::same((rad * side / 100.0).clamp(0.0, 255.0).round() as u8))
    }
    fn rrect(&self, p: &egui::Painter, x0: f32, y0: f32, x1: f32, y1: f32, rad: f32, c: Color32) {
        let (r, cr) = self.rect(x0, y0, x1, y1, rad);
        p.rect_filled(r, cr, c);
    }
    fn circle(&self, p: &egui::Painter, x: f32, y: f32, r: f32, c: Color32) {
        p.circle_filled(self.pt(x, y), r * self.r.width().min(self.r.height()), c);
    }
    fn ellipse(&self, p: &egui::Painter, x: f32, y: f32, rx: f32, ry: f32, c: Color32) {
        p.add(Shape::ellipse_filled(
            self.pt(x, y),
            Vec2::new(rx * self.r.width(), ry * self.r.height()),
            c,
        ));
    }
    fn poly(&self, p: &egui::Painter, pts: &[(f32, f32)], c: Color32) {
        let screen: Vec<Pos2> = pts.iter().map(|&(x, y)| self.pt(x, y)).collect();
        for tri in triangulate(pts) {
            p.add(Shape::convex_polygon(
                vec![screen[tri[0]], screen[tri[1]], screen[tri[2]]],
                c,
                Stroke::NONE,
            ));
        }
    }
    /// A thick round-capped "bead" stroke along a polyline: the plushy way
    /// to draw arcs and diagonals without worrying about cap style.
    fn beads(&self, p: &egui::Painter, pts: &[(f32, f32)], bead_r: f32, c: Color32) {
        if pts.len() < 2 {
            return;
        }
        // Walk the polyline stamping circles so the result is one soft tube.
        let radius = bead_r * self.r.width().min(self.r.height());
        for (a, b) in pts.windows(2).map(|w| (w[0], w[1])).collect::<Vec<_>>() {
            let a = self.pt(a.0, a.1);
            let b = self.pt(b.0, b.1);
            let dist = a.distance(b);
            let steps = ((dist / (radius * 0.55)).ceil() as usize).max(1);
            for i in 0..=steps {
                let t = i as f32 / steps as f32;
                p.circle_filled(a + (b - a) * t, radius, c);
            }
        }
    }
    /// Points on a (possibly rotated) ellipse, `n` samples.
    fn ellipse_pts(&self, cx: f32, cy: f32, rx: f32, ry: f32, rot: f32, n: usize) -> Vec<(f32, f32)> {
        let (sr, cr) = rot.sin_cos();
        (0..n)
            .map(|i| {
                let a = i as f32 / n as f32 * std::f32::consts::TAU;
                let (x, y) = (rx * a.cos(), ry * a.sin());
                (cx + x * cr - y * sr, cy + x * sr + y * cr)
            })
            .collect()
    }
}

fn bead_arc(cv: &Cv, p: &egui::Painter, cx: f32, cy: f32, r: f32, from: f32, to: f32, bead_r: f32, c: Color32) {
    let n = 18;
    let pts: Vec<(f32, f32)> = (0..=n)
        .map(|i| {
            let a = from + (to - from) * i as f32 / n as f32;
            (cx + r * a.cos(), cy + r * a.sin())
        })
        .collect();
    cv.beads(p, &pts, bead_r, c);
}

fn tri_head(cv: &Cv, p: &egui::Painter, tip: (f32, f32), back: (f32, f32), half_w: f32, c: Color32) {
    let (tx, ty) = tip;
    let (bx, by) = back;
    let dx = tx - bx;
    let dy = ty - by;
    let len = (dx * dx + dy * dy).sqrt().max(1e-4);
    let nx = -dy / len * half_w;
    let ny = dx / len * half_w;
    cv.poly(p, &[(tx, ty), (bx + nx, by + ny), (bx - nx, by - ny)], c);
}

/// Badge-style hero buttons (play/pause/stop): a soft disc with the glyph
/// in its shaded shade, so they read as one family at a glance.
fn badge(cv: &Cv, p: &egui::Painter, body: Color32) {
    cv.circle(p, 0.5, 0.47, 0.44, body);
    cv.ellipse(p, 0.38, 0.34, 0.16, 0.10, glow(64));
}
/// Shared round-arrow (refresh/reload/rotate): an arc that almost closes,
/// a triangle head at the leading end.
fn refresh_arrow(cv: &Cv, p: &egui::Painter, c: Color32, clockwise: bool) {
    let (cx, cy, r) = (0.5, 0.53, 0.28);
    let dir = if clockwise { 1.0 } else { -1.0 };
    let a0 = -std::f32::consts::FRAC_PI_2 + dir * 0.5;
    let span = 4.35_f32;
    let n = 20;
    let pts: Vec<(f32, f32)> = (0..=n)
        .map(|i| {
            let a = a0 + dir * span * i as f32 / n as f32;
            (cx + r * a.cos(), cy + r * a.sin())
        })
        .collect();
    cv.beads(p, &pts, 0.055, c);
    let a_end = a0 + dir * span;
    let end = (cx + r * a_end.cos(), cy + r * a_end.sin());
    // Tangent in the direction of travel.
    let tang = (-a_end.sin() * dir, a_end.cos() * dir);
    let tip = (end.0 + tang.0 * 0.13, end.1 + tang.1 * 0.13);
    let back = (end.0 - tang.0 * 0.02, end.1 - tang.1 * 0.02);
    tri_head(cv, p, tip, back, 0.10, c);
}

// ---------------------------------------------------------------- polygons

/// Signed area; positive means counter-clockwise.
fn signed_area(pts: &[(f32, f32)]) -> f32 {
    let mut a = 0.0;
    for i in 0..pts.len() {
        let p = pts[i];
        let q = pts[(i + 1) % pts.len()];
        a += p.0 * q.1 - q.0 * p.1;
    }
    a / 2.0
}

fn cross3(a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> f32 {
    (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)
}

fn point_in_tri(p: (f32, f32), t: [(f32, f32); 3]) -> bool {
    let d1 = cross3(t[0], t[1], p);
    let d2 = cross3(t[1], t[2], p);
    let d3 = cross3(t[2], t[0], p);
    let has_neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let has_pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(has_neg && has_pos)
}

/// Ear-clipping triangulation: fills simple (even concave) polygons.
fn triangulate(pts: &[(f32, f32)]) -> Vec<[usize; 3]> {
    let n = pts.len();
    let mut out = Vec::with_capacity(n.saturating_sub(2));
    if n < 3 {
        return out;
    }
    let mut idx: Vec<usize> = (0..n).collect();
    if signed_area(pts) < 0.0 {
        idx.reverse();
    }
    let mut guard = 0;
    while idx.len() > 3 && guard < 4096 {
        guard += 1;
        let m = idx.len();
        let mut cut = usize::MAX;
        for i in 0..m {
            let (a, b, c) = (idx[(i + m - 1) % m], idx[i], idx[(i + 1) % m]);
            if cross3(pts[a], pts[b], pts[c]) <= 0.0 {
                continue;
            }
            let tri = [pts[a], pts[b], pts[c]];
            if idx.iter().any(|&j| j != a && j != b && j != c && point_in_tri(pts[j], tri)) {
                continue;
            }
            cut = i;
            break;
        }
        if cut == usize::MAX {
            break;
        }
        let m = idx.len();
        out.push([idx[(cut + m - 1) % m], idx[cut], idx[(cut + 1) % m]]);
        idx.remove(cut);
    }
    if idx.len() == 3 {
        out.push([idx[0], idx[1], idx[2]]);
    }
    out
}

/// The checkered dispatch. Returns nothing; every glyph ends here.
fn draw(cv: &Cv, p: &egui::Painter, name: &str, c: Color32) {
    match name {
        // ------------------------------------------------ hero run controls
        "player-play-filled" | "player-play" | "player" => {
            badge(cv, p, c);
            cv.poly(p, &[(0.43, 0.335), (0.43, 0.665), (0.70, 0.50)], shaded(c));
        }
        "player-pause-filled" => {
            badge(cv, p, c);
            cv.rrect(p, 0.385, 0.335, 0.47, 0.665, 13.0, shaded(c));
            cv.rrect(p, 0.545, 0.335, 0.63, 0.665, 13.0, shaded(c));
        }
        "player-stop-filled" => {
            badge(cv, p, c);
            cv.rrect(p, 0.36, 0.345, 0.66, 0.66, 18.0, shaded(c));
        }
        "device-mobile" => {
            cv.rrect(p, 0.30, 0.08, 0.70, 0.92, 40.0, c);
            cv.rrect(p, 0.36, 0.20, 0.64, 0.72, 12.0, shaded(c));
            cv.circle(p, 0.5, 0.815, 0.030, shaded(c));
            cv.ellipse(p, 0.415, 0.145, 0.045, 0.018, glow(80));
        }
        // ----------------------------------------------------- top chrome
        "arrows-maximize" => {
            let b = 0.088;
            let l = 0.25;
            // TL / TR / BL / BR corner Ls.
            cv.rrect(p, 0.10, 0.13, 0.10 + l, 0.13 + b, 18.0, c);
            cv.rrect(p, 0.10, 0.13, 0.10 + b, 0.13 + l, 18.0, c);
            cv.rrect(p, 0.90 - l, 0.13, 0.90, 0.13 + b, 18.0, c);
            cv.rrect(p, 0.90 - b, 0.13, 0.90, 0.13 + l, 18.0, c);
            cv.rrect(p, 0.10, 0.87 - b, 0.10 + l, 0.87, 18.0, c);
            cv.rrect(p, 0.10, 0.87 - l, 0.10 + b, 0.87, 18.0, c);
            cv.rrect(p, 0.90 - l, 0.87 - b, 0.90, 0.87, 18.0, c);
            cv.rrect(p, 0.90 - b, 0.87 - l, 0.90, 0.87, 18.0, c);
            cv.circle(p, 0.5, 0.5, 0.035, lit(c));
        }
        "arrows-minimize" => {
            let head = |tx: f32, ty: f32, bx: f32, by: f32| tri_head(cv, p, (tx, ty), (bx, by), 0.085, c);
            cv.beads(p, &[(0.13, 0.13), (0.29, 0.29)], 0.048, c);
            head(0.345, 0.345, 0.235, 0.235);
            cv.beads(p, &[(0.87, 0.13), (0.71, 0.29)], 0.048, c);
            head(0.655, 0.345, 0.765, 0.235);
            cv.beads(p, &[(0.13, 0.87), (0.29, 0.71)], 0.048, c);
            head(0.345, 0.655, 0.235, 0.765);
            cv.beads(p, &[(0.87, 0.87), (0.71, 0.71)], 0.048, c);
            head(0.655, 0.655, 0.765, 0.765);
        }
        "arrow-back-up" => {
            // Arc over the top, swept right-to-left; head at the upper-left end.
            let (cx, cy, r) = (0.5, 0.60, 0.24);
            let a1 = -2.79_f32; // arc end, upper-left (y-down radians)
            bead_arc(cv, p, cx, cy, r, -0.35, a1, 0.055, c);
            let end = (cx + r * a1.cos(), cy + r * a1.sin());
            let (vx, vy) = (a1.sin(), -a1.cos()); // travel direction (a decreasing)
            let n = vx.hypot(vy);
            let (vx, vy) = (vx / n, vy / n);
            tri_head(cv, p, (end.0 + vx * 0.17, end.1 + vy * 0.17), (end.0 - vx * 0.015, end.1 - vy * 0.015), 0.085, c);
        }
        "arrow-forward-up" => {
            // Mirror: arc over the top, swept left-to-right; head at the upper-right end.
            let (cx, cy, r) = (0.5, 0.60, 0.24);
            let a0 = std::f32::consts::PI + 0.35;
            let a1 = std::f32::consts::PI + 2.79;
            bead_arc(cv, p, cx, cy, r, a0, a1, 0.055, c);
            let end = (cx + r * a1.cos(), cy + r * a1.sin());
            let (vx, vy) = (-a1.sin(), a1.cos()); // travel direction (a increasing)
            let n = vx.hypot(vy);
            let (vx, vy) = (vx / n, vy / n);
            tri_head(cv, p, (end.0 + vx * 0.17, end.1 + vy * 0.17), (end.0 - vx * 0.015, end.1 - vy * 0.015), 0.085, c);
        }
        "copy" => {
            // Two pages, back lit / front body with text lines.
            cv.rrect(p, 0.35, 0.10, 0.88, 0.66, 5.0, lit(c));
            cv.rrect(p, 0.12, 0.34, 0.65, 0.90, 5.0, c);
            cv.rrect(p, 0.225, 0.52, 0.545, 0.568, 1.5, shaded(c));
            cv.rrect(p, 0.225, 0.635, 0.545, 0.683, 1.5, shaded(c));
        }
        "trash" => {
            // A can: handle, rim bar, tapered body, two slots.
            cv.rrect(p, 0.40, 0.085, 0.60, 0.16, 3.0, c);
            cv.rrect(p, 0.235, 0.20, 0.765, 0.275, 2.0, c);
            cv.poly(p, &[(0.30, 0.335), (0.70, 0.335), (0.655, 0.90), (0.345, 0.90)], c);
            cv.rrect(p, 0.425, 0.45, 0.465, 0.76, 1.5, shaded(c));
            cv.rrect(p, 0.535, 0.45, 0.575, 0.76, 1.5, shaded(c));
        }
        "focus-2" => {
            let b = 0.08;
            let l = 0.22;
            cv.rrect(p, 0.12, 0.12, 0.12 + l, 0.12 + b, 16.0, c);
            cv.rrect(p, 0.12, 0.12, 0.12 + b, 0.12 + l, 16.0, c);
            cv.rrect(p, 0.88 - l, 0.12, 0.88, 0.12 + b, 16.0, c);
            cv.rrect(p, 0.88 - b, 0.12, 0.88, 0.12 + l, 16.0, c);
            cv.rrect(p, 0.12, 0.88 - b, 0.12 + l, 0.88, 16.0, c);
            cv.rrect(p, 0.12, 0.88 - l, 0.12 + b, 0.88, 16.0, c);
            cv.rrect(p, 0.88 - l, 0.88 - b, 0.88, 0.88, 16.0, c);
            cv.rrect(p, 0.88 - b, 0.88 - l, 0.88, 0.88, 16.0, c);
            cv.circle(p, 0.5, 0.5, 0.075, c);
        }
        "dots-vertical" => {
            cv.circle(p, 0.5, 0.22, 0.055, c);
            cv.circle(p, 0.5, 0.50, 0.055, c);
            cv.circle(p, 0.5, 0.78, 0.055, c);
        }
        "dots" => {
            cv.circle(p, 0.20, 0.5, 0.055, c);
            cv.circle(p, 0.50, 0.5, 0.055, c);
            cv.circle(p, 0.80, 0.5, 0.055, c);
        }
        // ------------------------------------------------------ the tools
        "pointer" => {
            // A crisp OS cursor: long tip, slim tail — not a mouse silhouette.
            cv.poly(p, &[(0.295, 0.09), (0.295, 0.72), (0.435, 0.565), (0.515, 0.835), (0.62, 0.79), (0.54, 0.525), (0.725, 0.52)], c);
        }
        "arrows-move" => {
            cv.poly(p, &[(0.5, 0.08), (0.35, 0.31), (0.65, 0.31)], c);
            cv.poly(p, &[(0.5, 0.92), (0.35, 0.69), (0.65, 0.69)], c);
            cv.poly(p, &[(0.08, 0.5), (0.31, 0.35), (0.31, 0.65)], c);
            cv.poly(p, &[(0.92, 0.5), (0.69, 0.35), (0.69, 0.65)], c);
            cv.circle(p, 0.5, 0.5, 0.10, c);
        }
        "resize" => {
            let b = 0.075;
            let l = 0.19;
            cv.rrect(p, 0.13, 0.13, 0.13 + l, 0.13 + b, 14.0, c);
            cv.rrect(p, 0.13, 0.13, 0.13 + b, 0.13 + l, 14.0, c);
            cv.rrect(p, 0.87 - l, 0.13, 0.87, 0.13 + b, 14.0, c);
            cv.rrect(p, 0.87 - b, 0.13, 0.87, 0.13 + l, 14.0, c);
            cv.rrect(p, 0.13, 0.87 - b, 0.13 + l, 0.87, 14.0, c);
            cv.rrect(p, 0.13, 0.87 - l, 0.13 + b, 0.87, 14.0, c);
            cv.rrect(p, 0.87 - l, 0.87 - b, 0.87, 0.87, 14.0, c);
            cv.rrect(p, 0.87 - b, 0.87 - l, 0.87, 0.87, 14.0, c);
            cv.rrect(p, 0.40, 0.40, 0.60, 0.60, 7.0, c);
        }
        "rotate-clockwise-2" | "rotate" | "reload" | "refresh" | "rotate-2" => {
            refresh_arrow(cv, p, c, true);
        }
        "restore" | "rotate-counterclockwise-2" => {
            refresh_arrow(cv, p, c, false);
        }
        "transform" => {
            cv.rrect(p, 0.08, 0.08, 0.26, 0.26, 7.0, c);
            cv.rrect(p, 0.74, 0.08, 0.92, 0.26, 7.0, c);
            cv.rrect(p, 0.08, 0.74, 0.26, 0.92, 7.0, c);
            cv.rrect(p, 0.74, 0.74, 0.92, 0.92, 7.0, c);
            cv.poly(p, &[(0.5, 0.29), (0.71, 0.5), (0.5, 0.71), (0.29, 0.5)], lit(c));
            cv.circle(p, 0.5, 0.5, 0.045, shaded(c));
        }
        "focus-centered" => {
            bead_arc(cv, p, 0.5, 0.5, 0.245, 0.0, std::f32::consts::TAU, 0.055, c);
            cv.circle(p, 0.5, 0.5, 0.075, c);
            cv.rrect(p, 0.462, 0.02, 0.538, 0.12, 6.0, c);
            cv.rrect(p, 0.462, 0.88, 0.538, 0.98, 6.0, c);
            cv.rrect(p, 0.02, 0.462, 0.12, 0.538, 6.0, c);
            cv.rrect(p, 0.88, 0.462, 0.98, 0.538, 6.0, c);
        }
        // --------------------------------------------------- avatar tools
        "mountain" => {
            cv.circle(p, 0.74, 0.22, 0.095, lit(c));
            cv.poly(p, &[(0.06, 0.82), (0.37, 0.28), (0.68, 0.82)], c);
            cv.poly(p, &[(0.42, 0.82), (0.66, 0.46), (0.90, 0.82)], lit(c));
        }
        "user-plus" => {
            cv.circle(p, 0.40, 0.32, 0.135, c);
            cv.ellipse(p, 0.40, 0.79, 0.215, 0.175, c);
            cv.circle(p, 0.76, 0.62, 0.165, c);
            cv.rrect(p, 0.685, 0.595, 0.835, 0.645, 6.0, shaded(c));
            cv.rrect(p, 0.715, 0.545, 0.805, 0.695, 6.0, shaded(c));
        }
        "user-cog" => {
            cv.circle(p, 0.35, 0.32, 0.125, c);
            cv.ellipse(p, 0.35, 0.79, 0.20, 0.165, c);
            for i in 0..6 {
                let a = i as f32 * std::f32::consts::TAU / 6.0;
                cv.circle(p, 0.74 + 0.145 * a.cos(), 0.70 + 0.145 * a.sin(), 0.052, c);
            }
            cv.circle(p, 0.74, 0.70, 0.115, c);
            cv.circle(p, 0.74, 0.70, 0.048, shaded(c));
        }
        "accessible" => {
            cv.circle(p, 0.5, 0.15, 0.082, c);
            cv.rrect(p, 0.40, 0.27, 0.60, 0.60, 14.0, c);
            cv.rrect(p, 0.27, 0.335, 0.73, 0.415, 10.0, c);
            cv.rrect(p, 0.375, 0.60, 0.475, 0.89, 8.0, c);
            cv.rrect(p, 0.525, 0.60, 0.625, 0.89, 8.0, c);
        }
        "hanger" => {
            bead_arc(cv, p, 0.5, 0.185, 0.075, std::f32::consts::PI * 0.15, std::f32::consts::PI * 1.35, 0.028, c);
            cv.beads(p, &[(0.5, 0.25), (0.5, 0.33)], 0.028, c);
            cv.poly(p, &[(0.08, 0.84), (0.92, 0.84), (0.5, 0.33)], c);
            cv.circle(p, 0.5, 0.36, 0.028, lit(c));
        }
        "shirt" => {
            cv.rrect(p, 0.30, 0.30, 0.70, 0.88, 10.0, c);
            cv.poly(p, &[(0.30, 0.33), (0.07, 0.49), (0.16, 0.65), (0.30, 0.54)], c);
            cv.poly(p, &[(0.70, 0.33), (0.93, 0.49), (0.84, 0.65), (0.70, 0.54)], c);
            cv.ellipse(p, 0.5, 0.30, 0.075, 0.045, shaded(c));
        }
        "checklist" => {
            cv.rrect(p, 0.24, 0.09, 0.76, 0.91, 14.0, c);
            let rows = [0.30, 0.50, 0.70];
            for y in rows {
                // The details sit on the filled plate, so they need the
                // dark shade of the same hue — `lit` vanishes on a light
                // plate and the glyph read as a blank white square.
                cv.beads(p, &[(0.335, y), (0.375, y + 0.045), (0.445, y - 0.05)], 0.022, shaded(c));
                cv.rrect(p, 0.51, y - 0.025, 0.675, y + 0.025, 5.0, shaded(c));
            }
        }
        "movie" => {
            cv.rrect(p, 0.11, 0.25, 0.89, 0.82, 14.0, c);
            cv.rrect(p, 0.11, 0.25, 0.89, 0.41, 14.0, shaded(c));
            cv.poly(p, &[(0.22, 0.28), (0.33, 0.28), (0.27, 0.385), (0.16, 0.385)], lit(c));
            cv.poly(p, &[(0.44, 0.28), (0.55, 0.28), (0.49, 0.385), (0.38, 0.385)], lit(c));
            cv.poly(p, &[(0.66, 0.28), (0.77, 0.28), (0.71, 0.385), (0.60, 0.385)], lit(c));
        }
        "chart-line" => {
            cv.beads(p, &[(0.15, 0.13), (0.15, 0.84), (0.88, 0.84)], 0.032, c);
            cv.beads(p, &[(0.26, 0.65), (0.41, 0.49), (0.53, 0.57), (0.73, 0.29)], 0.040, lit(c));
            cv.circle(p, 0.73, 0.29, 0.045, lit(c));
        }
        "chart-bar" => {
            cv.rrect(p, 0.16, 0.56, 0.32, 0.84, 6.0, c);
            cv.rrect(p, 0.41, 0.36, 0.57, 0.84, 6.0, c);
            cv.rrect(p, 0.66, 0.16, 0.82, 0.84, 6.0, c);
            cv.beads(p, &[(0.11, 0.88), (0.89, 0.88)], 0.025, lit(c));
        }
        "activity" => {
            cv.beads(p, &[(0.07, 0.55), (0.30, 0.55), (0.40, 0.24), (0.55, 0.81), (0.68, 0.40), (0.77, 0.55), (0.93, 0.55)], 0.040, c);
        }
        // ----------------------------------------------------- UI tools
        "app-window" => {
            cv.rrect(p, 0.09, 0.16, 0.91, 0.84, 16.0, c);
            cv.rrect(p, 0.09, 0.16, 0.91, 0.355, 16.0, shaded(c));
            cv.circle(p, 0.19, 0.255, 0.028, lit(c));
            cv.circle(p, 0.28, 0.255, 0.028, lit(c));
            cv.circle(p, 0.37, 0.255, 0.028, lit(c));
        }
        "square" => {
            cv.beads(p, &[(0.22, 0.22), (0.78, 0.22), (0.78, 0.78), (0.22, 0.78), (0.22, 0.22)], 0.065, c);
        }
        "typography" => {
            cv.beads(p, &[(0.23, 0.80), (0.44, 0.21)], 0.072, c);
            cv.beads(p, &[(0.77, 0.80), (0.56, 0.21)], 0.072, c);
            cv.rrect(p, 0.345, 0.565, 0.655, 0.665, 5.0, c);
        }
        "click" => {
            bead_arc(cv, p, 0.5, 0.5, 0.30, 0.0, std::f32::consts::TAU, 0.05, c);
            cv.circle(p, 0.5, 0.5, 0.135, c);
        }
        "hand-click" => {
            bead_arc(cv, p, 0.5, 0.54, 0.25, 0.0, std::f32::consts::TAU, 0.05, c);
            cv.circle(p, 0.5, 0.54, 0.115, c);
            cv.beads(p, &[(0.5, 0.03), (0.5, 0.15)], 0.026, c);
            cv.beads(p, &[(0.20, 0.17), (0.285, 0.255)], 0.026, c);
            cv.beads(p, &[(0.80, 0.17), (0.715, 0.255)], 0.026, c);
        }
        "forms" => {
            cv.rrect(p, 0.10, 0.24, 0.90, 0.76, 12.0, c);
            cv.rrect(p, 0.455, 0.375, 0.515, 0.625, 3.0, shaded(c));
            cv.rrect(p, 0.385, 0.335, 0.595, 0.395, 6.0, shaded(c));
            cv.rrect(p, 0.385, 0.605, 0.595, 0.665, 6.0, shaded(c));
        }
        "border-corner-rounded" => {
            bead_arc(cv, p, 0.28, 0.28, 0.17, std::f32::consts::PI, std::f32::consts::PI * 1.5, 0.048, c);
            bead_arc(cv, p, 0.72, 0.28, 0.17, std::f32::consts::PI * 1.5, std::f32::consts::TAU, 0.048, c);
            bead_arc(cv, p, 0.28, 0.72, 0.17, std::f32::consts::PI * 0.5, std::f32::consts::PI, 0.048, c);
            bead_arc(cv, p, 0.72, 0.72, 0.17, 0.0, std::f32::consts::PI * 0.5, 0.048, c);
        }
        "layout-list" => {
            for y in [0.24, 0.5, 0.76] {
                cv.circle(p, 0.19, y, 0.052, c);
                cv.rrect(p, 0.33, y - 0.047, 0.87, y + 0.047, 7.0, c);
            }
        }
        "layout-grid" => {
            cv.rrect(p, 0.15, 0.15, 0.45, 0.45, 9.0, c);
            cv.rrect(p, 0.55, 0.15, 0.85, 0.45, 9.0, c);
            cv.rrect(p, 0.15, 0.55, 0.45, 0.85, 9.0, c);
            cv.rrect(p, 0.55, 0.55, 0.85, 0.85, 9.0, c);
        }
        "aspect-ratio" => {
            cv.beads(p, &[(0.20, 0.20), (0.80, 0.20), (0.80, 0.80), (0.20, 0.80), (0.20, 0.20)], 0.05, c);
            cv.rrect(p, 0.31, 0.455, 0.69, 0.545, 5.0, lit(c));
        }
        "layout-align-center" => {
            cv.beads(p, &[(0.5, 0.08), (0.5, 0.92)], 0.030, lit(c));
            cv.rrect(p, 0.17, 0.24, 0.83, 0.365, 7.0, c);
            cv.rrect(p, 0.29, 0.455, 0.71, 0.58, 7.0, c);
            cv.rrect(p, 0.17, 0.675, 0.83, 0.80, 7.0, c);
        }
        "palette" => {
            cv.circle(p, 0.47, 0.47, 0.36, c);
            cv.circle(p, 0.64, 0.66, 0.085, shaded(c));
            cv.circle(p, 0.33, 0.38, 0.048, glow(150));
            cv.circle(p, 0.50, 0.27, 0.048, glow(150));
            cv.circle(p, 0.25, 0.55, 0.048, glow(150));
        }
        "brush" => {
            cv.beads(p, &[(0.22, 0.78), (0.49, 0.51)], 0.078, c);
            cv.circle(p, 0.545, 0.465, 0.062, lit(c));
            cv.poly(p, &[(0.575, 0.42), (0.815, 0.145), (0.885, 0.385), (0.63, 0.505)], c);
        }
        // -------------------------------------------------- Script tools
        "file-code" => {
            cv.rrect(p, 0.20, 0.07, 0.80, 0.93, 5.0, c);
            cv.poly(p, &[(0.56, 0.07), (0.80, 0.31), (0.56, 0.31)], lit(c));
            // Bold chevrons so they read at 24 px.
            cv.poly(p, &[(0.42, 0.44), (0.285, 0.585), (0.42, 0.73), (0.475, 0.65), (0.375, 0.585), (0.475, 0.52)], shaded(c));
            cv.poly(p, &[(0.58, 0.44), (0.715, 0.585), (0.58, 0.73), (0.525, 0.65), (0.625, 0.585), (0.525, 0.52)], shaded(c));
        }
        "comment" => {
            // Speech bubble with two lines of text.
            cv.rrect(p, 0.10, 0.12, 0.90, 0.66, 7.0, c);
            cv.poly(p, &[(0.30, 0.62), (0.22, 0.88), (0.50, 0.62)], c);
            cv.rrect(p, 0.25, 0.30, 0.75, 0.36, 1.5, shaded(c));
            cv.rrect(p, 0.25, 0.43, 0.58, 0.49, 1.5, shaded(c));
        }
        "wrap-text" => {
            // Lines with a return hook on the middle line.
            cv.rrect(p, 0.14, 0.18, 0.86, 0.255, 1.0, c);
            cv.rrect(p, 0.14, 0.40, 0.58, 0.475, 1.0, c);
            cv.beads(p, &[(0.64, 0.4375), (0.73, 0.4375), (0.73, 0.63)], 0.045, c);
            tri_head(cv, p, (0.485, 0.63), (0.72, 0.63), 0.085, c);
            cv.rrect(p, 0.14, 0.665, 0.86, 0.74, 1.0, c);
        }
        "minimap" => {
            // A page with a scrollbar on the right and its viewport window lit.
            cv.rrect(p, 0.14, 0.08, 0.86, 0.92, 4.0, c);
            cv.rrect(p, 0.66, 0.17, 0.77, 0.83, 1.5, shaded(c));
            cv.rrect(p, 0.655, 0.28, 0.775, 0.52, 1.5, lit(c));
        }
        "symbol" => {
            // Curly braces, bead-stroked.
            cv.beads(p, &[(0.37, 0.10), (0.265, 0.155), (0.33, 0.37), (0.225, 0.5), (0.33, 0.63), (0.265, 0.845), (0.37, 0.90)], 0.042, c);
            cv.beads(p, &[(0.63, 0.10), (0.735, 0.155), (0.67, 0.37), (0.775, 0.5), (0.67, 0.63), (0.735, 0.845), (0.63, 0.90)], 0.042, c);
        }
        "indent-increase" => {
            cv.rrect(p, 0.12, 0.24, 0.47, 0.30, 5.0, c);
            cv.rrect(p, 0.12, 0.455, 0.47, 0.515, 5.0, c);
            cv.rrect(p, 0.12, 0.67, 0.47, 0.73, 5.0, c);
            cv.beads(p, &[(0.575, 0.485), (0.77, 0.485)], 0.030, c);
            tri_head(cv, p, (0.92, 0.485), (0.755, 0.485), 0.105, c);
        }
        "search" => {
            bead_arc(cv, p, 0.44, 0.44, 0.225, 0.0, std::f32::consts::TAU, 0.070, c);
            cv.beads(p, &[(0.60, 0.60), (0.87, 0.87)], 0.070, c);
        }
        "list-numbers" => {
            cv.rrect(p, 0.36, 0.22, 0.88, 0.285, 5.0, c);
            cv.rrect(p, 0.36, 0.455, 0.88, 0.52, 5.0, c);
            cv.rrect(p, 0.36, 0.69, 0.88, 0.755, 5.0, c);
            cv.beads(p, &[(0.13, 0.20), (0.25, 0.27), (0.13, 0.34)], 0.026, lit(c));
            cv.beads(p, &[(0.13, 0.435), (0.25, 0.505), (0.13, 0.575)], 0.026, lit(c));
            cv.beads(p, &[(0.13, 0.67), (0.25, 0.74), (0.13, 0.81)], 0.026, lit(c));
        }
        "terminal" => {
            cv.rrect(p, 0.09, 0.15, 0.91, 0.85, 14.0, c);
            cv.beads(p, &[(0.25, 0.35), (0.41, 0.46), (0.25, 0.57)], 0.038, lit(c));
            cv.rrect(p, 0.49, 0.565, 0.70, 0.625, 5.0, lit(c));
        }
        "terminal-2" => {
            cv.rrect(p, 0.09, 0.15, 0.91, 0.85, 14.0, c);
            cv.beads(p, &[(0.24, 0.35), (0.40, 0.46), (0.24, 0.57)], 0.037, lit(c));
            cv.rrect(p, 0.475, 0.555, 0.66, 0.615, 5.0, lit(c));
            cv.beads(p, &[(0.755, 0.22), (0.755, 0.34)], 0.016, lit(c));
            cv.beads(p, &[(0.695, 0.28), (0.815, 0.28)], 0.016, lit(c));
        }
        "point" => {
            bead_arc(cv, p, 0.5, 0.5, 0.295, 0.0, std::f32::consts::TAU, 0.055, c);
            cv.circle(p, 0.5, 0.5, 0.125, c);
        }
        "stack-2" => {
            cv.rrect(p, 0.34, 0.62, 0.86, 0.78, 7.0, lit(c));
            cv.rrect(p, 0.26, 0.40, 0.78, 0.56, 7.0, c);
            cv.rrect(p, 0.14, 0.18, 0.66, 0.34, 7.0, shaded(c));
        }
        "eye" => {
            let pts = cv.ellipse_pts(0.5, 0.5, 0.36, 0.20, 0.0, 26);
            cv.beads(p, &pts, 0.042, c);
            cv.circle(p, 0.5, 0.5, 0.115, c);
        }
        "sparkles" => {
            cv.poly(p, &[(0.32, 0.06), (0.415, 0.335), (0.685, 0.425), (0.415, 0.50), (0.32, 0.78), (0.225, 0.50), (0.0, 0.425), (0.225, 0.335)], c);
            cv.poly(p, &[(0.78, 0.40), (0.83, 0.545), (0.985, 0.60), (0.83, 0.66), (0.78, 0.79), (0.72, 0.66), (0.575, 0.60), (0.72, 0.545)], lit(c));
        }
        // ------------------------------------------------- Model tools
        "box-multiple" => {
            cv.rrect(p, 0.34, 0.10, 0.89, 0.68, 5.0, lit(c));
            cv.rrect(p, 0.11, 0.32, 0.66, 0.90, 5.0, c);
            cv.rrect(p, 0.215, 0.50, 0.555, 0.548, 1.5, shaded(c));
            cv.rrect(p, 0.215, 0.61, 0.555, 0.658, 1.5, shaded(c));
        }
        "lock" => {
            bead_arc(cv, p, 0.5, 0.42, 0.175, std::f32::consts::PI, std::f32::consts::TAU, 0.052, c);
            cv.rrect(p, 0.22, 0.42, 0.78, 0.88, 13.0, c);
            cv.circle(p, 0.5, 0.62, 0.042, shaded(c));
            cv.rrect(p, 0.474, 0.63, 0.526, 0.74, 6.0, shaded(c));
        }
        "anchor" => {
            bead_arc(cv, p, 0.5, 0.20, 0.085, 0.0, std::f32::consts::TAU, 0.038, c);
            cv.beads(p, &[(0.5, 0.28), (0.5, 0.72)], 0.048, c);
            cv.rrect(p, 0.31, 0.385, 0.69, 0.445, 6.0, c);
            bead_arc(cv, p, 0.5, 0.50, 0.27, std::f32::consts::PI * 0.18, std::f32::consts::PI * 0.82, 0.048, c);
        }
        "list-tree" => {
            cv.beads(p, &[(0.22, 0.12), (0.22, 0.88)], 0.038, c);
            cv.beads(p, &[(0.22, 0.25), (0.42, 0.25)], 0.038, c);
            cv.beads(p, &[(0.22, 0.50), (0.42, 0.50)], 0.038, c);
            cv.beads(p, &[(0.22, 0.75), (0.42, 0.75)], 0.038, c);
            cv.circle(p, 0.57, 0.25, 0.062, c);
            cv.circle(p, 0.57, 0.50, 0.062, c);
            cv.circle(p, 0.57, 0.75, 0.062, lit(c));
        }
        "list-details" => {
            for y in [0.22, 0.5, 0.78] {
                cv.rrect(p, 0.12, y - 0.062, 0.265, y + 0.062, 6.0, c);
                cv.beads(p, &[(0.155, y), (0.183, y + 0.03), (0.235, y - 0.035)], 0.014, lit(c));
                cv.rrect(p, 0.36, y - 0.034, 0.88, y + 0.034, 5.0, c);
            }
        }
        "tools" => {
            bead_arc(cv, p, 0.34, 0.33, 0.155, std::f32::consts::PI * 0.55, std::f32::consts::PI * 1.9, 0.072, c);
            cv.beads(p, &[(0.455, 0.45), (0.83, 0.83)], 0.072, c);
            cv.circle(p, 0.34, 0.33, 0.045, shaded(c));
        }
        "folders" => {
            // Back folder sits up-right (lit), front folder down-left (body).
            cv.rrect(p, 0.155, 0.135, 0.42, 0.255, 3.0, lit(c));
            cv.rrect(p, 0.13, 0.235, 0.63, 0.62, 6.0, lit(c));
            cv.rrect(p, 0.36, 0.40, 0.60, 0.51, 3.0, c);
            cv.rrect(p, 0.33, 0.485, 0.88, 0.87, 6.0, c);
            cv.ellipse(p, 0.42, 0.56, 0.06, 0.022, glow(70));
        }
        "file-import" => {
            cv.rrect(p, 0.27, 0.08, 0.73, 0.92, 10.0, c);
            cv.beads(p, &[(0.5, 0.40), (0.5, 0.66)], 0.038, shaded(c));
            cv.poly(p, &[(0.5, 0.80), (0.345, 0.585), (0.655, 0.585)], shaded(c));
        }
        "link" => {
            bead_arc(cv, p, 0.33, 0.5, 0.155, 0.0, std::f32::consts::TAU, 0.048, c);
            bead_arc(cv, p, 0.67, 0.5, 0.155, 0.0, std::f32::consts::TAU, 0.048, c);
        }
        "link-plus" => {
            bead_arc(cv, p, 0.30, 0.62, 0.135, 0.0, std::f32::consts::TAU, 0.044, c);
            bead_arc(cv, p, 0.585, 0.62, 0.135, 0.0, std::f32::consts::TAU, 0.044, c);
            cv.circle(p, 0.795, 0.245, 0.145, c);
            cv.rrect(p, 0.722, 0.222, 0.868, 0.268, 3.0, shaded(c));
            cv.rrect(p, 0.748, 0.172, 0.842, 0.318, 3.0, shaded(c));
        }
        "circle-dot" => {
            cv.circle(p, 0.5, 0.5, 0.36, c);
            cv.circle(p, 0.5, 0.5, 0.135, shaded(c));
        }
        "cube" => {
            cv.poly(p, &[(0.5, 0.07), (0.875, 0.285), (0.875, 0.715), (0.5, 0.93), (0.125, 0.715), (0.125, 0.285)], c);
            cv.beads(p, &[(0.5, 0.5), (0.5, 0.885)], 0.026, shaded(c));
            cv.beads(p, &[(0.5, 0.5), (0.175, 0.315)], 0.026, shaded(c));
            cv.beads(p, &[(0.5, 0.5), (0.825, 0.315)], 0.026, shaded(c));
        }
        "photo" => {
            cv.rrect(p, 0.09, 0.17, 0.91, 0.83, 12.0, c);
            cv.circle(p, 0.665, 0.355, 0.072, lit(c));
            cv.poly(p, &[(0.15, 0.76), (0.40, 0.40), (0.62, 0.76)], lit(c));
            cv.poly(p, &[(0.42, 0.76), (0.63, 0.49), (0.86, 0.76)], shaded(c));
        }
        "photo-plus" => {
            cv.rrect(p, 0.07, 0.22, 0.68, 0.78, 10.0, c);
            cv.circle(p, 0.30, 0.40, 0.055, lit(c));
            cv.poly(p, &[(0.13, 0.71), (0.33, 0.45), (0.51, 0.71)], lit(c));
            cv.circle(p, 0.80, 0.26, 0.155, c);
            cv.rrect(p, 0.727, 0.24, 0.873, 0.283, 3.0, shaded(c));
            cv.rrect(p, 0.753, 0.19, 0.847, 0.333, 3.0, shaded(c));
        }
        // ------------------------------------------ Home & brand chrome
        "home" => {
            cv.poly(p, &[(0.08, 0.47), (0.50, 0.09), (0.92, 0.47), (0.82, 0.56), (0.50, 0.27), (0.18, 0.56)], lit(c));
            cv.rrect(p, 0.20, 0.42, 0.80, 0.90, 16.0, c);
            cv.rrect(p, 0.41, 0.61, 0.59, 0.90, 12.0, shaded(c));
            cv.ellipse(p, 0.37, 0.42, 0.13, 0.045, glow(76));
        }
        "bell" => {
            cv.rrect(p, 0.435, 0.08, 0.565, 0.20, 30.0, lit(c));
            cv.ellipse(p, 0.50, 0.43, 0.285, 0.29, c);
            cv.rrect(p, 0.215, 0.40, 0.785, 0.67, 32.0, c);
            cv.poly(p, &[(0.20, 0.58), (0.10, 0.76), (0.90, 0.76), (0.80, 0.58)], c);
            cv.rrect(p, 0.10, 0.71, 0.90, 0.80, 30.0, lit(c));
            cv.ellipse(p, 0.50, 0.84, 0.13, 0.10, c);
            cv.ellipse(p, 0.38, 0.34, 0.065, 0.14, glow(68));
        }
        "chat-dots" => {
            cv.rrect(p, 0.08, 0.13, 0.92, 0.75, 24.0, c);
            cv.poly(p, &[(0.22, 0.68), (0.17, 0.91), (0.43, 0.74)], c);
            cv.rrect(p, 0.16, 0.18, 0.80, 0.25, 18.0, glow(62));
            for x in [0.30, 0.50, 0.70] {
                cv.circle(p, x, 0.45, 0.060, shaded(c));
            }
        }
        "store" => {
            cv.rrect(p, 0.17, 0.38, 0.83, 0.90, 10.0, c);
            cv.rrect(p, 0.39, 0.58, 0.61, 0.90, 8.0, shaded(c));
            cv.rrect(p, 0.22, 0.55, 0.34, 0.70, 6.0, lit(c));
            cv.rrect(p, 0.66, 0.55, 0.78, 0.70, 6.0, lit(c));
            cv.rrect(p, 0.15, 0.12, 0.85, 0.25, 10.0, lit(c));
            for (i, x0) in [0.10, 0.30, 0.50, 0.70].into_iter().enumerate() {
                let x1 = x0 + 0.20;
                let color = if i % 2 == 0 { lit(c) } else { c };
                cv.poly(p, &[(x0 + 0.04, 0.24), (x1 + 0.04, 0.24), (x1, 0.43), (x0, 0.43)], color);
                cv.circle(p, (x0 + x1) * 0.5, 0.42, 0.10, color);
            }
        }
        "school" => {
            cv.poly(p, &[(0.50, 0.10), (0.96, 0.34), (0.50, 0.58), (0.04, 0.34)], lit(c));
            cv.poly(p, &[(0.50, 0.20), (0.78, 0.34), (0.50, 0.47), (0.22, 0.34)], c);
            cv.poly(p, &[(0.25, 0.49), (0.50, 0.62), (0.75, 0.49), (0.75, 0.69), (0.50, 0.85), (0.25, 0.69)], c);
            cv.beads(p, &[(0.87, 0.37), (0.87, 0.72)], 0.024, c);
            cv.circle(p, 0.87, 0.76, 0.055, lit(c));
        }
        "book-open" => {
            cv.poly(p, &[(0.08, 0.20), (0.27, 0.16), (0.48, 0.25), (0.48, 0.86), (0.27, 0.76), (0.08, 0.81)], c);
            cv.poly(p, &[(0.92, 0.20), (0.73, 0.16), (0.52, 0.25), (0.52, 0.86), (0.73, 0.76), (0.92, 0.81)], lit(c));
            cv.beads(p, &[(0.50, 0.27), (0.50, 0.86)], 0.018, shaded(c));
            cv.beads(p, &[(0.17, 0.35), (0.36, 0.39)], 0.016, shaded(c));
            cv.beads(p, &[(0.64, 0.39), (0.83, 0.35)], 0.016, c);
        }
        "roblox" => {
            cv.poly(p, &[(0.30, 0.08), (0.92, 0.30), (0.70, 0.92), (0.08, 0.70)], c);
            cv.poly(p, &[(0.43, 0.36), (0.64, 0.43), (0.57, 0.64), (0.36, 0.57)], shaded(c));
        }
        // ---------------------------------------------- generic chrome
        "check" => {
            cv.beads(p, &[(0.22, 0.53), (0.42, 0.72), (0.80, 0.29)], 0.072, c);
        }
        "x" => {
            cv.beads(p, &[(0.26, 0.26), (0.74, 0.74)], 0.068, c);
            cv.beads(p, &[(0.74, 0.26), (0.26, 0.74)], 0.068, c);
        }
        "plus" => {
            cv.beads(p, &[(0.5, 0.21), (0.5, 0.79)], 0.070, c);
            cv.beads(p, &[(0.21, 0.5), (0.79, 0.5)], 0.070, c);
        }
        "chevron-down" => {
            cv.beads(p, &[(0.23, 0.36), (0.5, 0.60), (0.77, 0.36)], 0.052, c);
        }
        "chevron-up" => {
            cv.beads(p, &[(0.23, 0.64), (0.5, 0.40), (0.77, 0.64)], 0.052, c);
        }
        "chevron-left" => {
            cv.beads(p, &[(0.62, 0.23), (0.38, 0.5), (0.62, 0.77)], 0.052, c);
        }
        "chevron-right" => {
            cv.beads(p, &[(0.38, 0.23), (0.62, 0.5), (0.38, 0.77)], 0.052, c);
        }
        "caret-down-filled" => {
            cv.poly(p, &[(0.21, 0.36), (0.79, 0.36), (0.5, 0.69)], c);
        }
        "caret-right-filled" => {
            cv.poly(p, &[(0.36, 0.21), (0.36, 0.79), (0.69, 0.5)], c);
        }
        "user" => {
            cv.circle(p, 0.5, 0.33, 0.155, c);
            cv.ellipse(p, 0.5, 0.82, 0.265, 0.20, c);
        }
        "users" => {
            cv.circle(p, 0.67, 0.34, 0.12, lit(c));
            cv.ellipse(p, 0.67, 0.78, 0.20, 0.165, lit(c));
            cv.circle(p, 0.38, 0.36, 0.14, c);
            cv.ellipse(p, 0.38, 0.84, 0.235, 0.185, c);
        }
        "settings" => {
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::TAU / 8.0 + std::f32::consts::FRAC_PI_8;
                cv.circle(p, 0.5 + 0.235 * a.cos(), 0.5 + 0.235 * a.sin(), 0.085, c);
            }
            cv.circle(p, 0.5, 0.5, 0.175, c);
            cv.circle(p, 0.5, 0.5, 0.068, shaded(c));
        }
        "cloud" => {
            cv.circle(p, 0.37, 0.57, 0.175, c);
            cv.circle(p, 0.56, 0.43, 0.21, c);
            cv.circle(p, 0.72, 0.60, 0.145, c);
            cv.rrect(p, 0.25, 0.55, 0.80, 0.72, 10.0, c);
        }
        "world" | "globe" => {
            bead_arc(cv, p, 0.5, 0.5, 0.33, 0.0, std::f32::consts::TAU, 0.052, c);
            let pts = cv.ellipse_pts(0.5, 0.5, 0.155, 0.325, 0.0, 22);
            cv.beads(p, &pts, 0.030, c);
            cv.beads(p, &[(0.175, 0.5), (0.825, 0.5)], 0.030, c);
        }
        "flag" => {
            cv.beads(p, &[(0.24, 0.13), (0.24, 0.89)], 0.045, c);
            cv.rrect(p, 0.29, 0.15, 0.78, 0.47, 6.0, c);
        }
        "file" => {
            cv.rrect(p, 0.27, 0.09, 0.73, 0.91, 10.0, c);
            cv.poly(p, &[(0.53, 0.09), (0.73, 0.29), (0.53, 0.29)], lit(c));
        }
        "edit" => {
            cv.beads(p, &[(0.21, 0.79), (0.63, 0.37)], 0.082, c);
            cv.poly(p, &[(0.645, 0.345), (0.84, 0.135), (0.795, 0.43)], c);
            cv.circle(p, 0.65, 0.36, 0.040, lit(c));
        }
        "clear-all" => {
            bead_arc(cv, p, 0.5, 0.5, 0.29, 0.0, std::f32::consts::TAU, 0.055, c);
            cv.beads(p, &[(0.36, 0.36), (0.64, 0.64)], 0.048, c);
            cv.beads(p, &[(0.64, 0.36), (0.36, 0.64)], 0.048, c);
        }
        "circle-check" | "circle-check-filled" => {
            cv.circle(p, 0.5, 0.5, 0.36, c);
            cv.beads(p, &[(0.32, 0.52), (0.45, 0.65), (0.71, 0.35)], 0.060, shaded(c));
        }
        "circle-x-filled" => {
            cv.circle(p, 0.5, 0.5, 0.36, c);
            cv.beads(p, &[(0.37, 0.37), (0.63, 0.63)], 0.055, shaded(c));
            cv.beads(p, &[(0.63, 0.37), (0.37, 0.63)], 0.055, shaded(c));
        }
        "alert-triangle" => {
            cv.poly(p, &[(0.5, 0.10), (0.93, 0.84), (0.07, 0.84)], c);
            cv.circle(p, 0.5, 0.22, 0.055, c);
            cv.circle(p, 0.165, 0.77, 0.055, c);
            cv.circle(p, 0.835, 0.77, 0.055, c);
            cv.rrect(p, 0.455, 0.37, 0.545, 0.61, 6.0, shaded(c));
            cv.circle(p, 0.5, 0.72, 0.027, shaded(c));
        }
        "adjustments-alt" => {
            cv.beads(p, &[(0.13, 0.30), (0.87, 0.30)], 0.028, lit(c));
            cv.circle(p, 0.63, 0.30, 0.085, c);
            cv.beads(p, &[(0.13, 0.70), (0.87, 0.70)], 0.028, lit(c));
            cv.circle(p, 0.37, 0.70, 0.085, c);
        }
        "arrow-right" => {
            // These glyphs often sit in a 12–16 pt slot. A needle-thin head
            // collapses visually into a minus sign at 1× phone density.
            cv.beads(p, &[(0.14, 0.5), (0.70, 0.5)], 0.056, c);
            tri_head(cv, p, (0.93, 0.5), (0.61, 0.5), 0.19, c);
        }
        "plug" => {
            cv.rrect(p, 0.40, 0.13, 0.465, 0.37, 4.0, c);
            cv.rrect(p, 0.535, 0.13, 0.60, 0.37, 4.0, c);
            cv.rrect(p, 0.31, 0.35, 0.69, 0.66, 10.0, c);
            cv.beads(p, &[(0.5, 0.66), (0.5, 0.78), (0.33, 0.88)], 0.042, c);
        }
        "mood-happy" => {
            cv.circle(p, 0.5, 0.5, 0.36, c);
            cv.circle(p, 0.37, 0.43, 0.045, shaded(c));
            cv.circle(p, 0.63, 0.43, 0.045, shaded(c));
            bead_arc(cv, p, 0.5, 0.52, 0.165, std::f32::consts::PI * 0.22, std::f32::consts::PI * 0.78, 0.038, shaded(c));
        }
        "device-floppy" => {
            // 3.5" floppy: chamfered corner, metal shutter with slot, label.
            cv.rrect(p, 0.13, 0.12, 0.87, 0.88, 5.0, c);
            cv.poly(p, &[(0.74, 0.12), (0.87, 0.25), (0.87, 0.12)], shaded(c));
            cv.rrect(p, 0.28, 0.12, 0.70, 0.44, 2.0, shaded(c));
            cv.rrect(p, 0.575, 0.175, 0.655, 0.385, 1.0, lit(c));
            cv.rrect(p, 0.25, 0.58, 0.75, 0.88, 2.0, lit(c));
            cv.rrect(p, 0.335, 0.655, 0.665, 0.70, 1.5, shaded(c));
            cv.rrect(p, 0.335, 0.745, 0.56, 0.79, 1.5, shaded(c));
        }
        "atom-2" => {
            for rot in [0.0, std::f32::consts::PI / 3.0, std::f32::consts::PI * 2.0 / 3.0] {
                let pts = cv.ellipse_pts(0.5, 0.5, 0.36, 0.135, rot, 22);
                cv.beads(p, &pts, 0.030, c);
            }
            cv.circle(p, 0.5, 0.5, 0.062, c);
        }
        "geometry" => {
            bead_arc(cv, p, 0.5, 0.52, 0.30, std::f32::consts::PI * 0.5, std::f32::consts::PI * 2.05, 0.045, c);
            cv.circle(p, 0.5, 0.60, 0.085, c);
        }
        "key" => {
            bead_arc(cv, p, 0.26, 0.28, 0.125, 0.0, std::f32::consts::TAU, 0.048, c);
            cv.beads(p, &[(0.355, 0.375), (0.84, 0.86)], 0.048, c);
            cv.beads(p, &[(0.62, 0.65), (0.70, 0.57)], 0.040, c);
            cv.beads(p, &[(0.735, 0.765), (0.815, 0.685)], 0.040, c);
        }
        "upload" | "download" => {
            cv.rrect(p, 0.13, 0.78, 0.87, 0.88, 6.0, c);
            if name == "download" {
                cv.beads(p, &[(0.5, 0.14), (0.5, 0.56)], 0.045, c);
                tri_head(cv, p, (0.5, 0.72), (0.5, 0.48), 0.115, c);
            } else {
                cv.beads(p, &[(0.5, 0.58), (0.5, 0.16)], 0.045, c);
                tri_head(cv, p, (0.5, 0.0 + 0.02), (0.5, 0.28), 0.115, c);
            }
        }
        "world-off" => {
            bead_arc(cv, p, 0.5, 0.5, 0.33, 0.0, std::f32::consts::TAU, 0.052, c);
            cv.beads(p, &[(0.24, 0.76), (0.76, 0.24)], 0.042, c);
        }
        // Unknown name: a soft dot, never an invisible button.
        _ => cv.circle(p, 0.5, 0.5, 0.18, c),
    }
}

/// Names this set draws itself.
pub fn drawn(name: &str) -> bool {
    if name == "ruppy" {
        return true;
    }
    if crate::icon_pack::handles(name) {
        return true;
    }
    const NAMES: &[&str] = &[
        "player-play-filled", "player-play", "player", "player-pause-filled", "player-stop-filled",
        "device-mobile", "arrows-maximize", "arrows-minimize", "arrow-back-up", "arrow-forward-up",
        "copy", "trash", "focus-2", "dots-vertical", "dots", "pointer", "arrows-move", "resize",
        "comment", "wrap-text", "minimap", "symbol",
        "rotate-clockwise-2", "rotate", "reload", "refresh", "rotate-2", "restore", "rotate-counterclockwise-2",
        "transform", "focus-centered", "mountain", "user-plus", "user-cog", "accessible", "hanger",
        "shirt", "checklist", "movie", "chart-line", "chart-bar", "activity", "app-window", "square",
        "typography", "click", "hand-click", "forms", "border-corner-rounded", "layout-list",
        "layout-grid", "aspect-ratio", "layout-align-center", "palette", "brush", "file-code",
        "indent-increase", "search", "list-numbers", "terminal", "terminal-2", "point", "stack-2",
        "eye", "sparkles", "box-multiple", "lock", "anchor", "list-tree", "list-details", "tools",
        "folders", "file-import", "link", "link-plus", "circle-dot", "cube", "photo", "photo-plus",
        "check", "x", "plus", "chevron-down", "chevron-up", "chevron-left", "chevron-right",
        "caret-down-filled", "caret-right-filled", "user", "users", "settings", "cloud", "world",
        "globe", "flag", "file", "edit", "clear-all", "circle-check", "circle-check-filled",
        "circle-x-filled", "alert-triangle", "adjustments-alt", "arrow-right", "plug", "mood-happy",
        "device-floppy", "atom-2", "geometry", "key", "upload", "download", "world-off",
        "home", "bell", "chat-dots", "store", "school", "book-open", "roblox",
    ];
    NAMES.contains(&name)
}

/// Whether an icon of this name can be drawn at all (plushy or Tabler).
pub fn has(name: &str) -> bool {
    drawn(name) || rustudio_engine::ti::has(name)
}

/// Paints icon `name` centred in `r`, sized to fit — the RForge icon pack
/// (white ink, tinted) when it covers the slot, the plushy glyph when this
/// set covers it, the Tabler glyph otherwise. Drop-in for `ti::paint`.
/// Ruppy (`name == "ruppy"`) is brand art and is painted untinted.
pub fn paint(p: &egui::Painter, r: Rect, name: &str, color: Color32) {
    if name == "ruppy" {
        crate::ruppy::paint(p, r);
        return;
    }
    if crate::icon_pack::paint(p, r, name, color) {
        return;
    }
    if !drawn(name) {
        rustudio_engine::ti::paint(p, r, name, color);
        return;
    }
    // Plushy fills read larger than the Tabler outline glyphs; inset a touch.
    let side = r.width().min(r.height());
    let r = r.shrink(side * 0.06);
    let cv = Cv { r };
    draw(&cv, p, name, color);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn star_area(pts: &[(f32, f32)]) -> f32 {
        let t = triangulate(pts);
        t.iter()
            .map(|[a, b, c]| {
                let (p, q, r) = (pts[*a], pts[*b], pts[*c]);
                ((q.0 - p.0) * (r.1 - p.1) - (q.1 - p.1) * (r.0 - p.0)).abs() / 2.0
            })
            .sum()
    }

    #[test]
    fn triangulate_handles_concave_stars() {
        // A 4-pointed sparkle: concave, but star-shaped.
        let star: &[(f32, f32)] = &[
            (0.32, 0.06),
            (0.415, 0.335),
            (0.685, 0.425),
            (0.415, 0.50),
            (0.32, 0.78),
            (0.225, 0.50),
            (0.0, 0.425),
            (0.225, 0.335),
        ];
        let a = star_area(star);
        assert!(a > 0.08, "star should retain its area, got {a}");
    }

    #[test]
    fn home_and_profile_glyphs_are_registered() {
        for name in ["home", "bell", "chat-dots", "store", "school", "book-open", "roblox", "arrow-right"] {
            assert!(has(name), "missing plushy glyph {name}");
        }
    }

    #[test]
    fn triangulate_handles_map_winding_both_ways() {
        let ccw = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
        let cw: Vec<(f32, f32)> = ccw.into_iter().rev().collect();
        assert!((signed_area(&ccw) - 1.0).abs() < 1e-6);
        assert!((signed_area(&cw) + 1.0).abs() < 1e-6);
        for tri in triangulate(&cw) {
            let [a, b, c] = [cw[tri[0]], cw[tri[1]], cw[tri[2]]];
            assert!(cross3(a, b, c) > 0.0);
        }
    }
}
