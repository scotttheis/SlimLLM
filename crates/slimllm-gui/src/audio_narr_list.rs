//! The right bar's narrator list: the chosen model's narrators only, with search and one
//! Filter button (sort, accent, gender, voice kind). Renaming lives in Manage Narrators.

use eframe::egui::{self, Button, Color32, PopupCloseBehavior, Sense, TextEdit};
use slimllm_audio::narrators::{AccentTag, GenderTag, Narrator};

use crate::audio_narr::{AudioNarratorState, NarratorSort, VoiceKind};
use crate::audio_narr_view_ids::{
    filter_button_id, manage_button_id, narrator_entry_id, search_id,
};
use crate::state::GuiState;
use crate::theme;

/// True when the right bar has something to offer: at least one narrator for the chosen
/// speech model. With none, the whole card hides.
pub(crate) fn has_narrator_options(state: &GuiState) -> bool {
    !state.audio.narrators.usable().is_empty()
}

/// What the Filter menu can offer for the current list; unknown ("Other") tags are left out.
struct Choices {
    accents: Vec<AccentTag>,
    genders: Vec<GenderTag>,
    kinds: Vec<VoiceKind>,
    many: bool,
}

impl Choices {
    fn of(usable: &[Narrator]) -> Self {
        Self {
            accents: distinct(
                usable
                    .iter()
                    .map(|n| n.accent)
                    .filter(|a| *a != AccentTag::Other),
            ),
            genders: distinct(
                usable
                    .iter()
                    .map(|n| n.gender)
                    .filter(|g| *g != GenderTag::Other),
            ),
            kinds: distinct(usable.iter().map(VoiceKind::of)),
            many: usable.len() > 1,
        }
    }

    fn tags_differ(&self) -> bool {
        self.accents.len() > 1 || self.genders.len() > 1
    }
}

/// The right bar's Narrators card.
pub(crate) fn narrators_section(ui: &mut egui::Ui, state: &mut GuiState) {
    let (entries, show_tags) = {
        let narrators = &mut state.audio.narrators;
        let usable: Vec<Narrator> = narrators.usable().into_iter().cloned().collect();
        let choices = Choices::of(&usable);
        drop_stale_filters(narrators, &choices);
        if choices.many {
            // Filter on the right; with a long list, search fills the rest of the row.
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    filter_button(ui, narrators, &choices);
                    if usable.len() > 8 {
                        let search = ui.add(
                            TextEdit::singleline(&mut narrators.search)
                                .hint_text("Search narrators")
                                .desired_width(f32::INFINITY),
                        );
                        ui.interact(search.rect, search_id(), Sense::hover());
                    }
                });
            });
        }
        let entries: Vec<Narrator> = narrators.visible().into_iter().cloned().collect();
        (entries, choices.tags_differ())
    };
    ui.add_space(theme::SP1);
    if entries.is_empty() {
        ui.label(theme::muted(
            ui,
            "No narrator matches. Clear the search or filters.",
        ));
    }
    let line_count = state.audio.book.selection.len();
    let hint = match line_count {
        0 if state.audio.book.rows.is_empty() => {
            "Click a narrator. The text you open next will use it.".to_owned()
        }
        0 => "Click a narrator to use it for every line.".to_owned(),
        1 => "1 line selected".to_owned(),
        count => format!("{count} lines selected"),
    };
    ui.label(theme::muted(ui, hint));
    let mut rows = Vec::with_capacity(entries.len());
    for narrator in &entries {
        let row = NarratorRow::new(
            ui,
            narrator_entry_id(&narrator.name),
            narrator_label(narrator, show_tags),
        );
        if row.response.clicked() {
            pick(state, &narrator.name);
        }
        rows.push(row);
    }
    let selected = shown_as_picked(state);
    for (narrator, row) in entries.iter().zip(rows) {
        row.paint(ui, narrator, selected == Some(narrator.name.as_str()));
    }
    ui.add_space(theme::SP1);
    let manage =
        ui.add(Button::new("Manage Narrators…").min_size(egui::vec2(ui.available_width(), 26.0)));
    ui.interact(manage.rect, manage_button_id(), Sense::hover());
    if manage.clicked() {
        state.audio.narrators.manager_open = true;
    }
}

