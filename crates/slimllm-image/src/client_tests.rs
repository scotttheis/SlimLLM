use std::sync::Mutex;
use std::time::Duration;

use crate::api::{Cancel, Phase, Progress, Request, Size};
use crate::bundle::Generation;
use crate::client::{Followed, SdClient, Timing};
use crate::error::ImageError;
use crate::server::ServerProcess;
use crate::server_args::new_key;
use crate::server_tests::{launch_for, mock_path};
use crate::wire::SubmitBody;

struct Rig {
    server: ServerProcess,
    client: SdClient,
    _dir: tempfile::TempDir,
}

/// `mode` is the mock's behaviour; each nextest test is its own process, so the variable is contained.
async fn rig(mode: &str, key_for_client: Option<&str>) -> Rig {
    unsafe { std::env::set_var("MOCK_SD", mode) };
    let dir = tempfile::tempdir().expect("tmp");
    let key = new_key();
    let launch = launch_for(mock_path(), &dir.path().join("run"), &key);
    let server = ServerProcess::start(launch, key.clone(), &dir.path().join("e.log"))
        .await
        .expect("start");
    let client = SdClient::new(&server.base_url(), key_for_client.unwrap_or(&key))
        .expect("client")
        .with_timing(Timing {
            poll: Duration::from_millis(10),
            stop_limit: Duration::from_millis(200),
        });
    Rig {
        server,
        client,
        _dir: dir,
    }
}

fn generation(lora: &str) -> Generation {
    Generation {
        sampler: "euler".into(),
        steps: 8,
        custom_sigmas: vec![1.0, 0.0],
        txt_cfg: 1.0,
        lora_file: lora.into(),
        lora_multiplier: 1.0,
        negative_prompt: String::new(),
    }
}

fn body(lora: &str) -> SubmitBody {
    let request = Request {
        prompt: "a cat".into(),
        refs: vec![],
        size: Size {
            width: 64,
            height: 64,
        },
        seed: 1,
    };
    SubmitBody::new(&request, &generation(lora))
}

#[tokio::test]
async fn full_job_gives_a_png_and_rising_progress() {
    let r = rig("ok", None).await;
    r.client.ready().await.expect("ready");
    let id = r
        .client
        .submit(&body("lora.safetensors"))
        .await
        .expect("id");
    let seen: Mutex<Vec<Progress>> = Mutex::new(vec![]);
    let cancel = Cancel::new();
    let out = r
        .client
        .follow(&id, &cancel, &|p| seen.lock().expect("lock").push(p))
        .await
        .expect("follow");
    match out {
        Followed::Done(png) => assert!(png.starts_with(b"\x89PNG")),
        other => panic!("{other:?}"),
    }
    let seen = seen.into_inner().expect("lock");
    assert!(seen.windows(2).all(|w| w[0].percent <= w[1].percent));
    assert!(
        seen.iter()
            .any(|p| matches!(p.phase, Phase::Drawing { .. }))
    );
}

#[tokio::test]
async fn cancel_mid_job_is_cancelled() {
    let r = rig("slow", None).await;
    let id = r
        .client
        .submit(&body("lora.safetensors"))
        .await
        .expect("id");
    let cancel = Cancel::new();
    let out = r
        .client
        .follow(&id, &cancel, &|p| {
            if matches!(p.phase, Phase::Drawing { .. }) {
                cancel.cancel();
            }
        })
        .await;
    assert!(matches!(out, Err(ImageError::Cancelled)), "{out:?}");
}

#[tokio::test]
async fn out_of_memory_is_failed_with_message() {
    let r = rig("oom", None).await;
    let id = r
        .client
        .submit(&body("lora.safetensors"))
        .await
        .expect("id");
    let out = r
        .client
        .follow(&id, &Cancel::new(), &|_| {})
        .await
        .expect("follow");
    match out {
        Followed::Failed(m) => assert!(m.contains("weight preparation"), "{m}"),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn second_submit_is_busy() {
    let r = rig("ok", None).await;
    r.client
        .submit(&body("lora.safetensors"))
        .await
        .expect("id");
    let second = r.client.submit(&body("lora.safetensors")).await;
    assert!(matches!(second, Err(ImageError::Busy)), "{second:?}");
}

#[tokio::test]
async fn bad_key_is_an_engine_error() {
    let r = rig("ok", Some("wrong")).await;
    assert!(matches!(r.client.ready().await, Err(ImageError::Engine(_))));
    let e = r.client.submit(&body("lora.safetensors")).await;
    match e {
        Err(ImageError::Engine(m)) => assert!(m.contains("refused the key"), "{m}"),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn unknown_lora_is_an_engine_error() {
    let r = rig("ok", None).await;
    let e = r.client.submit(&body("nope.safetensors")).await;
    assert!(matches!(e, Err(ImageError::Engine(_))), "{e:?}");
}

#[tokio::test]
async fn dead_engine_is_a_lost_connection() {
    let r = rig("ok", None).await;
    let id = r
        .client
        .submit(&body("lora.safetensors"))
        .await
        .expect("id");
    r.server.stop().await.expect("stop");
    let out = r.client.follow(&id, &Cancel::new(), &|_| {}).await;
    match out {
        Err(ImageError::Engine(m)) => assert!(m.contains("lost the connection"), "{m}"),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn connection_errors_never_name_the_address() {
    let client = SdClient::new("http://127.0.0.1:9", "secret-key").unwrap();
    let text = client.ready().await.unwrap_err().to_string();
    assert!(text.contains("cannot reach"), "{text}");
    assert!(
        !text.contains("127.0.0.1") && !text.contains("secret-key"),
        "{text}"
    );
}
