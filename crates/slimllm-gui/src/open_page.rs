//! Opens a model or project web page in the default browser (only those pages).

/// Only Hugging Face and GitHub pages (and the designer's support page) are opened;
/// anything else is refused.
pub(crate) fn open_page(url: &str) -> Result<(), String> {
    if !allowed(url) {
        return Err("Only Hugging Face and GitHub pages are opened.".into());
    }
    #[cfg(windows)]
    let mut command = {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut command = std::process::Command::new("rundll32");
        command
            .args(["url.dll,FileProtocolHandler", url])
            .creation_flags(CREATE_NO_WINDOW);
        command
    };
    #[cfg(not(windows))]
    let mut command = {
        let opener = if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        let mut command = std::process::Command::new(opener);
        command.arg(url);
        command
    };
    command
        .spawn()
        .map(drop)
        .map_err(|error| format!("Could not open the browser: {error}"))
}

fn allowed(url: &str) -> bool {
    url.starts_with("https://huggingface.co/")
        || url.starts_with("https://github.com/")
        || url == crate::view_about::SUPPORT_URL
}

#[cfg(test)]
mod tests {
    use super::open_page;

    #[test]
    fn other_addresses_are_refused() {
        for url in [
            "http://huggingface.co/x",
            "https://huggingface.co.evil.example/x",
            "https://example.com/",
            "file:///C:/Windows/notepad.exe",
        ] {
            assert!(open_page(url).is_err(), "{url}");
        }
    }
}
