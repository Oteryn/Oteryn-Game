use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::rust_lottery_fixtures::{bundle_action_room, exchange_with_visuals};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{ChannelContentPin, CharacterId, CharacterLease, MovementLocalPosition};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::map::boot::{BootPins, BundleWorld, boot, tests::bundle_with_item_ids};
use crate::map::overlay::{TilePos, map_revision};
use oteryn_protocol_oteryn::presentation::PresentationEventKind::MagicEffect;
use oteryn_protocol_oteryn::world_object::{
    UseDisposition, UseIntent, UseTarget, encode_item_use_intent,
};

const LOCKER_X: u16 = 6;
const DICE: &str = "oteryn:item.tibia.i5792";
const ROCKET: &str = "oteryn:item.tibia.i6576";

#[test]
fn dice_use_refused_in_depot() -> TestResult {
    exercise(DICE, LOCKER_X + 1, None, UseDisposition::NotPossible)
}

#[test]
fn dice_ground_use_refused_when_dice_tile_in_depot() -> TestResult {
    exercise(
        DICE,
        LOCKER_X + 2,
        Some(LOCKER_X + 1),
        UseDisposition::NotPossible,
    )
}

#[test]
fn dice_ground_use_refused_when_actor_in_depot() -> TestResult {
    exercise(
        DICE,
        LOCKER_X + 1,
        Some(LOCKER_X + 2),
        UseDisposition::NotPossible,
    )
}

#[test]
fn dice_use_allowed_outside_depot() -> TestResult {
    exercise(DICE, LOCKER_X + 2, None, UseDisposition::Committed)
}

#[test]
fn non_dice_novelty_use_allowed_in_depot() -> TestResult {
    exercise(ROCKET, LOCKER_X + 1, None, UseDisposition::Committed)
}

fn exercise(
    key: &'static str,
    actor_x: u16,
    ground_x: Option<u16>,
    expected: UseDisposition,
) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_async(async move |admin| {
        let harness = Harness::create_with_admission_seed(admin, "depot_dice", true, false).await?;
        super::reset();
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;

        let world = super::fence(1)?.runtime_scope.world_id();
        let channel = crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?;
        let (controller, pin) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
        let active = controller.active().ok_or("active")?;
        let native = active.native_gameplay().ok_or("native")?;
        let index = native.item_index().ok_or("index")?;
        let map = locker_world(native, world, channel, actor_x)?;
        let cells = map
            .movement_cells(pin.qualified_room().movement_cells())
            .map_err(debug)?;
        let room = bundle_action_room(pin.qualified_room(), &map, world, &cells)?;
        let origin = position(actor_x);
        let content_pin = ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            room.frame_binding().digest(),
            room.map_revision_digest(),
            (origin.x, origin.y, origin.floor),
        );
        let mut deps = Dependencies::with_content(
            content_pin,
            pin.qualified_room().clone(),
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let runtime = deps.runtime.get_mut();
        runtime
            .initialize_pinned_test_position(deps.actor, origin)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                deps.actor,
                deps.admitted.game_session_id,
                CharacterLease::new(CharacterId::decode(&id(41)).map_err(debug)?, 2)
                    .map_err(debug)?,
            )
            .map_err(debug)?;
        let mut owner = deps.owner(&harness, &authority);
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&room));
        deps.initialize(&owner).await;

        let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
            harness.root.clone(),
        )
        .current_session_at(deps.admitted.game_session_id)
        .await?
        .0;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
            .bind(id(41).as_slice()).execute(&harness.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice())
            .bind(pin.identity().server_artifact_digest().as_slice())
            .bind(pin.identity().client_artifact_digest().as_slice())
            .bind(pin.frame_binding().digest().as_slice()).execute(&harness.pool).await?;
        super::item_look_fixtures::seed_main_backpack(&harness, &[(key, 1)]).await?;
        let source = id(71);
        if let Some(x) = ground_x {
            let target = {
                let runtime = owner.runtime.lock().await;
                crate::durability::item_loop_move::LoopGround::from_native_owner(
                    &room, &runtime, position(x), &map_revision(map.base()),
                )
                .map_err(debug)?
            };
            let mut tx = harness.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
            sqlx::query("DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid")
                .bind(source.as_slice()).execute(&mut *tx).await?;
            let source_ref = [crate::durability::item_loop_move::ITEM_LOOP_DROP_REF_PREFIX, id(79).as_slice()].concat();
            sqlx::query("INSERT INTO game_item_ground_locations(item_instance_id,world_id,channel_id,runtime_scope_ownership_generation,spatial_position,corpse_ref,map_revision,content_revision,native_room_placement_context,stack_ordinal) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1,$4,$5,$6,$7,$8,1)")
                .bind(source.as_slice()).bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice())
                .bind(&target.spatial_position).bind(source_ref).bind(&target.map_revision)
                .bind(&target.content_revision).bind(&target.placement_context).execute(&mut *tx).await?;
            tx.commit().await?;
        }
        let snapshot = || {
            sqlx::query_scalar::<_, serde_json::Value>("SELECT to_jsonb(i) FROM game_item_instances i WHERE item_instance_id=encode($1,'hex')::uuid")
                .bind(source.as_slice()).fetch_one(&harness.pool)
        };
        let before = snapshot().await?;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence);
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 12, 14, 15, 18, 350])
                .ok_or("offers")?;
        let payload = encode_item_use_intent(&UseIntent {
            target: UseTarget::Item(std::num::NonZeroU64::MIN),
            use_with: None,
            use_with_map_item: None,
            use_with_position: None,
        }).map_err(debug)?;
        let reference = index.definition_ref("Item", key, "definition-r1").ok_or("source definition")?;
        // Capture the transient presentation cursor before wire setup resets ambience.
        let (before_sounds, _) = owner
            .observe_sounds(deps.actor, fence.game_session_id, u64::MAX)
            .await
            .ok_or("initial item presentation")?;
        let (_, disposition, _, visuals) =
            exchange_with_visuals(&owner, admitted, 1, &payload, Some(reference), None).await?;
        assert_eq!(disposition, expected);

        let records: Vec<serde_json::Value> =
            sqlx::query_scalar("SELECT effects FROM game_item_consume_transform_records")
                .fetch_all(&harness.pool).await?;
        if expected == UseDisposition::NotPossible {
            assert!(records.is_empty(), "refused dice must leave no roll receipt");
            assert_eq!(snapshot().await?, before);
            assert!(visuals.is_empty(), "refused dice must send no visual cue");
            // Flush the owner presentation into the sound journal and clear the
            // independent ambient state refreshed by connection setup.
            owner.observe_sounds(deps.actor, fence.game_session_id, u64::MAX)
                .await.ok_or("capture item presentation")?;
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            let (_, observed) = states.sounds
                .observe(&runtime, deps.actor, fence.game_session_id, before_sounds, true)
                .ok_or("item presentation")?;
            assert!(observed.is_empty(), "refused dice must publish no visual cue");
        } else {
            let definition = crate::gameplay_transport::item_look::typed_definition(index, reference)
                .ok_or("typed definition")?;
            let plan = oteryn_gameplay_items::novelty_items::plan(
                native, &definition, *fence.game_session_id.as_bytes(), 1, source,
            ).ok_or("novelty plan")?;
            let effects: oteryn_gameplay_items::novelty_items::NoveltyEffects =
                serde_json::from_value(plan.effects.clone())?;
            assert_eq!(records, vec![plan.effects]);
            assert_eq!(effects.dice_value.is_some(), key == DICE);
            assert_eq!(snapshot().await?["quantity"], 0);
            let cues: Vec<_> = visuals.iter().filter_map(|event| match event.kind {
                MagicEffect { effect_id, .. } => Some(effect_id),
                _ => None,
            }).collect();
            assert_eq!(cues, effects.cues.iter().map(|cue| u32::from(cue.effect_id)).collect::<Vec<_>>());
        }
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

