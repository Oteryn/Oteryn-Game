//! What no frame of a walk may show, whoever walks and however uneven the frames are.
use super::*;
use crate::map::{BLACK_CELL, Draw, MapTile, World};
use std::sync::Arc;

/// Plain ground under the whole scene of these tests, marked as a real map marks it: its one
/// layer is ground, and it is one cell large.
pub(super) fn ground() -> Result<Arc<World>, Failure> {
    let tiles = (80..=120).flat_map(|y| {
        (80..=120).map(move |x| {
            let under = vec![Draw {
                cell: BLACK_CELL,
                offset: [0, 0],
            }];
            (
                (x, y),
                MapTile {
                    under,
                    flat: 1,
                    ground: 1,
                    ..MapTile::default()
                },
            )
        })
    });
    Ok(Arc::new(World::builtin_with(tiles)?))
}

impl Client {
    /// Holds for every frame: the ground is one unbroken grid, the player is on the screen, and
    /// no ground is painted over a character.
    pub(super) fn check_frame(&self) -> TestResult {
        let scene = self.view.scene();
        let side = scene.view().tile_px() as f32;
        let black = scene.atlas().uv_rect(BLACK_CELL)?;
        let quads = scene.sprites().instances();
        let own = |index: usize| {
            scene
                .player_quads()
                .iter()
                .any(|range| range.contains(&index))
        };
        // The camera slides everything but the player.
        let place = |index: usize| {
            let scroll = if own(index) { [0.; 2] } else { scene.scroll };
            [0, 1].map(|axis| quads[index].position[axis] + scroll[axis])
        };
        let cells: Vec<_> = (0..quads.len())
            .filter(|index| quads[*index].size == [side; 2])
            .collect();
        let (ground, actors): (Vec<_>, Vec<_>) = cells
            .into_iter()
            .partition(|index| quads[*index].uv == black);
        let grid: std::collections::BTreeSet<_> = ground
            .iter()
            .map(|index| quads[*index].position.map(|v| (v / side).round() as i32))
            .collect();
        assert_eq!(grid.len(), ground.len(), "a ground tile is drawn twice");
        for index in &ground {
            let at = quads[*index].position;
            assert!(
                near(at, at.map(|v| (v / side).round() * side)),
                "the ground at {at:?} is off the grid"
            );
        }
        // The camera may uncover one tile past each edge.
        let (columns, rows) = (scene.view().columns() as i32, scene.view().rows() as i32);
        for y in -1..=rows {
            for x in -1..=columns {
                assert!(grid.contains(&[x, y]), "a hole in the ground at {x}, {y}");
            }
        }
        assert!(
            actors.iter().any(|index| own(*index)),
            "the player is not drawn"
        );
        for actor in &actors {
            for later in ground.iter().filter(|index| *index > actor) {
                let (over, under) = (place(*later), place(*actor));
                assert!(
                    [0, 1]
                        .iter()
                        .any(|axis| (over[*axis] - under[*axis]).abs() > side - 0.01),
                    "the ground at {over:?} covers a character at {under:?}, camera {:?}",
                    scene.scroll
                );
            }
        }
        Ok(())
    }
}

/// A creature and an NPC walk in circles against each other. Their steps come early, on time and
/// late, and the frames are uneven, one of them after a stall.
#[test]
fn walkers_never_vanish_jump_or_turn_back_at_uneven_frames() -> TestResult {
    const PACE_MS: u32 = 300;
    async fn scenario(mut client: Client, mut remotes: [Remote; 2]) -> TestResult {
        use StepDirection as D;
        // The wire knows four facings: a diagonal step faces east or west.
        let circle = [
            NORTH,
            (D::East, [1, -1]),
            EAST,
            (D::East, [1, 1]),
            SOUTH,
            (D::West, [-1, 1]),
            WEST,
            (D::West, [-1, -1]),
        ];
        let mut now = Instant::now();
        client.frame(now)?;
        let side = client.view.scene().view().tile_px() as f32;
        let mut last = [
            remotes[0].drawn(&client.view)?.1,
            remotes[1].drawn(&client.view)?.1,
        ];
        let mut gaps = [1, 7, 16, 33, 50, 16, 90, 120, 5].into_iter().cycle();
        for turn in 0..circle.len() * 2 {
            for (which, remote) in remotes.iter_mut().enumerate() {
                let step = circle[(turn + which * 4) % 8];
                let [dx, dy] = step.1;
                // A diagonal step takes three straight ones and is drawn as long as one.
                let diagonal = dx != 0 && dy != 0;
                remote.step(step, if diagonal { 3 * PACE_MS } else { PACE_MS });
                client.receive(remote).await?;
            }
            for (remote, last) in remotes.iter().zip(&last) {
                let (_, at) = remote.drawn(&client.view)?;
                assert!(
                    near(at, *last),
                    "step {turn}: jumped from {last:?} to {at:?}"
                );
            }
            // How long until the server's next step.
            let next = [PACE_MS * 3 / 4, PACE_MS, PACE_MS * 5 / 4, 900][turn % 4];
            let mut elapsed = 0;
            while elapsed < next {
                let gap = if next == 900 && elapsed > 100 && elapsed < 600 {
                    600
                } else {
                    gaps.next().unwrap_or(16)
                }
                .min(next - elapsed);
                elapsed += gap;
                now += Duration::from_millis(u64::from(gap));
                client.frame(now)?;
                let once = client.view.scene().sprites().instances().to_vec();
                client.frame(now)?;
                assert!(
                    once == client.view.scene().sprites().instances(),
                    "step {turn}: the same moment is drawn in two ways"
                );
                for (remote, last) in remotes.iter().zip(&mut last) {
                    let (_, at) = remote.drawn(&client.view)?;
                    let to = client.tile(remote);
                    for axis in [0, 1] {
                        let moved = (at[axis] - last[axis]).abs();
                        // An early step also carries the rest of the last one.
                        let most = 1.5 * side * gap as f32 / PACE_MS as f32 + 0.1;
                        assert!(
                            moved <= most,
                            "step {turn}, {elapsed} ms: {moved} px in {gap} ms"
                        );
                        assert!(
                            (to[axis] - at[axis]).abs() <= (to[axis] - last[axis]).abs() + 0.1,
                            "step {turn}, {elapsed} ms: moved back from {last:?} to {at:?}"
                        );
                    }
                    if elapsed >= PACE_MS {
                        assert!(
                            near(at, to),
                            "step {turn}: stopped at {at:?}, not at {to:?}"
                        );
                    }
                    *last = at;
                }
            }
        }
        Ok(())
    }
    run(scenario)
}
