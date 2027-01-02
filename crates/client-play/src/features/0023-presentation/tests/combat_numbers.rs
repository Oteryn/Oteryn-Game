//! Exact lines, amounts and colours of combat numbers, and which hits share one number.
use super::*;
use PresentationColor::{Blue, LightGreen, Red};
use std::time::Duration;

const BLACK: [u8; 3] = [0; 3];
const RED: [u8; 3] = [255, 0, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const LIGHT_GREEN: [u8; 3] = [102, 255, 102];

/// A view with the generated Tibia font, and its quad count without any number.
fn number_view() -> Result<(tempfile::TempDir, PlayView, usize), Box<dyn std::error::Error>> {
    let (fixture, pins) = bundle_root()?;
    let mut view = PlayView::new(TileCoord::new(0, 0), 0, &[])?;
    view.scene
        .prime_tibia_graphics(fixture.path().to_path_buf(), pins);
    let base = view.scene().sprites().len();
    Ok((fixture, view, base))
}

fn damage(
    primary: (u64, PresentationColor),
    secondary: Option<(u64, PresentationColor)>,
) -> PresentationEventKind {
    let value = |(value, color)| PresentationValue { value, color };
    PresentationEventKind::ValueText {
        kind: PresentationValueKind::DamageDealt,
        position: ActorPosition {
            x: 2,
            y: 2,
            floor: 0,
        },
        target: EntityRef {
            identity: [1; 16],
            generation: 1,
        },
        attacker: None,
        primary: value(primary),
        secondary: secondary.map(value),
        perfect_shot: false,
    }
}

/// The RGB of the atlas pixel that a one-pixel quad samples.
fn sampled(view: &PlayView, quad: &QuadInstance) -> Result<[u8; 3], &'static str> {
    let atlas = view.scene().atlas();
    let x = (quad.uv[0] * atlas.width() as f32) as usize;
    let y = (quad.uv[1] * atlas.height() as f32) as usize;
    let at = (y * atlas.width() as usize + x) * 4;
    match atlas.rgba().get(at..at + 3) {
        Some(&[r, g, b]) => Ok([r, g, b]),
        _ => Err("a quad outside the atlas"),
    }
}

/// Asserts that exactly `lines` are drawn, in that order, each in its fill colour and a black
/// outline. Neighbouring outlines overlap, so quads are counted glyph by glyph.
fn assert_lines(view: &PlayView, base: usize, lines: &[(&str, [u8; 3])]) -> TestResult {
    let pixels = painted(view, &view.scene().sprites().instances()[base..]);
    let mut quads = &pixels[..];
    for (text, fill) in lines {
        let count = text
            .chars()
            .map(|glyph| expected_pixels(&glyph.to_string()).len())
            .sum();
        let (line, rest) = quads.split_at_checked(count).ok_or("a missing line")?;
        assert_eq!(
            drawn_pixels(line),
            normalised(expected_pixels(text)),
            "{text}"
        );
        let colours = line
            .iter()
            .map(|quad| sampled(view, quad))
            .collect::<Result<BTreeSet<_>, _>>()?;
        assert_eq!(colours, BTreeSet::from([BLACK, *fill]), "{text}");
        quads = rest;
    }
    assert!(quads.is_empty(), "nothing else is drawn");
    Ok(())
}

#[test]
fn show_value_text_hides_and_restores_a_number_in_flight() -> TestResult {
    let (_fixture, mut view, base) = number_view()?;
    let now = Instant::now();
    view.receive_presentation(&[damage((70, Red), None)], now);
    view.project_presentation(now)?;
    assert_lines(&view, base, &[("70", RED)])?;

    let mut preferences = view.preferences().clone();
    preferences.game_window.value_text = false;
    view.set_preferences(preferences.clone())?;
    view.project_presentation(now + Duration::from_millis(250))?;
    assert_lines(&view, base, &[])?;

    preferences.game_window.value_text = true;
    view.set_preferences(preferences)?;
    view.project_presentation(now + Duration::from_millis(500))?;
    assert_lines(&view, base, &[("70", RED)])
}

#[test]
fn numbers_stay_when_the_effects_are_hidden() -> TestResult {
    let (_fixture, mut view, base) = number_view()?;
    let mut preferences = view.preferences().clone();
    preferences.show_effects = false;
    view.set_preferences(preferences)?;
    let now = Instant::now();
    view.receive_presentation(&[damage((70, Red), None)], now);
    view.project_presentation(now)?;
    assert_lines(&view, base, &[("70", RED)])
}

#[test]
fn matching_hits_merge_up_to_400_ms_and_stay_separate_after() -> TestResult {
    for (gap, lines) in [
        (400, &[("100", RED)][..]),
        (401, &[("70", RED), ("30", RED)][..]),
    ] {
        let (_fixture, mut view, base) = number_view()?;
        let first = Instant::now();
        let second = first + Duration::from_millis(gap);
        view.receive_presentation(&[damage((70, Red), None)], first);
        view.receive_presentation(&[damage((30, Red), None)], second);
        view.project_presentation(second)?;
        assert_lines(&view, base, lines)?;
    }
    Ok(())
}

