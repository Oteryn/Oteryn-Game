use std::sync::Arc;

use oteryn_gameplay_progression::atelier::{AtelierState, GemQuality};
use oteryn_gameplay_progression::wheel_gem_data::WheelGemData;
use oteryn_protocol_oteryn::{self as protocol, atelier as wire, wheel as wheel_wire};
use tokio::io::AsyncWriteExt;

use super::atelier_fixtures::fixture as atelier_fixture;
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, antidup, prepare_current_session, tutorial_vitals_fixture};
use crate::durability::character_wheel::WheelRuleset;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::npc_purchase::PurchaseOutcome;
use crate::foundation::WorldId;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS,
    serve_admitted,
};
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use crate::gameplay_transport::{ComposedFreshAdmission, item_fence_of, tcp_tls};

#[derive(Clone, Copy)]
enum Case {
    MaxGrade,
    MigrationPending,
    InVessel,
    LostReshapeAck,
    RevealDraw,
}

#[test]
fn max_grade_refuses_upgrade_without_changing_custody() -> TestResult {
    check(
        "max_grade_refuses_upgrade_without_changing_custody",
        Case::MaxGrade,
    )
}

#[test]
fn pending_ruleset_migration_refuses_upgrade_without_changing_custody() -> TestResult {
    check(
        "pending_ruleset_migration_refuses_upgrade_without_changing_custody",
        Case::MigrationPending,
    )
}

#[test]
fn socketed_gem_refuses_dismantle_without_changing_custody() -> TestResult {
    check(
        "socketed_gem_refuses_dismantle_without_changing_custody",
        Case::InVessel,
    )
}

#[test]
fn reshape_recovers_lost_ack_after_lease_supersession_without_another_charge() -> TestResult {
    check(
        "reshape_recovers_lost_ack_after_lease_supersession_without_another_charge",
        Case::LostReshapeAck,
    )
}

#[test]
fn greater_reveal_draws_uniform_vocation_pools_in_modifier_order() -> TestResult {
    check(
        "greater_reveal_draws_uniform_vocation_pools_in_modifier_order",
        Case::RevealDraw,
    )
}

