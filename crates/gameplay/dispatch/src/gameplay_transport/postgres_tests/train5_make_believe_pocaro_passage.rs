//! Exercise the original warehouse passage through the ordinary wire STEP owner.
use super::desert_earned_route_fixtures::walk_to;
use super::fixture::{Harness, debug, id, run};
use super::l6_paradox_native_fixtures::at;
use super::quest_world_callbacks_fixtures::{local, wire};
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::content::{NativeEntryStart, channel_content_pin::ChannelContentPin};
use crate::foundation::{GameSessionId, WorldId};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::map::{floor::current_teleport, overlay::TilePos};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::world_spatial::{
    CAPABILITY_PACED_MOVEMENT_V1, StepDirection, StepDisposition, decode_step_result_profile,
    encode_step_intent,
};

const CASE: &str = "train5_make_believe_pocaro_passage";
const QUEST: &str = "oteryn:quest.authored.make_believe_quest";
const TRACK: &str = "oteryn:quest-progress/make-believe/story";
const CALLBACK: &str = "oteryn:quest-callback/authored-make-believe-pocaro-approach";
const ORIGIN: Position = point(34066, 32482);
const FORWARD: Position = point(34066, 32483);
const LANDING: Position = point(34072, 32504);
const RETURN: Position = point(34069, 32503);
const RETURN_EAST: Position = point(34070, 32503);

const fn point(x: u16, y: u16) -> Position {
    Position { x, y, floor: -6 }
}

#[test]
fn train5_make_believe_pocaro_passage_uses_current_read_only_state_and_normal_return() -> TestResult
{
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(CASE, || {
        run(async |admin| {
            let world_id = WorldId::decode(&id(42)).map_err(debug)?;
            let (controller, activated) =
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                    world_id,
                    "content-1",
                )?;
            let generation = controller.active().ok_or("generation")?;
            let world = super::qc_pinned_world::crop(
                generation.native_gameplay().ok_or("native gameplay")?,
                ORIGIN,
                &[FORWARD, LANDING, RETURN],
            )?;
            let identity = generation.identity();
            let frame = world.frame_binding_digest(world_id);
            let start = NativeEntryStart {
                x: ORIGIN.x.into(),
                y: ORIGIN.y.into(),
                floor: -i16::from(ORIGIN.floor),
            };
            let cells = world
                .movement_cells(activated.qualified_room().movement_cells())
                .map_err(debug)?;
            let tile = |at: Position| TilePos {
                x: at.x,
                y: at.y,
                floor: at.floor,
            };
            assert_eq!(
                current_teleport(&cells, tile(RETURN)),
                Some(tile(ORIGIN)),
                "compiled World must carry the ordinary return"
            );
            for at in [ORIGIN, FORWARD, LANDING] {
                assert_eq!(
                    current_teleport(&cells, tile(at)),
                    None,
                    "compiled World must keep {at:?} inert"
                );
            }
            let pin = ChannelContentPin::from_activation(
                world_id,
                1,
                identity.server_artifact_digest(),
                identity.client_artifact_digest(),
                frame,
                world.map_revision_digest(),
                (start.x, start.y, start.floor),
            );
            let room = activated
                .qualified_room()
                .bundle_view(cells, frame, world.map_revision_digest(), start)
                .ok_or("warehouse bundle room")?;
            let mut deps = Dependencies::with_content(
                pin,
                room.clone(),
                crate::spell::cast::v1_spell_book().map_err(debug)?,
            )?;
            deps.combat_room = Some(room);
            deps.runtime
                .lock()
                .await
                .initialize_pinned_test_position(deps.actor, local(ORIGIN))
                .map_err(debug)?;
            let catalogue =
                oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                    .map_err(debug)?;
            let h = Harness::create_with_admission_seed(admin, CASE, false, false).await?;
            let fresh = super::prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = Some(generation);
            owner.quest_catalogue = Some(std::sync::Arc::new(catalogue.catalogue().clone()));
            let mut admitted = deps.admitted;
            admitted.first_entry = super::FirstEntryOutcome::Positioned;
            let fence = owner
                .current_quest_fence_durable(admitted.game_session_id)
                .await
                .map_err(debug)?
                .ok_or("current fence")?;
            deps.runtime
                .lock()
                .await
                .bind_attacker_lease(
                    deps.actor,
                    admitted.game_session_id,
                    crate::foundation::CharacterLease::new(
                        crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                            .map_err(debug)?,
                        fence.character_lease_generation,
                    )
                    .map_err(debug)?,
                )
                .map_err(debug)?;
            admitted.item_fence = Some(fence.item_fence());
            sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
                .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
            sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
                .bind(id(42).as_slice()).bind(id(43).as_slice())
                .bind(identity.server_artifact_digest().as_slice())
                .bind(identity.client_artifact_digest().as_slice())
                .bind(frame.as_slice()).execute(&h.pool).await?;
            // Ordinary STEP reads equipment even when the actor carries nothing.
            h.root
                .initialize_admission_equipment(
                    &authority,
                    &h.node,
                    &fence.item_fence(),
                    identity.server_artifact_digest(),
                    fresh.operation(),
                )
                .await
                .map_err(debug)?;
            owner.admit_progression_session(&mut admitted).await;
            deps.initialize(&owner).await;
            owner.admit_quest_session(&admitted).await;
            admitted.continuity.selected_capabilities =
                crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                    owner.offered_capabilities(),
                    &[4, 6, 11, CAPABILITY_PACED_MOVEMENT_V1, 15, 18],
                )
                .ok_or("paced STEP capabilities")?;

            let callback = owner
                .callback_content()
                .iter()
                .find(|row| row.key == CALLBACK)
                .ok_or("embedded Pocaro STEP missing; apply the authored callback first")?;
            assert!(callback.is_read_only() && callback.return_on_failure);
            assert_eq!(callback.selector.position, Some(FORWARD));
            assert_eq!(callback.teleport, Some(LANDING));
            let hash = catalogue
                .catalogue()
                .definition_hash(QUEST)
                .ok_or("quest definition")?;
            let hash = oteryn_world_bundle::npc::hex(&hash);
            exercise(
                &h,
                &mut owner,
                &mut admitted,
                fence.character_id.as_bytes(),
                &hash,
            )
            .await?;
            println!("POSTGRES_CASE_COMPLETED {CASE}");
            Ok(())
        })
    })
}

