//! The visual system. Every view takes its spacing, type sizes, radii, shadows and colors from
//! here; nothing else in the crate should contain a literal pixel size or color.
//!
//! Spacing is a 4 px grid, text is Inter in four sizes (JetBrains Mono for code), there is one
//! blue accent, every color comes in a light and a dark version, and raised surfaces (windows,
//! menus, the input card) float on soft two-layer shadows.

use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, FontId, Margin, Shadow, Stroke, TextStyle,
};

pub use crate::theme_fonts::{medium, semibold};

#[path = "theme_widgets.rs"]
mod widgets;
#[cfg(test)]
use widgets::accent_label;
pub use widgets::{
    Filled, canvas_frame, card_frame, danger_button, hover_outline, muted, panel_frame,
    primary_button, section, strong, title,
};

/// Spacing on a 4 px grid.
pub const SP1: f32 = 4.0;
pub const SP2: f32 = 8.0;
pub const SP3: f32 = 12.0;
pub const SP4: f32 = 16.0;
pub const SP6: f32 = 24.0;

/// Type scale (points): caption, body, title, and the code size.
pub const TEXT_SMALL: f32 = 12.0;
pub const TEXT_BODY: f32 = 14.0;
pub const TEXT_TITLE: f32 = 17.0;
pub const TEXT_CODE: f32 = 13.0;

/// Corner radii: small controls, menus and cards, windows, chat bubbles.
pub const RADIUS_CONTROL: u8 = 8;
pub const RADIUS_MENU: u8 = 10;
pub const RADIUS_WINDOW: u8 = 14;
pub const RADIUS_BUBBLE: u8 = 18;

/// Height of ordinary buttons, combo boxes and single-line fields.
pub const CONTROL_HEIGHT: f32 = 30.0;

/// Both left panes (Chat history, Audio controls) open this wide for a new user.
pub const LEFT_WIDTH: f32 = 280.0;
/// Chat history pane limits.
pub const SIDE_MIN: f32 = 180.0;
pub const SIDE_MAX: f32 = 420.0;
/// The right panel opens wide enough for its pickers, hints and buttons.
pub const RIGHT_WIDTH: f32 = 352.0;
/// Narrowest width that keeps right-panel labels and the four model controls readable.
pub const RIGHT_MIN: f32 = 352.0;
/// Keep enough room for the central conversation or image workspace when a side pane is open.
pub const CENTER_MIN: f32 = 360.0;
pub const RIGHT_MAX: f32 = 520.0;
/// Audio's left control bar (the Audiobook Maker column) limits.
pub const AUDIO_LEFT_MIN: f32 = 260.0;
pub const AUDIO_LEFT_MAX: f32 = 420.0;
/// The Assistant tab's character panel.
pub const ASSISTANT_CHAT_WIDTH: f32 = 420.0;
/// The message box under the character needs this much; less would push it over the settings.
pub const CHARACTER_MIN: f32 = 280.0;
/// A wide chat gives way until the character has this much.
pub const CHARACTER_WIDTH: f32 = 460.0;
pub const ASSISTANT_CHAT_MAX: f32 = 1200.0;
/// A bubble takes at most this share of the feed width.
pub const BUBBLE_SHARE: f32 = 0.75;
/// Animation length for panels and menus (seconds).
pub const ANIM: f32 = 0.15;

