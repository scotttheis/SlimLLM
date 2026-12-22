use std::sync::{Arc, Barrier, mpsc};
use std::thread;
use std::time::Duration;

use super::*;

fn paths(dir: &std::path::Path) -> AppPaths {
    AppPaths::from_roots(dir.join("c"), dir.to_path_buf(), None)
}

#[test]
fn living_owner_is_read_and_refuses_start() {
    let dir = tempfile::tempdir().unwrap();
    let p = paths(dir.path());
    write_lease(&p, &Lease::for_this_process("kokoro")).unwrap();
    let lease = read_lease(&p).expect("this process is alive");
    assert_eq!(lease.pid, std::process::id());
    let error = ensure_free(&p).unwrap_err().to_string();
    assert!(error.contains("GPU held by Audio"), "{error}");
    assert!(error.contains(&format!("pid {}", lease.pid)), "{error}");
    assert!(error.contains("slimllm audio release"), "{error}");
}

#[test]
fn stale_lease_is_removed() {
    let dir = tempfile::tempdir().unwrap();
    let p = paths(dir.path());
    write_lease(&p, &Lease::for_this_process("kokoro")).unwrap();
    assert!(read_lease_with(&p, &|_, _| false).is_none());
    assert!(!lease_file(&p).exists());
    assert!(ensure_free(&p).is_ok());
}

#[test]
fn stale_cleanup_is_serialized_with_a_new_claim() {
    let dir = tempfile::tempdir().unwrap();
    let p = paths(dir.path());
    let mut stale = Lease::for_this_process("old-model");
    stale.pid = u32::MAX - 1;
    stale.pid_name = None;
    write_lease(&p, &stale).unwrap();

    let entered_check = Arc::new(Barrier::new(2));
    let finish_check = Arc::new(Barrier::new(2));
    let check_paths = p.clone();
    let check_entered = Arc::clone(&entered_check);
    let check_finish = Arc::clone(&finish_check);
    let checker = thread::spawn(move || {
        check_lease_with(&check_paths, &|_, _| {
            check_entered.wait();
            check_finish.wait();
            false
        })
    });
    entered_check.wait();

    let (started_tx, started_rx) = mpsc::channel();
    let (done_tx, done_rx) = mpsc::channel();
    let claim_paths = p.clone();
    let claimer = thread::spawn(move || {
        started_tx.send(()).unwrap();
        let result = claim_lease(&claim_paths, &Lease::for_this_process("new-model"));
        done_tx
            .send(result.map_err(|error| error.to_string()))
            .unwrap();
    });
    started_rx.recv().unwrap();
    assert!(
        done_rx.recv_timeout(Duration::from_millis(50)).is_err(),
        "a new claim must wait while stale cleanup holds the lease lock"
    );

    finish_check.wait();
    assert!(matches!(
        checker.join().unwrap(),
        LeaseCheck::Stale(Some(_))
    ));
    done_rx
        .recv_timeout(Duration::from_secs(5))
        .unwrap()
        .unwrap();
    claimer.join().unwrap();
    assert_eq!(
        read_lease_with(&p, &|_, _| true).unwrap().model,
        "new-model"
    );
}

#[test]
fn garbage_lease_is_removed() {
    let dir = tempfile::tempdir().unwrap();
    let p = paths(dir.path());
    fs::write(lease_file(&p), "not json").unwrap();
    assert!(read_lease(&p).is_none());
    assert!(!lease_file(&p).exists());
}

#[test]
fn claim_refuses_when_a_lease_exists_and_keeps_it() {
    let dir = tempfile::tempdir().unwrap();
    let p = paths(dir.path());
    claim_lease(&p, &Lease::for_this_process("kokoro")).unwrap();
    let error = claim_lease(&p, &Lease::for_this_process("other")).unwrap_err();
    assert!(error.to_string().contains("GPU held by Audio"), "{error}");
    assert_eq!(read_lease(&p).unwrap().model, "kokoro", "first lease kept");
    let leftovers: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".tmp"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

#[test]
fn no_file_means_free() {
    let dir = tempfile::tempdir().unwrap();
    assert!(ensure_free(&paths(dir.path())).is_ok());
}

/// A harmless process that runs for about 30 seconds, and the name the OS gives it.
fn long_process() -> (std::process::Child, String) {
    #[cfg(windows)]
    let (program, args) = ("ping", ["-n", "30", "127.0.0.1"].as_slice());
    #[cfg(not(windows))]
    let (program, args) = ("sleep", ["30"].as_slice());
    let child = std::process::Command::new(program)
        .args(args)
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    (child, program.to_string())
}

/// An Images lease that names `child_pid` running as `child_name`.
fn images_lease(child_pid: u32, child_name: Option<&str>) -> Lease {
    Lease {
        child_pid: Some(child_pid),
        child_name: child_name.map(str::to_string),
        ..Lease::new(Owner::Images, "flux")
    }
}

#[test]
fn owner_strings_round_trip() {
    for owner in [Owner::Audio, Owner::Images] {
        assert_eq!(Owner::from_str(owner.as_str()), Some(owner));
    }
    assert_eq!(Owner::from_str("video"), None);
    assert_eq!(Lease::new(Owner::Images, "flux").owner, "images");
    assert_eq!(Lease::for_this_process("kokoro").owner, "audio");
}

#[test]
fn lease_without_the_new_fields_still_parses() {
    let text = r#"{"format_version":1,"owner":"audio","pid":7,"pid_name":"slimllm",
        "model":"kokoro","restart_engine":true,"since":5}"#;
    let lease: Lease = serde_json::from_str(text).unwrap();
    assert_eq!((lease.pid, lease.restart_engine), (7, true));
    assert_eq!((lease.child_pid, lease.child_name), (None, None));
}

