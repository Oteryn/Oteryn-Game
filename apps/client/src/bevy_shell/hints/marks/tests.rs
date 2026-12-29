use super::*;

#[test]
fn the_yellow_breathes_once_a_second() {
    for (at, strength) in [(0, 0.6), (250, 0.35), (500, 0.1), (750, 0.35), (1000, 0.6)] {
        assert!((glow(at) - strength).abs() < 1e-6, "{at} ms");
    }
}

#[test]
fn the_crosshair_marks_the_four_corners_of_the_tile() {
    let rgba = crosshair_rgba();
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
