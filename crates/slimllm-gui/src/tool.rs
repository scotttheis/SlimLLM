/// The selected top-level tool. Audio is absent from builds without its Cargo feature.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    #[default]
    Chat,
    Images,
    #[cfg(feature = "audio")]
    Audio,
}

impl Tool {
    pub fn preference_name(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::Images => "images",
            #[cfg(feature = "audio")]
            Self::Audio => "audio",
        }
    }

    pub fn from_preference(name: &str) -> Self {
        match name {
            "images" => Self::Images,
            #[cfg(feature = "audio")]
            "audio" => Self::Audio,
            _ => Self::Chat,
        }
    }
}
