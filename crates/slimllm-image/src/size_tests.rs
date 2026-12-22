use crate::api::Size;
use crate::size::*;

fn s(width: u32, height: u32) -> Size {
    Size { width, height }
}

#[test]
fn size_round32_nearest_and_clamped() {
    assert_eq!(round32(1500), 1504);
    assert_eq!(round32(1519), 1504);
    assert_eq!(round32(1520), 1536);
    assert_eq!(round32(10), 256);
    assert_eq!(round32(5000), 2048);
    assert_eq!(round32(u32::MAX), 2048);
}

#[test]
fn size_explicit_words() {
    assert_eq!(new_size(None, "a 1500x900 photo"), s(1504, 896));
    assert_eq!(new_size(None, "a 1500 x 900 photo"), s(1504, 896));
    assert_eq!(new_size(None, "A 1500X900 photo"), s(1504, 896));
    assert_eq!(new_size(None, "a 3000x3000 photo"), s(1024, 1024));
}

#[test]
fn size_shape_words() {
    assert_eq!(new_size(None, "A wide photo of a bridge"), s(1344, 768));
    assert_eq!(new_size(None, "a panorama of hills"), s(1344, 768));
    assert_eq!(new_size(None, "landscape orientation please"), s(1344, 768));
    assert_eq!(new_size(None, "a cat, 16:9"), s(1344, 768));
    assert_eq!(new_size(None, "tall picture"), s(768, 1344));
    assert_eq!(new_size(None, "a vertical image"), s(768, 1344));
    assert_eq!(new_size(None, "portrait format"), s(768, 1344));
    assert_eq!(new_size(None, "a cat 9:16"), s(768, 1344));
}

#[test]
fn size_portrait_of_is_no_stated_format_but_suits_an_upright_picture() {
    assert_eq!(size_from_words("portrait of a king"), None);
    assert_eq!(new_size(None, "portrait of a king"), s(896, 1152));
    assert_eq!(new_size(None, "a bonfire"), s(1024, 1024));
}

#[test]
fn size_edit_takes_the_shape_its_words_describe() {
    let base = EditBase::Result(s(1024, 1024));
    assert_eq!(edit_size(None, "show the full body", base), s(768, 1344));
    assert_eq!(
        edit_size(None, "show the full body, same shape", base),
        s(1024, 1024)
    );
    assert_eq!(
        edit_size(None, "put them in a landscape with mountains", base),
        s(1344, 768)
    );
}

#[test]
fn size_given_is_rounded() {
    assert_eq!(new_size(Some(s(1500, 900)), "wide photo"), s(1504, 896));
}

#[test]
fn size_edit_rules() {
    let base = EditBase::Result(s(1024, 768));
    assert_eq!(edit_size(None, "make it red", base), s(1024, 768));
    assert_eq!(edit_size(None, "make it a wide photo", base), s(1344, 768));
    assert_eq!(
        edit_size(Some(s(512, 512)), "wide photo", base),
        s(512, 512)
    );
}

#[test]
fn size_edit_attached_one_megapixel() {
    let out = edit_size(None, "fix it", EditBase::Attached { w: 4000, h: 3000 });
    assert_eq!(out, s(1184, 896));
    assert_eq!(out.width % 32, 0);
    assert_eq!(out.height % 32, 0);
    let area = f64::from(out.width) * f64::from(out.height);
    assert!((area / 1_048_576.0 - 1.0).abs() < 0.02); // nearest-32 rounding allows ~1.2 %
}

#[test]
fn size_check_given() {
    assert_eq!(check_given(None, None).ok(), Some(None));
    assert_eq!(
        check_given(Some(512), Some(768)).ok(),
        Some(Some(s(512, 768)))
    );
    for (w, h) in [(Some(512), None), (None, Some(512))] {
        let err = check_given(w, h).unwrap_err();
        assert_eq!(err.to_string(), "Give both width and height, or neither.");
    }
}
