//! Icon controls and delayed tooltips for assistant messages.

use std::time::Duration;

use eframe::egui::{self, Shape, Stroke, vec2};

#[derive(Clone, Copy)]
pub(crate) enum AnswerAction {
    Edit,
    Redo,
    Remove,
    Draw,
    Resume,
}

impl AnswerAction {
    fn title(self) -> &'static str {
        match self {
            Self::Edit => "Edit",
            Self::Redo => "Redo",
            Self::Remove => "Remove",
            Self::Draw => "Draw this",
            Self::Resume => "Continue",
        }
    }

    fn paint(self, ui: &egui::Ui, response: &egui::Response) {
        let stroke = Stroke::new(1.4, ui.style().interact(response).fg_stroke.color);
        let center = response.rect.center();
        let point = |x, y| center + vec2(x, y);
        let path = |points: &[(f32, f32)]| {
            ui.painter().add(Shape::line(
                points.iter().map(|&(x, y)| point(x, y)).collect(),
                stroke,
            ));
        };
        match self {
            Self::Edit => {
                path(&[
                    (-6., 6.),
                    (-5., 2.),
                    (3., -6.),
                    (6., -3.),
                    (-2., 5.),
                    (-6., 6.),
                ]);
                path(&[(1., -4.), (4., -1.)]);
            }
            Self::Redo => {
                let arc = (0..=24)
                    .map(|step| {
                        let angle = (30.0 + 285.0 * step as f32 / 24.0).to_radians();
                        point(5.5 * angle.cos(), 5.5 * angle.sin())
                    })
                    .collect();
                ui.painter().add(Shape::line(arc, stroke));
                path(&[(0., -4.), (4., -4.), (4., -8.)]);
            }
            Self::Remove => {
                path(&[(-6., -4.), (6., -4.)]);
                path(&[(-2., -4.), (-2., -6.), (2., -6.), (2., -4.)]);
                path(&[(-4., -4.), (-3., 6.), (3., 6.), (4., -4.)]);
                path(&[(0., -1.), (0., 3.)]);
            }
            // A framed landscape: a hill and the sun.
            Self::Draw => {
                path(&[(-7., -6.), (7., -6.), (7., 6.), (-7., 6.), (-7., -6.)]);
                path(&[(-7., 4.), (-2., -1.), (1., 2.), (3., 0.), (7., 4.)]);
                ui.painter()
                    .circle_filled(point(3.5, -3.), 1.3, stroke.color);
            }
            Self::Resume => {
                let start = response.rect.left_center() + vec2(12.0, 0.0);
                let points = [(-3., -5.), (4., 0.), (-3., 5.)].map(|(x, y)| start + vec2(x, y));
                ui.painter().add(Shape::convex_polygon(
                    points.to_vec(),
                    stroke.color,
                    Stroke::NONE,
                ));
            }
        }
    }
}

pub(crate) fn icon_button(
    ui: &mut egui::Ui,
    action: AnswerAction,
    blocked: Option<&str>,
) -> egui::Response {
    let title = action.title();
    // Continue says its name: its arrow alone looks like Voice's Play key.
    let label = if matches!(action, AnswerAction::Resume) {
        "\u{2003}Continue"
    } else {
        ""
    };
    let response = ui.add_enabled(
        blocked.is_none(),
        egui::Button::new(label).min_size(vec2(26.0, 24.0)),
    );
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, response.enabled(), title));
    action.paint(ui, &response);
    delayed_tooltip(&response, title, blocked);
    response
}

fn delayed_tooltip(response: &egui::Response, title: &str, blocked: Option<&str>) {
    const DELAY: f64 = 1.0;
    let ctx = &response.ctx;
    let id = response.id.with("tooltip-start");
    let hovered = response.hovered() || (!response.enabled() && response.contains_pointer());
    if !hovered {
        ctx.data_mut(|data| data.remove::<(f64, u64)>(id));
        return;
    }
    let now = ctx.input(|input| input.time);
    let frame = ctx.cumulative_frame_nr();
    let start = ctx.data_mut(|data| {
        let (start, last_frame) = data.get_temp_mut_or_insert_with(id, || (now, frame));
        if frame.saturating_sub(*last_frame) > 1 {
            *start = now;
        }
        *last_frame = frame;
        *start
    });
    let remaining = DELAY - (now - start);
    if remaining > 0.0 {
        ctx.request_repaint_after(Duration::from_secs_f64(remaining));
        return;
    }
    egui::Tooltip::for_widget(response).show(|ui| {
        ui.label(title);
        if let Some(reason) = blocked {
            ui.label(reason);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::tests::{pointer, sized};

    #[test]
    fn each_button_waits_a_second_for_its_tooltip() {
        let ctx = egui::Context::default();
        let mut buttons = Vec::new();
        let mut draw = |input: egui::RawInput| {
            ctx.run_ui(input, |ui| {
                buttons.clear();
                ui.horizontal(|ui| {
                    buttons.push(icon_button(ui, AnswerAction::Edit, None));
                    buttons.push(icon_button(ui, AnswerAction::Resume, Some("Unavailable")));
                });
            })
            .drop_without_applying_deltas();
            buttons.clone()
        };
        let buttons = draw(sized(500.0, 200.0));
        let hover = |button: &egui::Response, time| egui::RawInput {
            time: Some(time),
            ..pointer(button.rect.center(), None)
        };
        for (index, button) in buttons.iter().enumerate() {
            let start = 1.0 + 2.0 * index as f64;
            draw(hover(button, start));
            draw(hover(button, start + 0.99));
            assert!(!egui::Tooltip::was_tooltip_open_last_frame(&ctx, button.id));
            draw(hover(button, start + 1.01));
            draw(hover(button, start + 1.02));
            assert!(egui::Tooltip::was_tooltip_open_last_frame(&ctx, button.id));
        }
    }
}