/// A choice that no longer matches anything must not leave an empty list behind.
fn drop_stale_filters(narrators: &mut AudioNarratorState, choices: &Choices) {
    if narrators
        .accent_filter
        .is_some_and(|f| !choices.accents.contains(&f))
    {
        narrators.accent_filter = None;
    }
    if narrators
        .gender_filter
        .is_some_and(|f| !choices.genders.contains(&f))
    {
        narrators.gender_filter = None;
    }
    if narrators.kind_filter.is_some() && choices.kinds.len() < 2 {
        narrators.kind_filter = None;
    }
}

fn active_filters(narrators: &AudioNarratorState) -> usize {
    usize::from(narrators.accent_filter.is_some())
        + usize::from(narrators.gender_filter.is_some())
        + usize::from(narrators.kind_filter.is_some())
}

/// One small button; its menu stays open while choices are picked.
fn filter_button(ui: &mut egui::Ui, narrators: &mut AudioNarratorState, choices: &Choices) {
    let active = active_filters(narrators);
    let label = if active == 0 {
        "Filter".to_owned()
    } else {
        format!("Filter · {active}")
    };
    let config = egui::containers::menu::MenuConfig::new()
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside);
    let (response, _) = egui::containers::menu::MenuButton::new(label)
        .config(config)
        .ui(ui, |ui| filter_menu(ui, narrators, choices));
    ui.interact(response.rect, filter_button_id(), Sense::hover());
}

fn filter_menu(ui: &mut egui::Ui, narrators: &mut AudioNarratorState, choices: &Choices) {
    ui.set_min_width(160.0);
    ui.label(theme::section(ui, "SORT BY"));
    ui.radio_value(&mut narrators.sort, NarratorSort::Name, "Name");
    if !choices.genders.is_empty() {
        ui.radio_value(&mut narrators.sort, NarratorSort::Gender, "Gender");
    }
    if !choices.accents.is_empty() {
        ui.radio_value(&mut narrators.sort, NarratorSort::Accent, "Accent");
    }
    if choices.genders.len() > 1 {
        ui.separator();
        ui.label(theme::section(ui, "GENDER"));
        ui.radio_value(&mut narrators.gender_filter, None, "All");
        for gender in &choices.genders {
            ui.radio_value(
                &mut narrators.gender_filter,
                Some(*gender),
                gender_word(*gender),
            );
        }
    }
    if choices.accents.len() > 1 {
        ui.separator();
        ui.label(theme::section(ui, "ACCENT"));
        ui.radio_value(&mut narrators.accent_filter, None, "All");
        for accent in &choices.accents {
            ui.radio_value(
                &mut narrators.accent_filter,
                Some(*accent),
                accent_name(Some(*accent)),
            );
        }
    }
    if choices.kinds.len() > 1 {
        ui.separator();
        ui.label(theme::section(ui, "VOICE"));
        ui.radio_value(&mut narrators.kind_filter, None, "All");
        ui.radio_value(
            &mut narrators.kind_filter,
            Some(VoiceKind::BuiltIn),
            "Built-in",
        );
        ui.radio_value(
            &mut narrators.kind_filter,
            Some(VoiceKind::MyVoice),
            "My voices",
        );
    }
    if active_filters(narrators) > 0 {
        ui.separator();
        if ui.button("Clear filters").clicked() {
            narrators.accent_filter = None;
            narrators.gender_filter = None;
            narrators.kind_filter = None;
        }
    }
}

