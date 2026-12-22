use std::time::Duration;

use crate::api::Size;
use crate::error::ImageError;
use crate::fakes::{Call, FakeEngine};
use crate::ops_types::SendRequest;
use crate::plan::{Memory, Plan, Strategy};
use crate::store_types::TurnStatus;
use crate::worker_tests::{Opts, finished, rig, send, turn_of};

fn sized(prompt: &str, side: u32) -> SendRequest {
    SendRequest {
        size: Some(Size {
            width: side,
            height: side,
        }),
        ..send(prompt)
    }
}

fn plans(calls: &[Call]) -> Vec<Plan> {
    calls
        .iter()
        .filter_map(|c| match c {
            Call::Prepare(p, _) => Some(p.clone()),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn memory_failure_retries_once_with_the_same_seed() {
    let rig = rig(Opts {
        engine: Some(FakeEngine::new().fail_memory_once()),
        ..Opts::default()
    });
    let started = rig.handle.send(send("a fox")).await.unwrap();
    finished(&rig).await;
    let turn = turn_of(&rig, &started);
    assert_eq!(turn.status, TurnStatus::Done, "{:?}", turn.error);
    let calls = rig.calls.lock().unwrap().clone();
    let generates: Vec<_> = calls
        .iter()
        .filter_map(|c| match c {
            Call::Generate(r) => Some(r.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(generates.len(), 2);
    assert_eq!(generates[0], generates[1]);
    let used = plans(&calls);
    assert_eq!(used.len(), 2);
    assert!(used[1].budget_mib <= used[0].budget_mib || used[0].strategy == Strategy::Resident);
    assert_eq!(used[1].strategy, Strategy::Staged);
    assert!(calls.contains(&Call::Stop));
    let made = turn.made_with.unwrap();
    assert_eq!(
        (made.strategy, made.budget_mib),
        (used[1].strategy, used[1].budget_mib)
    );
}

#[tokio::test]
async fn memory_failure_twice_is_too_little_vram_or_too_big() {
    for (side, want_big) in [(1024, false), (2048, true)] {
        let rig = rig(Opts {
            engine: Some(FakeEngine::new().fail_memory_always()),
            ..Opts::default()
        });
        let started = rig.handle.send(sized("big", side)).await.unwrap();
        finished(&rig).await;
        let turn = turn_of(&rig, &started);
        assert_eq!(turn.status, TurnStatus::Failed);
        let text = turn.error.unwrap();
        let big = ImageError::TooBig {
            width: side,
            height: side,
        };
        assert_eq!(text == big.to_string(), want_big, "{text}");
        assert_eq!(text.contains("graphics card has only"), !want_big, "{text}");
        let generates = rig
            .calls
            .lock()
            .unwrap()
            .iter()
            .filter(|c| matches!(c, Call::Generate(_)))
            .count();
        assert_eq!(generates, 2);
    }
}

#[tokio::test]
async fn busy_card_between_jobs_restarts_with_a_lower_budget() {
    let rig = rig(Opts::default());
    let first = rig.handle.send(send("one")).await.unwrap();
    finished(&rig).await;
    rig.probe.set(Some(Memory {
        vram_total_mib: 24000,
        vram_free_mib: 8000,
        ram_free_mib: 32000,
    }));
    let again = SendRequest {
        conversation: Some(first.conversation),
        ..send("two")
    };
    rig.handle.send(again).await.unwrap();
    let mut rx = rig.handle.status.clone();
    tokio::time::timeout(
        Duration::from_secs(20),
        rx.wait_for(|s| s.last.as_ref().is_some_and(|l| l.0.turn == "t0002")),
    )
    .await
    .unwrap()
    .unwrap();
    let calls = rig.calls.lock().unwrap().clone();
    let first_prepare = calls
        .iter()
        .position(|c| matches!(c, Call::Prepare(..)))
        .unwrap();
    assert_eq!(calls[first_prepare + 2], Call::Stop);
    let used = plans(&calls);
    assert_eq!(used.len(), 2);
    assert_eq!(used[0].strategy, Strategy::Resident);
    assert_eq!(used[1].strategy, Strategy::Staged);
    assert_eq!(used[1].budget_mib, 6400);
}

fn mem(free: u32, ram: u32) -> Memory {
    Memory {
        vram_total_mib: 24576,
        vram_free_mib: free,
        ram_free_mib: ram,
    }
}

fn count(calls: &[Call], want: fn(&Call) -> bool) -> usize {
    calls.iter().filter(|c| want(c)).count()
}

fn is_prepare(c: &Call) -> bool {
    matches!(c, Call::Prepare(..))
}

fn is_generate(c: &Call) -> bool {
    matches!(c, Call::Generate(_))
}

/// Second job meets too little memory: it fails with `want`, touches nothing, and Retry works
/// once memory is back.
async fn second_job_cannot_start(low: Memory, want: ImageError) {
    let rig = rig(Opts::default());
    let first = rig.handle.send(send("one")).await.unwrap();
    finished(&rig).await;
    let before = rig.calls.lock().unwrap().len();
    rig.probe.set(Some(low));
    let again = SendRequest {
        conversation: Some(first.conversation.clone()),
        ..send("two")
    };
    let second = rig.handle.send(again).await.unwrap();
    assert_eq!(second.turn, "t0002");
    let mut rx = rig.handle.status.clone();
    tokio::time::timeout(
        Duration::from_secs(20),
        rx.wait_for(|s| s.last.as_ref().is_some_and(|l| l.0.turn == "t0002")),
    )
    .await
    .unwrap()
    .unwrap();
    let turn = turn_of(&rig, &second);
    assert_eq!(turn.status, TurnStatus::Failed);
    assert_eq!(turn.error.unwrap(), want.to_string());
    let calls = rig.calls.lock().unwrap().clone();
    assert_eq!(count(&calls[before..], is_prepare), 0);
    assert_eq!(count(&calls[before..], is_generate), 0);
    let kept = turn_of(&rig, &first);
    assert_eq!(kept.status, TurnStatus::Done);
    assert!(kept.result.is_some());
    assert_eq!(turn.prompt, "two");

    rig.probe.set(Some(mem(23500, 32000)));
    rig.handle
        .retry(&first.conversation, &second.turn)
        .await
        .unwrap();
    let conversation = first.conversation.clone();
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let c = rig
                .handle
                .store
                .open(&conversation, &|_| true, true)
                .unwrap();
            if c.turns.last().is_some_and(|t| t.status == TurnStatus::Done) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn second_job_with_a_busy_card_fails_without_touching_the_engine() {
    second_job_cannot_start(
        mem(4096, 32000),
        ImageError::TooLittleVram { free_mib: 4096 },
    )
    .await;
}

#[tokio::test]
async fn second_job_with_little_memory_fails_without_touching_the_engine() {
    second_job_cannot_start(
        mem(20000, 8000),
        ImageError::TooLittleRam { free_mib: 8000 },
    )
    .await;
}

#[tokio::test]
async fn memory_failure_retries_with_the_budget_read_at_that_moment() {
    let rig = rig(Opts {
        engine: Some(FakeEngine::new().fail_memory_once()),
        ..Opts::default()
    });
    rig.probe.set(Some(mem(23500, 32000)));
    rig.probe.then(mem(6144, 32000));
    let started = rig.handle.send(send("a fox")).await.unwrap();
    finished(&rig).await;
    let turn = turn_of(&rig, &started);
    assert_eq!(turn.status, TurnStatus::Done, "{:?}", turn.error);
    let calls = rig.calls.lock().unwrap().clone();
    let used = plans(&calls);
    assert_eq!(used.len(), 2);
    assert_eq!(used[0].strategy, Strategy::Resident);
    assert_eq!(used[1].strategy, Strategy::Staged);
    assert_eq!(used[1].budget_mib, 4608);
    let generates: Vec<_> = calls
        .iter()
        .filter_map(|c| match c {
            Call::Generate(r) => Some(r.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(generates.len(), 2);
    assert_eq!(generates[0], generates[1]);
}

#[tokio::test]
async fn memory_failure_then_a_full_card_fails_with_the_free_figure() {
    let rig = rig(Opts {
        engine: Some(FakeEngine::new().fail_memory_always()),
        ..Opts::default()
    });
    rig.probe.set(Some(mem(23500, 32000)));
    rig.probe.then(mem(4096, 32000));
    let started = rig.handle.send(send("a fox")).await.unwrap();
    finished(&rig).await;
    let turn = turn_of(&rig, &started);
    assert_eq!(turn.status, TurnStatus::Failed);
    assert_eq!(
        turn.error.unwrap(),
        ImageError::TooLittleVram { free_mib: 4096 }.to_string()
    );
    let calls = rig.calls.lock().unwrap().clone();
    assert_eq!(count(&calls, is_generate), 1);
    assert_eq!(calls.last(), Some(&Call::Stop));
}
