//! The cases that no longer fit in `cases.rs`.

use super::Area::{Chat as C, Extras as X, Images as I};
use super::Effect::{Adds, Destructive as Del, Read};
use super::Need::{Engine, Gpu};
use super::{Case, c};

pub fn cases() -> Vec<Case> {
    let built_in = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        r#"{"id":"flux2-klein-4b-q4"}"#
    } else {
        r#"{"id":"qwen-image-2.1-omni-q4km-turbo8"}"#
    };
    vec![
        c("compact_saved_chat", C, Adds, r#"{"id":"{chat_id}"}"#)
            .needs(&[Engine, Gpu])
            .expect(&["compacted_from"]),
        c("view_settings", C, Adds, "{}")
            .idempotent()
            .expect(&["Theme"]),
        c("avatar_get", C, Read, "{}")
            .idempotent()
            .expect(&["Avatar: none"]),
        c("avatar_set", C, Adds, r#"{"avatar":"","voice":""}"#)
            .idempotent()
            .expect(&["Avatar: none"]),
        c(
            "save_personality",
            C,
            Del,
            r#"{"name":"eval","words":"Be brief."}"#,
        )
        .idempotent()
        .expect(&["Saved the personality"]),
        c("delete_personality", C, Del, r#"{"name":"eval"}"#).expect(&["eval"]),
        c("avatar_picture", X, Read, "{}")
            .idempotent()
            .expect(&["as it is seen"])
            .not_real("needs an open window"),
        c("avatar_list", X, Read, "{}")
            .idempotent()
            .expect(&["of this avatar"])
            .not_real("needs an open window"),
        c("avatar_pose", X, Adds, r#"{"bones":{"head":[20,0,0]}}"#)
            .idempotent()
            .expect(&["Posed"])
            .not_real("needs an open window"),
        c("avatar_motion", X, Del, r#"{"play":"wave"}"#)
            .expect(&["Playing"])
            .not_real("needs an open window"),
        c("avatar_look", X, Adds, r#"{"reset":true}"#)
            .idempotent()
            .expect(&["Changed"])
            .not_real("needs an open window"),
        c("avatar_outfit", X, Adds, r#"{"outfit":"Yoga"}"#)
            .idempotent()
            .expect(&["Wearing"])
            .not_real("needs an open window"),
        c("image_models", I, Read, "{}").expect(&["selected", "models"]),
        c("image_select_model", I, Del, built_in).expect(&["selected"]),
        c(
            "image_edit",
            I,
            Adds,
            r#"{"prompt":"make it blue","conversation":"nope"}"#,
        )
        .needs(&[Gpu])
        .mock_error(""),
        c(
            "image_retry",
            I,
            Del,
            r#"{"conversation":"nope","turn":"t1"}"#,
        )
        .needs(&[Gpu])
        .mock_error(""),
        c("image_improve", I, Adds, r#"{"conversation":"nope"}"#)
            .needs(&[Gpu])
            .mock_error(""),
        c(
            "image_upscale",
            I,
            Adds,
            r#"{"conversation":"nope","factor":2}"#,
        )
        .mock_error(""),
        c("image_load", I, Adds, "{}")
            .idempotent()
            .expect(&["loaded"]),
        c("image_status", I, Read, "{}").expect(&["state", "loaded"]),
        c("image_stop", I, Adds, "{}")
            .idempotent()
            .expect(&["stopped"]),
        c("image_release", I, Del, "{}")
            .idempotent()
            .expect(&["released"]),
        c("image_list", I, Read, "{}").expect(&["conversations"]),
        c("image_get", I, Read, r#"{"conversation":"nope"}"#).mock_error(""),
        c(
            "image_export",
            I,
            Adds,
            r#"{"conversation":"nope","path":"{tmp}/pic.png"}"#,
        )
        .mock_error(""),
        c(
            "image_manage",
            I,
            Del,
            r#"{"conversation":"nope","action":"rename","title":"x"}"#,
        )
        .mock_error(""),
        c("image_folder", I, Adds, "{}")
            .idempotent()
            .expect(&["path", "opened"]),
        c("image_output", I, Del, r#"{"action":"get"}"#).expect(&["folder", "missing"]),
        c("image_prompt", I, Adds, r#"{"request":"a fox"}"#).expect(&["prompt"]),
        c("image_create", I, Adds, r#"{"prompt":"a fox"}"#)
            .needs(&[Gpu])
            .expect(&["running"]),
    ]
}
