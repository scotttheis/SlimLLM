use std::path::PathBuf;

use image::{ImageFormat, Rgb, RgbImage};

use crate::api::Size;
use crate::error::ImageError;
use crate::ops_types::SendRequest;
use crate::store::Store;
use crate::store_types::{Conversation, Input, TurnKind, TurnResult, TurnStatus};
use crate::worker_job::{prepare_job, retry_job};

fn png(w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::new();
    RgbImage::from_pixel(w, h, Rgb([10, 20, 30]))
        .write_to(&mut std::io::Cursor::new(&mut out), ImageFormat::Png)
        .unwrap();
    out
}

fn setup() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path().join("images"));
    (dir, store)
}

fn file(dir: &tempfile::TempDir, name: &str, w: u32, h: u32) -> PathBuf {
    let p = dir.path().join(name);
    std::fs::write(&p, png(w, h)).unwrap();
    p
}

fn send(prompt: &str) -> SendRequest {
    SendRequest {
        conversation: None,
        prompt: prompt.into(),
        attach: vec![],
        base: None,
        size: None,
        fresh: false,
    }
}

/// A conversation with `n` finished turns, each with a 64x64 picture (turn sizes 640x480).
fn with_results(store: &Store, n: usize) -> Conversation {
    let c = store.create("x").unwrap();
    store
        .update(&c.id, |c| {
            for _ in 0..n {
                let p = prepare_job(store, &send("a cat"), None).unwrap();
                let mut t = p.turn;
                t.id = crate::store_types::next_turn_id(c);
                let (file, sha256) = store.save_picture(&c.id, &t.id, &png(64, 64)).unwrap();
                t.status = TurnStatus::Done;
                t.size = Size {
                    width: 640,
                    height: 480,
                };
                t.result = Some(TurnResult {
                    file,
                    width: 64,
                    height: 64,
                    sha256,
                });
                t.made_with = Some(crate::store_types::MadeWith {
                    engine: "e".into(),
                    bundle: "b".into(),
                    seed: 5 + c.turns.len() as u32,
                    steps: 1,
                    strategy: crate::plan::Strategy::Resident,
                    budget_mib: 1,
                    seconds: 1.0,
                });
                c.turns.push(t);
            }
            Ok(())
        })
        .unwrap();
    store.open(&c.id, &|_| false, false).unwrap()
}

fn bad_text(r: crate::error::Result<crate::worker_job::Prepared>) -> String {
    match r {
        Err(ImageError::BadRequest(m)) => m,
        _ => "not a bad request".into(),
    }
}

#[test]
fn worker_job_create() {
    let (_d, s) = setup();
    let p = prepare_job(&s, &send("  a red fox \n"), None).unwrap();
    assert_eq!(p.request.prompt, "a red fox");
    assert!(p.request.refs.is_empty());
    assert_eq!(p.turn.kind, TurnKind::Create);
    assert_eq!(p.turn.status, TurnStatus::Running);
    assert_eq!(p.turn.id, "t0001");
    assert_eq!((p.request.size.width, p.request.size.height), (1024, 1024));
}

#[test]
fn worker_job_empty_prompt() {
    let (_d, s) = setup();
    let m = bad_text(prepare_job(&s, &send("   "), None));
    assert_eq!(m, "Write what the picture should show.");
}

#[test]
fn worker_job_size_from_words() {
    let (_d, s) = setup();
    let p = prepare_job(&s, &send("a 1500x900 photo"), None).unwrap();
    assert_eq!((p.request.size.width, p.request.size.height), (1504, 896));
    assert_eq!(p.turn.size, p.request.size);
}

#[test]
fn worker_job_edit_of_latest() {
    let (_d, s) = setup();
    let c = with_results(&s, 2);
    let p = prepare_job(&s, &send("make it blue"), Some(&c)).unwrap();
    assert_eq!(p.turn.kind, TurnKind::Edit);
    assert_eq!(p.turn.id, "t0003");
    assert_eq!(
        p.turn.inputs,
        vec![Input::Turn {
            turn: "t0002".into()
        }]
    );
    assert_eq!(p.request.refs.len(), 1);
    assert_eq!(
        p.request.size,
        Size {
            width: 640,
            height: 480
        }
    );
    assert!(!c.used_seeds().contains(&p.request.seed));
}

