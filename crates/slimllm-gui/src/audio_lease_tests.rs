use slimllm_core::engine::lease::{self, Lease};
use slimllm_core::paths::AppPaths;

use super::read;

#[test]
fn current_process_lease_is_kept_and_a_reused_pid_with_another_name_is_removed() {
    let temp = tempfile::tempdir().unwrap();
    let data = temp.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    let paths = AppPaths::from_roots(temp.path().join("config"), data, None);

    let current = Lease::for_this_process("fake");
    lease::write_lease(&paths, &current).unwrap();
    assert_eq!(read(&paths), Some(current.clone()));

    let mut old_process = current;
    old_process.pid_name = Some("another-gui-program".into());
    lease::write_lease(&paths, &old_process).unwrap();
    assert!(read(&paths).is_none());
    assert!(!lease::lease_file(&paths).exists());
}
