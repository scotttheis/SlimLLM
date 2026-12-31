//! The drawn closet: pale wood, rods, hangers, and a little shirt with its name for every
//! outfit. After the user's own drawing.

use eframe::egui::epaint::CubicBezierShape;
use eframe::egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, pos2, vec2};

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

// The closet has its own colours, the same in the light and the dark theme.
const LINE: Color32 = rgb(112, 80, 68);
const WOOD: Color32 = rgb(240, 223, 214);
const WOOD_TOP: Color32 = rgb(228, 199, 188);
const WALL: Color32 = rgb(190, 169, 157);
const SIDE: Color32 = rgb(160, 137, 125);
const SHADE: Color32 = rgb(171, 149, 137);
const HANGER: Color32 = rgb(190, 134, 88);
const HANGER_LINE: Color32 = rgb(125, 76, 42);
const INK: Color32 = rgb(74, 52, 50);
/// Pale shirts, and the darker trim of each.
const SHIRTS: [[Color32; 2]; 7] = [
    [rgb(252, 238, 240), rgb(236, 190, 200)],
    [rgb(233, 243, 250), rgb(172, 204, 226)],
    [rgb(240, 247, 234), rgb(184, 212, 168)],
    [rgb(255, 248, 226), rgb(238, 212, 146)],
    [rgb(243, 237, 250), rgb(202, 184, 228)],
    [rgb(255, 241, 230), rgb(242, 196, 164)],
    [rgb(232, 247, 244), rgb(164, 214, 204)],
];

const POST: f32 = 11.0;
const LIP: f32 = 13.0;
const TOP: f32 = 9.0;
const ROD: f32 = 9.0;
/// The narrowest place for a shirt whose name can be read.
const CELL_MIN: f32 = 74.0;

/// How a closet of some width is divided.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Plan {
    pub bays: usize,
    /// Hangers on one rod.
    pub each: usize,
    bay: f32,
    cell: f32,
}

impl Plan {
    pub(super) fn new(width: f32) -> Self {
        let mut bays = (width / 300.0).round().max(2.0) as usize;
        loop {
            let bay = (width - POST * (bays + 1) as f32) / bays as f32;
            let each = (bay / CELL_MIN).floor() as usize;
            if each >= 2 || bays == 1 {
                let each = each.clamp(1, 3);
                let cell = bay / each as f32;
                return Self {
                    bays,
                    each,
                    bay,
                    cell,
                };
            }
            bays -= 1;
        }
    }

    pub(super) fn across(&self) -> usize {
        self.bays * self.each
    }

    /// Half the width of a shirt.
    fn half(&self) -> f32 {
        (self.cell * 0.47).min(56.0)
    }

    pub(super) fn row_height(&self) -> f32 {
        TOP + LIP + self.half() * 2.75 + 14.0
    }

    /// The room of hanger `at` of a row, whose top is `top`.
    pub(super) fn place(&self, left: f32, top: f32, at: usize) -> Rect {
        let bay = (at / self.each) as f32;
        let x = left + POST + bay * (self.bay + POST) + (at % self.each) as f32 * self.cell;
        let under = top + TOP + LIP;
        Rect::from_min_max(pos2(x, under), pos2(x + self.cell, top + self.row_height()))
    }
}

fn outline(width: f32) -> Stroke {
    Stroke::new(width, LINE)
}

/// One row of the closet without what hangs in it: wall, shelf and rod of every bay.
pub(super) fn row(painter: &Painter, plan: &Plan, left: f32, top: f32) {
    let bottom = top + plan.row_height();
    for bay in 0..plan.bays {
        let x = left + POST + bay as f32 * (plan.bay + POST);
        let room = Rect::from_min_max(pos2(x, top), pos2(x + plan.bay, bottom));
        painter.rect_filled(room, 0.0, WALL);
        // The side of the closet, seen at a slant, and the shadow under the shelf.
        let side = Rect::from_min_max(room.min, pos2(x + 13.0, bottom));
        painter.rect_filled(side, 0.0, SIDE);
        painter.vline(side.right(), room.y_range(), outline(1.0));
        let shade = Rect::from_min_size(
            pos2(side.right(), top + TOP + LIP),
            vec2(plan.bay - 13.0, 8.0),
        );
        painter.rect_filled(shade, 0.0, SHADE);
        shelf(painter, room);
        let y = rod_y(plan, top);
        let rod = Rect::from_min_max(
            pos2(x + 6.0, y - ROD * 0.5),
            pos2(room.right(), y + ROD * 0.5),
        );
        painter.rect(rod, ROD * 0.5, WOOD_TOP, outline(1.2), StrokeKind::Inside);
        let light = pos2(x + 11.0, y - 1.5);
        painter.hline(
            light.x..=room.right() - 2.0,
            light.y,
            Stroke::new(1.5, WOOD),
        );
    }
}

