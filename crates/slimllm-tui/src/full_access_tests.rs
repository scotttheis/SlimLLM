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

#[test]
fn a_chosen_file_replaces_agents_md_in_every_folder() {
    let dir = tempfile::tempdir().unwrap();
    let sub = dir.path().join("sub");
    std::fs::create_dir(&sub).unwrap();
    std::fs::write(dir.path().join("AGENTS.md"), "Folder rule.").unwrap();
    std::fs::write(sub.join("AGENTS.md"), "Sub rule.").unwrap();
    let chosen = dir.path().join("mine.md");
    std::fs::write(&chosen, "My rule.").unwrap();

    let full = FullAccess::open_with(dir.path(), Instructions::File(chosen.clone())).unwrap();
    let moved = full.change_dir("sub").unwrap();
    for access in [&full, &moved] {
        assert!(access.system_prompt.contains("My rule."));
        assert!(!access.system_prompt.contains("Folder rule."));
        assert!(!access.system_prompt.contains("Sub rule."));
    }

    std::fs::remove_file(&chosen).unwrap();
    let gone = full.change_dir("sub").unwrap();
    assert!(
        gone.notice.contains("not there any more"),
        "{}",
        gone.notice
    );
    assert!(!gone.system_prompt.contains("My rule."));
}

#[test]
fn no_agents_file_means_none_in_any_folder() {
    let dir = tempfile::tempdir().unwrap();
    let sub = dir.path().join("sub");
    std::fs::create_dir(&sub).unwrap();
    std::fs::write(dir.path().join("AGENTS.md"), "Folder rule.").unwrap();
    std::fs::write(sub.join("AGENTS.md"), "Sub rule.").unwrap();

    let full = FullAccess::open_with(dir.path(), Instructions::None).unwrap();
    let moved = full.change_dir("sub").unwrap();
    for access in [&full, &moved] {
        assert!(
            !access.system_prompt.contains("rule."),
            "{}",
            access.system_prompt
        );
        assert!(access.notice.contains(".MD is off"), "{}", access.notice);
    }
}
