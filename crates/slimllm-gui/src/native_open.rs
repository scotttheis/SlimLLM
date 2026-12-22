//! The Windows "Open" dialog, called from this program itself. A dialog started from a hidden
//! PowerShell child has no right to come to the front, so it could open out of sight and
//! leave the app waiting forever. Blocks until the dialog closes; call it off the window's
//! thread.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt as _;
use std::path::PathBuf;

use windows::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST,
    OPENFILENAMEW,
};
use windows::core::{PCWSTR, PWSTR};

/// Asks for one file. `filter` is pairs of "description", "pattern" (for example
/// `("Books", "*.txt;*.epub")`). `None` when the user cancels.
pub fn pick_file(title: &str, filter: &[(&str, &str)]) -> Option<PathBuf> {
    let title: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
    let mut filter_text: Vec<u16> = Vec::new();
    for (description, pattern) in filter {
        filter_text.extend(description.encode_utf16());
        filter_text.push(0);
        filter_text.extend(pattern.encode_utf16());
        filter_text.push(0);
    }
    filter_text.push(0);
    let mut buffer = vec![0u16; 32_768];
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        lpstrFilter: PCWSTR(filter_text.as_ptr()),
        lpstrFile: PWSTR(buffer.as_mut_ptr()),
        nMaxFile: buffer.len() as u32,
        lpstrTitle: PCWSTR(title.as_ptr()),
        Flags: OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    // SAFETY: `dialog` points at buffers that outlive the call; the call fills `buffer`.
    let picked = unsafe { GetOpenFileNameW(&mut dialog) }.as_bool();
    if !picked {
        return None;
    }
    let length = buffer.iter().position(|unit| *unit == 0)?;
    Some(PathBuf::from(OsString::from_wide(&buffer[..length])))
}
