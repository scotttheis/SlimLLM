//! Audio's top-bar menus, in order. Book, Generate and Export controls live in the left bar
//! (`audio_left`) and Narrators in the right bar, below Get Models (`audio_side`), so they are not menus here.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AudioRibbonTab {
    Tools,
    View,
    Help,
}

impl AudioRibbonTab {
    pub const ALL: [Self; 3] = [Self::Tools, Self::View, Self::Help];

    pub fn label(self) -> &'static str {
        match self {
            Self::Tools => "Tools",
            Self::View => "View",
            Self::Help => "Help",
        }
    }
}

#[cfg(test)]
#[path = "audio_ribbon_tests.rs"]
mod tests;
