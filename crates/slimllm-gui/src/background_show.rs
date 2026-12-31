//! Which picture is behind the character at this moment: the slideshow, the fade from one to
//! the next, moving pictures and the slow drift. Files are read on their own threads.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};
use std::time::{Duration, Instant};

use image::{AnimationDecoder, DynamicImage, ImageDecoder, ImageReader};
use slimllm_core::background::{self, Background};

/// No side is kept larger than this.
const MOST: u32 = 1920;
const FADE: Duration = Duration::from_millis(1500);
/// One picture of thirty a second.
const TICK: Duration = Duration::from_millis(33);
/// How often folders and the time of day are looked at again.
const LOOK: Duration = Duration::from_secs(20);

pub(crate) struct Picture {
    /// Tells one from another on the graphics card.
    pub serial: u64,
    pub size: [u32; 2],
    /// Top row first.
    pub rgba: Vec<u8>,
}

/// One picture as it is shown now.
#[derive(Clone)]
pub(crate) struct Layer {
    pub picture: Arc<Picture>,
    /// 1 just covers; more is closer.
    pub zoom: f32,
    /// How far from the middle, in parts of the picture.
    pub shift: [f32; 2],
}

/// What is behind the character for one picture of the window.
#[derive(Clone)]
pub(crate) struct Behind {
    pub now: Layer,
    /// The one `now` is fading in over, and how far `now` has come.
    pub before: Option<(Layer, f32)>,
}

impl PartialEq for Layer {
    fn eq(&self, other: &Self) -> bool {
        self.picture.serial == other.picture.serial
            && self.zoom == other.zoom
            && self.shift == other.shift
    }
}

impl PartialEq for Behind {
    fn eq(&self, other: &Self) -> bool {
        self.now == other.now && self.before == other.before
    }
}

#[path = "background_video.rs"]
mod video;

type Read = Result<(Arc<Picture>, Duration), String>;

/// One file being shown.
struct Slide {
    file: PathBuf,
    reader: Receiver<Read>,
    picture: Option<Arc<Picture>>,
    /// When the next picture of a moving one is due.
    due: Instant,
    moving: bool,
    /// When it was first seen.
    seen: Option<Instant>,
}

impl Slide {
    fn new(file: PathBuf, ffmpeg: String, now: Instant) -> Self {
        let (send, reader) = sync_channel(2);
        let path = file.clone();
        std::thread::spawn(move || {
            let shown = if background::is_video(&path) {
                video::play(&ffmpeg, &path, &send)
            } else {
                read(&path, &send)
            };
            if let Err(error) = shown {
                let _ = send.send(Err(error));
            }
        });
        Self {
            file,
            reader,
            picture: None,
            due: now,
            moving: false,
            seen: None,
        }
    }

    /// Takes the picture that is due, if it has been read.
    fn step(&mut self, now: Instant) -> Result<(), String> {
        if self.picture.is_some() && now < self.due {
            return Ok(());
        }
        match self.reader.try_recv() {
            Ok(Ok((picture, lasts))) => {
                self.moving |= self.picture.is_some();
                self.picture = Some(picture);
                self.seen.get_or_insert(now);
                // From when it was due, so that a moving picture keeps its speed; from
                // now after a stop.
                self.due = if now > self.due + lasts * 3 {
                    now + lasts
                } else {
                    self.due + lasts
                };
                Ok(())
            }
            Ok(Err(error)) => Err(error),
            Err(TryRecvError::Empty | TryRecvError::Disconnected) => Ok(()),
        }
    }

    fn layer(&self, now: Instant, drift: bool) -> Option<Layer> {
        let picture = Arc::clone(self.picture.as_ref()?);
        let (mut zoom, mut shift) = (1.0, [0.0, 0.0]);
        if drift && !self.moving {
            let t = now.duration_since(self.seen?).as_secs_f32();
            let turn = |seconds: f32| (t * std::f32::consts::TAU / seconds).sin();
            zoom = 1.15 + 0.05 * turn(47.0);
            // Never past the edge of the picture.
            let room = (1.0 - 1.0 / zoom) * 0.5;
            shift = [room * turn(61.0), room * turn(83.0)];
        }
        Some(Layer {
            picture,
            zoom,
            shift,
        })
    }
}

