use std::time::Duration;

use slimllm_sound::{AudioOut, FakeOut};

#[test]
fn fake_output_records_chunks_in_order_and_finishes_on_request() {
    let output = FakeOut::new();
    output
        .play(&[0.1, 0.2], 24_000)
        .expect("first chunk should be accepted");
    output
        .play(&[-0.3], 44_100)
        .expect("second chunk should be accepted");

    let chunks = output.played_chunks();
    assert_eq!(chunks.len(), 2);
    assert_eq!(chunks[0].samples, [0.1, 0.2]);
    assert_eq!(chunks[0].sample_rate, 24_000);
    assert_eq!(chunks[1].samples, [-0.3]);
    assert_eq!(chunks[1].sample_rate, 44_100);
    assert!(output.is_playing());

    output.finish_all();
    assert!(!output.is_playing());
}

#[test]
fn fake_output_stop_clears_pending_chunks_and_counts_stops() {
    let output = FakeOut::new();
    output
        .play(&[0.1, 0.2], 24_000)
        .expect("chunk should be accepted");

    output.stop();

    assert!(!output.is_playing());
    assert_eq!(output.pending_chunks(), 0);
    assert_eq!(output.stop_count(), 1);
    assert_eq!(output.played_chunks().len(), 1);
}

#[test]
fn fake_output_can_finish_chunks_after_a_simulated_duration() {
    let output = FakeOut::with_chunk_duration(Duration::from_millis(10));
    output
        .play(&[0.1], 24_000)
        .expect("chunk should be accepted");
    assert!(output.is_playing());

    std::thread::sleep(Duration::from_millis(30));

    assert!(!output.is_playing());
}
