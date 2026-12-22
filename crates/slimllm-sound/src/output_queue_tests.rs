use super::SampleQueue;

#[test]
fn full_queue_drops_oldest_samples_and_counts_them() {
    let queue = SampleQueue::new(1).expect("test queue should be created");
    let first: Vec<f32> = (0..20).map(|sample| sample as f32).collect();
    let second: Vec<f32> = (20..45).map(|sample| sample as f32).collect();

    queue.push(&first).expect("first samples should queue");
    queue
        .push(&second)
        .expect("overflow should drop oldest samples");

    assert_eq!(queue.dropped_samples(), 15);
    let queued: Vec<_> = (0..30).map(|_| queue.pop()).collect();
    assert_eq!(
        queued,
        (15..45).map(|sample| sample as f32).collect::<Vec<_>>()
    );
    assert!(!queue.is_playing());
}

#[test]
fn input_longer_than_capacity_keeps_its_newest_samples() {
    let queue = SampleQueue::new(1).expect("test queue should be created");
    let samples: Vec<f32> = (0..40).map(|sample| sample as f32).collect();

    queue.push(&samples).expect("long input should be bounded");

    assert_eq!(queue.dropped_samples(), 10);
    let queued: Vec<_> = (0..30).map(|_| queue.pop()).collect();
    assert_eq!(
        queued,
        (10..40).map(|sample| sample as f32).collect::<Vec<_>>()
    );
}

#[test]
fn a_paused_queue_gives_silence_and_keeps_its_place() {
    let queue = SampleQueue::new(1).expect("queue");
    queue.push(&[0.5, 0.25]).expect("push");
    queue.set_paused(true);
    assert_eq!(queue.pop(), 0.0);
    assert!(queue.is_playing());
    queue.set_paused(false);
    assert_eq!(queue.pop(), 0.5);
}
