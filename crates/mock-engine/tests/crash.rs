use std::process::Command;
use std::time::{Duration, Instant};

#[test]
fn crash_after_secs_exits_with_code_1() {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut child = Command::new(env!("CARGO_BIN_EXE_mock-engine"))
        .args(["--port", &port.to_string(), "--crash-after-secs", "1"])
        .spawn()
        .unwrap();

    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if started.elapsed() > Duration::from_secs(10) {
            child.kill().unwrap();
            panic!("mock-engine did not crash within 10 s");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(status.code(), Some(1));
    assert!(started.elapsed() >= Duration::from_millis(900));
}