fn distinct<T: PartialEq + Copy>(items: impl Iterator<Item = T>) -> Vec<T> {
    let mut out = Vec::new();
    for item in items {
        if !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

/// One full-width narrator target shared by the sidebar and the manager.
pub(crate) struct NarratorRow {
    pub response: egui::Response,
    text: std::sync::Arc<egui::Galley>,
}

impl NarratorRow {
    pub fn new(ui: &mut egui::Ui, id: egui::Id, label: String) -> Self {
        let width = ui.available_width();
        let text = ui.painter().layout(
            label,
            theme::medium(theme::TEXT_BODY),
            Color32::PLACEHOLDER,
            (width - 2.0 * theme::SP2).max(1.0),
        );
        let height = (text.size().y + 2.0 * theme::SP1).max(26.0);
        let (_, rect) = ui.allocate_space(egui::vec2(width, height));
        let response = ui
            .interact(rect, id, Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        Self { response, text }
    }

    /// Paint after processing clicks so both the old and new rows update in the same frame.
    pub fn paint(self, ui: &egui::Ui, narrator: &Narrator, selected: bool) {
        self.response.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::Role::Button,
                ui.is_enabled(),
                selected,
                self.text.text(),
            )
        });
        let rect = self.response.rect;
        if !ui.is_rect_visible(rect) {
            return;
        }
        let colors = theme::colors(ui);
        let painter = ui.painter();
        let radius = theme::RADIUS_CONTROL;
        let text_color = if selected {
            painter.rect_filled(rect, radius, colors.accent);
            colors.accent_text
        } else {
            if self.response.contains_pointer() || self.response.has_focus() {
                painter.rect_stroke(
                    rect,
                    radius,
                    egui::Stroke::new(1.5, colors.accent),
                    egui::StrokeKind::Inside,
                );
            }
            Color32::from_rgb(narrator.color[0], narrator.color[1], narrator.color[2])
        };
        painter.galley(
            egui::pos2(
                rect.left() + theme::SP2,
                rect.center().y - self.text.size().y / 2.0,
            ),
            self.text,
            text_color,
        );
    }
}

fn narrator_label(narrator: &Narrator, show_tags: bool) -> String {
    let mut label = narrator.name.clone();
    if show_tags {
        if narrator.accent != AccentTag::Other {
            label.push_str(" · ");
            label.push_str(accent_name(Some(narrator.accent)));
        }
        if narrator.gender != GenderTag::Other {
            label.push_str(" · ");
            label.push_str(gender_name(Some(narrator.gender)));
        }
    }
    label
}

/// The narrator to highlight: the one every selected line has (every line when none is
/// selected), or with no book open the one waiting for the next text.
fn shown_as_picked(state: &GuiState) -> Option<&str> {
    let book = &state.audio.book;
    if book.rows.is_empty() {
        return state.audio.narrators.picked_usable();
    }
    let mut rows = book
        .rows
        .iter()
        .filter(|row| book.selection.is_empty() || book.selection.contains(&row.line_id));
    let name = rows.next()?.narrator.as_deref()?;
    rows.all(|row| row.narrator.as_deref() == Some(name))
        .then_some(name)
}

/// A click on a narrator: the selected lines get it, or every line when none is selected.
/// It also stays picked for the text opened next.
fn pick(state: &mut GuiState, name: &str) {
    if !state.audio.book.rows.is_empty()
        && let Err(error) = state.audio.assign_narrator(name)
    {
        state.audio.book.message = Some(error);
        return;
    }
    state.audio.narrators.picked = Some(name.to_owned());
}

fn gender_word(gender: GenderTag) -> &'static str {
    match gender {
        GenderTag::Male => "Male",
        GenderTag::Female => "Female",
        GenderTag::Other => "Other",
    }
}

pub(crate) fn accent_name(accent: Option<AccentTag>) -> &'static str {
    match accent {
        None => "All accents",
        Some(AccentTag::Us) => "US",
        Some(AccentTag::Uk) => "UK",
        Some(AccentTag::Other) => "Other accent",
    }
}

pub(crate) fn gender_name(gender: Option<GenderTag>) -> &'static str {
    match gender {
        None => "All genders",
        Some(GenderTag::Male) => "M",
        Some(GenderTag::Female) => "F",
        Some(GenderTag::Other) => "Other gender",
    }
}
