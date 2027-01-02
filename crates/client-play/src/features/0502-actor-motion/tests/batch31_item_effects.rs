//! The effects of items in use have a domain of their own (104). Each of them must be painted on
//! its tile with its own artwork, and be gone when it is over.
//! The server sends the domain from `connection/serve/refresh.rs::item_effects`.
use super::*;
use wire::presentation::{
    CAPABILITY_ITEM_EFFECTS_V1, PresentationEvent, PresentationEventKind, PresentationSource,
    STATE_DOMAIN_ITEM_EFFECTS, encode_item_effect_batch,
};

const WITH_ITEM_EFFECTS: &[u32] = &[
    entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
    world_spatial::CAPABILITY_PACED_MOVEMENT_V1,
    appearance::CAPABILITY_APPEARANCE_V1,
    CAPABILITY_ITEM_EFFECTS_V1,
    wire::actor_motion::CAPABILITY_ACTOR_MOTION_V1,
];
/// Puff, block, teleport, death, sparks, sleep, energy, critical and fatal, as the asset files
/// number them.
const EFFECTS: [u32; 9] = [3, 4, 11, 18, 29, 33, 48, 173, 230];
/// Out of the reach of the player's own picture.
const PLACE: ActorPosition = ActorPosition {
    x: 102,
    y: 98,
    floor: 7,
};
/// Longer than any effect lasts.
const OVER: Duration = Duration::from_secs(31);
/// Shorter than any picture of an effect lasts.
const SAMPLE: Duration = Duration::from_millis(40);

/// Every picture that each effect may show on a cell of the screen.
fn artwork_of(effects: &'static [u32]) -> Result<Vec<Vec<Vec<u8>>>, Failure> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<_, Failure> {
            let (index, mut sheets) = assets()?;
            let mut all = Vec::new();
            for effect in effects {
                let look = index.visual(*effect, false).ok_or("effect artwork")?;
                let mut pictures = Vec::new();
                for sprite in &look.sprite_ids {
                    let cells = batch8_sprite(&mut sheets, *sprite)?.cells;
                    pictures.extend(cells.into_iter().map(|(_, rgba)| rgba));
                }
                all.push(pictures);
            }
            Ok(all)
        })?
        .join()
        .map_err(|_| "effect artwork thread panicked")?
}

/// The cells painted over the tile of the effect, from the lowest to the topmost one.
fn over_the_tile(client: &Client) -> Vec<Cell> {
    let place = TileCoord::new(PLACE.x, PLACE.y);
    let place = client.view.scene().view().tile_to_screen(place);
    client
        .painted()
        .into_iter()
        .map(|(at, rgba)| (client.unscaled(at, place), rgba))
        .filter(|(at, _)| at.iter().all(|offset| offset.abs() < CELL_SIDE))
        .collect()
}

#[test]
fn every_item_effect_is_painted_on_its_tile_and_ends() -> TestResult {
    async fn scenario(mut client: Client, artwork: Vec<Vec<Vec<u8>>>) -> TestResult {
        client.view.advance_presentation(Instant::now())?;
        let empty = over_the_tile(&client);
        for (effect_id, pictures) in EFFECTS.into_iter().zip(artwork) {
            let payload = encode_item_effect_batch(&[PresentationEvent {
                decision_ordinal: 1,
                emission_ordinal: 1,
                kind: PresentationEventKind::MagicEffect {
                    position: PLACE,
                    effect_id,
                    source: PresentationSource::Own,
                },
            }])
            .map_err(|error| format!("effect {effect_id}: {error:?}"))?;
            client
                .send_delta(STATE_DOMAIN_ITEM_EFFECTS, 1, &payload)
                .await?;
            client.until(|view| view.visuals.len() == 1).await?;
            let started = client.view.visuals.iter().map(|cue| cue.received).max();
            let started = started.ok_or("no effect")?;

            let mut changed = false;
            for sample in 0..25 {
                client
                    .view
                    .advance_presentation(started + SAMPLE * sample)?;
                let now = over_the_tile(&client);
                changed |= flatten(&now) != flatten(&empty);
                let foreign = now
                    .iter()
                    .filter(|cell| !empty.contains(cell))
                    .filter(|(_, rgba)| rgba.iter().skip(3).step_by(4).any(|alpha| *alpha != 0))
                    .filter(|(_, rgba)| !pictures.contains(rgba))
                    .count();
                assert_eq!(foreign, 0, "effect {effect_id} shows another picture");
            }
            assert!(changed, "effect {effect_id} changes no pixel of its tile");

            client.view.advance_presentation(started + OVER)?;
            assert!(
                flatten(&over_the_tile(&client)) == flatten(&empty),
                "effect {effect_id} stays on its tile"
            );
        }
        Ok(())
    }
    if in_child_with_artwork()? {
        return Ok(());
    }
    let artwork = artwork_of(&EFFECTS)?;
    let join = Join {
        caps: WITH_ITEM_EFFECTS,
        own: OWN,
        others: false,
        map: None,
        clock: NOON,
    };
    joined(join, move |client, _| scenario(client, artwork))
}
