//! The icons drawn on the metal buttons.

use super::*;

/// The icon's unit size for a button `height` tall: icons stay small and crisp.
pub(super) fn icon_scale(height: f32) -> f32 {
    (height * 0.4).min(15.0)
}

/// The one line weight every icon uses at unit size `s`.
pub(super) fn weight(s: f32) -> f32 {
    (s * 0.11).clamp(1.3, 1.7)
}

pub(super) fn icon_width(icon: Icon, height: f32) -> f32 {
    let s = icon_scale(height);
    match icon {
        Icon::None => 0.0,
        Icon::Play | Icon::Pause | Icon::Stop => s * 1.2,
        Icon::GenerateAll | Icon::GenerateLine => s * 0.9,
        Icon::Regenerate => s * 1.1,
        Icon::Export => s * 2.1,
        Icon::Live => s * 2.0,
        Icon::Mouse => s,
        Icon::Hanger => height * 0.4 * 1.5,
    }
}

/// How one pass of an icon is drawn: its color, and how much wider than normal every line
/// and shape edge is (0 for the icon itself, more for the light around it).
#[derive(Clone, Copy)]
pub(super) struct Pen {
    pub(super) color: Color32,
    pub(super) grow: f32,
}

impl Pen {
    /// A line `width` wide at normal size.
    fn line(self, width: f32) -> Stroke {
        Stroke::new(width + self.grow, self.color)
    }

    /// The edge of a filled shape: nothing at normal size, the extra width when grown.
    fn edge(self) -> Stroke {
        if self.grow > 0.0 {
            Stroke::new(self.grow, self.color)
        } else {
            Stroke::NONE
        }
    }
}

pub(super) fn paint_icon(painter: &Painter, icon: Icon, area: Rect, pen: Pen) {
    painter.extend(icon_shapes(icon, area, pen));
}

