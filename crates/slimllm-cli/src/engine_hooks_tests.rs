use std::sync::mpsc;
use std::time::Duration;

use super::block_on_own;

/// The window closing drops the app's runtime while an engine hook is still waiting.
#[test]
fn engine_work_survives_the_app_runtime_closing() {
    let app = tokio::runtime::Runtime::new().unwrap();
    let (started_tx, started) = mpsc::channel();
    let (done_tx, done) = mpsc::channel();
    app.spawn_blocking(move || {
        let result = block_on_own(async {
            started_tx.send(()).unwrap();
            tokio::time::sleep(Duration::from_millis(500)).await;
            "finished"
        });
        done_tx.send(result.unwrap()).unwrap();
    });
    started.recv().unwrap();
    // Waits for the blocking thread, like the app does on exit.
    drop(app);
    assert_eq!(done.recv_timeout(Duration::from_secs(5)), Ok("finished"));
}
