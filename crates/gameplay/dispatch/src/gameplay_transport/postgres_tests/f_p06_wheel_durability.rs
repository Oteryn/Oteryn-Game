//! P06 allocation refusals, lost replies, and dedication through the composed owner.
use super::atelier_fixtures::fixture as atelier_fixture;
use super::fixture::{Harness, debug, id, run};
use super::{
    Dependencies, TestResult,
    house_transfer_fixtures::{RecoverySource, prepare_owned_session_request, resume_same_session},
    prepare_current_session,
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::{ExactActorRef, GameSessionId, MessageType, decode_wire_envelope};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority,
    IDLE_LIVENESS, serve_admitted,
};
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use crate::gameplay_transport::{ComposedFreshAdmission, item_fence_of};
use oteryn_gameplay_progression::wheel_gem_data::WheelGemData;
use oteryn_protocol_oteryn::wheel as wire;
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, encode_client_command,
};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[derive(Clone, Copy)]
enum Case {
    Malformed,
    OverBudget,
    LostReply,
    Dedication {
        blue: u16,
        purple: u16,
        health: u32,
        mana: u32,
    },
}

fn with_postgres(name: &str, checks: impl FnOnce() -> TestResult + Send + 'static) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || checks().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "P06 PostgreSQL thread panic")??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

#[test]
fn wheel_rejects_unknown_operation_without_mutation() -> TestResult {
    with_postgres("wheel_rejects_unknown_operation_without_mutation", || {
        scenario(51, "sorcerer", Case::Malformed)
    })
}

#[test]
fn wheel_refuses_a_point_over_earned_budget_without_mutation() -> TestResult {
    with_postgres(
        "wheel_refuses_a_point_over_earned_budget_without_mutation",
        || scenario(51, "sorcerer", Case::OverBudget),
    )
}

#[test]
fn wheel_replays_lost_save_reply_after_owner_restart_without_second_revision() -> TestResult {
    with_postgres(
        "wheel_replays_lost_save_reply_after_owner_restart_without_second_revision",
        || scenario(51, "sorcerer", Case::LostReply),
    )
}

#[test]
fn wheel_persists_reference_budget_and_applies_exact_vocation_dedication() -> TestResult {
    with_postgres(
        "wheel_persists_reference_budget_and_applies_exact_vocation_dedication",
        || {
            // Crystal 201189f8 src/creatures/players/wheel/player_wheel.cpp:2075-2085,2122-2134
            // and config.lua.dist:280:
            // level 51 opens the Wheel and one point is earned per level above 50.
            // Crystal 201189f8 src/io/io_wheel.cpp:798-829: blue gives vocation mana,
            // purple gives vocation health. These allocations are below Revelation thresholds.
            for (level, vocation, blue, purple, health, mana) in [
                (51, "sorcerer", 1, 0, 0, 6),
                (75, "sorcerer", 25, 0, 0, 150),
                (100, "paladin", 29, 21, 42, 87),
                (150, "knight", 50, 50, 150, 50),
            ] {
                scenario(
                    level,
                    vocation,
                    Case::Dedication {
                        blue,
                        purple,
                        health,
                        mana,
                    },
                )?;
            }
            Ok(())
        },
    )
}

fn scenario(level: i64, vocation: &str, case: Case) -> TestResult {
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "f_p06_wheel", true, false).await?;
        let recovery = if matches!(case, Case::LostReply) {
            Some(RecoverySource::start(&h).await?)
        } else {
            None
        };
        let admission_request = if recovery.is_some() {
            prepare_owned_session_request(&h).await?
        } else {
            prepare_current_session(&h).await?
        };
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_source(
                world,
                "content-1",
                Some(include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
                ))),
            )?;
        super::tutorial_vitals_fixture::publish_native_activation(&h, &pin).await?;
        let room = pin.qualified_room().clone();
        let start = room.entry_start();
        let channel_pin = ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            room.map_revision_digest(),
            (start.x, start.y, start.floor),
        );
        let deps = Dependencies::with_content(
            channel_pin,
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
        h.root
            .latch_premium_activation(
                &activation.activation_id,
                activation.switch_over_us,
                activation.switch_over_us + 60_000_000,
            )
            .await
            .map_err(debug)?;
        let gate = SpellPremiumCoordinator::new(
            consumer,
            Some(clock),
            Some(activation),
            Some(h.root.clone()),
        );
        let data = WheelGemData::embedded().map_err(debug)?;
        let ruleset = Arc::new(
            crate::durability::character_wheel::WheelRuleset::from_catalogue(
                data.revision(),
                data.wheel(),
            )
            .map_err(debug)?,
        );
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = controller.active();
        owner.wheel_ruleset = Some(Arc::clone(&ruleset));
        owner.premium_coordinator = Some(&gate);
        owner.rooms = crate::gameplay_transport::composed_test_owner::test_rooms(Some(&deps.room), Some(&deps.room));
        let session = deps.admitted.game_session_id;
        owner.admit_premium(id(40), session);
        atelier_fixture::eligible_at_level(&h.pool, level).await?;
        if vocation != "sorcerer" {
            // Adjust the historical vocation fixture and its matching build receipt.
            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            sqlx::query("UPDATE game_character_build_state SET vocation=$1 WHERE character_id=encode($2,'hex')::uuid")
                .bind(vocation).bind(id(41).as_slice()).execute(&mut *tx).await?;
            sqlx::query("UPDATE game_character_build_receipts SET vocation_after=$1 WHERE character_id=encode($2,'hex')::uuid")
                .bind(vocation).bind(id(41).as_slice()).execute(&mut *tx).await?;
            tx.commit().await?;
        }
        let purchase = atelier_fixture::prepare(&h).await?;
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(|_| "fence")?
            .ok_or("fence")?;
        let outcome = owner
            .revision_sequencer
            .acquire(fence.character_id)
            .await
            .commit_npc_purchase(&h.root, &authority, &h.node, fence, purchase, &gate)
            .await
            .map_err(debug)?;
        assert!(matches!(
            outcome,
            crate::durability::npc_purchase::PurchaseOutcome::Committed(_)
        ));
        super::tutorial_vitals_fixture::native_asset_revisions(
            &h,
            controller
                .active()
                .ok_or("active native Wheel generation")?,
        )
        .await?;
        super::tutorial_vitals_fixture::admit(&owner, &deps, &admission_request).await?;
        assert!(
            owner
                .refresh_and_apply_spell_access(deps.actor, session)
                .await
                .premium_gate()
                .premium_current()
        );
        owner.admit_wheel_session(session).await;
        let (current, _) =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(session)
                .await?;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = item_fence_of(current);
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[wire::CAPABILITY_WHEEL_ALLOCATION_V1],
        )
        .ok_or("Wheel capability")?;

        let baseline = owner
            .observe_actor_vitals(deps.actor, session)
            .await
            .ok_or("base vitals")?;
        let initial = stored(&h).await?;
        assert_eq!((initial.1, initial.2, initial.3), (None, 0, 0));
        assert!(initial.4.is_empty());
        let mut points = [0; 36];
        points[20] = 1;
        if let Case::Dedication { blue, purple, .. } = case {
            points[20] = blue;
            points[21] = purple;
            assert_eq!(
                points.iter().map(|points| i64::from(*points)).sum::<i64>(),
                level - 50
            );
        }
        if matches!(case, Case::OverBudget) {
            points[21] = 1;
        }
        let mut payload = wire::encode_wheel_request(&wire::WheelAllocationRequest {
            action: 1,
            occurrence: id(160),
            expected_revision: 0,
            points,
            vessels: None,
        })
        .map_err(debug)?;
        if matches!(case, Case::Malformed) {
            assert_eq!(payload[..2], [8, 1]);
            payload[1] = 3;
        }

        let expected = |refused, revision, points| -> TestResult<_> {
            Ok((
                CommandStatus::Accepted,
                wire::encode_wheel_reply(&wire::WheelAllocationReply {
                    refused,
                    revision,
                    points,
                    vessels: None,
                })
                .map_err(debug)?,
            ))
        };

        match case {
            Case::Malformed | Case::OverBudget => {
                let result = exchange(&owner, &mut admitted, &payload, true)
                    .await?
                    .ok_or("refusal reply")?;
                if matches!(case, Case::Malformed) {
                    assert_eq!(result.0, CommandStatus::Rejected);
                } else {
                    assert_eq!(result, expected(true, 0, [0; 36])?);
                }
                assert_eq!(stored(&h).await?, initial);
                assert_eq!(
                    live_vitals(&owner, deps.actor, session).await,
                    Some(baseline)
                );
                drop(owner);
            }
            Case::LostReply => {
                owner.states.command_ingress.admit(session);
                exchange(&owner, &mut admitted, &payload, false).await?;
                let committed = stored(&h).await?;
                assert_ne!(committed.0, initial.0);
                assert_eq!((committed.1, committed.2, committed.3), (Some(1), 1, 0));
                let allocated = owner
                    .observe_actor_vitals(deps.actor, session)
                    .await
                    .ok_or("allocated vitals")?
                    .1;
                assert_eq!(committed.4, [1]);
                let old = admitted;
                assert!(owner.states.command_ingress.resumable(&old));
                let channel = Arc::clone(&owner.states);
                let rooms = owner.rooms.clone();
                drop(owner);

                let mut restarted = deps.owner(&h, &authority);
                // Keep the Channel's transport continuity. The rebuilt Wheel owner
                // starts without a cached allocation and must read it from PostgreSQL.
                restarted.states = channel;
                assert!(
                    restarted
                        .states
                        .wheel_sessions
                        .lock()
                        .map_err(|_| "Wheel projection lock")?
                        .remove(&session)
                        .flatten()
                        .is_some()
                );
                restarted.active_generation = controller.active();
                restarted.wheel_ruleset = Some(Arc::clone(&ruleset));
                restarted.premium_coordinator = Some(&gate);
                restarted.rooms = rooms;
                restarted.evidence = &recovery.as_ref().ok_or("recovery source")?.evidence;
                // The replacement owner handles the disconnected transport after the
                // Save reply is discarded. Its native loss path publishes resume readiness.
                assert_eq!(
                    restarted
                        .lose_control(old, std::time::Duration::ZERO, None)
                        .await,
                    ControlLossResult::Recorded
                );
                let token = RecoverySource::token(92)?;
                let mut resumed = resume_same_session(
                    &restarted,
                    session,
                    &token,
                    92,
                    &[wire::CAPABILITY_WHEEL_ALLOCATION_V1],
                )
                .await?;
                assert_eq!(resumed.game_session_id, old.game_session_id);
                let resumed_actor = resumed.runtime_actor.ok_or("resumed actor")?;
                assert_eq!(
                    resumed.continuity.connection_generation,
                    old.continuity.connection_generation + 1
                );
                restarted.admit_premium(id(40), session);
                restarted.admit_wheel_session(session).await;
                let before_replay = stored(&h).await?;
                assert_eq!(
                    (before_replay.1, before_replay.2, before_replay.3),
                    (Some(1), 1, 0)
                );
                let mut stale = resumed;
                stale.item_fence = old.item_fence;
                let mut replacement = [0; 36];
                replacement[21] = 1;
                let stale_payload = wire::encode_wheel_request(&wire::WheelAllocationRequest {
                    action: 1,
                    occurrence: id(161),
                    expected_revision: 1,
                    points: replacement,
                    vessels: None,
                })
                .map_err(debug)?;
                assert!(matches!(
                    restarted
                        .wheel_allocation_command(
                            stale,
                            wire::COMMAND_TYPE_WHEEL_ALLOCATION,
                            &stale_payload
                        )
                        .await,
                    crate::gameplay_transport::wheel_allocation::WheelAllocationReply::Rejected
                ));
                assert_eq!(stored(&h).await?, before_replay);
                let reloaded = restarted
                    .observe_actor_vitals(resumed_actor, session)
                    .await
                    .ok_or("reloaded vitals")?;
                assert_eq!(
                    (reloaded.1.max_health, reloaded.1.max_mana),
                    (allocated.max_health, allocated.max_mana)
                );
                assert_eq!(
                    exchange(&restarted, &mut resumed, &payload, true).await?,
                    Some(expected(false, 1, points)?)
                );
                assert_eq!(stored(&h).await?, before_replay);
                assert_eq!(
                    live_vitals(&restarted, resumed_actor, session).await,
                    Some(reloaded)
                );
            }
            Case::Dedication { health, mana, .. } => {
                let accepted = exchange(&owner, &mut admitted, &payload, true)
                    .await?
                    .ok_or("allocation reply")?;
                assert_eq!(accepted, expected(false, 1, points)?);
                let stored = h
                    .root
                    .read_character_wheel(&authority, fence.character_id, ruleset)
                    .await
                    .map_err(debug)?;
                assert_eq!(stored.wheel_revision, 1);
                assert_eq!(stored.slots.points(), &points);
                let after = live_vitals(&owner, deps.actor, session)
                    .await
                    .ok_or("applied dedication")?
                    .1;
                assert_eq!(
                    (after.max_health, after.max_mana),
                    (baseline.1.max_health + health, baseline.1.max_mana + mana),
                    "reference dedication at level {level} for {vocation}"
                );
                drop(owner);
            }
        }
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

