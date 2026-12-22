use super::*;

#[test]
fn smi_parses_first_line() {
    assert_eq!(parse_smi("24576, 23010\n"), Some((24576, 23010)));
    assert_eq!(parse_smi("  8192 ,  100  \r\n12, 3"), Some((8192, 100)));
}

#[test]
fn smi_rejects_garbage() {
    for bad in [
        "",
        "\n",
        "abc",
        "1",
        "1,",
        ",2",
        "a, b",
        "1, 2, 3",
        "-1, 2",
        "No devices",
    ] {
        assert_eq!(parse_smi(bad), None, "{bad:?}");
    }
}

#[test]
fn meminfo_parses_available() {
    let text = "MemTotal:       16000000 kB\nMemFree: 1 kB\nMemAvailable:   2097152 kB\n";
    assert_eq!(parse_meminfo(text), Some(2048));
    assert_eq!(parse_meminfo("MemAvailable:  1234 kB"), Some(1));
}

#[test]
fn meminfo_rejects_garbage() {
    for bad in [
        "",
        "MemTotal: 5 kB",
        "MemAvailable: lots kB",
        "MemAvailable: 12",
        "MemAvailable:",
    ] {
        assert_eq!(parse_meminfo(bad), None, "{bad:?}");
    }
}

#[test]
#[ignore = "needs an NVIDIA GPU"]
fn real_probe_reads_memory() {
    let memory = RealProbe.read().expect("nvidia-smi should work");
    assert!(memory.vram_free_mib <= memory.vram_total_mib);
    assert!(memory.ram_free_mib > 0);
}
