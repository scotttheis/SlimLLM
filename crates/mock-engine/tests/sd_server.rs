use serde_json::{Value, json};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

struct Server {
    child: Child,
    base: String,
    _dir: tempfile::TempDir,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

const KEY: &str = "secretkey";

async fn start(mode: &str) -> Server {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let dir = tempfile::tempdir().unwrap();
    let key = dir.path().join("key.txt");
    std::fs::write(&key, format!("{KEY}\n")).unwrap();
    let child = Command::new(env!("CARGO_BIN_EXE_mock-sd-server"))
        .args(["--listen-port", &port.to_string(), "--log-level", "info"])
        .arg("--api-key-file")
        .arg(&key)
        .env("MOCK_SD", mode)
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let base = format!("http://127.0.0.1:{port}/sdcpp/v1");
    let c = reqwest::Client::new();
    for _ in 0..100 {
        if c.get(format!("{base}/capabilities")).send().await.is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    Server {
        child,
        base,
        _dir: dir,
    }
}

async fn submit(s: &Server, body: Value) -> reqwest::Response {
    reqwest::Client::new()
        .post(format!("{}/img_gen", s.base))
        .header("X-Api-Key", KEY)
        .json(&body)
        .send()
        .await
        .unwrap()
}

async fn poll(s: &Server, id: &str) -> Value {
    reqwest::Client::new()
        .get(format!("{}/jobs/{id}", s.base))
        .header("X-Api-Key", KEY)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap()
}

async fn run_to_end(s: &Server) -> Value {
    let r = submit(s, json!({"prompt": "a cat"})).await;
    assert_eq!(r.status(), 202);
    let id = r.json::<Value>().await.unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    for _ in 0..200 {
        let v = poll(s, &id).await;
        if matches!(
            v["status"].as_str(),
            Some("completed" | "failed" | "cancelled")
        ) {
            return v;
        }
    }
    panic!("job never ended");
}

#[tokio::test]
async fn sd_server_requires_key() {
    let s = start("ok").await;
    let r = reqwest::get(format!("{}/capabilities", s.base))
        .await
        .unwrap();
    assert_eq!(r.status(), 401);
    assert_eq!(r.json::<Value>().await.unwrap()["error"], "unauthorized");
    let r = reqwest::Client::new()
        .get(format!("{}/capabilities", s.base))
        .header("X-Api-Key", KEY)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
}

#[tokio::test]
async fn sd_server_ok_job_completes_with_image() {
    let s = start("ok").await;
    let v = run_to_end(&s).await;
    assert_eq!(v["status"], "completed");
    assert!(v["result"]["images"][0]["b64_json"].as_str().is_some());
}

#[tokio::test]
async fn sd_server_cancel_and_busy() {
    let s = start("ok").await;
    let r = submit(&s, json!({"prompt": "a cat"})).await;
    let id = r.json::<Value>().await.unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(submit(&s, json!({"prompt": "b"})).await.status(), 429);
    let c = reqwest::Client::new()
        .post(format!("{}/jobs/{id}/cancel", s.base))
        .header("X-Api-Key", KEY)
        .send()
        .await
        .unwrap();
    assert_eq!(c.status(), 200);
    assert_eq!(poll(&s, &id).await["status"], "cancelled");
}

#[tokio::test]
async fn sd_server_oom_once_fails_then_succeeds() {
    let s = start("oom_once").await;
    let v = run_to_end(&s).await;
    assert_eq!(v["status"], "failed");
    assert!(
        v["error"]["message"]
            .as_str()
            .unwrap()
            .contains("weight preparation")
    );
    assert_eq!(run_to_end(&s).await["status"], "completed");
}

#[tokio::test]
async fn sd_server_rejects_bad_requests() {
    let s = start("ok").await;
    let lora = json!({"prompt": "x", "lora": [{"path": "nope.safetensors", "multiplier": 1.0}]});
    assert_eq!(submit(&s, lora).await.status(), 400);
    assert_eq!(
        submit(&s, json!({"prompt": "x", "bogus": 1}))
            .await
            .status(),
        400
    );
    assert_eq!(submit(&s, json!({"width": 64})).await.status(), 400);
}