async fn live_vitals(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
) -> Option<crate::gameplay_transport::spell_cooldowns::Vitals> {
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    crate::gameplay_transport::actor_spell::observe_vitals(&runtime, &states, actor, session)
}

async fn stored(h: &Harness) -> TestResult<(String, Option<i64>, i64, i64, Vec<i16>)> {
    Ok(sqlx::query_as(
        "SELECT character_revision::text,
          (SELECT wheel_revision::bigint FROM game_character_wheel_state WHERE character_id=roots.character_id),
          (SELECT count(*) FROM game_character_wheel_receipts WHERE character_id=roots.character_id),
          (SELECT count(*) FROM game_character_vessel_refusal_receipts WHERE character_id=roots.character_id),
          ARRAY(SELECT points FROM game_character_wheel_slots WHERE character_id=roots.character_id ORDER BY slot LIMIT 36)
         FROM game_character_roots AS roots WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

async fn exchange(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    payload: &[u8],
    read_reply: bool,
) -> TestResult<Option<(CommandStatus, Vec<u8>)>> {
    let command_id = admitted.continuity.next_command_id;
    let frame = encode_client_command(
        admitted.continuity.connection_generation,
        &ClientCommandValue {
            command_id,
            command_type: wire::COMMAND_TYPE_WHEEL_ALLOCATION,
            payload,
        },
    )
    .map_err(debug)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    client
        .write_all(&(frame.len() as u32).to_be_bytes())
        .await?;
    client.write_all(&frame).await?;
    client.shutdown().await?;
    let end = Box::pin(serve_admitted(&mut server, *admitted, owner, IDLE_LIVENESS)).await;
    drop(server);
    if let ConnectionEnd::AdmittedThenDisconnected(current)
    | ConnectionEnd::AdmittedThenClosed(current, _) = end
    {
        *admitted = current;
    }
    if !read_reply {
        // The write half closed after sending Save. Discard the unread server reply.
        return Ok(None);
    }
    let mut output = Vec::new();
    client.read_to_end(&mut output).await?;
    let mut cursor = 0;
    while cursor < output.len() {
        let length = u32::from_be_bytes(output[cursor..cursor + 4].try_into()?) as usize;
        let envelope =
            decode_wire_envelope(&output[cursor + 4..cursor + 4 + length]).map_err(debug)?;
        cursor += 4 + length;
        if envelope.message_type() == MessageType::CommandResult {
            let reply = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(reply.command_id, command_id);
            return Ok(Some((reply.status, reply.payload.to_vec())));
        }
    }
    Err(format!("missing Wheel reply: {end:?}").into())
}
