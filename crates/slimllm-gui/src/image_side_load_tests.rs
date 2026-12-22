use crate::hub_state::{HubAction, HubReply};
use crate::setup_ui::SetupAction;
use crate::state::Action;

use super::{
    ALL, Availability, Entry, FileSpec, Kind, Ready, click_actions, frame, frame_actions, images,
    load_id,
};

#[test]
fn pending_load_fetches_the_listed_model_once_and_waits_while_downloading() {
    let ctx = eframe::egui::Context::default();
    let mut state = images(Ready {
        model: false,
        engine: false,
        ..ALL
    });
    frame(&ctx, &mut state);
    frame(&ctx, &mut state);
    let button = ctx.read_response(load_id()).expect("Load button").rect;

    let actions = click_actions(&ctx, &mut state, button.center());
    assert!(actions.iter().any(|action| matches!(
        action,
        Action::Setup(SetupAction::Images {
            engine: true,
            cuda: false
        })
    )));
    assert_eq!(state.image.load_after_install.as_deref(), Some("z-image"));

    state.hub.on_reply(HubReply::Entries {
        available: true,
        gpu_vram_mib: Some(8 * 1024),
        result: Ok(vec![super::picture_hub_entry()]),
    });
    let get_actions = frame_actions(&ctx, &mut state);
    let get_count = get_actions
        .iter()
        .filter(|action| {
            matches!(
                action,
                Action::Hub(HubAction::Get(id)) if id == "z-image"
            )
        })
        .count();
    assert_eq!(get_count, 1, "{get_actions:?}");

    state.hub.on_reply(HubReply::DownloadProgress {
        id: "z-image".into(),
        done: 0,
        total: 24_046_781_494,
    });
    let downloading_actions = frame_actions(&ctx, &mut state);
    assert!(
        !downloading_actions
            .iter()
            .any(|action| matches!(action, Action::Hub(HubAction::Get(_))))
    );
    assert_eq!(state.image.load_after_install.as_deref(), Some("z-image"));
}

#[test]
fn load_fetches_a_missing_model_from_the_model_list() {
    let ctx = eframe::egui::Context::default();
    let mut state = images(Ready {
        model: false,
        ..ALL
    });
    state.hub.available = true;
    state.hub.listed = true;
    state.hub.entries = vec![Entry {
        id: "z-image".into(),
        kind: Kind::Image,
        name: "Picture model".into(),
        about: String::new(),
        files: vec![FileSpec {
            path: "z-image/weights.gguf".into(),
            bytes: 20_000_000_000,
            sha256: String::new(),
            url: String::new(),
        }],
        licence: String::new(),
        gated: false,
        min_vram_mib: None,
        suggested: false,
        place: None,
        engine_id: None,
        page: None,
        local_bytes: None,
        availability: Availability::Download {
            bytes_left: 20_000_000_000,
        },
    }];
    frame(&ctx, &mut state);
    frame(&ctx, &mut state);
    let button = ctx.read_response(load_id()).expect("Load button").rect;
    let actions = click_actions(&ctx, &mut state, button.center());
    assert!(
        actions
            .iter()
            .any(|action| matches!(action, Action::Hub(HubAction::Get(id)) if id == "z-image"))
    );
    assert!(
        !actions
            .iter()
            .any(|action| matches!(action, Action::Setup(_)))
    );
}