fn check(name: &'static str, case: Case) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || scenario(case).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| format!("{name} panicked"))??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

fn scenario(case: Case) -> TestResult {
    run(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "p07_refusals", true, false).await?;
        let admission_request = prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = WorldId::decode(&id(42)).map_err(debug)?;
        let (generation, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                world,
                "content-1",
            )?;
        let (channel_pin, room) = if matches!(case, Case::LostReshapeAck) {
            bundle_room(&h, &pin, world).await?
        } else {
            tutorial_vitals_fixture::publish_native_activation(&h, &pin).await?;
            let room = pin.qualified_room().clone();
            (pin.into_channel_parts().0, room)
        };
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
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = generation.active();
        owner.wheel_ruleset = Some(Arc::new(
            WheelRuleset::from_catalogue(data.revision(), data.wheel()).map_err(debug)?,
        ));
        owner.premium_coordinator = Some(&gate);
        owner.rooms = crate::gameplay_transport::composed_test_owner::test_rooms(Some(&deps.room), Some(&deps.room));
        if matches!(case, Case::LostReshapeAck) {
            owner.movement_cells = deps.room.movement_cells().into();
            assert!(owner.bundle_map().is_some());
        }
        let session = deps.admitted.game_session_id;
        owner.admit_premium(id(40), session);
        atelier_fixture::eligible(&h.pool).await?;
        let purchase = atelier_fixture::prepare(&h).await?;
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(debug)?
            .ok_or("Atelier fence")?;
        let outcome = owner
            .revision_sequencer
            .acquire(fence.character_id)
            .await
            .commit_npc_purchase(&h.root, &authority, &h.node, fence, purchase, &gate)
            .await
            .map_err(debug)?;
        assert!(matches!(outcome, PurchaseOutcome::Committed(_)));
        atelier_fixture::paid_assets(&h).await?;
        if matches!(case, Case::InVessel) {
            atelier_fixture::higher_level(&h).await?;
        }
        tutorial_vitals_fixture::native_asset_revisions(
            &h,
            generation.active().ok_or("active native generation")?,
        )
        .await?;
        tutorial_vitals_fixture::admit(&owner, &deps, &admission_request).await?;
        owner.admit_wheel_session(session).await;

        let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(session)
            .await?;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let lease = current.current_character_lease();
        admitted.item_fence = item_fence_of(current);
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[wire::CAPABILITY_WHEEL_ALLOCATION_V1],
        )
        .ok_or("Wheel capability")?;

        if matches!(case, Case::LostReshapeAck) {
            deps.runtime
                .lock()
                .await
                .bind_attacker_lease(deps.actor, session, lease)
                .map_err(debug)?;
            admitted.continuity.selected_capabilities =
                crate::gameplay_transport::connection::fresh_capability_selection(
                    &owner,
                    &[
                        wire::CAPABILITY_WHEEL_ALLOCATION_V1,
                        wire::v2::CAPABILITY_GEM_ATELIER_V2,
                    ],
                )
                .await
                .ok_or("reshape capabilities")?;
            assert!(
                admitted
                    .continuity
                    .selected_capabilities
                    .contains(wire::v2::CAPABILITY_GEM_ATELIER_V2)
            );
            lost_ack(&h, &mut owner, admitted).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        if matches!(case, Case::RevealDraw) {
            reveal_draw(&h, &mut owner, &mut admitted).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }

        let state: AtelierState = serde_json::from_value(
            sqlx::query_scalar("SELECT state_json FROM game_character_atelier_state")
                .fetch_one(&h.pool)
                .await?,
        )?;
        let gem = state
            .gems
            .values()
            .find(|gem| gem.quality == GemQuality::Regular)
            .ok_or("Regular gem")?;
        let gem_id = gem.id.to_be_bytes();
        let mod_id = *gem.mods.first().ok_or("basic modifier")?;
        let mut revision = state.revision;
        let mutation = match case {
            Case::LostReshapeAck | Case::RevealDraw => return Err("expected a refusal case".into()),
            Case::InVessel => {
                let mut points = [0; 36];
                for (index, slot) in data.wheel()["topology"]
                    .as_array()
                    .ok_or("Wheel topology")?
                    .iter()
                    .enumerate()
                {
                    if slot["domain"] == "green" {
                        points[index] =
                            u16::try_from(slot["capacity"].as_u64().ok_or("slot capacity")?)?;
                    }
                }
                points[20] = 50;
                points[21] = 50;
                let payload =
                    wheel_wire::encode_wheel_request(&wheel_wire::WheelAllocationRequest {
                        action: 1,
                        occurrence: id(180),
                        expected_revision: 0,
                        points,
                        vessels: Some([Some(gem_id), None, None, None]),
                    })
                    .map_err(debug)?;
                let reply = command(
                    &owner,
                    &mut admitted,
                    wheel_wire::COMMAND_TYPE_WHEEL_ALLOCATION,
                    &payload,
                )
                .await?;
                let reply = wheel_wire::decode_wheel_reply(&reply).map_err(debug)?;
                assert!(!reply.refused);
                assert!(
                    reply
                        .vessels
                        .ok_or("socketed vessels")?
                        .contains(&Some(gem_id))
                );
                next_action(&mut owner)?;
                wire::Mutation::Dismantle { gem: gem_id }
            }
            Case::MaxGrade | Case::MigrationPending => {
                let upgrades = if matches!(case, Case::MaxGrade) { 3 } else { 1 };
                for grade in 1..=upgrades {
                    let reply = mutate(
                        &owner,
                        &mut admitted,
                        revision,
                        170 + grade,
                        wire::Mutation::GradeUp { kind: 0, mod_id },
                    )
                    .await?;
                    assert!(
                        !reply.refused,
                        "funded upgrade to grade {grade} must commit"
                    );
                    assert_eq!(reply.revision, revision + 1);
                    assert!(reply.grades.iter().any(|entry| entry.kind == 0
                        && entry.mod_id == mod_id
                        && entry.grade == grade));
                    revision = reply.revision;
                    next_action(&mut owner)?;
                }
                if matches!(case, Case::MigrationPending) {
                    // Restore a board written under a previous ruleset. Normal writes require
                    // the receipt from the same transaction, so seed only this historical field.
                    let mut tx = h.pool.begin().await?;
                    sqlx::query("SET LOCAL session_replication_role=replica")
                        .execute(&mut *tx)
                        .await?;
                    assert_eq!(sqlx::query("UPDATE game_character_atelier_state SET state_json = jsonb_set(state_json, '{grade_ruleset_revision}', to_jsonb('previous-ruleset'::text))")
                        .execute(&mut *tx).await?.rows_affected(), 1);
                    tx.commit().await?;
                }
                wire::Mutation::GradeUp { kind: 0, mod_id }
            }
        };

        let before = antidup::totals(&h.pool).await?;
        let reply = mutate(&owner, &mut admitted, revision, 181, mutation).await?;
        assert!(reply.refused);
        assert_eq!(reply.revision, revision);
        assert_eq!(antidup::totals(&h.pool).await?, before);
        let fees: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_item_fee_burns WHERE cause_occurrence_id = encode($1,'hex')::uuid",
        ).bind(id(181).as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(fees, 0);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

fn next_action(owner: &mut ComposedFreshAdmission<'_, '_, '_>) -> TestResult {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_millis(490))
        .ok_or("next fresh action time")?;
    Ok(())
}

async fn mutate(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    revision: u64,
    marker: u8,
    mutation: wire::Mutation,
) -> TestResult<wire::AtelierReply> {
    let payload = wire::encode_mutate(&wire::MutateRequest {
        occurrence: id(marker),
        expected_revision: revision,
        mutation,
    })
    .map_err(debug)?;
    let reply = command(owner, admitted, wire::COMMAND_TYPE_ATELIER_MUTATE, &payload).await?;
    wire::decode_reply(&reply).map_err(debug)
}

async fn command(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    kind: u32,
    payload: &[u8],
) -> TestResult<Vec<u8>> {
    let command_id = admitted.continuity.next_command_id;
    let frame = command_frame(*admitted, kind, payload)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    tcp_tls::write_frame(&mut client, &frame).await?;
    client.shutdown().await?;
    let end = Box::pin(serve_admitted(&mut server, *admitted, owner, IDLE_LIVENESS)).await;
    drop(server);
    if let ConnectionEnd::AdmittedThenDisconnected(current)
    | ConnectionEnd::AdmittedThenClosed(current, _) = &end
    {
        *admitted = *current;
    }
    while let Ok(frame) = tcp_tls::read_frame(&mut client).await {
        let envelope = protocol::decode_wire_envelope(&frame).map_err(debug)?;
        match envelope.message_type() {
            protocol::MessageType::CommandResult => {
                let result = protocol::decode_command_result(envelope.payload()).map_err(debug)?;
                assert_eq!(result.command_id, command_id);
                assert_eq!(result.status, protocol::CommandStatus::Accepted);
                return Ok(result.payload.to_vec());
            }
            protocol::MessageType::ProtocolError => {
                return Err(format!(
                    "Atelier command {kind}: {:?}",
                    protocol::decode_protocol_error(envelope.payload())
                )
                .into());
            }
            _ => {}
        }
    }
    Err(format!("Atelier command {kind} result missing: {end:?}").into())
}

fn command_frame(admitted: AdmittedSession, kind: u32, payload: &[u8]) -> TestResult<Vec<u8>> {
    protocol::encode_client_command(
        admitted.continuity.connection_generation,
        &protocol::ClientCommandValue {
            command_id: admitted.continuity.next_command_id,
            command_type: kind,
            payload,
        },
    )
    .map_err(debug)
}

async fn bundle_room(
    h: &Harness,
    pin: &crate::content::NativeEntryContentPin,
    world: WorldId,
) -> TestResult<(
    crate::foundation::ChannelContentPin,
    crate::content::QualifiedNativeEntryRoom,
)> {
    let map = crate::map::spell_tiles::tests::movement_arena::world();
    let entry = pin.qualified_room();
    let cells = map.movement_cells(entry.movement_cells()).map_err(debug)?;
    let start = crate::content::NativeEntryStart {
        x: 100,
        y: 100,
        floor: 7,
    };
    let room = entry
        .bundle_view(
            cells,
            map.frame_binding_digest(world),
            map.map_revision_digest(),
            start,
        )
        .ok_or("bundle room")?;
    let channel_pin = crate::foundation::ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::text::numeric,NULL,$4,$5,$6)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.activation_sequence().to_string())
        .bind(pin.identity().server_artifact_digest().as_slice())
        .bind(pin.identity().client_artifact_digest().as_slice())
        .bind(room.frame_binding().digest().as_slice()).execute(&h.pool).await?;
    Ok((channel_pin, room))
}

