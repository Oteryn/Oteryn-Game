use super::*;

#[test]
fn the_yellow_breathes_once_a_second() {
    // 0.6, 0.35 and 0.1 of the original, for a mix of light.
    for (at, strength) in [
        (0, 0.4416),
        (250, 0.1864),
        (500, 0.0251),
        (750, 0.1864),
        (1000, 0.4416),
    ] {
        assert!((glow(at) - strength).abs() < 1e-3, "{at} ms");
    }
}

#[test]
fn the_crosshair_marks_the_four_corners_of_the_tile() {
    let rgba = crosshair_rgba(0);
    let at = |x: usize, y: usize| &rgba[(y * 32 + x) * 4..][..4];
    assert_eq!(rgba.len(), 32 * 32 * 4);
    for (x, y) in [
        (0, 0),
        (6, 1),
        (31, 0),
        (25, 0),
        (0, 31),
        (5, 31),
        (31, 31),
        (25, 31),
    ] {
        assert_eq!(at(x, y), [0x00, 0xa2, 0xe8, 0xff], "({x}, {y})");
    }
    for (x, y) in [(13, 12), (18, 13), (19, 18), (13, 19)] {
        assert_eq!(at(x, y), [0xff, 0x7f, 0x27, 0xff], "({x}, {y})");
    }
    for (x, y) in [(7, 0), (6, 31), (2, 2), (16, 16)] {
        assert_eq!(at(x, y)[3], 0, "({x}, {y})");
    }
}

#[test]
fn the_other_crosshairs_are_a_closed_frame_and_corners_that_move_in_and_out() {
    let blue = |shown: usize, x: usize, y: usize| {
        crosshair_rgba(shown)[(y * 32 + x) * 4..][..4] == [0x00, 0xa2, 0xe8, 0xff]
    };
    for (x, y) in [(16, 0), (16, 31), (0, 16), (31, 16), (1, 1)] {
        assert!(blue(FULL, x, y), "({x}, {y})");
    }
    assert!(!blue(FULL, 2, 2) && !blue(0, 16, 0));
    assert!(blue(2, 2, 2) && blue(2, 29, 29) && !blue(2, 1, 1) && !blue(2, 31, 31));
    assert_eq!([0, 1, 2].map(|style| picture_of(style, 0)), [0, FULL, 0]);
    let steps = [0, 150, 300, 450, 600].map(|at| picture_of(2, at));
    assert_eq!(steps, [0, 1, 2, 1, 0]);
}

#[test]
fn a_mark_that_moves_with_the_map_leaves_the_layout_alone() -> Result<(), &'static str> {
    let mut world = World::new();
    let mark = world.spawn((Node::default(), Middle::default())).id();
    let mut show = |corner: Vec2| -> Result<bool, &'static str> {
        world.clear_trackers();
        let mut query = world.query::<(&mut Node, &mut Middle)>();
        let (mut node, mut middle) = query.get_mut(&mut world, mark).map_err(|_| "mark")?;
        place(&mut node, &mut middle, Some((corner, Vec2::splat(64.))), 2.);
        assert_eq!(middle.0, corner + 32.);
        assert_eq!((node.width, node.height), (px(32), px(32)));
        Ok(node.is_changed())
    };
    assert!(show(Vec2::new(100., 40.))?, "it appears");
    assert!(!show(Vec2::new(101.5, 40.))?, "it only moves");
    Ok(())
}