/// A shelf along the top of `room`: its upper side, and its front edge.
fn shelf(painter: &Painter, room: Rect) {
    let (left, right, top) = (room.left(), room.right(), room.top());
    painter.add(Shape::convex_polygon(
        vec![
            pos2(left + 11.0, top),
            pos2(right, top),
            pos2(right, top + TOP),
            pos2(left, top + TOP),
        ],
        WOOD_TOP,
        outline(1.0),
    ));
    let front = Rect::from_min_max(pos2(left, top + TOP), pos2(right, top + TOP + LIP));
    painter.rect(front, 0.0, WOOD, outline(1.2), StrokeKind::Inside);
}

/// The upright boards, drawn over the rows, and the board all stands on.
pub(super) fn boards(painter: &Painter, plan: &Plan, all: Rect) {
    for post in 0..=plan.bays {
        let x = all.left() + post as f32 * (plan.bay + POST);
        let board = Rect::from_min_max(pos2(x, all.top()), pos2(x + POST, all.bottom()));
        painter.rect(board, 0.0, WOOD, outline(1.2), StrokeKind::Inside);
    }
    let floor = Rect::from_min_max(pos2(all.left(), all.bottom() - LIP), all.max);
    painter.rect(floor, 0.0, WOOD, outline(1.2), StrokeKind::Inside);
}

fn rod_y(plan: &Plan, top: f32) -> f32 {
    top + TOP + LIP + plan.half() * 0.30 + 4.0
}

/// The hanger of `place`: its hook lies over the rod.
pub(super) fn hanger(painter: &Painter, plan: &Plan, place: Rect) {
    let half = plan.half();
    let rod = place.top() + half * 0.30 + 4.0;
    let x = place.center().x;
    let hook = half * 0.17;
    let mut line: Vec<Pos2> = (0..=16_u8)
        .map(|step| {
            let angle = (190.0 + 230.0 * f32::from(step) / 16.0).to_radians();
            pos2(x + hook * angle.cos(), rod + hook * angle.sin())
        })
        .collect();
    let neck = pos2(x, rod + half * 0.42);
    line.push(neck);
    let wide = half * 0.54;
    let low = neck.y + half * 0.34;
    let frame = vec![
        neck,
        pos2(x + wide, low - 3.0),
        pos2(x + wide, low),
        pos2(x - wide, low),
        pos2(x - wide, low - 3.0),
    ];
    for (width, color) in [(5.0, HANGER_LINE), (2.6, HANGER)] {
        painter.line(line.clone(), Stroke::new(width, color));
        painter.add(Shape::closed_line(frame.clone(), Stroke::new(width, color)));
    }
}

