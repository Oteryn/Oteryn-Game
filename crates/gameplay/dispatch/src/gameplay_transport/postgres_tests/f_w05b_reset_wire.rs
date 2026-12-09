use super::kill_reward_e2e_fixtures::scenario_thread;
use super::quest_world_callbacks_fixtures::wire;
use super::*;
use crate::foundation::{ChannelId, MovementLocalPosition, WorldId};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::map::{boot, overlay::TilePos};
use crate::native_admission_source::account_characters::{EpochFence, FenceUnusable};
use oteryn_gameplay_world_change::daily::DailyWorldChanges;
use oteryn_protocol_oteryn::world_event::{
    COMMAND_TYPE_WORLD_EVENT_QUERY, decode_world_event_state,
};
use oteryn_protocol_oteryn::world_spatial::{
    COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection, StepDisposition, decode_step_result,
    encode_step_intent,
};
use oteryn_world_bundle::{bundle, layers::Layer, sector};
use std::collections::BTreeMap;

#[path = "support/world_event/reset_fixture.rs"]
mod reset_fixture;

const START: TilePos = TilePos {
    x: 100,
    y: 100,
    floor: -7,
};
// Crystal 201189f8 nightmare_isles.lua:5-9 and TibiaWiki Nightmare Isles
// Mini World Change 76248@891482, the return goes to the selected city.
const NIGHTMARE: [(&str, u16, u16); 3] = [
    ("nightmare_isle/ankrahmun-north", 33255, 32678),
    ("nightmare_isle/darashia-north", 33215, 32273),
    ("nightmare_isle/darashia-west", 33032, 32400),
];

fn gate_map(
    changes: DailyWorldChanges,
    world: WorldId,
    channel: ChannelId,
) -> TestResult<boot::BundleWorld> {
    let (bytes, mut pins) = boot::tests::bundle();
    let mut data = bundle::read(&bytes)?;
    data.manifest.palette.truncate(1);
    data.manifest.palette.push(bundle::PaletteEntry {
        key: "oteryn:terrain.tibia.i100".into(),
        family: bundle::Family::Terrain,
        id: 1,
        terrain: Some(bundle::Terrain {
            kind: bundle::TerrainKind::Common,
            walkable: None,
            ground_speed: None,
            blocks_projectile: None,
        }),
    });
    data.manifest.world = bundle::Extent {
        min_x: 100,
        min_y: 100,
        max_x: 33256,
        max_y: 32678,
        floors: vec![-7],
    };
    let ground = |x, y| sector::Tile {
        x,
        y,
        flags: 0,
        house: 0,
        zones: vec![],
        items: vec![sector::Item {
            palette: 0,
            depth: 0,
            attrs: Default::default(),
        }],
    };
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for (x, y) in [(100, 100), (101, 100), (100, 101), (101, 101)]
        .into_iter()
        .chain(
            NIGHTMARE
                .into_iter()
                .flat_map(|(_, x, y)| [(x, y), (x + 1, y)]),
        )
    {
        groups
            .entry((y / 32, x / 32))
            .or_default()
            .push(ground(x, y));
    }
    let sectors: Vec<_> = groups
        .into_iter()
        .map(|((sy, sx), mut tiles)| {
            tiles.sort_by_key(|tile| (tile.y, tile.x));
            bundle::Sector {
                floor: -7,
                sx,
                sy,
                tiles,
            }
        })
        .collect();
    let mut gate = ground(101, 100);
    gate.items.push(sector::Item {
        palette: 1,
        depth: 0,
        attrs: sector::Attrs {
            unique: Some(35020),
            ..Default::default()
        },
    });
    let mut layers: Vec<_> = NIGHTMARE
        .map(|(key, _, _)| (key, gate.clone()))
        .into_iter()
        .chain([(changes.fury_exit, ground(101, 101))])
        .map(|(key, tile)| Layer {
            key: key.into(),
            palette: data.manifest.palette.clone(),
            sectors: vec![bundle::Sector {
                floor: -7,
                sx: 3,
                sy: 3,
                tiles: vec![tile],
            }],
        })
        .collect();
    layers.sort_by(|a, b| a.key.cmp(&b.key));
    let bytes = oteryn_world_bundle::writer::write_with_layers(
        &data.manifest,
        &sectors,
        &Default::default(),
        &Default::default(),
        &layers,
    )?;
    pins.digest = bundle::read(&bytes)?.digest;
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    let checked = boot::check(
        bytes,
        boot::BootPins {
            bundle: pins,
            map_revision: crate::map::overlay::map_revision(&base),
            start: START,
        },
    )
    .map_err(debug)?;
    checked
        .compose_epoch_layers(
            changes.reset_epoch,
            &changes.layers(),
            &changes.exit_layers(),
        )
        .map_err(debug)?
        .boot(world, channel, |_| None)
        .map_err(debug)
}

#[test]
fn f_w05b_committed_nightmare_rotations_publish_epoch_and_route_the_wire_return() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run("f-w05b-reset-wire", || {
        for (epoch, variant, fury_active) in [
            (1, NIGHTMARE[1], false),
            (4, NIGHTMARE[2], true),
            (5, NIGHTMARE[0], false),
        ] {
            run(async |admin| rotation(admin, epoch, variant, fury_active).await)?;
        }
        eprintln!(
            "POSTGRES_CASE_COMPLETED f_w05b_committed_nightmare_rotations_publish_epoch_and_route_the_wire_return"
        );
        Ok(())
    })
}

