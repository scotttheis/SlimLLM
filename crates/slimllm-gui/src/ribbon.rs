//! The ribbon (task 8.12): tabs in the top bar, each opening a strip of grouped buttons
//! under it. Which tab is open lives only for this session. The buttons reuse the same
//! state calls and `Action`s as the buttons they replace, so behaviour does not fork.

use std::path::PathBuf;

#[cfg(feature = "audio")]
use crate::state::Tool;
use crate::state::{Action, GuiState};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RibbonTab {
    Mcp,
    View,
    Help,
}

impl RibbonTab {
    pub fn label(self) -> &'static str {
        match self {
            Self::Mcp => "MCP",
            Self::View => "View",
            Self::Help => "Help",
        }
    }
}

/// The Help tab's windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HelpPage {
    Keys,
    About,
}

/// Every key the window reacts to: (key, where, what). One table, shown by Help > Keyboard.
pub const KEYS: &[(&str, &str, &str)] = &[
    ("Enter / Ctrl+Enter", "input box", "send"),
    ("Shift+Enter", "input box", "new line"),
    ("Esc", "while answering", "stop the answer"),
    ("Esc", "in a dialog", "Deny / Refuse / Cancel"),
    ("Esc", "ribbon open, nothing else", "close the ribbon"),
    (
        "Tab, Shift+Tab",
        "anywhere",
        "move between buttons and fields",
    ),
    ("Enter, Space", "on a button", "press it"),
];

#[derive(Debug, Default)]
pub struct Ribbon {
    /// The open tab; `None` shows only the tab row.
    pub open: Option<RibbonTab>,
    /// Help window shown, if any.
    pub help: Option<HelpPage>,
    /// Expand (`true`) or collapse (`false`) every tool block on the next frame.
    pub tools_open: Option<bool>,
    /// Shown by Help > About and Chat > details (set when the window starts).
    pub data_dir: Option<PathBuf>,
    pub chats_dir: Option<PathBuf>,
}

impl GuiState {
    /// The tabs to show: MCP only with `[[mcp]]` servers configured.
    pub fn ribbon_tabs(&self) -> Vec<RibbonTab> {
        let mut tabs = Vec::new();
        if self.tools.configured {
            tabs.push(RibbonTab::Mcp);
        }
        tabs.extend([RibbonTab::View, RibbonTab::Help]);
        tabs
    }

    /// A tab click: opens it, closes it if it was open, or switches to it.
    pub fn click_tab(&mut self, tab: RibbonTab) {
        self.ribbon.open = (self.ribbon.open != Some(tab)).then_some(tab);
    }

    /// Esc with no dialog or answer active closes the ribbon. Returns whether it did.
    pub fn ribbon_escape(&mut self) -> bool {
        #[cfg(feature = "audio")]
        let ribbon_open = match self.tool {
            Tool::Chat => self.ribbon.open.is_some(),
            Tool::Images => false,
            // Audio's menus are dropdowns; egui closes them itself.
            Tool::Audio => false,
        };
        #[cfg(not(feature = "audio"))]
        let ribbon_open = self.ribbon.open.is_some();
        let busy = self.streaming.is_some()
            || self.tools.approval.is_some()
            || self.server_requests.active.is_some()
            || self.pick.is_some()
            || self.editing.is_some()
            || self.ribbon.help.is_some()
            || {
                #[cfg(feature = "audio")]
                {
                    self.audio.confirm_modal.is_some()
                }
                #[cfg(not(feature = "audio"))]
                {
                    false
                }
            };
        if busy || !ribbon_open {
            return false;
        }
        self.ribbon.open = None;
        true
    }

    /// MCP > Servers and tools: the same as the old MCP button.
    pub fn open_mcp_window(&mut self) -> Action {
        self.tools.window = true;
        Action::FetchMcp
    }

    /// Help > About: (label, value) rows.
    pub fn about_rows(&self) -> Vec<(&'static str, String)> {
        let folder = |dir: &Option<PathBuf>| {
            dir.as_ref()
                .map_or_else(|| "unknown".into(), |d| d.display().to_string())
        };
        vec![
            ("Version", env!("CARGO_PKG_VERSION").to_owned()),
            ("Server", self.settings.base_url.clone()),
            ("Data folder", folder(&self.ribbon.data_dir)),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::RibbonTab;
    use crate::view::tests::state;

    #[test]
    fn tabs_open_close_and_switch() {
        let mut state = state();
        assert_eq!(
            state.ribbon_tabs(),
            [RibbonTab::View, RibbonTab::Help],
            "no MCP tab without servers"
        );
        state.tools.configured = true;
        assert!(state.ribbon_tabs().contains(&RibbonTab::Mcp));
        state.click_tab(RibbonTab::Mcp);
        assert_eq!(state.ribbon.open, Some(RibbonTab::Mcp));
        state.click_tab(RibbonTab::View);
        assert_eq!(
            state.ribbon.open,
            Some(RibbonTab::View),
            "one tab at a time"
        );
        state.click_tab(RibbonTab::View);
        assert_eq!(state.ribbon.open, None);
    }

    #[test]
    fn escape_closes_only_when_nothing_else_is_active() {
        let mut state = state();
        assert!(!state.ribbon_escape());
        state.click_tab(RibbonTab::Help);
        state.streaming = Some(1);
        assert!(!state.ribbon_escape(), "Esc stops the answer first");
        state.streaming = None;
        state.editing = Some((0, String::new()));
        assert!(!state.ribbon_escape());
        state.editing = None;
        assert!(state.ribbon_escape());
        assert_eq!(state.ribbon.open, None);
    }

    #[test]
    fn about_names_the_folders() {
        let state = state();
        let about = state.about_rows();
        assert_eq!(about[0].1, env!("CARGO_PKG_VERSION"));
        assert_eq!(about[2].1, "unknown");
    }
}
