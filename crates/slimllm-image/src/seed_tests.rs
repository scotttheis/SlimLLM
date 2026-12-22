use crate::seed::*;

#[test]
fn seed_in_range() {
    for _ in 0..1000 {
        let v = new_seed(&[]);
        assert!((1..=2_147_483_647).contains(&v));
    }
}

#[test]
fn seed_never_in_used() {
    let mut vals = vec![5u32, 6, 7, 99].into_iter();
    // value -> seed is 1 + v % MAX, so 4, 5, 6 are used; 98 -> 99 is used; then 10 -> 11.
    let seed = new_seed_with(|| vals.next().unwrap_or(10), &[5, 6, 7, 99]);
    assert!(![5, 6, 7, 99].contains(&seed));
}

#[test]
fn seed_zero_never_returned() {
    assert_eq!(new_seed_with(|| 0, &[]), 1);
    assert_eq!(
        new_seed_with(|| u32::MAX, &[]),
        1 + u32::MAX % 2_147_483_647
    );
    assert_ne!(new_seed_with(|| 2_147_483_647, &[]), 0);
}

#[test]
fn seed_skips_used_values() {
    let mut vals = vec![0u32, 1, 2].into_iter();
    assert_eq!(new_seed_with(|| vals.next().unwrap_or(0), &[1, 2]), 3);
}