/// A shirt on the hanger of `place`, with `name` on it. The one she wears has a `ring`.
pub(super) fn shirt(
    painter: &Painter,
    plan: &Plan,
    place: Rect,
    at: usize,
    name: &str,
    ring: Option<Color32>,
    lifted: bool,
) {
    let half = plan.half();
    let grow = if lifted { half * 1.05 } else { half };
    let top = pos2(
        place.center().x,
        place.top() + half * 0.30 + 4.0 + half * 0.50,
    );
    let [cloth, trim] = SHIRTS[at % SHIRTS.len()];
    let to = |x: f32, y: f32| top + vec2(x, y) * grow;
    let both = |points: &[(f32, f32)], paint: &dyn Fn(Vec<Pos2>)| {
        for side in [-1.0, 1.0] {
            paint(points.iter().map(|(x, y)| to(x * side, *y)).collect());
        }
    };
    let fill = |points: Vec<Pos2>, color| {
        painter.add(Shape::convex_polygon(points, color, Stroke::NONE));
    };
    // Short sleeves, long ones, or none.
    let sleeve: &[(f32, f32)] = match at % 3 {
        0 => &[(0.62, 0.10), (1.0, 0.56), (0.80, 0.78), (0.62, 0.62)],
        1 => &[(0.62, 0.10), (0.98, 1.16), (0.76, 1.24), (0.62, 0.62)],
        _ => &[],
    };
    let shoulder = if sleeve.is_empty() { 0.56 } else { 0.62 };
    if !sleeve.is_empty() {
        let mut wide = sleeve.to_vec();
        // Under the body, so that no seam shows.
        wide.push((0.45, 0.40));
        both(&wide, &|points| fill(points, cloth));
    }
    fill(
        [
            (-shoulder, 0.10),
            (-0.26, 0.0),
            (0.26, 0.0),
            (shoulder, 0.10),
            (0.68, 0.62),
            (0.70, 1.72),
            (-0.70, 1.72),
            (-0.68, 0.62),
        ]
        .iter()
        .map(|(x, y)| to(*x, *y))
        .collect(),
        cloth,
    );
    // Trim: the hem and the cuffs.
    fill(
        vec![
            to(-0.70, 1.62),
            to(0.70, 1.62),
            to(0.70, 1.72),
            to(-0.70, 1.72),
        ],
        trim,
    );
    if let [_, outer, inner, _] = sleeve {
        let up = |(x, y): (f32, f32)| {
            let lift = if at.is_multiple_of(3) {
                (-0.06, -0.07)
            } else {
                (-0.02, -0.09)
            };
            (x + lift.0, y + lift.1)
        };
        both(&[*outer, *inner, up(*inner), up(*outer)], &|p| {
            fill(p, trim)
        });
    }
    // The neck, with the inside of the back seen through it.
    let neck: Vec<Pos2> = (0..=12_u8)
        .map(|step| {
            let angle = std::f32::consts::PI * f32::from(step) / 12.0;
            to(0.26 * angle.cos(), 0.20 * angle.sin())
        })
        .collect();
    fill(neck.clone(), trim.lerp_to_gamma(LINE, 0.25));
    let mut edge: Vec<Pos2> = neck.clone();
    let mut left = vec![(shoulder, 0.10)];
    left.extend(sleeve.iter().skip(1));
    if sleeve.is_empty() {
        left.push((0.68, 0.62));
    }
    left.push((0.70, 1.72));
    edge.extend(left.iter().map(|(x, y)| to(-x, *y)));
    edge.extend(left.iter().rev().map(|(x, y)| to(*x, *y)));
    if let Some(ring) = ring {
        painter.add(Shape::closed_line(edge.clone(), Stroke::new(6.0, ring)));
    }
    painter.add(Shape::closed_line(edge, outline(1.6)));
    painter.line(neck, Stroke::new(2.4, trim.lerp_to_gamma(LINE, 0.35)));
    fold(painter, to(-0.52, 1.52), to(-0.44, 1.18), trim);
    fold(painter, to(0.54, 1.50), to(0.48, 1.24), trim);
    words(painter, to(0.0, 0.92), grow, name);
}

/// A soft crease in the cloth.
fn fold(painter: &Painter, from: Pos2, to: Pos2, color: Color32) {
    let bend = vec2((to.x - from.x) * 0.2, (to.y - from.y) * 0.5);
    painter.add(CubicBezierShape::from_points_stroke(
        [from, from + bend, to - vec2(0.0, bend.y * 0.4), to],
        false,
        Color32::TRANSPARENT,
        Stroke::new(1.2, color),
    ));
}

/// Every word on a line of its own, at most three.
pub(super) fn lines(name: &str) -> Vec<String> {
    let words: Vec<&str> = name.split_whitespace().collect();
    if words.len() <= 3 {
        return words.into_iter().map(str::to_owned).collect();
    }
    let each = words.len().div_ceil(3);
    words.chunks(each).map(|part| part.join(" ")).collect()
}

/// The name, as large as fits the shirt.
fn words(painter: &Painter, middle: Pos2, half: f32, name: &str) {
    let lines = lines(name);
    let (wide, high) = (half * 1.16, half * 1.10);
    let lay = |size: f32| -> Vec<_> {
        let font = crate::theme::semibold(size);
        lines
            .iter()
            .map(|line| painter.layout_no_wrap(line.clone(), font.clone(), INK))
            .collect()
    };
    let mut size = (half * 0.36).min(17.0);
    let mut laid = lay(size);
    while size > 7.5
        && (laid.iter().any(|line| line.size().x > wide)
            || laid.iter().map(|line| line.size().y).sum::<f32>() > high)
    {
        size -= 0.5;
        laid = lay(size);
    }
    let tall: f32 = laid.iter().map(|line| line.size().y).sum();
    let mut y = middle.y - tall * 0.5;
    let inside = Rect::from_center_size(middle, vec2(wide + 4.0, half * 1.4));
    let painter = painter.with_clip_rect(inside.intersect(painter.clip_rect()));
    for line in laid {
        let size = line.size();
        // A name too long even so begins at the left edge.
        let x = (middle.x - size.x * 0.5).max(inside.left());
        painter.galley(pos2(x, y), line, INK);
        y += size.y;
    }
}
