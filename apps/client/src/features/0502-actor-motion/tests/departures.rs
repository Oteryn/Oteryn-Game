//! What must be gone from the screen once an actor leaves the view, the floor or its life.
use super::*;
use std::num::{NonZeroU16, NonZeroU64};
use wire::{
    appearance, attack, item_view, world_spatial_entities::CAPABILITY_NATIVE_OBJECT_APPEARANCE_V1,
};

#[path = "batch22_marks.rs"]
mod batch22_marks;

const NAMED: &[u32] = &[
    entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
    world_spatial::CAPABILITY_PACED_MOVEMENT_V1,
    appearance::CAPABILITY_APPEARANCE_V1,
    CAPABILITY_WORLD_SPATIAL_ENTITIES_V2,
    wire::actor_motion::CAPABILITY_ACTOR_MOTION_V1,
];
const WITH_CORPSES: &[u32] = &[
    item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
    entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
    world_spatial::CAPABILITY_PACED_MOVEMENT_V1,
    appearance::CAPABILITY_APPEARANCE_V1,
    CAPABILITY_WORLD_SPATIAL_ENTITIES_V2,
    CAPABILITY_NATIVE_OBJECT_APPEARANCE_V1,
    wire::actor_motion::CAPABILITY_ACTOR_MOTION_V1,
];
/// The server sends the player's attack target.
pub(super) const WITH_COMBAT: &[u32] = &[
    entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
    world_spatial::CAPABILITY_PACED_MOVEMENT_V1,
    attack::CAPABILITY_ATTACK_V1,
    appearance::CAPABILITY_APPEARANCE_V1,
    CAPABILITY_WORLD_SPATIAL_ENTITIES_V2,
    wire::actor_motion::CAPABILITY_ACTOR_MOTION_V1,
];
const DEAD_RAT: NonZeroU16 = NonZeroU16::MIN.saturating_add(3_993);

/// One 32-pixel cell of artwork: its offset from the tile in unscaled pixels, and its colours.
pub(super) type Cell = ([i32; 2], Vec<u8>);

/// The cells of an item on `position`.
pub(super) fn item_cells(
    index: &AppearanceIndex,
    sheets: &mut SpriteSheets,
    appearance: u16,
    position: ActorPosition,
) -> Result<Vec<Cell>, Failure> {
    let place =
        oteryn_client_assets::Placement::at(position.x, position.y, i32::from(position.floor));
    let item = index.resolve(sheets, u32::from(appearance), place)?;
    item.cells
        .iter()
        .map(|cell| {
            let rgba = sheets.cell_rgba(cell.sprite_id, cell.cell_x, cell.cell_y)?;
            Ok::<_, Failure>(([cell.offset_x, cell.offset_y], rgba))
        })
        .collect()
}

impl Client {
    /// How often every one of `cells` is drawn at its place on `tile`.
    fn drawn_on(&self, cells: &[Cell], tile: [f32; 2]) -> usize {
        let scene = self.view.scene();
        let side = scene.view().tile_px() as f32;
        cells
            .iter()
            .map(|(offset, rgba)| {
                let at = [0, 1].map(|axis| tile[axis] + offset[axis] as f32 * side / 32.);
                scene
                    .sprites()
                    .instances()
                    .iter()
                    .filter(|quad| {
                        quad.size == [side; 2]
                            && near(quad.position, at)
                            && quad_rgba(scene.atlas(), quad.uv) == *rgba
                    })
                    .count()
            })
            .min()
            .unwrap_or(0)
    }

    /// How many bars hang over other actors.
    fn other_bars(&self) -> usize {
        let bars = self.view.creature_health_bars();
        bars.iter().filter(|bar| !bar.own).count()
    }

    /// The server removes `remote`; returns once the client applied it.
    async fn remove(&mut self, remote: &Remote) -> TestResult {
        let gone = remote.entity.entity;
        self.send_visibility(OWN, Vec::new(), Vec::new(), vec![gone])
            .await?;
        self.until(|view| {
            view.appearances
                .iter()
                .all(|entry| entry.entity.entity != gone)
        })
        .await
    }