/// The shapes of `icon` centered in `area` (kept apart from painting so tests can measure them).
pub(super) fn icon_shapes(icon: Icon, area: Rect, pen: Pen) -> Vec<Shape> {
    let c = area.center();
    // The hanger's key is a big one, and its picture grows with it.
    let (s, heavy) = match icon {
        Icon::Hanger => (area.height() * 0.4, area.height() * 0.05),
        _ => (icon_scale(area.height()), 0.0),
    };
    let line = pen.line(weight(s).max(heavy));
    let mut out = Vec::new();
    match icon {
        Icon::None => {}
        Icon::Play => out.push(play(c, s * 0.46, pen)),
        Icon::Pause => {
            for dx in [-0.2, 0.2] {
                let bar = Rect::from_center_size(pos2(c.x + dx * s, c.y), vec2(s * 0.24, s * 0.78));
                out.push(solid(bar, s * 0.08, pen));
            }
        }
        Icon::Stop => {
            let square = Rect::from_center_size(c, vec2(s * 0.72, s * 0.72));
            out.push(solid(square, s * 0.16, pen));
        }
        Icon::GenerateAll | Icon::GenerateLine => {
            let lines = if icon == Icon::GenerateAll { 3 } else { 1 };
            let sheet = Rect::from_center_size(c, vec2(s * 0.78, s));
            page(&mut out, sheet, lines, line);
        }
        Icon::Mouse => {
            // Two buttons over a rounded body, and the start of the cord. Solid: at this size
            // an outline would fill up.
            let body = Rect::from_center_size(c + vec2(0.0, s * 0.14), vec2(s, s * 1.26));
            let (gap, soft) = (s * 0.08, s * 0.44);
            let seam = body.top() + s * 0.5;
            let mut part = |min: Pos2, max: Pos2, radii: [f32; 4]| {
                let corners = [min, pos2(max.x, min.y), max, pos2(min.x, max.y)];
                let outline = rounded(&corners, &radii);
                out.push(Shape::convex_polygon(outline, pen.color, pen.edge()));
            };
            let (left, right) = (body.left_top(), pos2(c.x + gap, body.top()));
            part(left, pos2(c.x - gap, seam - gap), [soft, 0.0, 0.0, 0.0]);
            part(right, pos2(body.right(), seam - gap), [0.0, soft, 0.0, 0.0]);
            let lower = pos2(body.left(), seam + gap);
            part(lower, body.right_bottom(), [0.0, 0.0, soft, soft]);
            let top = body.top() - gap;
            out.push(Shape::line_segment(
                [pos2(c.x, top - s * 0.24), pos2(c.x, top)],
                line,
            ));
        }
        Icon::Hanger => {
            // A hook over two sloping shoulders and the bar that joins them.
            let hook = pos2(c.x, c.y - s * 0.31);
            let neck = pos2(c.x, c.y - s * 0.02);
            let mut curl = arc(hook, s * 0.16, 180.0, 450.0);
            curl.push(neck);
            out.push(Shape::line(curl, line));
            let low = c.y + s * 0.44;
            let corners = [neck, pos2(c.x + s * 0.72, low), pos2(c.x - s * 0.72, low)];
            let soft = [0.0, s * 0.14, s * 0.14];
            out.push(Shape::closed_line(rounded(&corners, &soft), line));
        }
        Icon::Regenerate => {
            // One clockwise sweep with a gap at the top; the shared arrowhead carries the
            // end of the sweep on along its curve, so the head sits square on the line.
            let (from, to) = (-45.0_f32, 222.0_f32);
            let points = arc(c, s * 0.42, from, to);
            let end = points[points.len() - 1];
            let a = to.to_radians();
            out.push(Shape::line(points, line));
            let size = s * 0.34;
            out.push(head(
                end + vec2(-a.sin(), a.cos()) * size * 0.75,
                vec2(-a.sin(), a.cos()),
                size,
                pen,
            ));
        }
        Icon::Export => {
            // A sound (level bars) carried out by the shared arrow.
            let first = area.left() + s * 0.12;
            for (i, h) in [0.2_f32, 0.44, 0.3, 0.14].into_iter().enumerate() {
                let x = first + i as f32 * s * 0.28;
                out.push(Shape::line_segment(
                    [pos2(x, c.y - h * s), pos2(x, c.y + h * s)],
                    line,
                ));
            }
            let from = pos2(first + s * 1.14, c.y);
            arrow(
                &mut out,
                from,
                pos2(area.right() - s * 0.06, c.y),
                s * 0.34,
                pen,
                line,
            );
        }
        Icon::Live => {
            // Playback going out: the play shape between two pairs of broadcast arcs.
            out.push(play(c, s * 0.28, pen));
            for center in [0.0_f32, 180.0] {
                for (reach, span) in [(0.56, 36.0), (0.84, 38.0)] {
                    let points = arc(c, s * reach, center - span, center + span);
                    out.push(Shape::line(points, line));
                }
            }
        }
    }
    out
}

/// A filled rounded rectangle (pause bars, the stop square).
pub(super) fn solid(rect: Rect, radius: f32, pen: Pen) -> Shape {
    Shape::Rect(egui::epaint::RectShape::new(
        rect,
        radius,
        pen.color,
        pen.edge(),
        StrokeKind::Middle,
    ))
}

/// A softly rounded play triangle `r` tall from its middle, balanced on `c`.
pub(super) fn play(c: Pos2, r: f32, pen: Pen) -> Shape {
    let c = c + vec2(r * 0.12, 0.0);
    let corners = [
        pos2(c.x - r * 0.78, c.y - r),
        pos2(c.x + r * 0.95, c.y),
        pos2(c.x - r * 0.78, c.y + r),
    ];
    Shape::convex_polygon(rounded(&corners, &[r * 0.35; 3]), pen.color, pen.edge())
}

