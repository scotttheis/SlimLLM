use super::*;

#[test]
fn every_way_of_lighting_has_its_own_number_and_word() {
    for (at, choice) in Lighting::ALL.into_iter().enumerate() {
        assert_eq!(choice.number(), i32::try_from(at).unwrap());
        let word = serde_json::to_value(choice).unwrap();
        assert_eq!(Lighting::from_word(word.as_str().unwrap()), Some(choice));
    }
}

#[test]
fn the_lamp_sees_the_whole_character() {
    let (min, max) = (Vec3::new(-0.7, 0.0, -0.3), Vec3::new(0.7, 1.7, 0.3));
    let view = lamp_view(LAMP, min, max);
    for corner in 0..8 {
        let pick = |bit: u32, low, high| if corner & bit == 0 { low } else { high };
        let at = Vec3::new(
            pick(1, min.x, max.x),
            pick(2, min.y, max.y),
            pick(4, min.z, max.z),
        );
        let seen = view.project_point3(at);
        assert!(seen.abs().max_element() <= 1.0, "{at} at {seen}");
    }
}

#[test]
fn a_point_on_the_ring_picks_its_wedge() {
    let at = |angle, far| wedge_at(toward(Pos2::ZERO, angle, far).to_vec2(), 1.0);
    for wedge in 0..Lighting::ALL.len() {
        assert_eq!(at(middle_of(wedge), 90.0), Some(wedge));
    }
    assert_eq!(at(90.0, 90.0), Some(0), "the first is at the top");
    assert_eq!(at(60.0, 90.0), Some(1), "and they go round like a clock");
    assert_eq!(at(75.0, HUB), None, "the hub");
    assert_eq!(at(75.0, 200.0), None, "outside");
}

#[test]
fn the_key_stands_beside_the_message_box_when_there_is_room() {
    let stage = Rect::from_min_max(pos2(0.0, 0.0), pos2(800.0, 500.0));
    let column = Rect::from_min_max(pos2(0.0, 0.0), pos2(800.0, 600.0));
    let narrow = Rect::from_min_max(pos2(150.0, 500.0), pos2(650.0, 600.0));
    assert_eq!(key_place(stage, column, Some(narrow)), pos2(725.0, 550.0));
    let wide = Rect::from_min_max(pos2(10.0, 500.0), pos2(790.0, 600.0));
    let middle = key_place(stage, column, Some(wide));
    assert!(stage.contains(middle), "{middle}");
}

#[test]
fn the_whole_wheel_is_in_sight_in_any_window() {
    for size in [[800.0, 600.0], [340.0, 500.0], [260.0, 200.0]] {
        let column = Rect::from_min_size(pos2(40.0, 20.0), size.into());
        let (middle, scale) = wheel_place(column, column.right_bottom());
        let reach = egui::Vec2::splat(2.0 * (OUTER + STICKS_OUT) * scale);
        let wheel = Rect::from_center_size(middle, reach);
        assert!(column.expand(0.1).contains_rect(wheel), "{size:?}: {wheel}");
    }
}

#[test]
fn mcp_knows_the_same_ways_of_lighting_by_the_same_words() {
    let words = slimllm_core::window::LIGHTINGS.map(|word| Lighting::from_word(word).unwrap());
    assert_eq!(words, Lighting::ALL);
}
