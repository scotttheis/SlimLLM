use super::*;
use std::path::Path;

#[test]
fn message_is_plain_words() {
    let err = check(Path::new("C:/Models"), 11_400_000_000, Some(8_100_000_000)).unwrap_err();
    assert_eq!(err.to_string(), "Needs 12.4 GB free on C:; 8.1 GB is free.");
}

#[test]
fn margin_of_one_gb_is_kept() {
    let dir = Path::new("C:/Models");
    assert!(check(dir, 5_000_000_000, Some(6_000_000_000)).is_ok());
    assert!(check(dir, 5_000_000_000, Some(5_999_999_999)).is_err());
}

#[test]
fn the_message_never_asks_for_less_than_is_free() {
    let err = check(Path::new("C:/Models"), 12_000_000_000, Some(12_500_000_000)).unwrap_err();
    assert_eq!(
        err.to_string(),
        "Needs 13.0 GB free on C:; 12.5 GB is free."
    );
}

#[test]
fn unknown_free_space_is_not_checked() {
    assert!(check(Path::new("x"), u64::MAX, None).is_ok());
}

#[cfg(windows)]
#[test]
fn free_bytes_works_for_a_missing_subfolder() {
    let tmp = tempfile::tempdir().unwrap();
    assert!(free_bytes(&tmp.path().join("not").join("here")).is_some());
    assert!(enough_space(tmp.path(), 1).is_ok());
}
