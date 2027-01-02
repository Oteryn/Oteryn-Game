//! An animated item: its pictures one after another, and the same one on every tile.
use super::*;

/// Three pictures of half a second each, in step on the whole map.
const ANIMATED: u16 = 660;
const PHASE: Duration = Duration::from_millis(500);
const PLACES: [ActorPosition; 2] = [at(95), at(103)];
const LATE_PLACE: ActorPosition = at(99);

const fn at(x: i32) -> ActorPosition {
    ActorPosition { x, y: 97, floor: 7 }
}

/// The one picture of the item that all these tiles show.
fn shown(
    client: &Client,
    sprites: &[Sprite],
    places: &[ActorPosition],
    when: &str,
) -> Result<usize, Failure> {
    let seen: Vec<_> = places
        .iter()
        .map(|place| client.batch8_shown(sprites, *place))
        .collect();
    sprites
        .iter()
        .position(|sprite| seen.iter().all(|ids| *ids == BTreeSet::from([sprite.id])))
        .ok_or_else(|| format!("{when} the tiles do not show one picture: {seen:?}").into())
}

#[test]
fn an_animated_item_shows_its_pictures_in_turn_and_in_step_on_every_tile() -> TestResult {
    async fn scenario(
        mut client: Client,
        [mut rat, _]: [Remote; 2],
        mut header: MapViewHeader,
        sprites: Vec<Sprite>,
    ) -> TestResult {
        let start = Instant::now();
        client.view.advance_presentation(start)?;
        let first = shown(&client, &sprites, &PLACES, "at the start")?;
        let mut late_tile_sent = false;
        for turn in 1..=9_usize {
            let now = start + PHASE * u32::try_from(turn)?;
            client.view.advance_presentation(now)?;
            let expected = (first + turn) % sprites.len();
            let picture = shown(&client, &sprites, &PLACES, "later")?;
            assert_eq!(picture, expected, "after {turn} phases");

            // A tile that arrives within the cycle joins it, and does not start its own.
            if expected != 0 && !late_tile_sent {
                late_tile_sent = true;
                let late = vec![tile(LATE_PLACE, &[ANIMATED])];
                client.send_map(&mut header, OWN, late).await?;
                // The turn follows the map, so the map is there once the turn is.
                rat.turn(StepDirection::North);
                client.receive(&rat).await?;
                client.view.advance_presentation(now)?;
            }
            if late_tile_sent {
                let all = [PLACES[0], LATE_PLACE, PLACES[1]];
                let picture = shown(&client, &sprites, &all, "with the late tile")?;
                assert_eq!(picture, expected, "after {turn} phases with the late tile");
            }
        }
        assert!(late_tile_sent);
        Ok(())
    }
    if in_child_with_artwork()? {
        return Ok(());
    }
    let map = batch8_map(&PLACES.map(|place| tile(place, &[ANIMATED])));
    let sprites = batch8_sprites(&[ANIMATED], map.clone())?.remove(0);
    assert_eq!(sprites.len(), 3);
    let header = map.header;
    let setup = Setup {
        caps: WITH_MAP,
        map: Some(map),
        ..Setup::default()
    };
    run_with(setup, move |client, remotes| {
        scenario(client, remotes, header, sprites)
    })
}