#[test]
fn audio_lease_file_has_no_child_fields() {
    let mut lease = Lease::for_this_process("kokoro");
    lease.pid = 7;
    lease.pid_name = Some("slimllm".into());
    lease.since = 5;
    assert_eq!(
        serde_json::to_string(&lease).unwrap(),
        r#"{"format_version":1,"owner":"audio","pid":7,"pid_name":"slimllm","model":"kokoro","restart_engine":false,"since":5}"#
    );
}

#[test]
fn child_fields_survive_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let p = paths(dir.path());
    let lease = images_lease(42, Some("sd-server"));
    write_lease(&p, &lease).unwrap();
    assert_eq!(
        check_lease_with(&p, &|_, _| true),
        LeaseCheck::Held(lease),
        "a living owner keeps its lease and its child"
    );
}

#[test]
fn refusal_message_names_the_owner_and_its_command() {
    let mut lease = Lease::for_this_process("kokoro");
    lease.pid = 7;
    assert_eq!(
        refusal_message(&lease),
        "GPU held by Audio (pid 7, model kokoro). Release it in the Audio tab or run \
         `slimllm audio release`."
    );
    let mut lease = Lease::new(Owner::Images, "flux");
    lease.pid = 7;
    assert_eq!(
        refusal_message(&lease),
        "GPU held by Images (pid 7, model flux). Release it in the Images tab or run \
         `slimllm image release`."
    );
}

#[test]
fn unknown_owner_is_another_slimllm_tool() {
    let mut lease = Lease::for_this_process("x");
    lease.owner = "video".into();
    lease.pid = 7;
    assert_eq!(lease.owner_name(), "another SlimLLM tool");
    assert_eq!(
        refusal_message(&lease),
        "GPU held by another SlimLLM tool (pid 7, model x). Release it in that tool."
    );
}

#[test]
fn stale_lease_with_a_living_child_kills_the_child() {
    let dir = tempfile::tempdir().unwrap();
    let p = paths(dir.path());
    let (mut child, name) = long_process();
    write_lease(&p, &images_lease(child.id(), Some(&name))).unwrap();

    let check = check_lease_with(&p, &|_, _| false);

    // Well below the process's own 30 seconds, so ending by itself does not count.
    let started = std::time::Instant::now();
    let mut ended = false;
    while !ended && started.elapsed() < std::time::Duration::from_secs(10) {
        ended = child.try_wait().unwrap().is_some();
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let _ = child.kill();
    let _ = child.wait();
    assert!(ended, "the orphan was killed");
    assert!(matches!(check, LeaseCheck::Stale(Some(_))), "{check:?}");
    assert!(!lease_file(&p).exists());
}

#[test]
fn a_child_that_is_not_surely_ours_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let p = paths(dir.path());
    let (mut child, _) = long_process();
    let mut survived = Vec::new();
    // The OS gave the pid to another program, or the lease never recorded a name.
    for name in [Some("sd-server"), None] {
        write_lease(&p, &images_lease(child.id(), name)).unwrap();
        let _ = check_lease_with(&p, &|_, _| false);
        std::thread::sleep(std::time::Duration::from_millis(200));
        survived.push(child.try_wait().unwrap().is_none());
    }
    let _ = child.kill();
    let _ = child.wait();
    assert_eq!(survived, [true, true]);
    assert!(!lease_file(&p).exists());
}

#[test]
fn stale_lease_whose_child_already_ended_keeps_only_the_lock_file() {
    let dir = tempfile::tempdir().unwrap();
    let p = paths(dir.path());
    let (mut child, name) = long_process();
    child.kill().unwrap();
    child.wait().unwrap();
    write_lease(&p, &images_lease(child.id(), Some(&name))).unwrap();
    assert!(matches!(
        check_lease_with(&p, &|_, _| false),
        LeaseCheck::Stale(Some(_))
    ));
    let files: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(files, ["gpu_lease.lock"]);
}
