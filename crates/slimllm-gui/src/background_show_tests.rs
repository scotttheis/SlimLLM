use slimllm_core::background::Kind;

use super::*;

/// Steps until something is shown.
fn shown(back: &mut Backgrounds, mut now: Instant) -> (Behind, Instant) {
    for _ in 0..500 {
        if let (Some(behind), _) = back.step(now) {
            return (behind, now);
        }
        std::thread::sleep(Duration::from_millis(10));
        now += Duration::from_millis(1);
    }
    panic!("nothing shown: {:?}", back.error);
}

fn picture(file: &Path, width: u32) {
    image::RgbaImage::new(width, 4).save(file).unwrap();
}

#[test]
fn a_slideshow_fades_to_the_next_picture_and_drifts() {
    let dir = tempfile::tempdir().unwrap();
    picture(&dir.path().join("a.png"), 3000);
    picture(&dir.path().join("b.png"), 6);
    let mut back = Backgrounds::default();
    back.open_in(dir.path());
    let start = Instant::now();
    assert!(back.step(start).0.is_none(), "none is chosen");
    back.choose(Background {
        show: Kind::Slideshow,
        folders: vec![dir.path().to_path_buf()],
        every: 10,
        ..Background::default()
    });
    assert!(!back.reading());
    back.step(start);
    assert!(back.reading());
    let (first, at) = shown(&mut back, start);
    assert!(!back.reading());
    assert_eq!(
        first.now.picture.size[0], MOST,
        "large ones are made smaller"
    );
    assert!(first.before.is_none());
    assert_eq!(first.now.zoom, 1.0);
    let mut now = at + Duration::from_secs(11);
    let second = loop {
        let behind = back.step(now).0.expect("never nothing in between");
        if behind.now.picture.size[0] == 6 {
            break behind;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(second.before.is_some(), "it fades in");
    now += FADE;
    assert!(back.step(now).0.expect("shown").before.is_none());
    back.set.drift = true;
    let (behind, wait) = back.step(now + Duration::from_secs(1));
    assert!(behind.expect("shown").now.zoom > 1.0);
    assert_eq!(wait, Some(TICK));
}

#[test]
fn a_gif_moves() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("move.gif");
    let mut encoder = image::codecs::gif::GifEncoder::new(std::fs::File::create(&file).unwrap());
    let frame =
        |value| image::Frame::new(image::RgbaImage::from_pixel(2, 2, image::Rgba([value; 4])));
    encoder.encode_frames([frame(255), frame(128)]).unwrap();
    drop(encoder);
    let mut back = Backgrounds::default();
    back.open_in(dir.path());
    back.choose(Background {
        show: Kind::Picture,
        picture: Some(file),
        ..Background::default()
    });
    let (first, mut now) = shown(&mut back, Instant::now());
    for _ in 0..500 {
        now += Duration::from_millis(200);
        let behind = back.step(now).0.expect("shown");
        if behind.now.picture.serial != first.now.picture.serial {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("it stood still");
}

#[test]
fn a_file_that_is_no_picture_is_said() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("broken.png");
    std::fs::write(&file, "no").unwrap();
    let mut back = Backgrounds::default();
    back.open_in(dir.path());
    back.choose(Background {
        show: Kind::Picture,
        picture: Some(file),
        ..Background::default()
    });
    for _ in 0..500 {
        assert!(back.step(Instant::now()).0.is_none());
        if back.error.is_some() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("no error");
}
