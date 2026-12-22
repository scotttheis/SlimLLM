use super::{VramSample, VramWatch, status_text};

#[test]
fn both_sides_show_when_both_hold_memory() {
    let sample = VramSample {
        chat_mb: Some(5325),
        app_mb: 1400,
    };
    assert_eq!(
        status_text(sample, true, Some(300)),
        "VRAM  Chat 5.2 GB  ·  Audio 1.1 GB"
    );
}

#[test]
fn a_side_with_nothing_loaded_is_left_out() {
    let only_app = VramSample {
        chat_mb: None,
        app_mb: 300,
    };
    assert_eq!(status_text(only_app, false, None), "VRAM  no models loaded");
    let only_chat = VramSample {
        chat_mb: Some(800),
        app_mb: 300,
    };
    assert_eq!(status_text(only_chat, false, None), "VRAM  Chat 800 MB");
}

#[test]
fn the_window_s_own_drawing_is_not_counted_as_audio() {
    // Idle reading: 300 MB is the window. Then Audio loads and the app grows to 2348 MB.
    let mut watch = VramWatch::fixed(
        VramSample {
            chat_mb: None,
            app_mb: 300,
        },
        None,
    );
    assert_eq!(
        watch.text(false, true).as_deref(),
        Some("VRAM  no models loaded")
    );
    let mut loaded = VramWatch::fixed(
        VramSample {
            chat_mb: None,
            app_mb: 2348,
        },
        watch.baseline_mb,
    );
    assert_eq!(
        loaded.text(true, false).as_deref(),
        Some("VRAM  Audio 2.0 GB")
    );
}

#[test]
fn no_reading_means_no_text() {
    let mut watch = VramWatch::default();
    assert_eq!(watch.text(true, false), None);
}
