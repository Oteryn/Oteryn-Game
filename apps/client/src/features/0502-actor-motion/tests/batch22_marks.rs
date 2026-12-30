//! The options that mark an NPC and a corpse on the map, from server frames to the drawn pixels.
use super::*;

/// The speech bubble of an NPC, one bit for each dot, right of its health bar.
const BUBBLE: [u8; 4] = [0b111, 0b101, 0b111, 0b010];
const DOT_PX: f32 = 2.;
/// The corner of the bubble from the corner of the health bar, as `Creature::drawInformation`
/// puts the icon.
const FROM_BAR: [f32; 2] = [27., 5.];
const SKY_BLUE: [u8; 3] = [0, 204, 255];
const YELLOW: [u8; 3] = [255, 255, 0];

impl Client {
    /// Where quads of this size are drawn in this one colour.
    fn batch22_painted(&self, size: [f32; 2], colour: [u8; 3]) -> Vec<[f32; 2]> {
        let scene = self.view.scene();
        let atlas = scene.atlas();
        scene
            .sprites()
            .instances()
            .iter()
            .filter(|quad| {
                let x = (quad.uv[0] * atlas.width() as f32) as usize;
                let y = (quad.uv[1] * atlas.height() as f32) as usize;
                let at = (y * atlas.width() as usize + x) * 4;
                quad.size == size && atlas.rgba()[at..at + 3] == colour
            })
            .map(|quad| quad.position)
            .collect()
    }

    /// The only bubble is the one of `npc`, whose tile is drawn at `tile`.
    fn batch22_assert_bubble(&self, npc: &Remote, tile: [f32; 2], when: &str) {
        let zoom = self.view.scene().view().tile_px() as f32 / 32.;
        let [left, top] = npc.art.first().map_or([0; 2], |art| art.displacement);
        // The bar is 31 pixels wide, over the middle of the tile and moved with the artwork.
        let bar = [
            tile[0] + (16 - left) as f32 * zoom - 16.,
            tile[1] - (top + 2) as f32 * zoom + 3.,
        ];
        let dots = self.batch22_painted([DOT_PX; 2], SKY_BLUE);
        let mut expected = Vec::new();
        for (row, bits) in BUBBLE.into_iter().enumerate() {
            for column in (0..3).filter(|column| bits & (4 >> column) != 0) {
                expected.push([
                    bar[0] + FROM_BAR[0] + column as f32 * DOT_PX,
                    bar[1] + FROM_BAR[1] + row as f32 * DOT_PX,
                ]);
            }
        }
        assert!(
            dots.len() == expected.len()
                && expected
                    .iter()
                    .all(|wanted| dots.iter().any(|dot| near(*dot, *wanted))),
            "{when} the bubble is at {dots:?}, not at {expected:?}"
        );
    }

    /// The yellow frames are around exactly these tiles.
    fn batch22_assert_frames(&self, tiles: &[ActorPosition], when: &str) {
        let view = self.view.scene().view();
        let side = view.tile_px() as f32;
        for (size, offset) in [([side, 2.], [0., side - 2.]), ([2., side], [side - 2., 0.])] {
            let edges = self.batch22_painted(size, YELLOW);
            let expected: Vec<_> = tiles
                .iter()
                .map(|tile| view.tile_to_screen(TileCoord::new(tile.x, tile.y)))
                .flat_map(|[x, y]| [[x, y], [x + offset[0], y + offset[1]]])
                .collect();
            assert!(
                edges.len() == expected.len()
                    && expected
                        .iter()
                        .all(|wanted| edges.iter().any(|edge| near(*edge, *wanted))),
                "{when} the frames have {edges:?}, not {expected:?}"
            );
        }
    }

    fn batch22_prefer(
        &mut self,
        change: impl FnOnce(&mut crate::play::ReferencePreferences),
    ) -> TestResult {
        let mut preferences = self.view.preferences().clone();
        change(&mut preferences);
        self.view
            .set_preferences(preferences)
            .map_err(|error| format!("{error:?}"))?;
        Ok(())
    }
}

