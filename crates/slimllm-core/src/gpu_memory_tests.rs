use std::collections::HashMap;

use super::{GpuMemory, compute_apps, instance_pid, size_text};

const MIB: u64 = 1024 * 1024;

fn sample() -> GpuMemory {
    // 10 = the app, 20 = llama-server (its child), 21/22 = model processes the router
    // started, 30 = an unrelated program, 40 = a process that names itself as its parent.
    let bytes = HashMap::from([
        (10, 300 * MIB),
        (20, 100 * MIB),
        (21, 4000 * MIB),
        (22, 1000 * MIB),
        (30, 2000 * MIB),
        (40, 50 * MIB),
    ]);
    GpuMemory::from_parts(
        bytes,
        [
            (10, 1, "SlimLLM.exe".to_owned()),
            (20, 10, "llama-server.exe".to_owned()),
            (21, 20, "llama-server.exe".to_owned()),
            (22, 20, "llama-server.exe".to_owned()),
            (30, 1, "game.exe".to_owned()),
            (40, 40, "odd.exe".to_owned()),
        ],
    )
}

#[test]
fn a_tree_counts_the_engine_and_every_model_process_it_started() {
    let gpu = sample();
    assert_eq!(gpu.tree_mb(20), 5100);
    assert_eq!(gpu.process_mb(20), 100);
    assert_eq!(gpu.process_mb(10), 300);
    assert_eq!(gpu.tree_mb(99), 0, "a process that is gone holds nothing");
    assert_eq!(gpu.tree_mb(40), 50, "a self-parented process does not loop");
    assert_eq!(gpu.name(20), Some("llama-server"));
}

#[test]
fn counter_instance_names_give_their_process_id() {
    assert_eq!(
        instance_pid("pid_41400_luid_0x00000000_0x0001225c_phys_0"),
        Some(41400)
    );
    assert_eq!(instance_pid("_Total"), None);
    assert_eq!(instance_pid("pid_x_luid"), None);
}

#[test]
fn nvidia_smi_lines_are_read_and_unknowns_skipped() {
    let apps = compute_apps("1234, 5120\n99, [N/A]\nnot a line\n1234, 100\n");
    assert_eq!(apps.get(&1234), Some(&(5220 * MIB)));
    assert!(!apps.contains_key(&99));
}

#[test]
fn sizes_read_as_megabytes_or_gigabytes() {
    assert_eq!(size_text(512), "512 MB");
    assert_eq!(size_text(5325), "5.2 GB");
}
