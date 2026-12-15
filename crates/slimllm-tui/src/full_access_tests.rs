use super::*;

#[test]
fn agents_md_goes_into_the_system_prompt() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("AGENTS.md"), "\u{feff}Always say pear.").unwrap();
    let full = FullAccess::open(dir.path()).unwrap();
    assert!(full.system_prompt.ends_with("\n\nAlways say pear."));
    assert!(full.notice.contains("Read "), "{}", full.notice);
}

#[test]
fn a_folder_without_agents_md_still_works() {
    let dir = tempfile::tempdir().unwrap();
    let full = FullAccess::open(dir.path()).unwrap();
    assert!(full.notice.contains("No AGENTS.md"), "{}", full.notice);
}

#[test]
fn cd_moves_and_keeps_the_starting_instructions() {
    let dir = tempfile::tempdir().unwrap();
    let sub = dir.path().join("my project");
    std::fs::create_dir(&sub).unwrap();
    std::fs::write(dir.path().join("AGENTS.md"), "Rule one.").unwrap();
    std::fs::write(sub.join("AGENTS.md"), "Rule two.").unwrap();
    let start = FullAccess::open(dir.path()).unwrap();

    let moved = start.change_dir("\"my project\"").unwrap();
    assert_eq!(moved.dir(), sub);
    assert!(moved.system_prompt.contains("Rule one."));
    assert!(moved.system_prompt.contains("Rule two."));

    let back = moved.change_dir("..").unwrap();
    assert_eq!(back.dir(), dir.path());
    assert!(!back.system_prompt.contains("Rule two."));

    assert!(
        start
            .change_dir("missing")
            .unwrap_err()
            .contains("no folder")
    );
    assert!(start.change_dir("").unwrap_err().contains("You are in"));
}
