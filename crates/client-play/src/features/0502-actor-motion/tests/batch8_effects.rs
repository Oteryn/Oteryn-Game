//! Magic effects on a creature's tile: over the creature, and in the order of the reference,
//! which keeps an older effect over a newer one unless the asset files put an effect on top.
use super::{
    batch8_join::{Join, NOON, joined},
    *,
};
use wire::presentation::CAPABILITY_PRESENTATION_V1;

#[path = "batch21_opacity.rs"]
mod batch21_opacity;
#[path = "batch31_item_effects.rs"]
mod batch31_item_effects;

const WITH_EFFECTS: &[u32] = &[
    entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
    world_spatial::CAPABILITY_PACED_MOVEMENT_V1,
    CAPABILITY_PRESENTATION_V1,
    appearance::CAPABILITY_APPEARANCE_V1,
    wire::actor_motion::CAPABILITY_ACTOR_MOTION_V1,
];
const BLOOD: u32 = 1;
const POFF: u32 = 3;
/// Flagged to be drawn on top.
const ON_TOP: u32 = 342;
/// All three effects show their first picture until then.
const FIRST_PICTURE: Duration = Duration::from_millis(20);

/// The first picture of an effect with one pattern.
fn first_picture(effect: u32) -> Result<Vec<Cell>, Failure> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<_, Failure> {
            let (index, mut sheets) = assets()?;
            let look = index.visual(effect, false).ok_or("effect artwork")?;
            assert_eq!(
                (look.pattern_width, look.pattern_height, look.layers),
                (1, 1, 1)
            );
            assert_eq!((look.displacement_x, look.displacement_y), (0, 0));
            assert!(
                look.phase_ms
                    .first()
                    .is_some_and(|first| u128::from(*first) > FIRST_PICTURE.as_millis())
            );
            let sprite = *look.sprite_ids.first().ok_or("effect sprite")?;
            Ok(batch8_sprite(&mut sheets, sprite)?.cells)
        })?
        .join()
        .map_err(|_| "effect artwork thread panicked")?
}

/// The server sends the effects in the order of `sent`; `painted` is the order from the lowest
/// to the topmost one.
fn paints(sent: &'static [u32], painted: &[u32]) -> TestResult {
    async fn scenario(
        mut client: Client,
        rat: Remote,
        sent: &[u32],
        expected: Vec<Vec<Cell>>,
    ) -> TestResult {
        let place = client.tile(&rat);
        let picture = |client: &Client| -> Vec<Cell> {
            client
                .painted()
                .into_iter()
                .map(|(at, rgba)| (client.unscaled(at, place), rgba))
                .collect()
        };
        client.view.advance_presentation(Instant::now())?;
        let before = picture(&client);
        let started = client.batch8_send_effects(RAT_TILE, sent).await?;
        client.view.advance_presentation(started + FIRST_PICTURE)?;
        let drawn = flatten(&picture(&client));

        let expected: Vec<Cell> = expected.concat();
        let creature = &rat
            .art
            .iter()
            .find(|art| art.direction == pattern(StepDirection::West))
            .ok_or("standing creature")?
            .cells;
        let under = flatten(before.iter().chain(&expected).chain(creature));
        let expected = flatten(before.iter().chain(&expected));
        assert_ne!(under, expected, "the effects do not reach the creature");
        let wrong = drawn
            .iter()
            .zip(&expected)
            .filter(|(drawn, expected)| drawn != expected)
            .count();
        assert_eq!(wrong, 0, "pixels of the tile with the effects {sent:?}");
        Ok(())
    }
    if in_child_with_artwork()? {
        return Ok(());
    }
    let pictures = |order: &[u32]| {
        order
            .iter()
            .map(|effect| first_picture(*effect))
            .collect::<Result<Vec<_>, _>>()
    };
    let expected = pictures(painted)?;
    // Another order of the same effects shows another picture.
    let turned: Vec<_> = painted.iter().rev().copied().collect();
    let turned = pictures(&turned)?;
    assert_eq!(
        flatten(expected.iter().flatten()) == flatten(turned.iter().flatten()),
        painted.len() == 1
    );
    let join = Join {
        caps: WITH_EFFECTS,
        own: OWN,
        others: true,
        map: None,
        clock: NOON,
    };
    joined(join, move |client, [rat, _]| {
        scenario(client, rat, sent, expected)
    })
}

#[test]
fn an_effect_covers_the_creature_on_its_tile() -> TestResult {
    paints(&[BLOOD], &[BLOOD])
}

#[test]
fn an_effect_on_top_covers_the_creature_on_its_tile() -> TestResult {
    paints(&[ON_TOP], &[ON_TOP])
}

#[test]
fn an_effect_on_top_covers_an_older_ordinary_one() -> TestResult {
    paints(&[BLOOD, ON_TOP], &[BLOOD, ON_TOP])
}

#[test]
fn an_effect_on_top_covers_a_newer_ordinary_one() -> TestResult {
    paints(&[ON_TOP, BLOOD], &[BLOOD, ON_TOP])
}

#[test]
fn an_older_effect_covers_a_newer_one() -> TestResult {
    paints(&[BLOOD, POFF], &[POFF, BLOOD])
}