#[test]
fn a_split_hit_draws_its_second_amount_one_line_above_in_its_own_colour() -> TestResult {
    let (_fixture, mut view, base) = number_view()?;
    let now = Instant::now();
    view.receive_presentation(&[damage((70, Red), Some((12, Blue)))], now);
    view.project_presentation(now)?;
    assert_lines(&view, base, &[("70", RED), ("12", BLUE)])?;
    let quads = &view.scene().sprites().instances()[base..];
    let top = |quads: &[QuadInstance]| {
        quads
            .iter()
            .map(|quad| quad.position[1])
            .fold(f32::MAX, f32::min)
    };
    let (primary, secondary) = quads.split_at(quads.len() / 2);
    assert_eq!(top(secondary), top(primary) - 12.0);
    Ok(())
}

#[test]
fn a_number_over_a_fresh_one_starts_below_it() -> TestResult {
    let now = Instant::now();
    let top = |quads: &[QuadInstance]| {
        quads
            .iter()
            .map(|quad| quad.position[1])
            .fold(f32::MAX, f32::min)
    };
    // The first number rises 48 px in its second: 5 px after 100 ms, 14 px after 300 ms.
    for (after, gap) in [(0, 12.), (100, 12.), (300, 14.)] {
        let (_fixture, mut view, base) = number_view()?;
        let later = now + Duration::from_millis(after);
        view.receive_presentation(&[damage((70, Red), None)], now);
        view.receive_presentation(&[damage((70, Blue), None)], later);
        view.project_presentation(later)?;
        let quads = painted(&view, &view.scene().sprites().instances()[base..]);
        let (first, second) = quads.split_at(quads.len() / 2);
        assert!(
            (top(second) - top(first) - gap).abs() <= 1.,
            "{after} ms: {} and {}",
            top(first),
            top(second)
        );
    }
    Ok(())
}

#[test]
fn numbers_have_the_chosen_size() -> TestResult {
    let now = Instant::now();
    let mut heights = Vec::new();
    for percent in [100, 200] {
        let (_fixture, mut view, base) = number_view()?;
        let mut preferences = view.preferences().clone();
        preferences.value_scale = percent;
        view.set_preferences(preferences)?;
        view.receive_presentation(&[damage((70, Red), None)], now);
        view.project_presentation(now)?;
        let quads = &painted(&view, &view.scene().sprites().instances()[base..]);
        let pixel = f32::from(percent) / 100.;
        assert!(!quads.is_empty());
        assert!(quads.iter().all(|quad| quad.size == [pixel; 2]));
        let rows = quads.iter().map(|quad| quad.position[1]);
        heights.push(rows.clone().fold(f32::MIN, f32::max) - rows.fold(f32::MAX, f32::min));
    }
    assert!((heights[1] - heights[0] * 2.).abs() < 0.01, "{heights:?}");
    Ok(())
}

#[test]
fn split_hits_sum_per_component_only_when_both_colours_match() -> TestResult {
    let now = Instant::now();
    for (second, lines) in [
        (Blue, &[("100", RED), ("17", BLUE)][..]),
        (
            LightGreen,
            &[("70", RED), ("12", BLUE), ("30", RED), ("5", LIGHT_GREEN)][..],
        ),
    ] {
        let (_fixture, mut view, base) = number_view()?;
        view.receive_presentation(&[damage((70, Red), Some((12, Blue)))], now);
        view.receive_presentation(
            &[damage((30, Red), Some((5, second)))],
            now + Duration::from_millis(100),
        );
        view.project_presentation(now + Duration::from_millis(100))?;
        assert_lines(&view, base, lines)?;
    }
    Ok(())
}

#[test]
fn every_value_colour_fills_the_digits_inside_a_black_outline() -> TestResult {
    use PresentationColor::*;
    let now = Instant::now();
    for (color, fill) in [
        (Red, [255, 0, 0]),
        (LightGreen, [102, 255, 102]),
        (LightGrey, [204, 204, 204]),
        (Orange, [255, 153, 0]),
        (Purple, [204, 51, 255]),
        (SkyBlue, [0, 204, 255]),
        (Yellow, [255, 255, 0]),
        (DarkRed, [153, 0, 0]),
        (LightBlue, [102, 153, 255]),
        (Blue, [0, 0, 255]),
        (PastelRed, [255, 102, 102]),
        (MayaBlue, [102, 204, 255]),
        (White, [255, 255, 255]),
    ] {
        let (_fixture, mut view, base) = number_view()?;
        // One digit, so no outline covers a neighbour's fill.
        view.receive_presentation(&[damage((8, color), None)], now);
        view.project_presentation(now)?;
        let quads = &painted(&view, &view.scene().sprites().instances()[base..]);
        assert_eq!(drawn_pixels(quads), normalised(expected_pixels("8")));
        let left = quads
            .iter()
            .map(|quad| quad.position[0])
            .fold(f32::MAX, f32::min);
        let top = quads
            .iter()
            .map(|quad| quad.position[1])
            .fold(f32::MAX, f32::min);
        for quad in quads {
            let [x, y] = quad.position;
            let outline = fixture::glyph_index('8', (x - left) as usize, (y - top) as usize) == 1;
            let expected = if outline { BLACK } else { fill };
            assert_eq!(sampled(&view, quad)?, expected, "{color:?} at {x},{y}");
        }
    }
    Ok(())
}
