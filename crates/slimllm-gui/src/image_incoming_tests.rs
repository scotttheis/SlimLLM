use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui;

use super::{chat_id, save_pasted};
use crate::image_state::ImageAction;
use crate::state::{Action, GuiState, Tool};
use crate::view::tests::{frame, sized, state};

fn images() -> GuiState {
    let mut state = state();
    state.image.enabled = true;
    state.select_tool(Tool::Images);
    state
}

fn picture() -> egui::ColorImage {
    egui::ColorImage::filled([3, 2], egui::Color32::from_rgb(200, 10, 20))
}

#[derive(Debug)]
struct Dropped(PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &std::path::Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        Err("not read".into())
    }
}

#[test]
fn a_dropped_file_is_asked_for() {
    let ctx = egui::Context::default();
    let mut state = images();
    frame(&ctx, &mut state, sized(1200.0, 800.0));
    let mut input = sized(1200.0, 800.0);
    input
        .dropped_files
        .push(Arc::new(Dropped("cat.PNG".into())));
    let actions = frame(&ctx, &mut state, input);
    assert!(actions.iter().any(|a| matches!(
        a,
        Action::Image(ImageAction::Dropped(paths)) if paths == &[PathBuf::from("cat.PNG")]
    )));
}

#[test]
fn a_pasted_picture_is_asked_for() {
    let ctx = egui::Context::default();
    let mut state = images();
    frame(&ctx, &mut state, sized(1200.0, 800.0));
    let mut input = sized(1200.0, 800.0);
    input
        .events
        .push(egui::Event::PasteImage(Arc::new(picture())));
    let actions = frame(&ctx, &mut state, input);
    assert!(
        actions
            .iter()
            .any(|a| matches!(a, Action::Image(ImageAction::Pasted(_))))
    );
}

#[test]
fn right_clicking_the_chat_offers_paste() {
    let ctx = egui::Context::default();
    let mut state = images();
    for _ in 0..3 {
        frame(&ctx, &mut state, sized(1200.0, 800.0));
    }
    let at = ctx
        .read_response(chat_id())
        .expect("chat is drawn")
        .rect
        .center();
    for pressed in [true, false] {
        let mut input = sized(1200.0, 800.0);
        input.events.push(egui::Event::PointerMoved(at));
        input.events.push(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        frame(&ctx, &mut state, input);
    }
    frame(&ctx, &mut state, sized(1200.0, 800.0));
    assert!(egui::Popup::is_any_open(&ctx));
}

#[test]
fn dropped_pictures_are_attached_and_other_files_refused() {
    let mut state = images();
    state
        .image
        .add_dropped(vec!["a.jpg".into(), "notes.txt".into(), "b.webp".into()]);
    assert_eq!(state.image.attached.len(), 2);
    assert!(state.image.error.as_deref().unwrap().contains("Only PNG"));
    state
        .image
        .add_dropped(vec!["c.png".into(), "d.png".into()]);
    assert_eq!(state.image.attached.len(), 3);
    assert_eq!(state.image.error.as_deref(), Some("At most 3 pictures."));
    assert!(state.image.paste_folder().is_none());
}

#[test]
fn a_pasted_picture_becomes_a_png_file() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("pasted");
    let path = save_pasted(&folder, &picture()).unwrap();
    let read = image::open(&path).unwrap().to_rgba8();
    assert_eq!(read.dimensions(), (3, 2));
    assert_eq!(read.get_pixel(0, 0).0, [200, 10, 20, 255]);
}
