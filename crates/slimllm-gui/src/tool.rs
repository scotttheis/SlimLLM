use crate::state::GuiState;

/// The selected top-level tool. Audio is absent from builds without its Cargo feature.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    #[default]
    Chat,
    Images,
    /// The same conversation as Chat beside the character; full access works only here.
    Assistant,
    #[cfg(feature = "audio")]
    Audio,
}

impl Tool {
    pub fn preference_name(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::Images => "images",
            Self::Assistant => "assistant",
            #[cfg(feature = "audio")]
            Self::Audio => "audio",
        }
    }

    pub fn from_preference(name: &str) -> Self {
        match name {
            "images" => Self::Images,
            "assistant" => Self::Assistant,
            #[cfg(feature = "audio")]
            "audio" => Self::Audio,
            _ => Self::Chat,
        }
    }
}

impl GuiState {
    pub fn select_tool(&mut self, tool: Tool) {
        #[cfg(feature = "audio")]
        if tool == Tool::Audio && !self.audio.enabled {
            return;
        }
        self.tool = tool;
    }
}