    /// The outfit, its name and its bar are gone and stay gone.
    fn assert_gone(
        &mut self,
        remote: &Remote,
        now: Instant,
        names: usize,
        bars: usize,
    ) -> TestResult {
        for elapsed in [0, 16, 100, 400, 1_000] {
            self.frame(now + Duration::from_millis(elapsed))?;
            let kind = remote.entity.kind;
            let ghosts = remote.sightings(&self.view)?;
            assert!(
                ghosts.is_empty(),
                "{elapsed} ms after it left, the {kind:?} is at {ghosts:?}"
            );
            assert_eq!(
                self.view.scene().name_count(),
                names,
                "the name of the {kind:?} stays"
            );
            assert_eq!(self.other_bars(), bars, "the bar of the {kind:?} stays");
        }
        Ok(())
    }
}

fn named() -> Setup {
    Setup {
        caps: NAMED,
        ..Setup::default()
    }
}

/// The creature walks to the edge of the view and is removed in its next step, half way there.
#[test]
fn an_actor_that_walks_out_of_view_leaves_nothing_behind() -> TestResult {
    async fn scenario(mut client: Client, [mut rat, mut mage]: [Remote; 2]) -> TestResult {
        const STEP_MS: u32 = 200;
        let mut now = Instant::now();
        client.frame(now)?;
        assert_eq!(
            client.view.scene().name_count(),
            3,
            "every actor has a name"
        );
        assert_eq!(client.other_bars(), 1, "the creature has a health bar");
        // The view shows seven tiles to each side of the player.
        while rat.entity.position.x > OWN.x - 7 {
            let from = client.tile(&rat);
            rat.step(WEST, STEP_MS);
            client.receive(&rat).await?;
            client.assert_slides(&rat, WEST.0, from, now, STEP_MS)?;
            now += Duration::from_millis(u64::from(STEP_MS));
        }
        let edge = client.tile(&rat);
        rat.step(NORTH, STEP_MS);
        client.receive(&rat).await?;
        now += Duration::from_millis(u64::from(STEP_MS / 2));
        client.frame(now)?;
        let (_, halfway) = rat.drawn(&client.view)?;
        assert!(halfway[1] < edge[1], "the creature is still walking");
        client.remove(&rat).await?;
        client.assert_gone(&rat, now, 2, 0)?;
        now += Duration::from_secs(1);

        mage.step(EAST, STEP_MS);
        client.receive(&mage).await?;
        now += Duration::from_millis(u64::from(STEP_MS / 2));
        client.frame(now)?;
        mage.drawn(&client.view)?;
        client.remove(&mage).await?;
        client.assert_gone(&mage, now, 1, 0)
    }
    run_with(named(), scenario)
}

/// The server still knows the actor, but it stands upstairs or downstairs.
#[test]
fn an_actor_on_another_floor_is_not_drawn_on_this_one() -> TestResult {
    async fn scenario(mut client: Client, [mut rat, _]: [Remote; 2]) -> TestResult {
        let mut now = Instant::now();
        client.frame(now)?;
        for floor in [6, 8] {
            rat.drawn(&client.view)?;
            assert_eq!(client.other_bars(), 1);
            rat.step(NORTH, 400);
            client.receive(&rat).await?;
            now += Duration::from_millis(200);
            client.frame(now)?;
            rat.step(EAST, 0);
            rat.entity.position.floor = floor;
            client.receive(&rat).await?;
            client.assert_gone(&rat, now, 2, 0)?;
            now += Duration::from_secs(1);
            // Back on this floor, it is there once.
            rat.step(SOUTH, 0);
            rat.entity.position.floor = OWN.floor;
            client.receive(&rat).await?;
            client.frame(now)?;
            client.assert_drawn(&rat, SOUTH.0, client.tile(&rat), "back on this floor")?;
            assert_eq!(client.view.scene().name_count(), 3);
        }
        Ok(())
    }
    run_with(named(), scenario)
}