/// Colors for one theme.
#[derive(Clone, Copy)]
pub struct Palette {
    pub accent: Color32,
    pub accent_text: Color32,
    /// "Connect to Hugging Face": a colour used nowhere else.
    #[allow(dead_code)] // used once the Hugging Face connect button lands
    pub signin: Color32,
    #[allow(dead_code)]
    pub signin_text: Color32,
    /// The window behind the feed.
    pub canvas: Color32,
    /// The light behind the Assistant's character; it fades into the canvas.
    pub backdrop: Color32,
    /// Side panels and bars.
    pub panel: Color32,
    /// Raised controls (buttons, fields, cards) on a panel.
    pub surface: Color32,
    /// Hairlines between areas and around controls.
    pub border: Color32,
    /// Control outlines on hover and focus.
    pub border_strong: Color32,
    pub text: Color32,
    /// Secondary text.
    pub muted: Color32,
    pub ai_bubble: Color32,
    pub ai_text: Color32,
    pub danger: Color32,
    pub ok: Color32,
    /// Warnings and "stale" states.
    pub warn: Color32,
    /// Hover and pressed backgrounds for quiet controls and rows.
    pub hover: Color32,
    pub pressed: Color32,
    /// Shadow color under raised surfaces.
    pub shadow: Color32,
}

pub fn palette(dark: bool) -> Palette {
    let c = Color32::from_rgb;
    if dark {
        // Three clear steps (canvas < panel < surface) with a faint cool tint, so cards and
        // panels read as layers instead of one flat grey.
        Palette {
            accent: c(28, 134, 255),
            signin: c(175, 82, 222),
            signin_text: Color32::WHITE,
            accent_text: Color32::WHITE,
            canvas: c(16, 17, 21),
            backdrop: c(44, 49, 63),
            panel: c(23, 25, 30),
            surface: c(33, 36, 43),
            border: c(43, 46, 55),
            border_strong: c(62, 66, 79),
            text: c(237, 238, 242),
            muted: c(150, 155, 168),
            ai_bubble: c(36, 39, 47),
            ai_text: c(237, 238, 242),
            danger: c(255, 105, 97),
            ok: c(48, 209, 88),
            warn: c(255, 176, 56),
            hover: c(40, 43, 51),
            pressed: c(50, 54, 64),
            shadow: Color32::from_black_alpha(120),
        }
    } else {
        // A soft off-white canvas and a cool grey panel; white cards sit on top of both.
        Palette {
            accent: c(0, 102, 214),
            signin: c(137, 44, 190),
            signin_text: Color32::WHITE,
            accent_text: Color32::WHITE,
            canvas: c(251, 251, 253),
            backdrop: c(221, 228, 242),
            panel: c(243, 244, 247),
            surface: c(255, 255, 255),
            border: c(224, 226, 232),
            border_strong: c(201, 205, 214),
            text: c(22, 24, 29),
            muted: c(94, 99, 112),
            ai_bubble: c(238, 240, 245),
            ai_text: c(22, 24, 29),
            danger: c(205, 43, 38),
            ok: c(25, 135, 64),
            warn: c(176, 98, 0),
            hover: c(233, 235, 240),
            pressed: c(223, 226, 233),
            // Slate-tinted, so shadows look like shade rather than grey smudges.
            shadow: Color32::from_rgba_unmultiplied(16, 24, 40, 30),
        }
    }
}

/// The palette of the theme the `ui` is drawn in.
pub fn colors(ui: &egui::Ui) -> Palette {
    palette(ui.visuals().dark_mode)
}

/// A soft shadow for floating surfaces: windows (`lift` large) and menus (small).
pub fn shadow(p: &Palette, lift: u8) -> Shadow {
    // Light from above: a short drop and a wide, soft blur (less heavy than a deep drop).
    Shadow {
        offset: [0, (lift / 4) as i8],
        blur: lift.saturating_mul(3) / 2,
        spread: 0,
        color: p.shadow,
    }
}

/// A faint shadow that only separates a card from the surface under it.
pub fn card_shadow(p: &Palette) -> Shadow {
    Shadow {
        offset: [0, 2],
        blur: 10,
        spread: 0,
        color: p.shadow.gamma_multiply(0.75),
    }
}

/// A soft glow in the accent color under things that stand out: your messages, the focused
/// input card.
pub fn accent_glow(p: &Palette, strength: f32) -> Shadow {
    Shadow {
        offset: [0, 3],
        blur: 16,
        spread: 0,
        color: p.accent.gamma_multiply(strength),
    }
}

