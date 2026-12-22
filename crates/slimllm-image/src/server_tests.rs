use std::path::{Path, PathBuf};

use slimllm_core::engine::process;

use crate::error::ImageError;
use crate::server::ServerProcess;
use crate::server_args::{Launch, free_port, new_key, write_key};

pub(crate) fn mock_path() -> PathBuf {
    mock_engine::binaries::binary_path("mock-sd-server")
}

pub(crate) fn launch_for(program: PathBuf, run: &Path, key: &str) -> Launch {
    std::fs::create_dir_all(run).expect("run dir");
    let key_file = run.join("key.txt");
    write_key(&key_file, key).expect("key");
    let port = free_port().expect("port");
    Launch {
        program,
        args: vec![
            "--listen-port".into(),
            port.to_string(),
            "--api-key-file".into(),
            key_file.to_string_lossy().into_owned(),
        ],
        env_path: std::env::var_os("PATH").unwrap_or_default(),
        run_dir: run.to_path_buf(),
        key_file,
        port,
    }
}

#[tokio::test]
async fn start_wait_401_and_stop() {
    let dir = tempfile::tempdir().expect("tmp");
    let key = new_key();
    let launch = launch_for(mock_path(), &dir.path().join("engine-run"), &key);
    let log = dir.path().join("logs").join("image-engine.log");
    let mut server = ServerProcess::start(launch, key.clone(), &log)
        .await
        .expect("start");
    assert!(server.is_running());
    assert_eq!(server.key(), key);
    let url = format!("{}/sdcpp/v1/capabilities", server.base_url());
    let client = reqwest::Client::new();
    let bad = client.get(&url).send().await.expect("get");
    assert_eq!(bad.status().as_u16(), 401);
    let good = client
        .get(&url)
        .header("X-Api-Key", &key)
        .send()
        .await
        .expect("get");
    assert_eq!(good.status().as_u16(), 200);
    let pid = server.pid().expect("pid");
    server.stop().await.expect("stop");
    assert!(!process::is_alive(pid));
}

#[tokio::test]
async fn missing_program_is_engine_error() {
    let dir = tempfile::tempdir().expect("tmp");
    let launch = launch_for(
        dir.path().join("no-such-engine"),
        &dir.path().join("engine-run"),
        "k",
    );
    let result = ServerProcess::start(launch, "k".into(), &dir.path().join("e.log")).await;
    assert!(matches!(result, Err(ImageError::Engine(_))));
}

#[tokio::test]
async fn exit_mode_ends_the_process() {
    let dir = tempfile::tempdir().expect("tmp");
    let key = new_key();
    // Each nextest test is its own process, so setting the variable here is contained.
    unsafe { std::env::set_var("MOCK_SD", "exit") };
    let launch = launch_for(mock_path(), &dir.path().join("engine-run"), &key);
    let mut server = ServerProcess::start(launch, key.clone(), &dir.path().join("e.log"))
        .await
        .expect("start");
    let url = format!("{}/sdcpp/v1/jobs/job_mock_00000000", server.base_url());
    let _ = reqwest::Client::new()
        .get(&url)
        .header("X-Api-Key", &key)
        .send()
        .await;
    for _ in 0..50 {
        if !server.is_running() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert!(!server.is_running());
    server.stop().await.expect("stop after exit");
}

#[tokio::test]
async fn dropping_kills_the_child() {
    let dir = tempfile::tempdir().expect("tmp");
    let key = new_key();
    let launch = launch_for(mock_path(), &dir.path().join("engine-run"), &key);
    let server = ServerProcess::start(launch, key, &dir.path().join("e.log"))
        .await
        .expect("start");
    let pid = server.pid().expect("pid");
    drop(server);
    assert!(process::wait_gone(&[pid], std::time::Duration::from_secs(10)).await);
}

#[tokio::test]
async fn a_failed_start_keeps_the_log_out_of_the_message() {
    let dir = tempfile::tempdir().expect("tmp");
    let mut launch = launch_for(mock_path(), &dir.path().join("engine-run"), "k");
    launch.args = vec!["--api-key-file".into(), "no-such-file".into()];
    let result = ServerProcess::start(launch, "k".into(), &dir.path().join("e.log")).await;
    let Err(error) = result else {
        panic!("started without a port and key");
    };
    assert_eq!(
        error.to_string(),
        "The image engine failed: the picture engine stopped while starting"
    );
}
