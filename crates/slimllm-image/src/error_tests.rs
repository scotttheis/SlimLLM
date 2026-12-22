use crate::ImageError as E;

#[test]
fn every_variant_text_matches_the_design() {
    let cases: Vec<(E, &str)> = vec![
        (
            E::NeedsModel,
            "The image model is not on this PC yet. Get it from the model list first.",
        ),
        (E::NeedsEngine, "The image engine is not installed yet."),
        (
            E::NeedsCuda("cudart".into()),
            "Images needs NVIDIA's CUDA libraries (cudart missing). Download them once in Setup.",
        ),
        (
            E::GpuBusy("Audio is using the card.".into()),
            "Audio is using the card.",
        ),
        (
            E::TooLittleVram { free_mib: 2048 },
            "The graphics card has only 2.0 GB free. Close other programs that use it, then press Retry.",
        ),
        (
            E::TooLittleRam { free_mib: 900 },
            "This PC has only 0.9 GB of memory free. Close other programs, then press Retry.",
        ),
        (
            E::TooBig {
                width: 2048,
                height: 1536,
            },
            "This picture (2048x1536) does not fit in the free graphics memory. Ask for a smaller one, or close other programs.",
        ),
        (
            E::BadPicture {
                name: "a.png".into(),
                reason: "bad header".into(),
            },
            "'a.png' could not be opened as a picture: bad header",
        ),
        (E::BadRequest("Write a prompt.".into()), "Write a prompt."),
        (
            E::Busy,
            "A picture is already being made. Wait for it or press Stop.",
        ),
        (E::Cancelled, "Stopped."),
        (E::Engine("boom".into()), "The image engine failed: boom"),
        (E::Store("disk full".into()), "disk full"),
    ];
    for (err, text) in cases {
        assert_eq!(err.to_string(), text);
    }
}

#[test]
fn io_error_passes_through() {
    let e: E = std::io::Error::other("oops").into();
    assert_eq!(e.to_string(), "oops");
}