#[derive(Default)]
pub(crate) struct Backgrounds {
    pub set: Background,
    /// `[audio] ffmpeg`, for videos; empty means the one on PATH.
    pub ffmpeg: String,
    dir: Option<PathBuf>,
    files: Vec<PathBuf>,
    now: Option<Slide>,
    before: Option<Slide>,
    /// When the slideshow goes on, and when it next looks at the folders.
    next: Option<Instant>,
    look: Option<Instant>,
    /// Why nothing, or not everything, can be shown.
    pub error: Option<String>,
}

impl std::fmt::Debug for Backgrounds {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Backgrounds")
            .field("set", &self.set)
            .finish_non_exhaustive()
    }
}

impl Backgrounds {
    pub fn open_in(&mut self, data_dir: &Path) {
        self.dir = Some(data_dir.to_path_buf());
        self.reload();
    }

    /// Reads the saved choice again, as after a change over MCP.
    pub fn reload(&mut self) {
        let Some(dir) = &self.dir else { return };
        match Background::load(dir) {
            Ok(set) => self.changed_to(set),
            Err(error) => self.error = Some(error),
        }
    }

    fn changed_to(&mut self, set: Background) {
        self.set = set;
        self.error = None;
        self.look = None;
        self.next = None;
    }

    /// Takes a choice made in the window, and saves it.
    pub fn choose(&mut self, set: Background) {
        let saved = self.dir.as_ref().map_or(Ok(()), |dir| set.save(dir));
        self.changed_to(set);
        if let Err(error) = saved {
            self.error = Some(format!("Could not save the background: {error}"));
        }
    }

    fn show(&mut self, file: PathBuf, now: Instant) {
        let next = Slide::new(file, self.ffmpeg.clone(), now);
        // One that was never seen is not faded away from.
        if let Some(old) = self.now.replace(next).filter(|old| old.picture.is_some()) {
            self.before = Some(old);
        }
    }

    fn follow(&mut self, now: Instant) {
        let due = self.next.is_some_and(|next| now >= next);
        if self.look.is_some_and(|look| now < look) && !due {
            return;
        }
        self.look = Some(now + LOOK);
        self.files = self.set.files(background::part_now());
        let at = self
            .now
            .as_ref()
            .and_then(|slide| self.files.iter().position(|file| *file == slide.file));
        let every = Duration::from_secs(u64::from(self.set.every.max(1)));
        match at {
            _ if self.files.is_empty() => {
                if self.set.show != background::Kind::None && self.error.is_none() {
                    self.error = Some("No pictures or videos there.".into());
                }
                (self.now, self.before) = (None, None);
                self.next = None;
            }
            Some(at) if due && self.files.len() > 1 => {
                self.show(self.files[(at + 1) % self.files.len()].clone(), now);
                self.next = Some(now + every);
            }
            Some(_) => {
                self.next = self.next.filter(|next| *next > now).or(Some(now + every));
            }
            None => {
                self.show(self.files[0].clone(), now);
                self.next = Some(now + every);
            }
        }
    }

    /// The first picture is on its way; one that cannot be read is an `error` instead.
    #[must_use]
    pub fn reading(&self) -> bool {
        let coming = self.now.as_ref().is_some_and(|new| new.picture.is_none());
        coming && self.before.is_none() && self.error.is_none()
    }