async fn lost_ack(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
) -> TestResult {
    use crate::gameplay_transport::connection::{
        ControllerBinding, LogoutReply, SessionContinuity,
    };
    use wire::v2;

    let bytes = command(owner, &mut admitted, v2::COMMAND_TYPE_ATELIER_V2_QUERY, &[]).await?;
    let before = v2::decode_reply(&bytes).map_err(debug)?;
    assert!(before.premium && before.in_temple && !before.refused);
    let gem = before
        .gems
        .iter()
        .find(|gem| gem.quality == 1)
        .ok_or("Regular gem")?;
    let request = v2::ReshapeRequest {
        occurrence: id(180),
        expected_revision: before.revision,
        gem: gem.id,
        position: 1,
    };
    let payload = v2::encode_reshape(&request).map_err(debug)?;
    let kind = v2::COMMAND_TYPE_ATELIER_V2_RESHAPE;
    // Capture the reply payloads consumed by the client regression on request.
    let capture = std::env::var_os("OTERYN_P07_CAPTURE_DIR").map(std::path::PathBuf::from);
    if let Some(directory) = &capture {
        let stale = v2::encode_reshape(&v2::ReshapeRequest {
            occurrence: id(179),
            expected_revision: before.revision + 1,
            ..request
        })
        .map_err(debug)?;
        let refused = command(owner, &mut admitted, kind, &stale).await?;
        let reply = v2::decode_reply(&refused).map_err(debug)?;
        assert!(reply.refused);
        assert_eq!(reply.revision, before.revision);
        std::fs::write(directory.join("current.bin"), &bytes)?;
        std::fs::write(directory.join("refused.bin"), refused)?;
        next_action(owner)?;
    }
    let fragment_quantity = || async {
        sqlx::query_scalar::<_, i64>("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
            .bind(id(229).as_slice()).fetch_one(&h.pool).await
    };
    let fragments_before = fragment_quantity().await?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let first_frame = command_frame(admitted, kind, &payload)?;
    let serving = Box::pin(serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS));
    let cut = async {
        tcp_tls::write_frame(&mut client, &first_frame).await?;
        // Observe the committed receipt through an independent PG connection.
        // The peer reads zero reply bytes and closes at this boundary.
        loop {
            let committed: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM game_character_atelier_receipts WHERE occurrence=encode($1,'hex')::uuid AND kind='RESHAPE')",
            ).bind(request.occurrence.as_slice()).fetch_one(&h.pool).await?;
            if committed {
                break;
            }
            tokio::task::yield_now().await;
        }
        drop(client);
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, cut) = tokio::time::timeout(std::time::Duration::from_secs(30), async {
        tokio::join!(serving, cut)
    })
    .await?;
    cut?;
    let (ConnectionEnd::AdmittedThenDisconnected(incumbent)
    | ConnectionEnd::AdmittedThenClosed(incumbent, _)) = end
    else {
        return Err(format!("old transport did not close after commit: {end:?}").into());
    };
    assert_eq!(fragment_quantity().await?, fragments_before - 1);
    let durable = antidup::totals(&h.pool).await?;
    let paid_fee = || async {
        sqlx::query_scalar::<_, i64>(
            "SELECT fee_gold_units FROM game_item_fee_burns WHERE cause_occurrence_id=encode($1,'hex')::uuid",
        ).bind(request.occurrence.as_slice()).fetch_all(&h.pool).await
    };
    assert_eq!(paid_fee().await?, [125_000]);

    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(120))
        .ok_or("logout clock")?;
    assert_eq!(
        owner.logout_session(incumbent).await,
        LogoutReply::Result(protocol::logout::LogoutResult::Accepted)
    );
    let (session, login) = super::full_world_support::relogin_request(h).await?;
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await?;
    let transport = current.current_transport().ok_or("successor transport")?;
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        runtime.commit_fresh_session(reservation).map_err(debug)?
    };
    owner.admit_premium(id(40), session);
    let (first_entry, _, _) =
        Box::pin(owner.initialize_first_entry(&login, session, transport, actor)).await;
    assert!(matches!(
        first_entry,
        FirstEntryOutcome::Positioned | FirstEntryOutcome::Reconciled
    ));
    owner.admit_wheel_session(session).await;
    let fence = owner
        .current_quest_fence_durable(session)
        .await?
        .ok_or("successor fence")?;
    let old_fence = incumbent.item_fence.ok_or("incumbent fence")?;
    assert_ne!(session, incumbent.game_session_id);
    assert!(fence.character_lease_generation > old_fence.character_lease_generation);
    let mut successor = AdmittedSession {
        game_session_id: session,
        runtime_actor: Some(actor),
        first_entry,
        controller: Some(ControllerBinding {
            transport,
            account_id: id(40),
        }),
        item_fence: Some(fence.item_fence()),
        continuity: SessionContinuity {
            connection_generation: fence.connection_generation.get(),
            selected_capabilities: admitted.continuity.selected_capabilities,
            ..SessionContinuity::FRESH
        },
        ..admitted
    };

    let recovered = command(owner, &mut successor, kind, &payload).await?;
    if let Some(directory) = capture {
        std::fs::write(directory.join("recovered.bin"), &recovered)?;
    }
    let recovered = v2::decode_reply(&recovered).map_err(debug)?;
    assert!(!recovered.refused);
    assert_eq!(recovered.revision, before.revision + 1);
    let rerolled = recovered
        .gems
        .iter()
        .find(|candidate| candidate.id == gem.id)
        .ok_or("rerolled gem")?;
    assert_ne!(rerolled.modifiers[0], gem.modifiers[0]);
    assert_eq!(rerolled.modifiers[1..], gem.modifiers[1..]);
    assert_eq!(paid_fee().await?, [125_000]);
    assert_eq!(antidup::totals(&h.pool).await?, durable);

    let fresh = v2::encode_reshape(&v2::ReshapeRequest {
        occurrence: id(181),
        expected_revision: recovered.revision,
        ..request
    })
    .map_err(debug)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    tcp_tls::write_frame(&mut client, &command_frame(incumbent, kind, &fresh)?).await?;
    client.shutdown().await?;
    let end = Box::pin(serve_admitted(&mut server, incumbent, owner, IDLE_LIVENESS)).await;
    assert!(matches!(
        end,
        ConnectionEnd::AdmittedThenClosed(..) | ConnectionEnd::AdmittedThenDisconnected(..)
    ));
    let has_second_receipt: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_atelier_receipts WHERE occurrence=encode($1,'hex')::uuid)")
        .bind(id(181).as_slice()).fetch_one(&h.pool).await?;
    assert!(!has_second_receipt);
    assert_eq!(antidup::totals(&h.pool).await?, durable);
    Ok(())
}