async fn rotation(
    admin: String,
    epoch: u64,
    (variant, x, y): (&str, u16, u16),
    fury_active: bool,
) -> TestResult {
    let h = Harness::create_with_admission_seed(admin, "w05b_reset_wire", true, false).await?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let channel = ChannelId::decode(&id(43)).map_err(debug)?;
    let (controller, pin) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(
            world,
            Some(include_bytes!(
                "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
            )),
        );
    let room = pin.qualified_room();
    let generation = controller.active().ok_or("active native generation")?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;

    h.root
        .t94_initialize(
            &authority,
            "oteryn:game:primary",
            &mut TestEpochFence::default(),
        )
        .await?;
    h.root
        .t94_start_world(
            &authority,
            world,
            &Default::default(),
            "oteryn:game:primary",
        )
        .await?;
    sqlx::query(
        "CREATE FUNCTION w05b_fixture_clock() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
             NEW.activated_at = TIMESTAMPTZ '2026-06-13 06:00 Europe/Berlin'
                 + (NEW.reset_epoch::integer - 1) * interval '1 day';
             NEW.reset_month = '2026-06';
             RETURN NEW;
         END $$",
    )
    .execute(&h.pool)
    .await?;
    sqlx::query(
        "CREATE TRIGGER w05b_fixture_clock BEFORE INSERT ON game_world_reset_epochs
         FOR EACH ROW WHEN (NEW.reset_epoch > 0) EXECUTE FUNCTION w05b_fixture_clock()",
    )
    .execute(&h.pool)
    .await?;
    reset_fixture::reset_epochs(&h, &authority, room, world, channel, epoch)
        .await
        .map_err(|error| format!("world reset to epoch {epoch}: {error:?}"))?;
    assert_eq!(h.root.active_world_event_epoch(world).await?, Some(epoch));
    let changes = h.root.world_change_snapshot(world, epoch).await?;
    assert_eq!(
        h.root.world_change_calendar(world, epoch).await?,
        (6, 12 + u8::try_from(epoch)?)
    );
    assert_eq!(changes.grimvale_full_moon, epoch == 1);
    assert_eq!(changes.nightmare_isles, variant);
    assert_eq!(changes.fury_gates.is_some(), fury_active);
    if epoch > 1 {
        assert!(
            h.root
                .world_change_snapshot(world, epoch - 1)
                .await
                .is_err()
        );
    }
    let map = gate_map(changes, world, channel)?;
    assert_eq!(map.base().layer_epoch(), Some(epoch));

    let assignment = epoch + 1;
    reset_fixture::admit(&h, assignment).await?;
    let mut deps = Dependencies::new()?;
    deps.room = room.clone();
    let cells = map.movement_cells(room.movement_cells()).map_err(debug)?;
    let frame = map.frame_binding_digest(world);
    deps.combat_room = Some(
        room.bundle_view(
            cells.clone(),
            frame,
            map.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: 100,
                y: 100,
                floor: 7,
            },
        )
        .ok_or("bundle movement room")?,
    );
    let content_pin = ChannelContentPin::from_activation(
        world,
        assignment,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        map.map_revision_digest(),
        (100, 100, 7),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        channel,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        assignment,
        assignment,
        &format!("runtime-scope-assignment:{assignment}"),
        2,
        content_pin,
    )
    .map_err(debug)?;
    let mut admitted = deps.admitted;
    let reservation = runtime
        .reserve_fresh_session(admitted.game_session_id)
        .map_err(debug)?;
    let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    admitted.runtime_actor = Some(actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = crate::gameplay_transport::item_fence_of(
        FreshAdmissionStore::from_root(h.root.clone())
            .current_session(admitted.game_session_id)
            .await?,
    );
    let item_fence = admitted.item_fence.ok_or("admitted item fence")?;
    runtime
        .bind_attacker_lease(
            actor,
            admitted.game_session_id,
            crate::foundation::CharacterLease::new(
                crate::foundation::CharacterId::decode(item_fence.character_id.as_bytes())
                    .map_err(debug)?,
                item_fence.character_lease_generation,
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;
    runtime
        .initialize_first_entry_position(actor)
        .map_err(debug)?;
    deps.actor = actor;
    deps.runtime = Mutex::new(runtime);

    let mut owner = deps.owner(&h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.reset_epoch = epoch;
    deps.initialize(&owner).await;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[6, 11, 53])
            .ok_or("movement and event capabilities")?;
    let announcement = wire(
        &owner,
        &mut admitted,
        1,
        COMMAND_TYPE_WORLD_EVENT_QUERY,
        Vec::new(),
    )
    .await?;
    let state = decode_world_event_state(&announcement).map_err(debug)?;
    assert_eq!(state.reset_epoch, epoch);
    assert_eq!(state.announcement.contains("Fury Gates"), fury_active);
    let saved: Vec<u8> =
        sqlx::query_scalar("SELECT result FROM game_world_event_query_receipts WHERE command_id=1")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(saved, announcement);

    let step = wire(
        &owner,
        &mut admitted,
        2,
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        encode_step_intent(StepDirection::East),
    )
    .await?;
    assert_eq!(
        decode_step_result(&step).map_err(debug)?,
        StepDisposition::Moved
    );
    let arrival = deps
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?;
    assert_eq!(
        arrival.position(),
        MovementLocalPosition {
            x: i32::from(x),
            y: i32::from(y),
            floor: 7
        }
    );
    let replay = wire(
        &owner,
        &mut admitted,
        2,
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        encode_step_intent(StepDirection::East),
    )
    .await?;
    assert_eq!(replay, step);
    assert_eq!(
        deps.runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?,
        arrival
    );

    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await
}

#[derive(Default)]
struct TestEpochFence(u64);

impl EpochFence for TestEpochFence {
    fn read(&mut self) -> Result<u64, FenceUnusable> {
        Ok(self.0)
    }

    fn persist(&mut self, epoch: u64) -> Result<(), FenceUnusable> {
        self.0 = epoch;
        Ok(())
    }
}
