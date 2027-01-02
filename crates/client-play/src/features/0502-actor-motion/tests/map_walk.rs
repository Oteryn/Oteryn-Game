//! The map the server sends while the player walks: no frame of the walk shows a hole in it.
use super::{
    map_stack::{WITH_MAP, joined_map, tile, window},
    *,
};
use wire::world_map::{self, MapViewHeader};

/// Long, so that two steps in one burst overlap on a slow machine too.
const STEP_MS: u32 = 1_000;
const FRAMES: std::ops::RangeInclusive<u32> = 0..=8;

impl Client {
    /// Every tile of the view, and every part of one the camera uncovers, has a map tile.
    fn assert_no_hole(&mut self, now: Instant, when: &str) -> TestResult {
        self.view.advance_presentation(now)?;
        let scene = self.view.scene();
        let side = scene.view().tile_px() as f32;
        let minimap = scene.minimap_quad_range();
        let still = |index: usize| {
            let mut own = scene.player_quads().iter();
            minimap.contains(&index) || own.any(|range| range.contains(&index))
        };
        let ground: std::collections::BTreeSet<_> = scene
            .sprites()
            .instances()
            .iter()
            .enumerate()
            .filter(|(index, quad)| quad.size == [side; 2] && !still(*index))
            .map(|(_, quad)| (quad.position, quad.position.map(|v| (v / side).round())))
            .filter(|(at, cell)| near(*at, cell.map(|v| v * side)))
            .map(|(_, cell)| cell.map(|v| v as i32))
            .collect();
        let (width, height) = scene.view().viewport_px();
        let shown = |cell: i32, scroll: f32, size: u32| {
            let at = cell as f32 * side + scroll;
            at + side > 0.01 && at < size as f32 - 0.01
        };
        let mut holes = Vec::new();
        for y in -4..=scene.view().rows() as i32 + 4 {
            for x in -4..=scene.view().columns() as i32 + 4 {
                if shown(x, scene.scroll[0], width)
                    && shown(y, scene.scroll[1], height)
                    && !ground.contains(&[x, y])
                {
                    holes.push([x, y]);
                }
            }
        }
        assert!(
            holes.is_empty(),
            "{when}, the camera at {:?}: no map at the view tiles {holes:?}",
            scene.scroll
        );
        Ok(())
    }

    /// The server moves the player: the rest of the window it now sees, and the step itself, in
    /// either order. Returns when the client applied both, with the start of the walk.
    async fn walk(
        &mut self,
        header: &mut MapViewHeader,
        (direction, [dx, dy]): (StepDirection, [i32; 2]),
        map_first: bool,
    ) -> Result<Instant, Failure> {
        let from = header.origin;
        let to = ActorPosition {
            x: from.x + dx,
            y: from.y + dy,
            ..from
        };
        let slice = window(to)
            .filter(|position| !world_map::in_window(from, *position))
            .map(|position| tile(position, &[]))
            .collect();
        let mut own = self.own_entry()?;
        own.position = to;
        if let EntityDetail::Actor {
            direction: facing, ..
        } = &mut own.detail
        {
            *facing = direction;
        }
        let motion = own.motion.unwrap_or_default();
        own.motion = Some(ActorMotion {
            translation_revision: motion.translation_revision + 1,
            step_duration_ms: STEP_MS,
            ..motion
        });
        if map_first {
            self.send_map(header, to, slice).await?;
            self.push_own(own).await?;
        } else {
            self.push_own(own).await?;
            let start = self.view.walk_started().ok_or("no walk before the map")?;
            self.assert_no_hole(start, "between the step and its map")?;
            self.send_map(header, to, slice).await?;
            self.until(|view| {
                let (x, y, _) = view.local.world().center();
                (x, y) == (to.x, to.y)
            })
            .await?;
        }
        let start = self
            .view
            .walk_started()
            .ok_or("the server step does not walk")?;
        Ok(start)
    }

    /// The server puts the player where it is, which ends the walk; its clock runs in real time.
    async fn stand(&mut self) -> TestResult {
        let mut own = self.own_entry()?;
        let motion = own.motion.unwrap_or_default();
        own.motion = Some(ActorMotion {
            translation_revision: motion.translation_revision + 1,
            step_duration_ms: 0,
            ..motion
        });
        self.push_own(own).await?;
        assert_eq!(self.view.walk_started(), None);
        Ok(())
    }
}

fn setup() -> (Setup, MapViewHeader) {
    let map = joined_map(&tile(OWN, &[]));
    let header = map.header;
    let setup = Setup {
        caps: WITH_MAP,
        map: Some(map),
        ..Setup::default()
    };
    (setup, header)
}

#[test]
fn a_walk_of_twenty_tiles_shows_no_hole_in_the_map() -> TestResult {
    async fn scenario(mut client: Client, mut header: MapViewHeader) -> TestResult {
        client.assert_no_hole(Instant::now(), "after the join")?;
        // The wire knows four facings: a diagonal step faces east or west.
        let route = [
            EAST,
            EAST,
            (StepDirection::East, [1, 1]),
            SOUTH,
            SOUTH,
            (StepDirection::West, [-1, 1]),
            WEST,
            (StepDirection::West, [-1, -1]),
            NORTH,
            (StepDirection::East, [1, -1]),
        ];
        for (step, moved) in route.into_iter().cycle().take(20).enumerate() {
            let start = client.walk(&mut header, moved, step % 2 == 0).await?;
            for elapsed in FRAMES.map(|frame| frame * STEP_MS / 8) {
                let now = start + Duration::from_millis(u64::from(elapsed));
                let when = format!("{elapsed} ms into step {step} {:?}", moved.1);
                client.assert_no_hole(now, &when)?;
            }
            client.stand().await?;
        }
        Ok(())
    }
    let (setup, header) = setup();
    run_with(setup, move |client, _| scenario(client, header))
}

/// Two steps reach the client in one burst: the second starts while the first is being drawn.
#[test]
fn a_step_that_arrives_early_shows_no_hole_in_the_map() -> TestResult {
    async fn scenario(mut client: Client, mut header: MapViewHeader) -> TestResult {
        for moved in [WEST, NORTH, EAST, SOUTH] {
            client.walk(&mut header, moved, true).await?;
            let start = client.walk(&mut header, moved, true).await?;
            for elapsed in FRAMES.map(|frame| frame * STEP_MS / 8) {
                let now = start + Duration::from_millis(u64::from(elapsed));
                let when = format!("{elapsed} ms into an early step {:?}", moved.1);
                client.assert_no_hole(now, &when)?;
            }
            client.stand().await?;
        }
        Ok(())
    }
    let (setup, header) = setup();
    run_with(setup, move |client, _| scenario(client, header))
}