    /// Moves on, and says what to show and when to draw again.
    pub fn step(&mut self, now: Instant) -> (Option<Behind>, Option<Duration>) {
        self.follow(now);
        let Some(slide) = &mut self.now else {
            let wait = (self.set.show != background::Kind::None).then_some(LOOK);
            return (None, wait);
        };
        if let Err(error) = slide.step(now) {
            self.error = Some(error);
        }
        if let Some(before) = &mut self.before {
            // A read that fails here was reported while it was in front.
            let _ = before.step(now);
        }
        let drift = self.set.drift;
        let faded = slide
            .seen
            .map(|seen| now.duration_since(seen).as_secs_f32() / FADE.as_secs_f32());
        if faded.is_some_and(|faded| faded >= 1.0) {
            self.before = None;
        }
        let old = self.before.as_ref().and_then(|s| s.layer(now, drift));
        let behind = match slide.layer(now, drift) {
            Some(layer) => Some(Behind {
                now: layer,
                before: old.map(|old| (old, faded.unwrap_or(0.0).min(1.0))),
            }),
            // Still being read: the old one stays.
            None => old.map(|now| Behind { now, before: None }),
        };
        let reading = slide.picture.is_none() && self.error.is_none();
        let gliding = self.before.is_some() || (drift && !slide.moving);
        let wait = if reading || gliding {
            TICK
        } else if slide.moving {
            let soon = Duration::from_millis(5);
            slide.due.saturating_duration_since(now).max(soon)
        } else {
            let next = self.next.map_or(LOOK, |n| n.saturating_duration_since(now));
            next.min(LOOK).max(TICK)
        };
        (behind, Some(wait))
    }
}

fn shrunk(image: DynamicImage) -> Arc<Picture> {
    static SERIAL: AtomicU64 = AtomicU64::new(1);
    let image = if image.width().max(image.height()) > MOST {
        image.thumbnail(MOST, MOST)
    } else {
        image
    };
    let image = image.into_rgba8();
    Arc::new(Picture {
        serial: SERIAL.fetch_add(1, Ordering::Relaxed),
        size: [image.width(), image.height()],
        rgba: image.into_raw(),
    })
}

/// Sends a still picture once. A moving one is sent picture by picture, over and over, until
/// nobody listens.
fn read(file: &Path, send: &SyncSender<Read>) -> Result<(), String> {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let failed = |error: image::ImageError| format!("Cannot show {name}: {error}");
    let open = || {
        std::fs::File::open(file)
            .map(std::io::BufReader::new)
            .map_err(|error| format!("Cannot show {name}: {error}"))
    };
    let ending = file
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default();
    let gif = ending.eq_ignore_ascii_case("gif");
    let webp = ending.eq_ignore_ascii_case("webp");
    loop {
        let frames = if gif {
            image::codecs::gif::GifDecoder::new(open()?)
                .map_err(failed)?
                .into_frames()
        } else if webp {
            let decoder = image::codecs::webp::WebPDecoder::new(open()?).map_err(failed)?;
            if !decoder.has_animation() {
                break;
            }
            decoder.into_frames()
        } else {
            break;
        };
        let mut count = 0;
        for frame in frames {
            let frame = frame.map_err(failed)?;
            let (top, under) = frame.delay().numer_denom_ms();
            // Files that give no time mean a tenth of a second.
            let ms = top.checked_div(under).filter(|ms| *ms > 10).unwrap_or(100);
            let picture = shrunk(DynamicImage::ImageRgba8(frame.into_buffer()));
            let lasts = Duration::from_millis(u64::from(ms));
            if send.send(Ok((picture, lasts))).is_err() {
                return Ok(());
            }
            count += 1;
        }
        if count < 2 {
            return Ok(());
        }
    }
    let reader = ImageReader::new(open()?)
        .with_guessed_format()
        .map_err(|error| format!("Cannot show {name}: {error}"))?;
    let mut decoder = reader.into_decoder().map_err(failed)?;
    // Phones write how the picture is to be turned.
    let turn = decoder.orientation().map_err(failed)?;
    let mut image = DynamicImage::from_decoder(decoder).map_err(failed)?;
    image.apply_orientation(turn);
    let _ = send.send(Ok((shrunk(image), Duration::ZERO)));
    Ok(())
}

#[cfg(test)]
#[path = "background_show_tests.rs"]
mod tests;
