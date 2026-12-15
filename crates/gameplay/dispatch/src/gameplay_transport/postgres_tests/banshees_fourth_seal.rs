//! The pinned altar and flame through the live item move and movement callers.
use super::{
    TestResult,
    fixture::{Harness, debug},
    quest_world_callbacks_fixtures::{callback, input_item, local, scenario, wire},
};
use crate::{
    foundation::MovementLocalPosition,
    gameplay_transport::{
        ComposedFreshAdmission,
        connection::{AdmittedSession, FreshAdmissionAuthority, UseCommand},
        item_move::{LoopMove, LoopMoveResult, LoopTarget},
        item_view::ItemKey,
    },
};
use oteryn_gameplay_quests::quest::world_callbacks::Callback;
use oteryn_protocol_oteryn::{
    item_view::WorldTilePosition,
    world_spatial::{StepDirection, encode_step_intent},
};

#[test]
fn banshees_fourth_seal_consumes_only_blood_and_emits_ground_add_once() -> TestResult {
    run_case("banshees-fourth-seal")
}

#[test]
fn banshees_fourth_seal_settles_a_poured_blood_pool() -> TestResult {
    run_case("banshees-fourth-seal-splash")
}

fn run_case(name: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        let row = callback("banshees-fourth-seal")?;
        scenario(name, row.selector.position.ok_or("flame")?, false)
    })
}

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    harness: &Harness,
    step: &Callback,
    origin: MovementLocalPosition,
    splash: bool,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let fence = admitted.item_fence.ok_or("item fence")?;
    let [offering] = step.offerings.as_slice() else {
        return Err("fourth-seal offering".into());
    };
    let add = callback("banshees-fourth-seal-sacrifice")?;
    let filter = add.effects.add_item.as_ref().ok_or("AddItem filter")?;
    let map = owner.bundle_map().ok_or("map")?;
    let cues = || {
        map.facts
            .movement_effects_since(0)
            .into_iter()
            .filter(|(_, _, effect)| *effect == filter.magic[0].effect)
            .map(|(_, at, effect)| (at, effect))
            .collect::<Vec<_>>()
    };
    let position = async || {
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map(|snapshot| snapshot.position())
            .map_err(debug)
    };
    let reposition = async |destination| -> TestResult {
        let mut runtime = owner.runtime.lock().await;
        let expected = runtime.read_actor_position(actor).map_err(debug)?;
        let doors = crate::map::floor::BundleDoors(&map.facts);
        let proof = crate::map::floor::prepare_quest_callback_teleport_facing(
            &runtime,
            owner.movement_cells(),
            actor,
            fence.game_session_id,
            expected,
            destination,
            false,
            &doors,
            None,
        )
        .map_err(debug)?;
        runtime.commit_source_step(proof).map_err(debug)?;
        Ok(())
    };
    let near_altar = local(oteryn_gameplay_quests::quest::world_callbacks::Position {
        x: offering.position.x + 1,
        ..offering.position
    });
    let seed_vial = async |seed, subtype| -> TestResult<_> {
        input_item(owner, fence, offering, seed, true).await?;
        let id: [u8; 16] = sqlx::query_scalar::<_, Vec<u8>>(
            "SELECT uuid_send(i.item_instance_id) FROM game_item_instances i
             JOIN game_item_container_entries e USING(item_instance_id)
             WHERE i.lifecycle=1 AND i.definition_production_key=$1",
        )
        .bind(&offering.item)
        .fetch_one(&harness.pool)
        .await?
        .try_into()
        .map_err(|_| "vial id")?;
        let mut tx = harness.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO game_item_fluid_states(item_instance_id,world_id,fluid_subtype,last_transaction_id)
             SELECT item_instance_id,world_id,$2,game_character_uuid_v7() FROM game_item_instances
             WHERE item_instance_id=encode($1,'hex')::uuid",
        )
        .bind(id.as_slice()).bind(i16::from(subtype)).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(id)
    };
    let drop_vial = async |seed, subtype, command_id| -> TestResult<_> {
        let id = seed_vial(seed, subtype).await?;
        let command = UseCommand {
            game_session_id: fence.game_session_id,
            command_id,
            item_fence: Some(fence),
        };
        let request = LoopMove {
            slot: None,
            item: ItemKey::Instance(id),
            count: None,
            target: LoopTarget::Ground(WorldTilePosition {
                x: i32::from(offering.position.x),
                y: i32::from(offering.position.y),
                floor: i16::from(offering.position.floor),
            }),
        };
        assert_eq!(
            owner.move_loop_item(actor, command, request).await,
            LoopMoveResult::Committed
        );
        Ok((id, command, request))
    };
    let direction = encode_step_intent(StepDirection::East);
    reposition(near_altar).await?;
    let (wrong, _, _) = drop_vial(50, 1_u8, 100).await?;
    assert!(cues().is_empty());
    reposition(origin).await?;
    wire(owner, admitted, 1, 1, direction.clone()).await?;
    assert_eq!(position().await?, origin);
    reposition(near_altar).await?;
    let expected = filter
        .magic
        .iter()
        .map(|cue| {
            (
                crate::map::overlay::TilePos {
                    x: cue.position.x,
                    y: cue.position.y,
                    floor: cue.position.floor,
                },
                cue.effect,
            )
        })
        .collect::<Vec<_>>();
    let blood = if splash {
        use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};
        let blood = seed_vial(51, filter.fluid_subtype).await?;
        let at = offering.position;
        let key = oteryn_world_bundle::bundle::placement_key(at.floor, at.x, at.y, 0)
            .ok_or("altar placement")?;
        let mut placement = map.overlay.base().digest().to_vec();
        placement.extend_from_slice(&key.to_be_bytes());
        let command = UseCommand {
            game_session_id: fence.game_session_id,
            command_id: 101,
            item_fence: Some(fence),
        };
        let outcome = owner
            .use_fluid_map(
                actor,
                command,
                ItemKey::Instance(blood),
                WorldObjectTarget {
                    placement,
                    expected_revision: 0,
                },
            )
            .await
            .ok_or("pour at altar")?;
        assert_eq!(outcome.disposition, UseDisposition::Committed);
        assert_eq!(sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM game_item_fluid_splashes WHERE item_instance_id=encode($1,'hex')::uuid",
        ).bind(blood.as_slice()).fetch_one(&harness.pool).await?, 1);
        blood
    } else {
        let (blood, command, request) = drop_vial(51, filter.fluid_subtype, 101).await?;
        assert_eq!(cues(), expected);
        let _ = owner.move_loop_item(actor, command, request).await;
        blood
    };
    assert_eq!(cues(), expected);

    reposition(origin).await?;
    wire(owner, admitted, 2, 1, direction).await?;
    assert_eq!(position().await?, local(step.teleport.ok_or("landing")?));
    let (settled, burned_vial): (bool, bool) = sqlx::query_as(
        "SELECT EXISTS(SELECT 1 FROM game_character_quest_receipts r
         WHERE r.transition_key=$1 AND r.cause_kind='step' AND cardinality(r.track_keys)=2)
         AND EXISTS(SELECT 1 FROM game_item_ground_locations WHERE item_instance_id=encode($3,'hex')::uuid)
         AND NOT EXISTS(SELECT 1 FROM game_item_ground_locations WHERE item_instance_id=encode($2,'hex')::uuid)
         AND NOT EXISTS(SELECT 1 FROM game_item_fluid_splashes WHERE item_instance_id=encode($2,'hex')::uuid),
         EXISTS(SELECT 1 FROM game_quest_callback_consumptions c
         JOIN game_character_quest_receipts r USING(character_id,cause_id,cause_ordinal,transition_key)
         WHERE c.transition_key=$1 AND c.item_instance_id=encode($2,'hex')::uuid
         AND c.created_xact_id=r.created_xact_id)",
    ).bind(&step.key).bind(blood.as_slice()).bind(wrong.as_slice()).fetch_one(&harness.pool).await?;
    assert!(settled);
    assert_eq!(burned_vial, !splash);
    Ok(())
}