fn position(x: u16) -> MovementLocalPosition {
    MovementLocalPosition {
        x: i32::from(x),
        y: 0,
        floor: 7,
    }
}

fn locker_world(
    native: &crate::content::native_gameplay::NativeGameplayState,
    world: crate::foundation::WorldId,
    channel: crate::foundation::ChannelId,
    actor_x: u16,
) -> TestResult<BundleWorld> {
    let index = native.item_index().ok_or("index")?;
    let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
    let bag = "oteryn:item.tibia.i2854";
    let oven = "oteryn:item.tibia.i2535";
    let (bytes, mut pins) = bundle_with_item_ids(
        (bag, reference(bag).ok_or("bag")?.get() - 1),
        (oven, reference(oven).ok_or("oven")?.get() - 1),
    );
    let mut bundle = oteryn_world_bundle::bundle::read(&bytes)?;
    let sector = bundle.sectors.first_mut().ok_or("sector")?;
    let locker = sector
        .tiles
        .iter_mut()
        .find(|tile| tile.x == LOCKER_X)
        .ok_or("locker tile")?;
    locker.items.get_mut(1).ok_or("locker item")?.attrs.depot = Some(0);
    let adjacent = sector
        .tiles
        .iter_mut()
        .find(|tile| tile.x == LOCKER_X + 1)
        .ok_or("adjacent tile")?;
    adjacent.items.truncate(1);
    let mut outside = adjacent.clone();
    outside.x = LOCKER_X + 2;
    sector.tiles.push(outside);
    let bytes = oteryn_world_bundle::writer::write(&bundle.manifest, &bundle.sectors, &bundle.spawns)?;
    pins.digest = oteryn_world_bundle::bundle::read(&bytes)?.digest;
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    let map = boot(
        &bytes,
        &BootPins {
            map_revision: map_revision(&base),
            bundle: pins,
            start: TilePos {
                x: actor_x,
                y: 0,
                floor: -7,
            },
        },
        world,
        channel,
        |key| {
            use crate::content::ReferenceItemField;
            let policy = native.item_policy(key, "definition-r1")?.record();
            let ReferenceItemField::Known(physical) = &policy.semantics.physical else {
                return None;
            };
            Some(crate::map::facts::ItemDefinition {
                reference: reference(key)?,
                solid: policy.attributes.blocks_movement,
                blocks_projectile: policy.attributes.blocks_projectile.unwrap_or(true),
                pickupable: physical.pickupable == ReferenceItemField::Known(true),
                door: false,
            })
        },
    )
    .map_err(debug)?;
    Ok(map)
}
