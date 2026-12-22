use std::sync::{Arc, Mutex};

use crate::{
    Cancel, ImageEngine, ImageError, Memory, Phase, Plan, Progress, Request, Size, Variant,
    fakes::{Call, FakeEngine, FakeProbe},
    plan::Strategy,
};

fn request() -> Request {
    Request {
        prompt: "a cat".into(),
        refs: vec![],
        size: Size {
            width: 64,
            height: 64,
        },
        seed: 1,
    }
}

fn plan() -> Plan {
    Plan {
        strategy: Strategy::Resident,
        budget_mib: 0,
    }
}

fn collector() -> (Arc<Mutex<Vec<Progress>>>, impl Fn(Progress) + Send + Sync) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    (seen, move |p| sink.lock().unwrap().push(p))
}

#[tokio::test]
async fn progress_is_ordered_and_picture_valid() {
    let mut engine = FakeEngine::new();
    let calls = engine.calls();
    engine.prepare(&plan(), Variant::Normal).await.unwrap();
    assert_eq!(engine.child(), Some((4242, "fake-sd".to_string())));
    let (seen, cb) = collector();
    let pic = engine
        .generate(&request(), &Cancel::new(), &cb)
        .await
        .unwrap();
    assert_eq!(pic.size, request().size);
    assert!(image::load_from_memory(&pic.png).is_ok());
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen.first().unwrap().phase, Phase::Starting);
    assert_eq!(seen.last().unwrap().phase, Phase::Finishing);
    let steps: Vec<u32> = seen
        .iter()
        .filter_map(|p| match p.phase {
            Phase::Drawing { step, .. } => Some(step),
            _ => None,
        })
        .collect();
    assert_eq!(steps, (1..=8).collect::<Vec<_>>());
    assert!(seen.windows(2).all(|w| w[0].percent <= w[1].percent));
    engine.stop().await;
    assert_eq!(engine.child(), None);
    let calls = calls.lock().unwrap();
    assert_eq!(calls.len(), 3);
    assert!(matches!(calls[0], Call::Prepare(..)));
    assert!(matches!(calls[1], Call::Generate(_)));
    assert_eq!(calls[2], Call::Stop);
}

#[tokio::test]
async fn cancel_after_step_two() {
    let mut engine = FakeEngine::new();
    let cancel = Cancel::new();
    let c = cancel.clone();
    let cb = move |p: Progress| {
        if matches!(p.phase, Phase::Drawing { step: 2, .. }) {
            c.cancel();
        }
    };
    let err = engine.generate(&request(), &cancel, &cb).await.unwrap_err();
    assert!(matches!(err, ImageError::Cancelled));
}

#[tokio::test]
async fn memory_failure_happens_once() {
    let mut engine = FakeEngine::new().fail_memory_once();
    let cb = |_: Progress| {};
    let err = engine
        .generate(&request(), &Cancel::new(), &cb)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("weight preparation"));
    assert!(
        engine
            .generate(&request(), &Cancel::new(), &cb)
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn fail_with_fails_first_call_only() {
    let mut engine = FakeEngine::new().fail_with("boom");
    let cb = |_: Progress| {};
    let err = engine
        .generate(&request(), &Cancel::new(), &cb)
        .await
        .unwrap_err();
    assert!(matches!(err, ImageError::Engine(m) if m == "boom"));
    assert!(
        engine
            .generate(&request(), &Cancel::new(), &cb)
            .await
            .is_ok()
    );
}

#[test]
fn probe_returns_what_was_set() {
    let m = Memory {
        vram_total_mib: 8000,
        vram_free_mib: 7000,
        ram_free_mib: 16000,
    };
    let probe = FakeProbe::new(m.clone());
    assert_eq!(probe.read_via_trait(), Some(m));
    probe.set(None);
    assert_eq!(probe.read_via_trait(), None);
    probe.set_process_vram_mib(900);
    assert_eq!(crate::MemoryProbe::process_vram_mib(&probe, 1), 900);
}

trait ReadVia {
    fn read_via_trait(&self) -> Option<Memory>;
}
impl ReadVia for FakeProbe {
    fn read_via_trait(&self) -> Option<Memory> {
        crate::MemoryProbe::read(self)
    }
}

#[test]
fn probe_queue_moves_on_after_each_read() {
    let mem = |free| Memory {
        vram_total_mib: 24000,
        vram_free_mib: free,
        ram_free_mib: 32000,
    };
    let probe = FakeProbe::new(mem(1));
    probe.then(mem(2));
    probe.then(mem(3));
    let free = |p: &FakeProbe| crate::MemoryProbe::read(p).map(|m| m.vram_free_mib);
    assert_eq!(free(&probe), Some(1));
    assert_eq!(free(&probe), Some(2));
    assert_eq!(free(&probe), Some(3));
    assert_eq!(free(&probe), Some(3));
    probe.then(mem(4));
    probe.set(Some(mem(9)));
    assert_eq!(free(&probe), Some(9));
    assert_eq!(free(&probe), Some(9));
}
