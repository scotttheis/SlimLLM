//! Rows of the Chat and Audio model pickers: the model on the left, a heart on the right.
//! A hearted model moves to the top of its list (`slimllm_core::favorites`).

use eframe::egui::{self, AtomExt as _, Button, Color32, Sense, Stroke, vec2};
use slimllm_core::favorites::{FavoriteKind, Favorites};

use crate::state::GuiState;
use crate::theme;

impl GuiState {
    /// Reads the favorites file (the desktop app and `slimllm mcp` share it).
    pub fn load_favorites(&mut self, data_dir: &std::path::Path) {
        self.favorites_dir = Some(data_dir.to_path_buf());
        self.favorites = Favorites::load(data_dir);
    }

    /// Picks up favorites changed elsewhere (an MCP client) when a list opens.
    pub fn reload_favorites(&mut self) {
        if let Some(dir) = &self.favorites_dir {
            self.favorites = Favorites::load(dir);
        }
    }

    /// The heart: favorite or not, saved at once.
    pub fn toggle_favorite(&mut self, kind: FavoriteKind, id: &str) {
        self.reload_favorites();
        self.favorites.toggle(kind, id);
        if let Some(dir) = &self.favorites_dir
            && let Err(error) = self.favorites.save(dir)
        {
            tracing::warn!("could not save favorite models: {error}");
        }
    }

    /// The list's order: favorites first, the rest as given.
    pub fn favorites_first<'a, T>(
        &self,
        kind: FavoriteKind,
        items: &'a [T],
        id: impl Fn(&T) -> &str,
    ) -> Vec<&'a T> {
        let mut sorted: Vec<&T> = items.iter().collect();
        self.favorites.sort(kind, &mut sorted, |item| id(item));
        sorted
    }
}

/// What a click on a row did.
#[derive(Clone, Copy, Debug)]
pub struct RowClick {
    pub chosen: bool,
    pub heart: bool,
    /// Where the model button is.
    pub rect: egui::Rect,
}

/// One picker row: the model button fills the row and the heart sits at its right end.
pub fn model_row(
    ui: &mut egui::Ui,
    enabled: bool,
    selected: bool,
    text: impl Into<egui::WidgetText>,
    favorite: bool,
    heart_id: egui::Id,
) -> RowClick {
    let text = text.into();
    let heart = ui.spacing().interact_size.y;
    let gap = ui.spacing().item_spacing.x;
    ui.horizontal(|ui| {
        let width = (ui.available_width() - heart - gap).max(0.0);
        let item = ui.add_enabled(
            enabled,
            // The name fills the button and starts at its left edge, like any list.
            Button::selectable(
                selected,
                text.atom_grow(true).atom_align(egui::Align2::LEFT_CENTER),
            )
            .min_size(vec2(width, 0.0)),
        );
        let hearted = heart_button(ui, favorite, heart_id, item.rect.height().max(heart));
        RowClick {
            chosen: item.clicked(),
            heart: hearted.clicked(),
            rect: item.rect,
        }
    })
    .inner
}

fn heart_button(ui: &mut egui::Ui, favorite: bool, id: egui::Id, height: f32) -> egui::Response {
    let size = ui.spacing().interact_size.y;
    let (rect, _) = ui.allocate_exact_size(vec2(size, height), Sense::hover());
    let response = ui
        .interact(rect, id, Sense::click())
        .on_hover_text(if favorite {
            "Remove from favorites"
        } else {
            "Favorite: keep at the top"
        });
    let colors = theme::colors(ui);
    let color = if favorite {
        colors.danger
    } else if response.hovered() {
        colors.danger.gamma_multiply(0.7)
    } else {
        colors.muted
    };
    let heart = egui::Rect::from_center_size(rect.center(), vec2(size, size) * 0.62);
    paint_heart(ui.painter(), heart, favorite, color);
    response
}

/// Points around a heart filling `rect` (the classic heart curve), top notch first.
fn heart_points(rect: egui::Rect) -> Vec<egui::Pos2> {
    const STEPS: usize = 40;
    (0..STEPS)
        .map(|i| {
            let t = i as f32 / STEPS as f32 * std::f32::consts::TAU;
            let x = 16.0 * t.sin().powi(3);
            let y =
                13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos();
            // x runs -16..16 and y -17..12; flip y so the point is at the bottom.
            egui::pos2(
                rect.center().x + x / 32.0 * rect.width(),
                rect.top() + (12.0 - y) / 29.0 * rect.height(),
            )
        })
        .collect()
}

fn paint_heart(painter: &egui::Painter, rect: egui::Rect, filled: bool, color: Color32) {
    let points = heart_points(rect);
    if filled {
        // A heart is not convex, but every edge is visible from a point inside its middle,
        // so a fan of triangles from there fills it.
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(
            egui::pos2(rect.center().x, rect.top() + rect.height() * 0.45),
            color,
        );
        for point in &points {
            mesh.colored_vertex(*point, color);
        }
        let n = points.len() as u32;
        for i in 0..n {
            mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
        }
        painter.add(mesh);
    }
    painter.add(egui::Shape::closed_line(points, Stroke::new(1.5, color)));
}

/// egui keeps an open list at the size it had, so a list that fills in after it opened
/// (opening it re-reads the models) stayed a few rows tall with a scroll bar until it was
/// opened again. Forgetting the size when the rows change makes egui measure it again on
/// the next frame. `rows` is anything that changes when the list does.
pub fn remeasure_list_when_it_changes(ctx: &egui::Context, popup: egui::Id, rows: u64) {
    let rows_id = popup.with("rows");
    let before: Option<u64> = ctx.data_mut(|d| {
        let before = d.get_temp(rows_id);
        d.insert_temp(rows_id, rows);
        before
    });
    if before.is_none_or(|before| before == rows) {
        return;
    }
    if let Some(mut area) = egui::AreaState::load(ctx, popup) {
        area.size = None;
        let layer = egui::LayerId::new(egui::Order::Foreground, popup);
        ctx.memory_mut(|m| m.areas_mut().set_state(layer, area));
        ctx.request_repaint();
    }
}

/// The heart's id in a picker, for tests and the hover check.
pub fn heart_id(kind: FavoriteKind, model: &str) -> egui::Id {
    egui::Id::unique(("model-heart", kind == FavoriteKind::Chat, model))
}