#[test]
fn worker_job_edit_of_older_base() {
    let (_d, s) = setup();
    let c = with_results(&s, 2);
    let mut r = send("again");
    r.base = Some("t0001".into());
    let p = prepare_job(&s, &r, Some(&c)).unwrap();
    assert_eq!(
        p.turn.inputs,
        vec![Input::Turn {
            turn: "t0001".into()
        }]
    );
}

#[test]
fn worker_job_wrong_base() {
    let (_d, s) = setup();
    let c = with_results(&s, 1);
    let mut r = send("again");
    r.base = Some("t0009".into());
    assert_eq!(
        bad_text(prepare_job(&s, &r, Some(&c))),
        "That picture is not available to edit."
    );
    assert_eq!(
        bad_text(prepare_job(&s, &r, None)),
        "That picture is not available to edit."
    );
}

#[test]
fn worker_job_attach_only_first_message_is_edit() {
    let (d, s) = setup();
    let a = file(&d, "me.png", 2000, 1000);
    let mut r = send("add a hat");
    r.attach = vec![a.clone()];
    let p = prepare_job(&s, &r, None).unwrap();
    assert_eq!(p.turn.kind, TurnKind::Edit);
    assert_eq!(p.request.refs.len(), 1);
    assert_eq!(
        p.turn.inputs,
        vec![Input::Attached {
            file: "attached/t0001-1.png".into(),
            name: "me.png".into()
        }]
    );
    assert_eq!(p.attachments, vec![a]);
    // 2:1 at about one megapixel
    assert_eq!(
        p.request.size,
        Size {
            width: 1440,
            height: 736
        }
    );
}

#[test]
fn worker_job_limits() {
    let (d, s) = setup();
    let a = file(&d, "a.png", 64, 64);
    let mut r = send("x");
    r.attach = vec![a.clone(); 4];
    assert_eq!(
        bad_text(prepare_job(&s, &r, None)),
        "Add at most 3 pictures to the first message."
    );
    r.attach = vec![a.clone(); 3];
    assert!(prepare_job(&s, &r, None).is_ok());
    let c = with_results(&s, 1);
    assert_eq!(
        bad_text(prepare_job(&s, &r, Some(&c))),
        "Add at most 2 pictures to one message."
    );
    r.attach = vec![a.clone(); 2];
    let p = prepare_job(&s, &r, Some(&c)).unwrap();
    assert_eq!(p.request.refs.len(), 3);
}

#[test]
fn worker_job_retry_same_refs_new_seed() {
    let (d, s) = setup();
    let c = with_results(&s, 1);
    let a = file(&d, "a.png", 64, 64);
    let mut r = send("blue");
    r.attach = vec![a];
    let p = prepare_job(&s, &r, Some(&c)).unwrap();
    // Store the turn the way the worker does, with its copy and a seed.
    let (file_name, _) = s
        .save_attachment(&c.id, &p.turn.id, 1, &p.attachments[0])
        .unwrap();
    assert_eq!(
        p.turn.inputs[1],
        Input::Attached {
            file: file_name,
            name: "a.png".into()
        }
    );
    s.update(&c.id, |c| {
        let mut t = p.turn.clone();
        t.status = TurnStatus::Failed;
        t.made_with = Some(crate::store_types::MadeWith {
            engine: "e".into(),
            bundle: "b".into(),
            seed: p.request.seed,
            steps: 1,
            strategy: crate::plan::Strategy::Resident,
            budget_mib: 1,
            seconds: 1.0,
        });
        c.turns.push(t);
        Ok(())
    })
    .unwrap();
    let c = s.open(&c.id, &|_| false, false).unwrap();
    let q = retry_job(&s, &c, &p.turn.id).unwrap();
    assert_eq!(q.turn.id, "t0003");
    assert_eq!(q.request.prompt, "blue");
    assert_eq!(q.request.refs.len(), 2);
    assert_eq!(q.request.size, p.turn.size);
    assert_ne!(q.request.seed, p.request.seed);
    assert!(!c.used_seeds().contains(&q.request.seed));
    assert_eq!(
        q.turn.inputs[1],
        Input::Attached {
            file: "attached/t0003-1.png".into(),
            name: "a.png".into()
        }
    );
}

