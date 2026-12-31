//! What the character does by itself, to switch off one by one.

use crate::{Error, Result};

pub const SWITCHES: [&str; 7] = [
    "blinking",
    "breathing",
    "swaying",
    "eyes",
    "lip-sync",
    "moods",
    "hair",
];

/// All on, unless switched off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Switches([bool; SWITCHES.len()]);

impl Default for Switches {
    fn default() -> Self {
        Self([true; SWITCHES.len()])
    }
}

impl Switches {
    pub fn set(&mut self, name: &str, on: bool) -> Result<()> {
        let at = SWITCHES.iter().position(|known| *known == name);
        let at = at.ok_or_else(|| {
            Error::new(format!(
                "no switch named '{name}'; there are: {}",
                SWITCHES.join(", ")
            ))
        })?;
        self.0[at] = on;
        Ok(())
    }

    pub fn all(self) -> impl Iterator<Item = (&'static str, bool)> {
        SWITCHES.into_iter().zip(self.0)
    }

    #[must_use]
    pub fn blinking(self) -> bool {
        self.0[0]
    }

    #[must_use]
    pub fn breathing(self) -> bool {
        self.0[1]
    }

    /// Weight shifting, looking around and talking hands.
    #[must_use]
    pub fn swaying(self) -> bool {
        self.0[2]
    }

    /// Eyes and head follow the mouse or the viewer.
    #[must_use]
    pub fn eyes(self) -> bool {
        self.0[3]
    }

    #[must_use]
    pub fn lip_sync(self) -> bool {
        self.0[4]
    }

    #[must_use]
    pub fn moods(self) -> bool {
        self.0[5]
    }

    /// Hair and cloth swing.
    #[must_use]
    pub fn hair(self) -> bool {
        self.0[6]
    }
}
