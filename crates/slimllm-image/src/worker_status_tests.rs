use crate::fakes::FakeEngine;
use crate::plan::Memory;
use crate::worker_tests::{Opts, finished, rig, send};

#[tokio::test]
async fn status_keeps_the_reading_until_release() {
    let rig = rig(Opts::default());
    assert!(rig.handle.status.borrow().memory.is_none());
    rig.handle.send(send("a fox")).await.unwrap();
    finished(&rig).await;
    let memory = rig.handle.status.borrow().memory.clone();
    assert_eq!(
        memory,
        Some(Memory {
            vram_total_mib: 24000,
            vram_free_mib: 23500,
            ram_free_mib: 32000,
        })
    );
    rig.handle.release().await.unwrap();
    let status = rig.handle.status.borrow().clone();
    assert!(status.memory.is_none());
    assert!(status.plan.is_none());
}

#[tokio::test]
async fn status_shows_the_retry_reading_after_out_of_memory() {
    let rig = rig(Opts {
        engine: Some(FakeEngine::new().fail_memory_once()),
        ..Opts::default()
    });
    rig.probe.set(Some(Memory {
        vram_total_mib: 24000,
        vram_free_mib: 23500,
        ram_free_mib: 32000,
    }));
    rig.probe.then(Memory {
        vram_total_mib: 24000,
        vram_free_mib: 6144,
        ram_free_mib: 32000,
    });
    rig.handle.send(send("a fox")).await.unwrap();
    finished(&rig).await;
    let memory = rig.handle.status.borrow().memory.clone();
    assert_eq!(memory.map(|m| m.vram_free_mib), Some(6144));
}
