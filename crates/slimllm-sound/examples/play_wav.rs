use std::env;
use std::io;
use std::path::Path;
use std::thread;
use std::time::Duration;

use slimllm_sound::{AudioOut, CpalOut, wav::read_wav};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = env::args_os().nth(1).ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "usage: play_wav <path-to-wav>")
    })?;
    let (samples, sample_rate) = read_wav(Path::new(&path))?;
    let output = CpalOut::new("")?;
    output.play(&samples, sample_rate)?;
    while output.is_playing() {
        thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}
