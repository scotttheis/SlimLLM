use super::*;

fn mem(free: u32, ram: u32) -> Memory {
    Memory {
        vram_total_mib: 24576,
        vram_free_mib: free,
        ram_free_mib: ram,
    }
}

#[test]
fn resident() {
    let (level, detail, _) = memory_line(Some(&mem(23500, 32000)), 0, false);
    assert_eq!(level, Level::Ok);
    assert!(
        detail.contains("whole model on the graphics card"),
        "{detail}"
    );
    assert!(detail.contains("graphics card 24.0 GB"), "{detail}");
    assert!(detail.contains("22.9 GB free"), "{detail}");
    assert!(detail.contains("31.2 GB memory free"), "{detail}");
}

#[test]
fn staged() {
    let (level, detail, _) = memory_line(Some(&mem(20480, 32000)), 0, false);
    assert_eq!(level, Level::Ok);
    assert!(
        detail.contains("18.5 GB graphics budget, parts kept in memory"),
        "{detail}"
    );
}

#[test]
fn staged_from_disk() {
    let (level, detail, _) = memory_line(Some(&mem(20480, 16384)), 0, false);
    assert_eq!(level, Level::Ok);
    assert!(detail.contains("text part read from disk"), "{detail}");
}

#[test]
fn chat_is_added() {
    let with_chat = memory_line(Some(&mem(12000, 32000)), 8000, false);
    let plain = memory_line(Some(&mem(20000, 32000)), 0, false);
    assert_eq!(with_chat, plain);
    assert!(with_chat.1.contains("19.5 GB free once Chat steps aside"));
}

#[test]
fn refusal() {
    let (level, detail, fix) = memory_line(Some(&mem(4096, 32000)), 0, false);
    assert_eq!(level, Level::Warn);
    assert_eq!(
        detail,
        slimllm_image::ImageError::TooLittleVram { free_mib: 4096 }.to_string()
    );
    assert_eq!(fix, "close other programs that use the graphics card");
}

#[test]
fn no_reading() {
    let (level, detail, fix) = memory_line(None, 0, false);
    assert_eq!(level, Level::Warn);
    assert_eq!(detail, "no NVIDIA driver");
    assert_eq!(fix, "install the NVIDIA driver");
}

#[test]
fn lease_wins() {
    let (level, detail, _) = memory_line(None, 0, true);
    assert_eq!(level, Level::Ok);
    assert!(detail.starts_with("in use by Images now"));
}

#[test]
fn presence() {
    assert_eq!(presence_line(true, true, None).0, Level::Ok);
    let (level, detail, fix) = presence_line(false, true, Some("cublas"));
    assert_eq!(level, Level::Warn);
    assert!(detail.contains("image model") && detail.contains("cublas"));
    assert!(fix.contains("model list"));
}
