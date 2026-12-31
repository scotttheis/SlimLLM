use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::*;

fn plan(pairs: &[(&str, &str)]) -> Option<ShotPlan> {
    let map: HashMap<String, String> = pairs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect();
    ShotPlan::from_vars(|name| map.get(name).cloned())
}

#[cfg_attr(not(feature = "audio"), allow(dead_code))]
fn capture(pairs: &[(&str, &str)]) -> Shot {
    Shot {
        plan: plan(pairs).expect("screenshot path is required"),
        started: None,
        requested: false,
        saved: Arc::new(Mutex::new(None)),
    }
}

#[test]
fn off_without_a_path() {
    assert_eq!(plan(&[]), None);
    assert_eq!(plan(&[("SLIMLLM_GUI_SHOT", " ")]), None);
}

#[test]
fn reads_ribbon_chat_and_delay() {
    let p = plan(&[
        ("SLIMLLM_GUI_SHOT", "a.bmp"),
        ("SLIMLLM_GUI_SHOT_RIBBON", "Help"),
        ("SLIMLLM_GUI_SHOT_CHAT", "abc"),
        ("SLIMLLM_GUI_SHOT_DELAY_MS", "300"),
    ])
    .expect("screenshot plan");
    assert_eq!(p.ribbon, Some(RibbonTab::Help));
    assert_eq!(p.chat.as_deref(), Some("abc"));
    assert_eq!(p.delay, Duration::from_millis(300));
    let d = plan(&[
        ("SLIMLLM_GUI_SHOT", "a.bmp"),
        ("SLIMLLM_GUI_SHOT_RIBBON", "x"),
    ]);
    assert_eq!(d.expect("screenshot plan").ribbon, None);
}

#[cfg(feature = "audio")]
#[test]
fn reads_audio_tool_tab_and_modal_options() {
    let p = plan(&[
        ("SLIMLLM_GUI_SHOT", "audio.png"),
        ("SLIMLLM_GUI_SHOT_TOOL", "audio"),
        ("SLIMLLM_GUI_SHOT_AUDIO_TAB", "tools"),
        ("SLIMLLM_GUI_SHOT_AUDIO_MODAL", "yes"),
        ("SLIMLLM_GUI_SHOT_AUDIO_BOOK_SAMPLE", "true"),
        ("SLIMLLM_GUI_SHOT_AUDIO_DEMO", "Generate"),
    ])
    .expect("screenshot plan");
    assert_eq!(p.tool, Some(Tool::Audio));
    assert_eq!(p.audio_tab, Some(AudioRibbonTab::Tools));
    assert!(p.audio_modal);
    assert!(p.audio_book_sample);
    assert_eq!(p.audio_demo, Some(AudioShotDemo::Generate));
}

#[cfg(feature = "audio")]
#[test]
fn narrator_preview_opens_the_manager_with_three_filtered_rows() {
    let mut capture = capture(&[
        ("SLIMLLM_GUI_SHOT", "narrators.png"),
        ("SLIMLLM_GUI_SHOT_TOOL", "audio"),
        ("SLIMLLM_GUI_SHOT_AUDIO_DEMO", "narrators"),
    ]);
    let mut state = crate::view::tests::state();

    capture.frame(&egui::Context::default(), &mut state);

    assert!(state.audio.narrators.manager_open);
    assert_eq!(state.audio.narrators.narrators.len(), 3);
    assert!(state.audio.narrators.accent_filter.is_none());
    assert!(state.audio.narrators.gender_filter.is_none());
    assert_eq!(state.audio.narrators.selected.as_deref(), Some("Avery"));
}

#[cfg(feature = "audio")]
#[test]
fn word_preview_opens_with_two_ordered_rules() {
    let mut capture = capture(&[
        ("SLIMLLM_GUI_SHOT", "words.png"),
        ("SLIMLLM_GUI_SHOT_TOOL", "audio"),
        ("SLIMLLM_GUI_SHOT_AUDIO_DEMO", "words"),
    ]);
    let mut state = crate::view::tests::state();

    capture.frame(&egui::Context::default(), &mut state);

    assert!(state.audio.words.open);
    assert_eq!(state.audio.words.rules.len(), 2);
}

#[test]
fn window_size() {
    assert_eq!(size_from(Some("1280x760".into())), Some([1280.0, 760.0]));
    assert_eq!(size_from(Some("10x10".into())), None);
    assert_eq!(size_from(Some("wide".into())), None);
    assert_eq!(size_from(None), None);
}

#[test]
fn bmp_is_bottom_up_bgr_with_padded_rows() {
    let red = egui::Color32::from_rgb(255, 0, 0);
    let blue = egui::Color32::from_rgb(0, 0, 255);
    let image = egui::ColorImage::new([1, 2], vec![red, blue]);
    let bytes = crate::shot_bmp::bmp_bytes(&image);
    assert_eq!(&bytes[..2], b"BM");
    assert_eq!(bytes.len(), 54 + 8);
    assert_eq!(u32::from_le_bytes(bytes[2..6].try_into().unwrap()), 62);
    assert_eq!(&bytes[54..58], &[255, 0, 0, 0]);
    assert_eq!(&bytes[58..62], &[0, 0, 255, 0]);
}

#[test]
fn images_demo_is_read_and_fills_the_screen_state() {
    let p = plan(&[
        ("SLIMLLM_GUI_SHOT", "a.png"),
        ("SLIMLLM_GUI_SHOT_TOOL", "images"),
        ("SLIMLLM_GUI_SHOT_IMAGES_DEMO", "true"),
    ])
    .expect("screenshot plan");
    assert!(p.images_demo);
    assert_eq!(p.tool, Some(crate::tool::Tool::Images));
    assert!(
        !plan(&[("SLIMLLM_GUI_SHOT", "a.png")])
            .expect("plan")
            .images_demo
    );

    let dir = std::env::temp_dir().join("slimllm-shot-images-test");
    let mut state = crate::view::tests::state();
    crate::shot_images::install(&mut state, &dir).expect("demo");
    assert_eq!(state.image.attached.len(), 2);
    let turns = &state.image.current.as_ref().expect("conversation").turns;
    assert_eq!(turns.len(), 2);
    assert!(state.image.attached.iter().all(|path| path.exists()));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn view_and_look_need_the_right_number_of_numbers() {
    let with = |view, look| {
        plan(&[
            ("SLIMLLM_GUI_SHOT", "a.png"),
            ("SLIMLLM_GUI_SHOT_VIEW", view),
            ("SLIMLLM_GUI_SHOT_LOOK", look),
        ])
        .unwrap()
    };
    let good = with("30, 0, 4", "-1,0.5");
    assert_eq!(good.avatar.view, Some([30.0, 0.0, 4.0]));
    assert_eq!(good.avatar.look, Some([-1.0, 0.5]));
    let bad = with("30,0", "left");
    assert_eq!((bad.avatar.view, bad.avatar.look), (None, None));
}
