//! Stable widget identities for the Narrators page and manager.

use eframe::egui;

pub(crate) fn filter_button_id() -> egui::Id {
    egui::Id::unique("audio-narrator-filter")
}

pub(crate) fn manage_button_id() -> egui::Id {
    egui::Id::unique("audio-manage-narrators")
}

pub(crate) fn narrator_entry_id(name: &str) -> egui::Id {
    egui::Id::unique(("audio-narrator-entry", name))
}

pub(crate) fn manage_narrator_entry_id(name: &str) -> egui::Id {
    egui::Id::unique(("audio-narrator-manager-entry", name))
}

pub(crate) fn new_name_id() -> egui::Id {
    egui::Id::unique("audio-narrator-new-name")
}

pub(crate) fn add_preset_id() -> egui::Id {
    egui::Id::unique("audio-narrator-add-preset")
}

pub(crate) fn add_clip_id() -> egui::Id {
    egui::Id::unique("audio-narrator-add-clip")
}

pub(crate) fn add_prompt_id() -> egui::Id {
    egui::Id::unique("audio-narrator-add-prompt")
}

pub(crate) fn apply_id() -> egui::Id {
    egui::Id::unique("audio-narrator-apply")
}

pub(crate) fn delete_id() -> egui::Id {
    egui::Id::unique("audio-narrator-delete")
}

pub(crate) fn search_id() -> egui::Id {
    egui::Id::unique("audio-narrator-search")
}

pub(crate) fn likeness_id() -> egui::Id {
    egui::Id::unique("audio-narrator-likeness")
}

pub(crate) fn manage_menu_id() -> egui::Id {
    egui::Id::unique("audio-manage-narrators-menu")
}

pub(crate) fn model_rename_id() -> egui::Id {
    egui::Id::unique("audio-model-rename")
}

#[cfg(test)]
#[path = "audio_narr_view_ids_tests.rs"]
mod tests;
