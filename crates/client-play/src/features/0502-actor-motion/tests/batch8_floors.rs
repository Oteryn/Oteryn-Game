//! Holes in the ground: what lies on the floors below shows one tile off per floor.
//! The server sends floors below the player's only under the ground.
use super::{
    batch8_join::{Join, NOON, joined},
    *,
};

const GOLD_COIN: u16 = 3_031;

/// The map around a player on floor 8, two floors deep: plain ground but for the `special`
/// tiles, and nothing at `holes`.
pub(super) fn underground(special: &[MapTile], holes: &[ActorPosition]) -> WorldMapViewSnapshot {
    let origin = ActorPosition { floor: 8, ..OWN };
    // The deepest floor comes first.
    let tiles = [10, 9, 8]
        .into_iter()
        .flat_map(|floor| (80..=120).map(move |y| (floor, y)))
        .flat_map(|(floor, y)| (80..=120).map(move |x| ActorPosition { x, y, floor }))
        .filter(|position| world_map::in_window(origin, *position) && !holes.contains(position))
        .map(|position| {
            special
                .iter()
                .find(|one| one.position == position)
                .cloned()
                .unwrap_or_else(|| tile(position, &[]))
        })
        .collect();
    WorldMapViewSnapshot {
        header: MapViewHeader {
            origin,
            first_visible_floor: origin.floor,
            ..joined_map(&tile(OWN, &[])).header
        },
        tiles,
    }
}

const fn on(floor: i16, x: i32, y: i32) -> ActorPosition {
    ActorPosition { x, y, floor }
}

impl Client {
    /// Whether every pixel of `cell` shows in the finished picture of the tile at `x`, `y`.
    fn batch8_in_sight(&self, cell: &Cell, (x, y): (i32, i32)) -> bool {
        let place = self.view.scene().view().tile_to_screen(TileCoord::new(x, y));
        let painted: Vec<Cell> = self
            .painted()
            .into_iter()
            .map(|(at, rgba)| (self.unscaled(at, place), rgba))
            .collect();
        flatten(&painted)
            .iter()
            .zip(flatten([cell]))
            .all(|(shown, pixel)| pixel[3] == 0 || *shown == pixel)
    }
}

#[test]
fn a_hole_shows_the_floors_below_one_tile_off_per_floor() -> TestResult {
    async fn scenario(mut client: Client, coin: Cell) -> TestResult {
        client.view.advance_presentation(Instant::now())?;
        assert!(client.batch8_in_sight(&coin, (97, 98)), "one floor below");
        assert!(client.batch8_in_sight(&coin, (102, 98)), "two floors below");
        for unshifted in [(96, 97), (100, 96), (101, 97)] {
            assert!(!client.batch8_in_sight(&coin, unshifted), "{unshifted:?}");
        }
        assert!(
            !client.batch8_in_sight(&coin, (94, 98)),
            "through the ground"
        );
        Ok(())
    }
    if in_child_with_artwork()? {
        return Ok(());
    }
    // The last coin lies under closed ground.
    let coins = [on(9, 96, 97), on(10, 100, 96), on(9, 93, 97)].map(|at| tile(at, &[GOLD_COIN]));
    let map = underground(&coins, &[on(8, 97, 98), on(8, 102, 98), on(9, 101, 97)]);
    let own = map.header.origin;
    let sprites = batch8_sprites(&[GOLD_COIN], map.clone())?;
    let coin = sprites
        .first()
        .and_then(|coins| coins.first()?.cells.first())
        .ok_or("coin")?
        .clone();
    let join = Join {
        caps: WITH_MAP,
        own,
        others: false,
        map: Some(map),
        clock: NOON,
    };
    joined(join, move |client, _| scenario(client, coin))
}