async fn reveal_draw(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    let seeded = sqlx::query("UPDATE game_atelier_decision_root SET secret = $1 WHERE singleton")
        .bind([7_u8; 32].as_slice())
        .execute(&h.pool)
        .await?;
    assert_eq!(seeded.rows_affected(), 1);
    let board = command(owner, admitted, wire::COMMAND_TYPE_ATELIER_QUERY, &[]).await?;
    let mut revision = wire::decode_reply(&board).map_err(debug)?.revision;
    // Crystal 201189f8 player_wheel.cpp:1243–1250 and 4124–4129 select each
    // position uniformly and exclude the first Basic modifier from the second.
    // These golden draws use the Sorcerer catalogue pools and the pinned Game
    // decision profile. Occurrence 117 would repeat modifier 5 without exclusion.
    for (marker, expected) in [(117, [5, 24, 44]), (182, [48, 6, 47])] {
        let reply = mutate(
            owner,
            admitted,
            revision,
            marker,
            wire::Mutation::Reveal { quality: 2 },
        )
        .await?;
        assert!(!reply.refused);
        assert_eq!(reply.revision, revision + 1);
        let rolled = reply
            .gems
            .iter()
            .find(|gem| gem.id == id(marker))
            .ok_or("revealed gem")?;
        assert_eq!(rolled.modifiers, expected);
        let stored: AtelierState = serde_json::from_value(
            sqlx::query_scalar("SELECT state_json FROM game_character_atelier_state")
                .fetch_one(&h.pool)
                .await?,
        )?;
        assert_eq!(stored.gems[&u128::from_be_bytes(rolled.id)].mods, expected);
        revision = reply.revision;
        next_action(owner)?;
    }
    Ok(())
}
