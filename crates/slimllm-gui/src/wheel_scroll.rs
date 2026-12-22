//! Scrolling as Windows does it: the wheel moves as many lines as Windows says, and a middle
//! click starts "autoscroll" (move away from the mark to scroll, faster the farther). It works
//! on the raw input, so every scrolling area gets it: while it runs, the app sees the pointer
//! resting on the mark and a wheel turning under it.

use eframe::egui::{
    self, Color32, CursorIcon, Event, Id, Key, LayerId, Modifiers, MouseWheelSource,
    MouseWheelUnit, Order, PointerButton, Pos2, Shape, Stroke, TouchPhase, pos2, vec2,
};

/// Pointer travel from the mark that does not scroll yet.
const DEAD: f32 = 12.0;
/// Fastest scroll, in points a second.
const FASTEST: f32 = 20_000.0;
/// Points one wheel line moves: Windows' usual 3 lines come to 100, as in web browsers.
const PER_LINE: f32 = 100.0 / 3.0;

/// Sets the wheel to the "lines to scroll" chosen in Windows' mouse settings.
pub(crate) fn follow_system_speed(ctx: &egui::Context) {
    let lines = system_lines();
    ctx.options_mut(|o| o.input_options.line_scroll_speed = lines * PER_LINE);
}

/// Windows' "lines to scroll at a time"; 3 (its default) elsewhere, when it cannot be read, or
/// for "one screen at a time".
fn system_lines() -> f32 {
    #[cfg(windows)]
    {
        let mut command = std::process::Command::new("reg");
        command.args([
            "query",
            r"HKCU\Control Panel\Desktop",
            "/v",
            "WheelScrollLines",
        ]);
        slimllm_core::engine::process::hide_std(&mut command);
        if let Some(lines) = command
            .output()
            .ok()
            .and_then(|o| lines_in(&String::from_utf8_lossy(&o.stdout)))
        {
            return lines;
        }
    }
    3.0
}

/// The number in `reg query` output, when it is a usable count.
#[cfg_attr(not(windows), allow(dead_code))]
fn lines_in(text: &str) -> Option<f32> {
    let value: u16 = text.split_whitespace().last()?.parse().ok()?;
    (value <= 100).then(|| f32::from(value))
}

/// Points a second for a pointer `away` points below (or, negative, above) the mark.
fn speed(away: f32) -> f32 {
    let past = (away.abs() - DEAD).max(0.0);
    (6.0 * past + 0.03 * past * past).min(FASTEST) * away.signum()
}

#[derive(Clone, Copy)]
struct Running {
    mark: Pos2,
    pointer: Pos2,
    /// The middle button is still down from the click that started it.
    held: bool,
    /// The pointer has left the mark, so letting go of a held button ends it.
    moved: bool,
}

#[derive(Default)]
pub(crate) struct AutoScroll {
    running: Option<Running>,
}

impl AutoScroll {
    /// Takes over the mouse while autoscroll runs. `allowed` is false where the wheel does
    /// something else (the large picture).
    pub(crate) fn input(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput, allowed: bool) {
        if !allowed {
            self.running = None;
            return;
        }
        let mut events = Vec::with_capacity(raw.events.len() + 2);
        for event in raw.events.drain(..) {
            let Some(mut run) = self.running else {
                match event {
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Middle,
                        pressed: true,
                        ..
                    } => {
                        self.running = Some(Running {
                            mark: pos,
                            pointer: pos,
                            held: true,
                            moved: false,
                        });
                    }
                    other => events.push(other),
                }
                continue;
            };
            let mut stop = false;
            match event {
                Event::PointerMoved(pos) => {
                    run.pointer = pos;
                    run.moved |= (pos.y - run.mark.y).abs() > DEAD;
                }
                Event::PointerButton {
                    button: PointerButton::Middle,
                    pressed: false,
                    ..
                } if run.held => {
                    stop = run.moved;
                    run.held = false;
                }
                // Any other click only stops it: nothing under the pointer is pressed.
                Event::PointerButton { pressed: true, .. } => stop = true,
                Event::PointerButton { .. } | Event::PointerGone => {}
                Event::Key {
                    key: Key::Escape,
                    pressed: true,
                    ..
                } => stop = true,
                Event::MouseWheel { .. } | Event::WindowFocused(false) => {
                    stop = true;
                    events.push(event);
                }
                other => events.push(other),
            }
            if stop {
                events.push(Event::PointerMoved(run.pointer));
                self.running = None;
            } else {
                self.running = Some(run);
            }
        }
        if let Some(run) = self.running {
            events.push(Event::PointerMoved(run.mark));
            let step = speed(run.pointer.y - run.mark.y) * ctx.input(|i| i.stable_dt).min(0.05);
            if step != 0.0 {
                events.push(Event::MouseWheel {
                    unit: MouseWheelUnit::Point,
                    delta: vec2(0.0, -step),
                    phase: TouchPhase::Move,
                    source: MouseWheelSource::Wheel,
                    modifiers: Modifiers::NONE,
                });
            }
        }
        raw.events = events;
    }

    /// The round mark with its two arrows, and the up-down cursor.
    pub(crate) fn draw(&self, ctx: &egui::Context) {
        let Some(run) = self.running else {
            return;
        };
        let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::unique("autoscroll")));
        let at = run.mark;
        let ink = Color32::from_gray(40);
        painter.circle(
            at,
            14.0,
            Color32::from_white_alpha(230),
            Stroke::new(1.0, ink),
        );
        painter.circle_filled(at, 2.0, ink);
        for way in [-1.0, 1.0] {
            painter.add(Shape::convex_polygon(
                vec![
                    pos2(at.x, at.y + way * 11.0),
                    pos2(at.x - 4.5, at.y + way * 5.5),
                    pos2(at.x + 4.5, at.y + way * 5.5),
                ],
                ink,
                Stroke::NONE,
            ));
        }
        ctx.set_cursor_icon(CursorIcon::ResizeVertical);
        ctx.request_repaint();
    }
}
