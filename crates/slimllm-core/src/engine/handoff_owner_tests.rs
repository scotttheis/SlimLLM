//! Two owners, Audio and Images: who may take, who may release, and the image engine.

use super::*;

/// The running stand-in for an image engine, and the name the OS gives it.
fn engine_process() -> (std::process::Child, &'static str) {
    (sleeper(), if cfg!(windows) { "ping" } else { "sleep" })
}

/// True once `child` ended; waits far less than the 30 seconds it runs by itself.
fn ended_soon(child: &mut std::process::Child) -> bool {
    let started = std::time::Instant::now();
    while started.elapsed() < Duration::from_secs(10) {
        if child.try_wait().unwrap().is_some() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

async fn take(p: &AppPaths, owner: Owner, engine_running: bool) -> Result<TakenGpu> {
    let host = FakeHost::new(&[], engine_running);
    take_gpu(&host, &FakeProbe::new(&[1_000]), p, owner, "some-model").await
}

#[tokio::test]
async fn images_takes_a_free_gpu() {
    let dir = tempfile::tempdir().unwrap();
    let p = paths(dir.path());
    take(&p, Owner::Images, true).await.unwrap();
    let text = std::fs::read_to_string(lease::lease_file(&p)).unwrap();
    assert!(text.contains(r#""owner": "images""#), "{text}");
    assert!(lease::read_lease(&p).unwrap().restart_engine);
}

#[tokio::test]
async fn each_tool_is_refused_while_the_other_holds_the_gpu() {
    for (holder, asking, name, command) in [
        (
            Owner::Audio,
            Owner::Images,
            "GPU held by Audio",
            "slimllm audio release",
        ),
        (
            Owner::Images,
            Owner::Audio,
            "GPU held by Images",
            "slimllm image release",
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let p = paths(dir.path());
        take(&p, holder, true).await.unwrap();
        let host = FakeHost::new(&["big-27b"], true);
        let error = take_gpu(&host, &FakeProbe::new(&[1]), &p, asking, "other")
            .await
            .unwrap_err()
            .to_string();
        assert!(error.contains(name), "{error}");
        assert!(error.contains(command), "{error}");
        assert!(host.calls().is_empty(), "nothing was touched");
        assert_eq!(lease::read_lease(&p).unwrap().owner, holder.as_str());
    }
}

#[tokio::test]
async fn set_child_writes_the_fields_and_keeps_the_rest() {
    let dir = tempfile::tempdir().unwrap();
    let p = paths(dir.path());
    let taken = take(&p, Owner::Images, true).await.unwrap();
    set_child(&p, 42, "sd-server").unwrap();
    let expected = Lease {
        child_pid: Some(42),
        child_name: Some("sd-server".into()),
        ..taken.lease
    };
    assert_eq!(lease::read_lease(&p), Some(expected));
}

#[tokio::test]
async fn set_child_changes_only_our_own_images_lease() {
    let dir = tempfile::tempdir().unwrap();
    let p = paths(dir.path());
    assert!(set_child(&p, 42, "sd-server").is_err(), "no lease");
    assert!(!lease::lease_file(&p).exists());

    let audio = take(&p, Owner::Audio, true).await.unwrap().lease;
    assert!(set_child(&p, 42, "sd-server").is_err(), "Audio's lease");
    assert_eq!(lease::read_lease(&p), Some(audio));

    let (mut other_program, name) = engine_process();
    let mut foreign = Lease::new(Owner::Images, "flux");
    foreign.pid = other_program.id();
    foreign.pid_name = Some(name.into());
    lease::write_lease(&p, &foreign).unwrap();
    let result = set_child(&p, 42, "sd-server");
    let kept = lease::read_lease(&p);
    let _ = other_program.kill();
    let _ = other_program.wait();
    assert!(result.is_err(), "another program's lease");
    assert_eq!(kept, Some(foreign));
}

#[tokio::test]
async fn release_never_touches_the_other_tools_lease() {
    for (holder, asking) in [(Owner::Audio, Owner::Images), (Owner::Images, Owner::Audio)] {
        let dir = tempfile::tempdir().unwrap();
        let p = paths(dir.path());
        take(&p, holder, true).await.unwrap();
        let host = FakeHost::new(&[], false);
        for force in [false, true] {
            let outcome = release(&host, &p, asking, force).await.unwrap();
            assert!(
                matches!(outcome, ReleaseOutcome::HeldByOther(ref l) if l.owner == holder.as_str()),
                "{outcome:?}"
            );
        }
        assert!(lease::read_lease(&p).is_some(), "nothing was released");
        assert!(host.calls().is_empty());
    }
}

#[tokio::test]
async fn images_restarts_the_chat_engine_only_if_it_ran_before() {
    for ran in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let p = paths(dir.path());
        let host = FakeHost::new(&[], ran);
        let probe = FakeProbe::new(&[1_000]);
        let taken = take_gpu(&host, &probe, &p, Owner::Images, "flux")
            .await
            .unwrap();
        set_child(&p, 42, "sd-server").unwrap();
        let report = give_back(taken, &host, &probe, &FakeClock::default(), &p)
            .await
            .unwrap();
        assert_eq!(report.engine_restarted, ran);
        assert_eq!(host.calls().contains(&"start".to_string()), ran);
        assert!(!lease::lease_file(&p).exists());
    }
}

#[tokio::test]
async fn forced_release_of_images_kills_the_image_engine() {
    let dir = tempfile::tempdir().unwrap();
    let p = paths(dir.path());
    let (mut owner, name) = engine_process();
    let (mut engine, _) = engine_process();
    let mut foreign = Lease::new(Owner::Images, "flux");
    foreign.pid = owner.id();
    foreign.pid_name = Some(name.into());
    foreign.child_pid = Some(engine.id());
    foreign.child_name = Some(name.into());
    foreign.restart_engine = true;
    lease::write_lease(&p, &foreign).unwrap();
    let host = FakeHost::new(&[], false);

    let refused = release(&host, &p, Owner::Images, false).await.unwrap();
    let survived = engine.try_wait().unwrap().is_none();
    let forced = release(&host, &p, Owner::Images, true).await.unwrap();
    let killed = ended_soon(&mut engine);
    let owner_lives = owner.try_wait().unwrap().is_none();
    for child in [&mut engine, &mut owner] {
        let _ = child.kill();
        let _ = child.wait();
    }

    assert!(
        matches!(refused, ReleaseOutcome::OwnerRunning(_)),
        "{refused:?}"
    );
    assert!(survived, "without force the engine is left alone");
    assert!(
        matches!(
            forced,
            ReleaseOutcome::Released {
                engine_restarted: true,
                ..
            }
        ),
        "{forced:?}"
    );
    assert!(killed, "the image engine was killed");
    assert!(owner_lives, "only the engine is killed, not its owner");
    assert_eq!(host.calls(), ["start"]);
    assert!(!lease::lease_file(&p).exists());
}

#[tokio::test]
async fn a_late_give_back_leaves_the_next_holders_lease_alone() {
    let dir = tempfile::tempdir().unwrap();
    let p = paths(dir.path());
    let first = take(&p, Owner::Images, true).await.unwrap();
    lease::remove_lease(&p); // released by force
    take(&p, Owner::Audio, false).await.unwrap();
    let host = FakeHost::new(&[], false);
    let report = give_back(first, &host, &FakeProbe::new(&[1_000]), &TokioClock, &p)
        .await
        .unwrap();
    assert!(!report.engine_restarted);
    assert!(host.calls().is_empty(), "Chat's engine stays off");
    assert_eq!(lease::read_lease(&p).unwrap().owner, "audio");
}