/// Sends `prompt` into `c` and stores it as a finished turn.
fn finished(store: &Store, c: &str, request: &SendRequest) -> Conversation {
    let open = store.open(c, &|_| true, true).unwrap();
    let p = prepare_job(store, request, Some(&open)).unwrap();
    store
        .update(c, |c| {
            let mut t = p.turn.clone();
            let (file, sha256) = store.save_picture(&c.id, &t.id, &png(64, 64)).unwrap();
            t.status = TurnStatus::Done;
            t.result = Some(TurnResult {
                file,
                width: 64,
                height: 64,
                sha256,
            });
            c.turns.push(t);
            Ok(())
        })
        .unwrap();
    store.open(c, &|_| false, false).unwrap()
}

#[test]
fn worker_job_follow_up_sends_the_last_picture_and_keeps_the_prompts() {
    let (_d, s) = setup();
    let id = s.create("x").unwrap().id;
    let first = finished(&s, &id, &send("a red apple"));
    assert!(first.turns[0].memory.is_empty() && first.turns[0].sent.is_none());
    finished(&s, &id, &send("make it\ngreen"));
    // Read from disk again: a reopened chat remembers the same.
    let reopened = s.open(&id, &|_| false, false).unwrap();
    let p = prepare_job(&s, &send("add a hat"), Some(&reopened)).unwrap();
    assert_eq!(p.turn.memory, ["a red apple", "make it green"]);
    assert_eq!(p.turn.prompt, "add a hat");
    // The old words are not repeated to the engine.
    assert_eq!(p.request.prompt, "add a hat");
    assert_eq!(p.turn.sent, None);
    assert_eq!(
        crate::memory::with_earlier(&p.turn.memory, "add a hat"),
        "add a hat\n\nEarlier in this chat:\n- a red apple\n- make it green"
    );
    // Only one picture goes in: the last one.
    assert_eq!(p.request.refs.len(), 1);
    assert_eq!(
        p.turn.inputs,
        vec![Input::Turn {
            turn: "t0002".into()
        }]
    );
    let again = retry_job(&s, &reopened, "t0002").unwrap();
    assert_eq!(again.turn.memory, ["a red apple"]);
    assert_eq!(again.request.prompt, "make it\ngreen");
}

#[test]
fn worker_job_fresh_and_a_new_chat_remember_nothing() {
    let (_d, s) = setup();
    let id = s.create("x").unwrap().id;
    let c = finished(&s, &id, &send("a red apple"));
    let mut fresh = send("a blue car");
    fresh.fresh = true;
    let p = prepare_job(&s, &fresh, Some(&c)).unwrap();
    assert_eq!(p.turn.kind, TurnKind::Create);
    assert!(p.request.refs.is_empty() && p.turn.inputs.is_empty());
    assert!(p.turn.memory.is_empty());
    assert_eq!(p.request.prompt, "a blue car");

    let new = prepare_job(&s, &send("a blue car"), None).unwrap();
    assert!(new.turn.memory.is_empty() && new.request.refs.is_empty());

    // What follows a fresh picture starts its story there.
    let c = finished(&s, &id, &fresh);
    let p = prepare_job(&s, &send("add snow"), Some(&c)).unwrap();
    assert_eq!(p.turn.memory, ["a blue car"]);
}

#[test]
fn worker_job_memory_is_capped() {
    use crate::memory::{MAX_CHARS, MAX_PROMPTS, story};
    let (_d, s) = setup();
    let id = s.create("x").unwrap().id;
    finished(&s, &id, &send("prompt 1"));
    let mut c = s.open(&id, &|_| false, false).unwrap();
    for n in 2..=8 {
        c = finished(&s, &id, &send(&format!("prompt {n}")));
    }
    let kept = story(&c, "t0008");
    assert_eq!(kept.len(), MAX_PROMPTS);
    assert_eq!(kept.first().map(String::as_str), Some("prompt 3"));
    assert_eq!(kept.last().map(String::as_str), Some("prompt 8"));

    // Long prompts: the oldest go first, and one too long on its own is cut.
    finished(&s, &id, &send(&"a".repeat(1000)));
    c = finished(&s, &id, &send(&"b".repeat(1000)));
    assert_eq!(story(&c, "t0010"), ["b".repeat(1000)]);
    c = finished(&s, &id, &send(&"c".repeat(4000)));
    assert_eq!(story(&c, "t0011"), ["c".repeat(MAX_CHARS)]);
}
