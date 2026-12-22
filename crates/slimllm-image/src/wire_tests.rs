use crate::{
    api::{RefPicture, Request, Size},
    bundle::Catalog,
    fakes::tiny_png,
    wire::{JobAnswer, SubmitBody, Submitted},
};

fn request(refs: Vec<RefPicture>) -> Request {
    Request {
        prompt: "a red fox".into(),
        refs,
        size: Size {
            width: 1024,
            height: 768,
        },
        seed: 42,
    }
}

fn body_json(refs: Vec<RefPicture>) -> serde_json::Value {
    let generation = Catalog::qwen_image().expect("catalog").generation;
    serde_json::to_value(SubmitBody::new(&request(refs), &generation)).expect("json")
}

#[test]
fn every_recorded_line_parses() {
    for name in ["gen_ok.jsonl", "edit_ok.jsonl"] {
        for line in crate::wire_tests_support::fixture_lines(name) {
            let a: JobAnswer = serde_json::from_value(line).expect("parse");
            assert!(!a.status.is_empty());
        }
    }
}

#[test]
fn last_line_has_a_picture() {
    let lines = crate::wire_tests_support::fixture_lines("gen_ok.jsonl");
    let last = lines.last().cloned().expect("line");
    let a: JobAnswer = serde_json::from_value(last).expect("parse");
    assert_eq!(a.status, "completed");
    let png = a.picture().expect("picture");
    assert_eq!(&png[..4], b"\x89PNG");
}

#[test]
fn submitted_parses() {
    let s: Submitted =
        serde_json::from_str(&crate::wire_tests_support::fixture("submitted.json")).expect("p");
    assert!(s.id.starts_with("job_"));
}

#[test]
fn cancelled_and_failed_parse() {
    let c: JobAnswer =
        serde_json::from_str(&crate::wire_tests_support::fixture("cancelled.json")).expect("p");
    assert_eq!(c.status, "cancelled");
    let f: JobAnswer =
        serde_json::from_str(&crate::wire_tests_support::fixture("failed_memory.json")).expect("p");
    assert_eq!(f.status, "failed");
    let msg = f.error.and_then(|e| e.message).expect("message");
    assert!(msg.contains("device memory precheck"));
}

#[test]
fn unknown_fields_and_empty_answer_are_tolerated() {
    let a: JobAnswer =
        serde_json::from_str(r#"{"new":1,"progress":{"stage":"zzz","x":2}}"#).expect("parse");
    assert_eq!(a.status, "");
    assert!(a.picture().is_none());
}

#[test]
fn submit_body_matches_the_design() {
    let v = body_json(Vec::new());
    assert!(v.get("ref_images").is_none());
    assert!(v.get("negative_prompt").is_none());
    assert_eq!(v["batch_count"], 1);
    assert_eq!(v["embed_image_metadata"], false);
    assert_eq!(v["output_format"], "png");
    assert_eq!(v["width"], 1024);
    assert_eq!(v["seed"], 42);
    assert_eq!(
        v["lora"][0]["path"],
        "chatrlabs-omni-turbo-8step-fp32.safetensors"
    );
    assert_eq!(v["sample_params"]["sample_steps"], 8);
    assert_eq!(
        v["sample_params"]["custom_sigmas"].as_array().map(Vec::len),
        Some(9)
    );
    assert_eq!(v["sample_params"]["guidance"]["txt_cfg"], 1.0);
}

#[test]
fn refs_become_base64() {
    let r = RefPicture {
        png: tiny_png(),
        size: Size {
            width: 1,
            height: 1,
        },
    };
    let v = body_json(vec![r]);
    assert_eq!(v["ref_images"].as_array().map(Vec::len), Some(1));
    assert!(
        v["ref_images"][0]
            .as_str()
            .is_some_and(|s| s.starts_with("iVBOR"))
    );
}

#[test]
fn improve_settings_send_a_negative_prompt_and_no_lora_or_sigmas() {
    let generation = crate::ImproveCatalog::built_in()
        .expect("catalog")
        .generation;
    let v = serde_json::to_value(SubmitBody::new(&request(Vec::new()), &generation)).expect("json");
    assert_eq!(v["negative_prompt"], " ");
    assert_eq!(v["lora"], serde_json::json!([]));
    assert!(v["sample_params"].get("custom_sigmas").is_none());
    assert_eq!(v["sample_params"]["sample_steps"], 35);
    assert_eq!(v["sample_params"]["guidance"]["txt_cfg"], 5.0);
}