/// The soft accent tint behind a selected row (the open chat); a little stronger on hover.
pub fn selected_fill(ui: &egui::Ui, hovered: bool) -> Color32 {
    let p = colors(ui);
    let base = if ui.visuals().dark_mode { 0.20 } else { 0.11 };
    p.accent
        .gamma_multiply(if hovered { base * 1.35 } else { base })
}

/// What a control's mode is right now; a control whose mode is on stays tinted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Idle,
    /// Running (playing, generating, exporting): the accent.
    Active,
    /// Paused: orange.
    Paused,
    /// A stop or cancel while something runs: red.
    Danger,
}

/// The tint of a mode; `None` when idle.
pub fn mode_color(p: &Palette, mode: Mode) -> Option<Color32> {
    match mode {
        Mode::Idle => None,
        Mode::Active => Some(p.accent),
        Mode::Paused => Some(p.warn),
        Mode::Danger => Some(p.danger),
    }
}

/// How long the accent flash after a click lasts (seconds).
pub const FLASH: f32 = 0.45;

/// 0..=1: full while the button is held down, then fading out over [`FLASH`] after a click.
/// Keeps repainting while it fades.
pub fn click_flash(ui: &egui::Ui, response: &egui::Response) -> f32 {
    if response.is_pointer_button_down_on() {
        return 1.0;
    }
    let id = response.id.with("click-flash");
    let now = ui.input(|i| i.time);
    if response.clicked() {
        ui.ctx().data_mut(|d| d.insert_temp(id, now));
    }
    let Some(at) = ui.ctx().data(|d| d.get_temp::<f64>(id)) else {
        return 0.0;
    };
    let t = ((now - at) as f32 / FLASH).clamp(0.0, 1.0);
    if t >= 1.0 {
        ui.ctx().data_mut(|d| d.remove::<f64>(id));
        return 0.0;
    }
    ui.ctx().request_repaint();
    (1.0 - t) * (1.0 - t)
}

/// Installs fonts, sizes, spacing, shadows and colors for both themes. Called once at start.
pub fn apply(ctx: &egui::Context) {
    crate::theme_fonts::install(ctx);
    ctx.all_styles_mut(|style| {
        let text = |size| FontId::new(size, FontFamily::Proportional);
        style.text_styles = [
            (TextStyle::Small, text(TEXT_SMALL)),
            (TextStyle::Body, text(TEXT_BODY)),
            (TextStyle::Button, medium(TEXT_BODY)),
            (TextStyle::Heading, semibold(TEXT_TITLE)),
            (
                TextStyle::Monospace,
                FontId::new(TEXT_CODE, FontFamily::Monospace),
            ),
        ]
        .into();
        let s = &mut style.spacing;
        s.item_spacing = egui::vec2(SP2, SP2);
        s.button_padding = egui::vec2(SP3, SP1 + 1.0);
        s.interact_size.y = CONTROL_HEIGHT;
        s.window_margin = Margin::same(SP4 as i8 + 2);
        s.menu_margin = Margin::same(SP1 as i8 + 2);
        s.menu_spacing = SP1;
        s.menu_width = 180.0;
        s.combo_height = 320.0;
        s.icon_width = 16.0;
        s.icon_width_inner = 9.0;
        s.icon_spacing = SP2 - 2.0;
        s.tooltip_width = 320.0;
        s.indent = SP4 + 2.0;
        // A solid bar with its own room and a visible track, so a list that goes on is
        // plain to see.
        s.scroll = egui::style::ScrollStyle::solid();
        s.scroll.bar_width = 10.0;
        style.animation_time = ANIM;
    });
    for (theme, dark) in [(egui::Theme::Light, false), (egui::Theme::Dark, true)] {
        let p = palette(dark);
        ctx.style_mut_of(theme, |style| visuals(&mut style.visuals, &p));
    }
}