/// A page with its top right corner folded over, holding `lines` lines of text.
pub(super) fn page(out: &mut Vec<Shape>, sheet: Rect, lines: usize, line: Stroke) {
    let (l, r, t, b) = (sheet.left(), sheet.right(), sheet.top(), sheet.bottom());
    let w = sheet.width();
    let fold = w * 0.36;
    let soft = w * 0.18;
    let outline = rounded(
        &[
            pos2(l, t),
            pos2(r - fold, t),
            pos2(r, t + fold),
            pos2(r, b),
            pos2(l, b),
        ],
        &[soft, 0.0, 0.0, soft, soft],
    );
    out.push(Shape::closed_line(outline, line));
    out.push(Shape::line(
        vec![
            pos2(r - fold, t),
            pos2(r - fold, t + fold),
            pos2(r, t + fold),
        ],
        line,
    ));
    let (x0, x1) = (l + w * 0.24, r - w * 0.24);
    let rows: &[(f32, f32)] = if lines == 1 {
        &[(0.62, 1.0)]
    } else {
        &[(0.44, 1.0), (0.63, 1.0), (0.82, 0.6)]
    };
    for &(at, length) in rows {
        let y = t + sheet.height() * at;
        out.push(Shape::line_segment(
            [pos2(x0, y), pos2(x0 + (x1 - x0) * length, y)],
            line,
        ));
    }
}

/// A straight arrow from `from` to `to` ending in the shared arrowhead.
pub(super) fn arrow(out: &mut Vec<Shape>, from: Pos2, to: Pos2, size: f32, pen: Pen, line: Stroke) {
    let dir = (to - from).normalized();
    out.push(Shape::line_segment([from, to - dir * size * 0.6], line));
    out.push(head(to, dir, size, pen));
}

/// The solid arrowhead every arrow ends in: a softly rounded triangle `size` long whose
/// tip is `tip`, pointing along `dir`. Solid, so it reads whole at any size and on curves.
pub(super) fn head(tip: Pos2, dir: Vec2, size: f32, pen: Pen) -> Shape {
    let side = vec2(-dir.y, dir.x) * size * 0.68;
    let base = tip - dir * size;
    let corners = [tip, base + side, base - side];
    Shape::convex_polygon(rounded(&corners, &[size * 0.18; 3]), pen.color, pen.edge())
}

/// Points along a circle around `c`, from `from` to `to` degrees (clockwise on screen).
pub(super) fn arc(c: Pos2, radius: f32, from: f32, to: f32) -> Vec<Pos2> {
    let steps = ((to - from).abs() / 10.0).ceil().max(2.0) as usize;
    (0..=steps)
        .map(|i| {
            let angle = (from + (to - from) * i as f32 / steps as f32).to_radians();
            pos2(c.x + radius * angle.cos(), c.y + radius * angle.sin())
        })
        .collect()
}

/// A closed outline through `corners`, each corner rounded by its own radius (0 keeps it sharp).
pub(super) fn rounded(corners: &[Pos2], radii: &[f32]) -> Vec<Pos2> {
    let n = corners.len();
    let mut out = Vec::with_capacity(n * 5);
    for (i, (&p, &radius)) in corners.iter().zip(radii).enumerate() {
        let before = corners[(i + n - 1) % n];
        let after = corners[(i + 1) % n];
        let d = radius
            .min((before - p).length() / 2.0)
            .min((after - p).length() / 2.0);
        if d <= 0.0 {
            out.push(p);
            continue;
        }
        let (p0, p1) = (
            p + (before - p).normalized() * d,
            p + (after - p).normalized() * d,
        );
        for k in 0..=4 {
            let t = k as f32 / 4.0;
            let q = p0.to_vec2() * (1.0 - t) * (1.0 - t)
                + p.to_vec2() * 2.0 * t * (1.0 - t)
                + p1.to_vec2() * t * t;
            out.push(q.to_pos2());
        }
    }
    out
}