#[test]
fn a_dead_creature_is_replaced_by_its_corpse() -> TestResult {
    async fn scenario(mut client: Client, mut rat: Remote, corpse: Vec<Cell>) -> TestResult {
        let mut now = Instant::now();
        client.frame(now)?;
        let tile = client.tile(&rat);
        client.assert_drawn(&rat, StepDirection::West, tile, "alive")?;
        assert_eq!(client.drawn_on(&corpse, tile), 0);
        assert_eq!(
            (client.view.scene().name_count(), client.other_bars()),
            (3, 1)
        );

        if let EntityDetail::Actor { health_percent, .. } = &mut rat.entity.detail {
            *health_percent = 0;
        }
        client.receive(&rat).await?;
        now += Duration::from_millis(50);
        client.frame(now)?;
        assert_eq!(
            (client.view.scene().name_count(), client.other_bars()),
            (2, 0)
        );

        let body = WorldSpatialEntity {
            motion: None,
            display_name: None,
            kind: EntityKind::Corpse,
            entity: EntityRef {
                identity: id(9),
                generation: 0,
            },
            position: rat.entity.position,
            detail: EntityDetail::ObjectWithAppearance {
                item_definition_ref: u32::from(DEAD_RAT.get()),
                quantity: 1,
                item_handle: Some(NonZeroU64::MIN),
                appearance_id: DEAD_RAT,
            },
        };
        let dead = rat.entity.entity;
        client
            .send_visibility(OWN, vec![body], Vec::new(), vec![dead])
            .await?;
        client
            .until(|view| view.appearances.iter().any(|entry| entry.entity == body))
            .await?;
        client.assert_gone(&rat, now, 2, 0)?;
        assert_eq!(
            client.drawn_on(&corpse, tile),
            1,
            "one corpse lies on the tile"
        );

        client
            .send_visibility(OWN, Vec::new(), Vec::new(), vec![body.entity])
            .await?;
        client
            .until(|view| view.appearances.iter().all(|entry| entry.entity != body))
            .await?;
        client.frame(now + Duration::from_secs(1))?;
        assert_eq!(client.drawn_on(&corpse, tile), 0, "the corpse decays");
        Ok(())
    }
    let corpse = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<_, Failure> {
            let (index, mut sheets) = assets()?;
            let place = ActorPosition {
                x: 96,
                y: 101,
                floor: 7,
            };
            item_cells(&index, &mut sheets, DEAD_RAT.get(), place)
        })?
        .join()
        .map_err(|_| "corpse artwork thread panicked")??;
    assert!(!corpse.is_empty());
    let setup = Setup {
        caps: WITH_CORPSES,
        ..Setup::default()
    };
    run_with(setup, move |client, [rat, _]| scenario(client, rat, corpse))
}

#[test]
fn a_removed_target_loses_its_frame_and_its_battle_row() -> TestResult {
    async fn scenario(mut client: Client, [rat, _]: [Remote; 2]) -> TestResult {
        // The frame around the opponent is an option.
        let mut preferences = client.view.preferences().clone();
        preferences.game_window.combat_frames = true;
        client
            .view
            .set_preferences(preferences)
            .map_err(|error| format!("{error:?}"))?;
        let target = rat.entity.entity;
        for (attacked, in_fight) in [(Some(target), true), (None, false)] {
            let state = attack::encode_actor_combat_state(&attack::ActorCombatState {
                target: attacked,
                modes: attack::FightModes::DEFAULT,
                in_fight,
            })
            .map_err(|error| format!("combat: {error:?}"))?;
            if attacked.is_none() {
                // The body is gone before the server ends the attack.
                assert!(near(client.target_frame(&rat)?, client.tile(&rat)));
                client.remove(&rat).await?;
                client.assert_no_target(target)?;
            }
            client
                .send_delta(
                    attack::STATE_DOMAIN_ACTOR_COMBAT_STATE,
                    attack::DELTA_TYPE_ACTOR_COMBAT_STATE_V1,
                    &state,
                )
                .await?;
            loop {
                client.tick()?;
                let shown = client.link.battle_panel().combat;
                if shown.is_some_and(|combat| combat.target == attacked) {
                    break;
                }
                tokio::task::yield_now().await;
            }
            client.frame(Instant::now())?;
            if attacked.is_some() {
                let rows = client.link.battle_panel().rows;
                assert!(rows.iter().any(|row| row.entity == target), "no battle row");
            }
        }
        client.assert_no_target(target)
    }
    let setup = Setup {
        caps: WITH_COMBAT,
        ..Setup::default()
    };
    run_with(setup, scenario)
}

impl Client {
    fn assert_no_target(&mut self, target: EntityRef) -> TestResult {
        self.tick()?;
        self.frame(Instant::now())?;
        let scene = self.view.scene();
        let side = scene.view().tile_px() as f32;
        let edges = scene
            .sprites()
            .instances()
            .iter()
            .filter(|quad| [[side, side / 16.], [side / 16., side]].contains(&quad.size))
            .count();
        assert_eq!(edges, 0, "the target frame stays");
        let rows = self.link.battle_panel().rows;
        assert!(
            rows.iter().all(|row| row.entity != target),
            "the battle row stays"
        );
        Ok(())
    }
}
