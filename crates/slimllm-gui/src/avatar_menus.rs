//! What the Gestures panel, the closet and the lighting wheel have in common: a click beside
//! an open one closes it, and a drag, which moves the character around, leaves it open.

use eframe::egui::{self, Rect};

/// Whether the mouse was clicked, not dragged, outside all of `own`.
pub(crate) fn clicked_beside(ui: &egui::Ui, own: &[Rect]) -> bool {
    ui.input(|i| {
        i.pointer.any_click()
            && i.pointer
                .interact_pos()
                .is_some_and(|at| !own.iter().any(|rect| rect.contains(at)))
    })
}

#[cfg(test)]
#[path = "avatar_menus_tests.rs"]
mod tests;
