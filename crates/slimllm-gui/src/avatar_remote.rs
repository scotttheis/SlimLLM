//! What MCP is told about the character, and the simple controls it has (`avatar_get`,
//! `avatar_set`).

use slimllm_core::window::{AvatarChange, AvatarNow, LIGHTINGS};

use crate::avatar_lighting::Lighting;

use super::*;

impl AvatarView {
    /// The controls over MCP.
    pub fn change(&mut self, change: &AvatarChange) {
        if change.reset_view {
            self.camera = Camera::default();
        }
        self.camera.set(change.turn, change.tilt, change.zoom);
        self.camera.place([change.move_x, change.move_y]);
        self.gestures.ask(change.gesture);
        self.settled = self.camera;
        self.paused = change.paused.unwrap_or(self.paused);
        self.ignore_mouse = change
            .follow_mouse
            .map_or(self.ignore_mouse, |follow| !follow);
        if let Some(lighting) = change.lighting.and_then(|at| Lighting::ALL.get(at)) {
            self.lighting = *lighting;
        }
        self.hands_off = change.model_moves.map_or(self.hands_off, |may| !may);
    }

    /// What MCP is told. `name` is the chosen avatar.
    pub fn report(&self, name: Option<&str>, found: bool) -> AvatarNow {
        let mut now = AvatarNow {
            name: name.unwrap_or_default().to_owned(),
            state: "waiting".into(),
            turn: self.settled.turn.round(),
            tilt: self.settled.tilt.round(),
            move_x: hundredths(self.settled.shift[0]),
            move_y: hundredths(self.settled.shift[1]),
            paused: self.paused,
            follow_mouse: !self.ignore_mouse,
            lighting: LIGHTINGS[self.lighting.number() as usize].into(),
            talking: !self.paused && !self.lips.is_empty(),
            zoom: hundredths(self.settled.zoom),
            gesture: self.gestures.playing(),
            model_moves: !self.hands_off,
            ..AvatarNow::default()
        };
        if name.is_none() {
            now.state = "none".into();
        } else if !found {
            now.state = "missing".into();
        } else if let Some(error) = self.error() {
            now.state = "error".into();
            now.error = Some(error);
        } else if self.is_loading() {
            now.state = "loading".into();
        } else if let Now::Shown(_, shown) = &self.now {
            now.state = "ready".into();
            let info = &shown.model.info;
            now.title.clone_from(&info.title);
            now.authors.clone_from(&info.authors);
            now.license.clone_from(&info.licence);
            now.outfit = self.wearing().to_owned();
            now.outfits = self.outfit_names();
        }
        now
    }
}

impl AvatarView {
    /// Who made the character shown and under which licence, as its file says it.
    pub(crate) fn credit(&self) -> Vec<String> {
        let Now::Shown(_, shown) = &self.now else {
            return Vec::new();
        };
        let info = &shown.model.info;
        credit_lines(&info.title, &info.authors, &info.licence)
    }
}

/// The words come from a downloaded file: each line stays one line.
fn credit_lines(title: &str, authors: &[String], licence: &str) -> Vec<String> {
    let one_line = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut made = one_line(title);
    let by = one_line(&authors.join(", "));
    if !by.is_empty() {
        let join = if made.is_empty() { "By " } else { " by " };
        made = format!("{made}{join}{by}");
    }
    let licence = one_line(licence);
    let licence = (!licence.is_empty()).then(|| format!("License: {licence}"));
    [(!made.is_empty()).then_some(made), licence]
        .into_iter()
        .flatten()
        .collect()
}

/// Writes the picture; the file appears whole or not at all.
pub(super) fn save_picture(file: &Path, pixels: &[u8]) -> Result<(), String> {
    let pixels = pixels.as_chunks::<4>().0;
    let solid: Vec<u8> = pixels
        .iter()
        .flat_map(|[r, g, b, _]| [*r, *g, *b])
        .collect();
    let [width, height] = PICTURE.map(|side| side as u32);
    let temporary = file.with_extension("tmp");
    image::save_buffer_with_format(
        &temporary,
        &solid,
        width,
        height,
        image::ColorType::Rgb8,
        image::ImageFormat::Png,
    )
    .map_err(|error| error.to_string())?;
    std::fs::rename(&temporary, file).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_credit_says_what_the_file_says_and_nothing_more() {
        let two = ["Ada".to_owned(), "Bo\nLi".to_owned()];
        assert_eq!(
            credit_lines("Kyle", &two, "https://example.org/l"),
            ["Kyle by Ada, Bo Li", "License: https://example.org/l"]
        );
        assert_eq!(credit_lines("", &two[..1], ""), ["By Ada"]);
        assert_eq!(credit_lines("Kyle", &[], " "), ["Kyle"]);
        assert!(credit_lines("", &[], "").is_empty());
    }
}
