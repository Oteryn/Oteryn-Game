//! The marks on the minimap of the player and of those in sight, while the player walks.
use super::*;
use crate::play::feature_local_minimap::view::MinimapNavigation;
use oteryn_renderer::world::MARKER_CELL;

/// The middle and the size of a quad.
type Mark = ([f32; 2], [f32; 2]);

/// The two others. The second one is an NPC unless both are players, and NPCs have no mark.
const OTHERS: &[(i32, i32)] = &[(RAT_TILE.x, RAT_TILE.y), (102, 101)];

impl Client {
    /// The middle and the size of every minimap quad with the picture of `cell`, in pixels.
    fn batch21_marks(&self, cell: u16) -> Result<Vec<Mark>, Failure> {
        self.batch21_quads(self.view.scene().atlas().uv_rect(cell)?)
    }

    fn batch21_quads(&self, uv: [f32; 4]) -> Result<Vec<Mark>, Failure> {
        let scene = self.view.scene();
        Ok(scene.sprites().instances()[scene.minimap_quad_range()]
            .iter()
            .filter(|quad| quad.uv == uv)
            .map(|quad| {
                let [x, y] = quad.position;
                let [width, height] = quad.size;
                ([x + width / 2., y + height / 2.], quad.size)
            })
            .collect())
    }

    /// The cross is on the middle cell, six pixels wide, and each of `others` has the mark of
    /// one cell where it stands.
    fn batch21_assert_marks(
        &self,
        own: ActorPosition,
        others: &[(i32, i32)],
        when: &str,
    ) -> TestResult {
        let middle = |[x, y]: [i32; 2]| [x, y].map(|at| (at as f32 + 0.5) * CELL_PX);
        assert_eq!(
            self.batch21_quads(self.view.scene().minimap_cross_uv())?,
            [(middle(MIDDLE), [6., 2.]), (middle(MIDDLE), [2., 6.])],
            "the cross of the player {when}"
        );
        let marks = self.batch21_marks(MARKER_CELL)?;
        for &(x, y) in others {
            let at = middle([x - own.x + MIDDLE[0], y - own.y + MIDDLE[1]]);
            assert!(
                marks.contains(&(at, [CELL_PX; 2])),
                "no mark for the one at {x}, {y} {when}: {marks:?}"
            );
        }
        // The player's own cell may have a mark too, under the cross.
        let strangers: Vec<_> = marks
            .iter()
            .filter(|(at, _)| *at != middle(MIDDLE))
            .collect();
        assert_eq!(strangers.len(), others.len(), "{when}: {strangers:?}");
        Ok(())
    }
}

#[test]
fn the_cross_stays_in_the_middle_and_the_marks_move_when_the_player_walks() -> TestResult {
    async fn scenario(
        mut client: Client,
        mut header: MapViewHeader,
        others: &'static [(i32, i32)],
    ) -> TestResult {
        client.view.advance_presentation(Instant::now())?;
        client.batch21_assert_marks(OWN, others, "after the join")?;
        for step in 1..=3 {
            let own = client.walk_east(&mut header).await?;
            client.batch21_assert_marks(own, others, &format!("after step {step}"))?;
        }
        // The floor above has neither the player nor the others.
        client.view.navigate_minimap(MinimapNavigation::FloorUp)?;
        assert!(client.batch21_quads(client.view.scene().minimap_cross_uv())?.is_empty());
        assert!(client.batch21_marks(MARKER_CELL)?.is_empty());
        Ok(())
    }
    if in_child_with_artwork()? {
        return Ok(());
    }
    let mut map = joined_map(&painted_tile(OWN));
    map.tiles = window(OWN).map(painted_tile).collect();
    let header = map.header;
    for (players, marked) in [(false, &OTHERS[..1]), (true, OTHERS)] {
        let setup = Setup {
            caps: WITH_MAP,
            map: Some(map.clone()),
            players,
            ..Setup::default()
        };
        run_with(setup, move |client, _| scenario(client, header, marked))
            .map_err(|error| format!("players {players}: {error}"))?;
    }
    Ok(())
}