async fn exercise(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    character: &[u8],
    hash: &str,
) -> TestResult {
    let absent = quest_rows(h, character).await?;
    assert!(
        absent.is_empty(),
        "fresh character has no Make Believe state"
    );
    step_to(owner, admitted, StepDirection::South, ORIGIN, 2).await?;
    assert_eq!(quest_rows(h, character).await?, absent);

    super::qc_pinned_world::seed_saved_progress(h, owner, admitted, QUEST, hash, TRACK, 2).await?;
    let admitted_rows = quest_rows(h, character).await?;
    assert_eq!(admitted_rows.len(), 2, "one admitted track and quest pin");
    let blocker = {
        let mut runtime = owner.runtime.lock().await;
        let other = GameSessionId::decode(&id(211)).map_err(debug)?;
        let reservation = runtime.reserve_fresh_session(other).map_err(debug)?;
        let other = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(other, local(LANDING))
            .map_err(debug)?;
        other
    };
    step_to(owner, admitted, StepDirection::South, ORIGIN, 2).await?;
    assert_eq!(quest_rows(h, character).await?, admitted_rows);
    {
        let mut runtime = owner.runtime.lock().await;
        assert_eq!(
            runtime
                .read_actor_position(blocker)
                .map_err(debug)?
                .position(),
            local(LANDING)
        );
        runtime.remove_test_actor(blocker).map_err(debug)?;
    }

    step_to(owner, admitted, StepDirection::South, LANDING, 2).await?;
    assert_eq!(quest_rows(h, character).await?, admitted_rows);
    walk_to(owner, admitted, RETURN_EAST).await?;
    step_to(owner, admitted, StepDirection::West, ORIGIN, 1).await?;
    assert_eq!(quest_rows(h, character).await?, admitted_rows);

    step_to(owner, admitted, StepDirection::South, LANDING, 2).await?;
    assert_eq!(quest_rows(h, character).await?, admitted_rows);

    // Revoke the saved grant without refreshing the in-memory quest copy.
    // The single-source callback must re-read authority even after successful trips.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let changed = sqlx::query(
        "UPDATE game_character_quest_tracks SET value=1
         WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2 AND track_key=$3 AND value=2",
    )
    .bind(character)
    .bind(QUEST)
    .bind(TRACK)
    .execute(&mut *tx)
    .await?;
    assert_eq!(changed.rows_affected(), 1);
    tx.commit().await?;
    let revoked = quest_rows(h, character).await?;
    assert_ne!(revoked, admitted_rows);
    walk_to(owner, admitted, RETURN_EAST).await?;
    step_to(owner, admitted, StepDirection::West, ORIGIN, 1).await?;
    assert_eq!(quest_rows(h, character).await?, revoked);
    step_to(owner, admitted, StepDirection::South, ORIGIN, 2).await?;
    assert_eq!(quest_rows(h, character).await?, revoked);
    Ok(())
}

async fn quest_rows(h: &Harness, character: &[u8]) -> TestResult<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT row_text FROM (
           SELECT to_jsonb(s)::text AS row_text FROM game_character_quest_states s
            WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2
           UNION ALL
           SELECT to_jsonb(t)::text FROM game_character_quest_tracks t
            WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2
           UNION ALL
           SELECT to_jsonb(r)::text FROM game_character_quest_receipts r
            WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2
         ) AS rows ORDER BY row_text",
    )
    .bind(character)
    .bind(QUEST)
    .fetch_all(&h.pool)
    .await?)
}

async fn step_to(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    direction: StepDirection,
    destination: Position,
    revisions: u64,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let before = owner
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?;
    owner.clock_origin -= std::time::Duration::from_secs(2);
    let command = admitted.continuity.next_command_id;
    let reply = wire(owner, admitted, command, 1, encode_step_intent(direction)).await?;
    assert_eq!(
        decode_step_result_profile(&reply, true, false)
            .map_err(debug)?
            .disposition,
        StepDisposition::Moved
    );
    assert_eq!(
        at(owner, admitted).await?,
        destination,
        "STEP {direction:?} from {before:?}"
    );
    let after = owner
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?;
    // Refusal must visit the ordinary pad and roll back, rather than fail at collision.
    assert_eq!(after.revision(), before.revision() + revisions);
    Ok(())
}
