//! Opens a model or project web page in the default browser (only those pages).

/// Only Hugging Face and GitHub pages (and the designer's support page) are opened;
/// anything else is refused.
pub(crate) fn open_page(url: &str) -> Result<(), String> {
    if !allowed(url) {
        return Err("Only Hugging Face and GitHub pages are opened.".into());
    }
    slimllm_core::app_info::open_in_browser(url)
        .map_err(|error| format!("Could not open the browser: {error}"))
}

fn allowed(url: &str) -> bool {
    url.starts_with("https://huggingface.co/")
        || url.starts_with("https://github.com/")
        || url == slimllm_core::app_info::SUPPORT_URL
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
