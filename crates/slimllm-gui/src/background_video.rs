//! A video behind the character: FFmpeg, run hidden, decodes it and sends one picture after
//! another. It decodes on the processor, so the graphics memory stays the model's, and it
//! waits while nobody takes its pictures (another tab, a minimized window).

use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::SyncSender;
use std::time::Duration;

use image::{DynamicImage, RgbaImage};

use super::{Picture, shrunk};

/// Thirty pictures a second.
const LASTS: Duration = Duration::from_micros(33_333);
/// No side of a video is decoded larger than this: enough behind a character, and quiet.
const FILTER: &str = "fps=30,scale=w='min(1280,iw)':h='min(1280,ih)':\
                      force_original_aspect_ratio=decrease";

/// Stops FFmpeg when its pictures are no longer wanted.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn command(program: &str, file: &Path) -> Command {
    let program = if program.is_empty() {
        "ffmpeg"
    } else {
        program
    };
    let mut command = Command::new(program);
    command
        .args(["-nostdin", "-v", "error", "-threads", "2"])
        .args(["-stream_loop", "-1", "-i"])
        .arg(file)
        .args(["-an", "-sn", "-vf", FILTER])
        .args([
            "-f",
            "image2pipe",
            "-c:v",
            "pam",
            "-pix_fmt",
            "rgba",
            "pipe:1",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// The next picture of a stream of PAM files; `None` at its end or at anything else.
fn next_picture(stream: &mut impl BufRead) -> Option<RgbaImage> {
    let (mut width, mut height) = (0_u32, 0_u32);
    let mut line = String::new();
    loop {
        line.clear();
        // A header line is short; anything longer is not one.
        if stream.by_ref().take(64).read_line(&mut line).ok()? == 0 {
            return None;
        }
        let mut words = line.split_whitespace();
        match (words.next(), words.next()) {
            (Some("ENDHDR"), _) => break,
            (Some("WIDTH"), Some(n)) => width = n.parse().ok()?,
            (Some("HEIGHT"), Some(n)) => height = n.parse().ok()?,
            _ => {}
        }
    }
    if width == 0 || height == 0 || width > 4096 || height > 4096 {
        return None;
    }
    let mut pixels = vec![0; width as usize * height as usize * 4];
    stream.read_exact(&mut pixels).ok()?;
    RgbaImage::from_raw(width, height, pixels)
}

/// Sends the video picture by picture, over and over, until nobody listens.
pub(super) fn play(
    program: &str,
    file: &Path,
    send: &SyncSender<Result<(std::sync::Arc<Picture>, Duration), String>>,
) -> Result<(), String> {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let child = command(program, file).spawn().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            "Videos need FFmpeg, which was not found. Install it, or set [audio] ffmpeg in \
             slimllm.toml."
                .to_owned()
        } else {
            format!("Cannot show {name}: {error}")
        }
    })?;
    let mut running = Running(child);
    let Some(out) = running.0.stdout.take() else {
        return Err(format!("Cannot show {name}: FFmpeg gave no output."));
    };
    let mut out = BufReader::with_capacity(1 << 20, out);
    let mut any = false;
    while let Some(image) = next_picture(&mut out) {
        any = true;
        let picture = shrunk(DynamicImage::ImageRgba8(image));
        if send.send(Ok((picture, LASTS))).is_err() {
            return Ok(());
        }
    }
    if any {
        Ok(())
    } else {
        Err(format!("Cannot show {name}: FFmpeg could not read it."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::sync_channel;

    #[test]
    fn pictures_are_read_one_after_another_until_the_stream_ends() {
        let mut bytes = Vec::new();
        for shade in [1_u8, 2] {
            bytes.extend_from_slice(
                b"P7\nWIDTH 2\nHEIGHT 1\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n",
            );
            bytes.extend_from_slice(&[shade; 8]);
        }
        let mut stream = bytes.as_slice();
        assert_eq!(next_picture(&mut stream).unwrap().as_raw(), &[1; 8]);
        assert_eq!(next_picture(&mut stream).unwrap().as_raw(), &[2; 8]);
        assert!(next_picture(&mut stream).is_none());
        assert!(next_picture(&mut b"not a picture".as_slice()).is_none());
    }

    #[test]
    fn a_real_video_plays_round_and_round() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("short.mp4");
        let made = Command::new("ffmpeg")
            .args(["-v", "error", "-f", "lavfi", "-i"])
            .arg("testsrc=size=64x48:rate=10:duration=0.2")
            .args(["-c:v", "mpeg4"])
            .arg(&file)
            .status();
        if !made.is_ok_and(|status| status.success()) {
            eprintln!("skipped: no FFmpeg on this computer");
            return;
        }
        let (send, pictures) = sync_channel(2);
        let playing = std::thread::spawn(move || play("", &file, &send));
        // 0.2 seconds are six pictures, so twenty of them are several rounds.
        for _ in 0..20 {
            let (picture, lasts) = pictures
                .recv_timeout(Duration::from_secs(20))
                .unwrap()
                .unwrap();
            assert_eq!((picture.size, lasts), ([64, 48], LASTS));
        }
        drop(pictures);
        playing.join().unwrap().unwrap();
    }
}