fn visuals(v: &mut egui::Visuals, p: &Palette) {
    let radius = CornerRadius::same(RADIUS_CONTROL);
    v.panel_fill = p.panel;
    v.window_fill = p.surface;
    v.extreme_bg_color = p.canvas;
    // Fields sit a step below the cards they are on (dark) or are plain white (light).
    v.text_edit_bg_color = Some(if v.dark_mode {
        p.panel.lerp_to_gamma(p.surface, 0.4)
    } else {
        p.surface
    });
    v.code_bg_color = p.hover;
    v.faint_bg_color = p.hover;
    v.warn_fg_color = p.warn;
    v.error_fg_color = p.danger;
    v.window_stroke = Stroke::new(1.0, p.border);
    v.window_corner_radius = CornerRadius::same(RADIUS_WINDOW);
    v.window_shadow = shadow(p, 36);
    v.window_highlight_topmost = false;
    v.popup_shadow = shadow(p, 18);
    v.menu_corner_radius = CornerRadius::same(RADIUS_MENU);
    v.hyperlink_color = p.accent;
    v.selection.bg_fill = p
        .accent
        .gamma_multiply(if v.dark_mode { 0.32 } else { 0.16 });
    v.selection.stroke = Stroke::new(1.0, p.accent);
    v.override_text_color = Some(p.text);
    v.weak_text_color = Some(p.muted);
    v.striped = false;
    v.indent_has_left_vline = false;
    v.slider_trailing_fill = true;
    v.handle_shape = egui::style::HandleShape::Circle;
    v.resize_corner_size = 10.0;
    v.interact_cursor = Some(egui::CursorIcon::PointingHand);
    v.collapsing_header_frame = false;
    let w = &mut v.widgets;
    for state in [
        &mut w.noninteractive,
        &mut w.inactive,
        &mut w.hovered,
        &mut w.active,
        &mut w.open,
    ] {
        state.corner_radius = radius;
        state.expansion = 0.0;
        state.fg_stroke = Stroke::new(1.0, p.text);
    }
    // Labels, separators and frames.
    w.noninteractive.bg_fill = p.panel;
    w.noninteractive.weak_bg_fill = p.panel;
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
    w.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    // Buttons and fields at rest: a raised surface with a hairline.
    w.inactive.weak_bg_fill = p.surface;
    w.inactive.bg_fill = p.pressed;
    w.inactive.bg_stroke = Stroke::new(1.0, p.border);
    w.hovered.weak_bg_fill = p.hover;
    w.hovered.bg_fill = p.border_strong;
    w.hovered.bg_stroke = Stroke::new(1.0, p.border_strong.lerp_to_gamma(p.accent, 0.55));
    w.active.weak_bg_fill = p.pressed;
    w.active.bg_fill = p.accent;
    w.active.bg_stroke = Stroke::new(1.0, p.border_strong);
    w.open.weak_bg_fill = p.hover;
    w.open.bg_fill = p.pressed;
    w.open.bg_stroke = Stroke::new(1.0, p.border_strong.lerp_to_gamma(p.accent, 0.55));
}

/// Honours `SLIMLLM_GUI_THEME=light|dark` (for screenshots and tests); anything else
/// follows the system theme.
pub fn apply_preference(ctx: &egui::Context) {
    match std::env::var("SLIMLLM_GUI_THEME").as_deref() {
        Ok("dark") => ctx.set_theme(egui::ThemePreference::Dark),
        Ok("light") => ctx.set_theme(egui::ThemePreference::Light),
        _ => {}
    }
}

/// Keeps the native title bar in step with the app's theme (dark title bar in dark mode on
/// Windows). Sends the command only when the theme changed since the last frame.
pub fn sync_window_theme(ctx: &egui::Context, last_dark: &mut Option<bool>) {
    let dark = ctx.theme() == egui::Theme::Dark;
    if *last_dark != Some(dark) {
        *last_dark = Some(dark);
        let theme = if dark {
            egui::SystemTheme::Dark
        } else {
            egui::SystemTheme::Light
        };
        ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(theme));
    }
}

#[cfg(test)]
#[path = "theme_tests.rs"]
mod tests;
