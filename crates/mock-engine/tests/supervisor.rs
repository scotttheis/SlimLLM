//! Task 3.4: `EngineSupervisor` against the mock engine (no GPU needed).

use std::path::Path;
use std::time::Duration;

use slimllm_core::engine::process::is_alive;
use slimllm_core::engine::{EngineStatus, EngineSupervisor, SupervisorOptions};

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn options(log_dir: &Path, port: u16, extra: &[&str]) -> SupervisorOptions {
    let mut args = vec!["--port".into(), port.to_string().into()];
    args.extend(extra.iter().map(Into::into));
    SupervisorOptions {
        program: env!("CARGO_BIN_EXE_mock-engine").into(),
        args,
        health_url: format!("http://127.0.0.1:{port}/health"),
        log_path: log_dir.join("logs").join("engine.log"),
        startup_timeout: Duration::from_secs(15),
        max_restarts: 2,
        restart_delay: Duration::from_millis(100),
        stable_after: Duration::from_secs(60),
        stop_grace: Duration::from_secs(2),
    }
}

/// PIDs of every engine process the supervisor started, from its log lines.
fn started_pids(supervisor: &EngineSupervisor) -> Vec<u32> {
    supervisor
        .last_log_lines(500)
        .iter()
        .filter_map(|line| line.strip_prefix("--- slimllm: engine pid "))
        .filter_map(|rest| rest.trim_end_matches(" ---").parse().ok())
        .collect()
}

/// Minimal blocking HTTP GET of `/health`, so the test needs no HTTP client crate.
async fn health(port: u16) -> Option<u16> {
    tokio::task::spawn_blocking(move || {
        use std::io::{Read, Write};
        let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).ok()?;
        stream
            .write_all(b"GET /health HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
            .ok()?;
        let mut text = String::new();
        stream.read_to_string(&mut text).ok()?;
        text.split_whitespace().nth(1)?.parse().ok()
    })
    .await
    .ok()?
}

async fn assert_gone(pid: u32) {
    for _ in 0..50 {
        if !is_alive(pid) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("engine process {pid} is still alive");
}

async fn start_and_stop(mode: &str) {
    let tmp = tempfile::tempdir().unwrap();
    let port = free_port();
    let mut supervisor = EngineSupervisor::new(options(
        tmp.path(),
        port,
        &["--startup-delay-ms", "700", "--startup-mode", mode],
    ));
    supervisor
        .start()
        .await
        .expect("engine should become ready");
    let EngineStatus::Running { pid } = supervisor.status() else {
        panic!("expected Running, got {:?}", supervisor.status());
    };
    assert!(is_alive(pid));
    assert_eq!(health(port).await, Some(200));

    supervisor.stop().await;
    assert_eq!(supervisor.status(), EngineStatus::Stopped);
    assert_gone(pid).await;
    assert_eq!(health(port).await, None, "port should be closed");
    let log = std::fs::read_to_string(supervisor.log_path()).unwrap();
    assert!(log.contains("mock-engine: listening"), "{log}");
}

#[tokio::test(flavor = "multi_thread")]
async fn ready_with_delayed_listener_then_stop() {
    start_and_stop("delayed-listener").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn ready_with_http_503_then_stop() {
    start_and_stop("http503").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn startup_timeout_kills_the_engine() {
    let tmp = tempfile::tempdir().unwrap();
    let mut opts = options(tmp.path(), free_port(), &["--startup-delay-ms", "30000"]);
    opts.startup_timeout = Duration::from_secs(1);
    let mut supervisor = EngineSupervisor::new(opts);

    let error = supervisor.start().await.unwrap_err().to_string();
    assert!(error.contains("not ready after 1 s"), "{error}");
    assert!(matches!(supervisor.status(), EngineStatus::Failed { .. }));
    let pids = started_pids(&supervisor);
    assert_eq!(pids.len(), 1);
    assert_gone(pids[0]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn exit_before_ready_reports_code_and_log_lines() {
    let tmp = tempfile::tempdir().unwrap();
    let mut supervisor =
        EngineSupervisor::new(options(tmp.path(), free_port(), &["--no-such-flag"]));

    let error = supervisor.start().await.unwrap_err().to_string();
    assert!(error.contains("exited before it was ready"), "{error}");
    assert!(
        error.contains("--no-such-flag"),
        "log lines missing: {error}"
    );
    let EngineStatus::Failed { code, .. } = supervisor.status() else {
        panic!("expected Failed, got {:?}", supervisor.status());
    };
    assert_eq!(code, Some(2), "clap exits with code 2 on a bad flag");
}

#[tokio::test(flavor = "multi_thread")]
async fn missing_program_gives_a_clear_error() {
    let tmp = tempfile::tempdir().unwrap();
    let mut opts = options(tmp.path(), free_port(), &[]);
    opts.program = tmp.path().join("no such engine.exe");
    let error = EngineSupervisor::new(opts)
        .start()
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("cannot start the engine"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn crashes_are_restarted_a_limited_number_of_times() {
    let tmp = tempfile::tempdir().unwrap();
    let mut supervisor = EngineSupervisor::new(options(
        tmp.path(),
        free_port(),
        &["--crash-after-secs", "1"],
    ));
    supervisor.start().await.unwrap();

    let mut statuses = supervisor.subscribe();
    let mut saw_crashed = false;
    let failed = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            statuses.changed().await.unwrap();
            let status = statuses.borrow_and_update().clone();
            match status {
                EngineStatus::Crashed { code, .. } => {
                    assert_eq!(code, Some(1));
                    saw_crashed = true;
                }
                EngineStatus::Failed { .. } => return status,
                _ => {}
            }
        }
    })
    .await
    .expect("supervisor should give up within 30 s");

    assert!(saw_crashed);
    let EngineStatus::Failed {
        code,
        last_log_lines,
    } = failed
    else {
        unreachable!()
    };
    assert_eq!(code, Some(1));
    assert!(
        last_log_lines.iter().any(|l| l.contains("simulated crash")),
        "{last_log_lines:?}"
    );
    // First start plus max_restarts (2) restarts, then no more.
    let pids = started_pids(&supervisor);
    assert_eq!(pids.len(), 3, "{pids:?}");
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(started_pids(&supervisor).len(), 3);
    for pid in pids {
        assert_gone(pid).await;
    }
    supervisor.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn dropping_the_supervisor_kills_the_engine() {
    let tmp = tempfile::tempdir().unwrap();
    let mut supervisor = EngineSupervisor::new(options(tmp.path(), free_port(), &[]));
    supervisor.start().await.unwrap();
    let EngineStatus::Running { pid } = supervisor.status() else {
        panic!("not running");
    };
    drop(supervisor);
    assert_gone(pid).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn port_already_in_use_is_refused_without_starting() {
    let tmp = tempfile::tempdir().unwrap();
    // A plain listener that never answers HTTP still counts as "in use".
    let busy = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = busy.local_addr().unwrap().port();
    let mut supervisor = EngineSupervisor::new(options(tmp.path(), port, &[]));

    let error = supervisor.start().await.unwrap_err().to_string();
    assert!(error.contains("already listening"), "{error}");
    assert_eq!(supervisor.status(), EngineStatus::Stopped);
    assert!(started_pids(&supervisor).is_empty(), "no engine may start");
}