#[test]
fn an_npc_has_a_bubble_that_walks_with_it_and_the_creature_has_none() -> TestResult {
    async fn scenario(mut client: Client, [_, mut mage]: [Remote; 2]) -> TestResult {
        let now = Instant::now();
        client.frame(now)?;
        assert!(client.batch22_painted([DOT_PX; 2], SKY_BLUE).is_empty());
        client.batch22_prefer(|preferences| preferences.hud_npc_icons = true)?;
        client.frame(now)?;
        client.batch22_assert_bubble(&mage, client.tile(&mage), "standing");

        mage.step(EAST, 400);
        client.receive(&mage).await?;
        client.frame(now + Duration::from_millis(200))?;
        let (_, halfway) = mage.drawn(&client.view)?;
        assert!(!near(halfway, client.tile(&mage)), "still walking");
        client.batch22_assert_bubble(&mage, halfway, "walking");

        client.batch22_prefer(|preferences| preferences.hud_npc_icons = false)?;
        client.frame(now + Duration::from_secs(1))?;
        assert!(client.batch22_painted([DOT_PX; 2], SKY_BLUE).is_empty());
        client.batch22_prefer(|preferences| preferences.hud_npc_icons = true)?;
        client.frame(now + Duration::from_secs(1))?;
        client.batch22_assert_bubble(&mage, client.tile(&mage), "arrived");
        client.remove(&mage).await?;
        client.frame(now + Duration::from_secs(2))?;
        assert!(client.batch22_painted([DOT_PX; 2], SKY_BLUE).is_empty());
        Ok(())
    }
    run(scenario)
}

/// A dead rat on this tile of the player's floor.
fn corpse(number: u8, x: i32) -> WorldSpatialEntity {
    WorldSpatialEntity {
        motion: None,
        display_name: None,
        kind: EntityKind::Corpse,
        entity: EntityRef {
            identity: id(number),
            generation: 0,
        },
        position: ActorPosition { x, y: 98, floor: 7 },
        detail: EntityDetail::ObjectWithAppearance {
            item_definition_ref: u32::from(DEAD_RAT.get()),
            quantity: 1,
            item_handle: NonZeroU64::new(u64::from(number)),
            appearance_id: DEAD_RAT,
        },
    }
}

#[test]
fn a_corpse_is_framed_until_it_leaves_the_map() -> TestResult {
    async fn scenario(mut client: Client, _: [Remote; 2]) -> TestResult {
        let bodies = [corpse(9, 97), corpse(10, 103)];
        let [first, second] = bodies;
        client.batch22_prefer(|preferences| preferences.game_window.loot_highlight = true)?;
        client.frame(Instant::now())?;
        client.batch22_assert_frames(&[], "before a death");

        client
            .send_visibility(OWN, bodies.to_vec(), Vec::new(), Vec::new())
            .await?;
        client
            .until(|view| {
                bodies
                    .iter()
                    .all(|body| view.appearances.iter().any(|entry| entry.entity == *body))
            })
            .await?;
        client.frame(Instant::now())?;
        client.batch22_assert_frames(&[first.position, second.position], "with two corpses");

        client
            .send_visibility(OWN, Vec::new(), Vec::new(), vec![first.entity])
            .await?;
        client
            .until(|view| view.appearances.iter().all(|entry| entry.entity != first))
            .await?;
        client.frame(Instant::now())?;
        client.batch22_assert_frames(&[second.position], "after one corpse is gone");

        client.batch22_prefer(|preferences| preferences.game_window.loot_highlight = false)?;
        client.frame(Instant::now())?;
        client.batch22_assert_frames(&[], "without the option");
        Ok(())
    }
    let setup = Setup {
        caps: WITH_CORPSES,
        ..Setup::default()
    };
    run_with(setup, scenario)
}
