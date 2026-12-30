//! W-2: framed commands -> composed owner -> fenced PostgreSQL -> durable allocation/reload.
use super::atelier_fixtures::fixture as atelier_fixture;
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::{MessageType, decode_wire_envelope};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS,
    serve_admitted,
};
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use crate::gameplay_transport::{ComposedFreshAdmission, SeamRooms, item_fence_of};
use oteryn_gameplay_progression::wheel_gem_data::WheelGemData;
use oteryn_protocol_oteryn::wheel as wire;
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, encode_client_command,
};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[path = "wheel_allocation/atelier_v2.rs"]
mod atelier_v2;
#[path = "wheel_allocation/capacity.rs"]
mod capacity;

async fn send(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    body: &[u8],
) -> TestResult<(CommandStatus, Vec<u8>)> {
    send_kind(owner, admitted, wire::COMMAND_TYPE_WHEEL_ALLOCATION, body).await
}

async fn send_kind(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    command_type: u32,
    body: &[u8],
) -> TestResult<(CommandStatus, Vec<u8>)> {
    let command = admitted.continuity.next_command_id;
    let frame = encode_client_command(
        admitted.continuity.connection_generation,
        &ClientCommandValue {
            command_id: command,
            command_type,
            payload: body,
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
    let mut output = Vec::new();
    client.read_to_end(&mut output).await?;
    if let ConnectionEnd::AdmittedThenDisconnected(current)
    | ConnectionEnd::AdmittedThenClosed(current, _) = &end
    {
        *admitted = *current;
    }
    let mut cursor = 0;
    while cursor < output.len() {
        let length = u32::from_be_bytes(output[cursor..cursor + 4].try_into()?) as usize;
        let envelope =
            decode_wire_envelope(&output[cursor + 4..cursor + 4 + length]).map_err(debug)?;
        cursor += 4 + length;
        if envelope.message_type() == MessageType::CommandResult {
            let reply = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(reply.command_id, command);
            return Ok((reply.status, reply.payload.to_vec()));
        }
    }
    Err(format!("Wheel result missing: {end:?}").into())
}

fn move_wheel_actor(
    runtime: &mut crate::foundation::ChannelRuntimeV1,
    actor: crate::foundation::ExactActorRef,
    x: i32,
    y: i32,
) -> TestResult {
    loop {
        let before = runtime.read_actor_position(actor).map_err(debug)?;
        let mut position = before.position();
        assert_eq!(position.floor, -5);
        if position.x != x {
            position.x += (x - position.x).signum();
        } else if position.y != y {
            position.y += (y - position.y).signum();
        } else {
            return Ok(());
        }
        runtime
            .borrow_movement_position()
            .commit_cardinal(before, position)
            .map_err(debug)?;
    }
}

fn next_fresh_wheel_action(owner: &mut ComposedFreshAdmission<'_, '_, '_>) -> TestResult {
    // Functional refusals below must reach their own rule, not the shared UI limit.
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_millis(490))
        .ok_or("next fresh Wheel action")?;
    Ok(())
}

fn reply(refused: bool, revision: u64, points: [u16; 36]) -> TestResult<(CommandStatus, Vec<u8>)> {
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
}

#[test]
fn wheel_allocation_postgres_real_dispatch_refusal_reset_and_relogin_allocation() -> TestResult {
    run_wheel_case(None)
}

#[test]
fn wheel_allocation_postgres_socket_refusals_replay_and_relogin() -> TestResult {
    run_wheel_case(Some(WheelExtensionCase::Socket))
}

#[test]
fn wheel_allocation_postgres_unsocket_refusals_replay_and_relogin() -> TestResult {
    run_wheel_case(Some(WheelExtensionCase::Unsocket))
}

#[test]
fn wheel_allocation_postgres_gift_trigger_snapshot_receipts_and_relogin() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run_wheel_case(Some(WheelExtensionCase::Gift))
}

#[test]
fn wheel_gift_status_preserves_active_vitals_across_busy_join() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    run_wheel_case(Some(WheelExtensionCase::GiftBusyJoin))
}

#[test]
fn wheel_allocation_postgres_atelier_v2_replace_vessel_accepts_refuses_and_replays() -> TestResult {
    run_wheel_case(Some(WheelExtensionCase::ReplaceVessel))
}

#[test]
fn wheel_allocation_postgres_capacity_uses_current_allocation_and_live_premium_at_commit()
-> TestResult {
    run_wheel_case(Some(WheelExtensionCase::Capacity))
}

#[test]
fn replace_vessel_refusal_replays_after_premium_restored() -> TestResult {
    check_vessel_refusal(false)
}

#[test]
fn replace_vessel_mismatch_keeps_wheel_query_available() -> TestResult {
    check_vessel_refusal(true)
}

fn check_vessel_refusal(mismatch: bool) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            scenario(
                Some(WheelExtensionCase::ReplaceVesselRefusal { mismatch }),
                None,
            )
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Replace Vessel refusal PostgreSQL thread panic")??;
    eprintln!("REPLACE_VESSEL_REFUSAL POSTGRES_CASE_COMPLETED");
    Ok(())
}

#[derive(Clone, Copy)]
enum WheelExtensionCase {
    Socket,
    Unsocket,
    Gift,
    GiftBusyJoin,
    Capacity,
    CapacityPublication { on_admission: bool },
    ReplaceVessel,
    ReplaceVesselRefusal { mismatch: bool },
}

#[derive(Clone, Copy, Debug)]
enum WheelCombatCase {
    Unlocked,
    Pve,
    Pvp,
    ProtectionZone,
}

#[test]
fn wheel_pz_postgres_removal_outside_temple_without_lock() -> TestResult {
    run_wheel_combat_case(WheelCombatCase::Unlocked)
}

#[test]
fn wheel_pz_postgres_removal_refused_until_pve_expires() -> TestResult {
    run_wheel_combat_case(WheelCombatCase::Pve)
}

#[test]
fn wheel_pz_postgres_removal_refused_until_pvp_expires() -> TestResult {
    run_wheel_combat_case(WheelCombatCase::Pvp)
}

#[test]
fn wheel_pz_postgres_removal_in_non_temple_pz_while_in_fight() -> TestResult {
    run_wheel_combat_case(WheelCombatCase::ProtectionZone)
}

fn run_wheel_combat_case(case: WheelCombatCase) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || scenario(None, Some(case)).map_err(|e| e.to_string()))?
        .join()
        .map_err(|_| "Wheel combat PostgreSQL thread panic")??;
    Ok(())
}

fn run_wheel_case(transition: Option<WheelExtensionCase>) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || scenario(transition, None).map_err(|e| e.to_string()))?
        .join()
        .map_err(|_| "Wheel live PostgreSQL thread panic")??;
    Ok(())
}

fn scenario(transition: Option<WheelExtensionCase>, combat: Option<WheelCombatCase>) -> TestResult {
    run(async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "wheel_live_dispatch", true, false).await?;
        let admission_request = prepare_current_session(&h).await?;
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
        let (consumer, clock, activation, mut denial) = purchase_fixture::current(id(40));
        h.root
            .latch_premium_activation(
                &activation.activation_id,
                activation.switch_over_us,
                activation.switch_over_us + 60_000_000,
            )
            .await
            .map_err(debug)?;
        // Only a known end of Premium removes installed Wheel bonuses; no evidence keeps them.
        denial.state = crate::durability::premium_fence::EntitlementState::Expired;
        denial.effective_until_us = denial.authority_issued_at_us;
        let unpaid = Arc::new(crate::premium::PremiumConsumer::default());
        unpaid.prove_for_test(denial);
        let free = SpellPremiumCoordinator::new(
            unpaid,
            Some(clock.clone()),
            Some(activation.clone()),
            Some(h.root.clone()),
        );
        let cold_gate = SpellPremiumCoordinator::new(
            Arc::clone(&consumer),
            Some(clock.clone()),
            Some(activation.clone()),
            Some(h.root.clone()),
        );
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
        // Current Premium/promotion application qualifies the same activated content
        // as the real actor. Every live Wheel scenario needs that owner, not only capacity.
        owner.active_generation = controller.active();
        owner.wheel_ruleset = Some(Arc::clone(&ruleset));
        owner.premium_coordinator = Some(&gate);
        owner.rooms = SeamRooms::new(Some(&deps.room), Some(&deps.room));
        let session = deps.admitted.game_session_id;
        owner.admit_premium(id(40), session);
        atelier_fixture::eligible(&h.pool).await?;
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
        if !matches!(transition, Some(WheelExtensionCase::Capacity)) {
            atelier_fixture::higher_level(&h).await?;
        }
        super::tutorial_vitals_fixture::native_asset_revisions(
            &h,
            controller
                .active()
                .ok_or("active native Wheel generation")?,
        )
        .await?;
        // The actual first-entry owner initializes equipment, build, vitals and access.
        let crate::gameplay_transport::CastFactsLoad::Ready { facts, .. } =
            crate::gameplay_transport::load_character_cast_facts(
                &h.root,
                &authority,
                fence.character_id,
            )
            .await
        else {
            return Err("cast facts".into());
        };
        assert_eq!(
            facts.vocation,
            crate::spell::Vocation::Sorcerer,
            "permanent promotion does not rewrite the Character's base vocation"
        );
        super::tutorial_vitals_fixture::admit(&owner, &deps, &admission_request).await?;
        assert!(
            owner
                .refresh_and_apply_spell_access(deps.actor, session)
                .await
                .premium_gate()
                .premium_current(),
            "native admission must qualify current SQL content, equipment, promotion and Premium"
        );
        // A session without an allocation must not compete with death reconciliation for
        // the root's single holder. No durable read may even request a replacement holder.
        h.root.maintain_ready_once().await?;
        let pass = crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())?;
        assert!(!h.root.has_ready_demand());
        assert!(owner.refresh_wheel_vitals(deps.actor, session).await);
        assert!(
            !h.root.has_ready_demand(),
            "unallocated Wheel vitals refresh must not attempt a durable read"
        );
        pass.run(|_, _| Box::pin(async { Ok(()) })).await?;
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
        if matches!(transition, Some(WheelExtensionCase::Capacity)) {
            capacity::incoming_transfer(&h, &owner, &mut admitted, &gate, &free).await?;
            eprintln!("WHEEL_CAPACITY POSTGRES_CASE_COMPLETED");
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        if let Some(WheelExtensionCase::CapacityPublication { on_admission }) = transition {
            Box::pin(capacity::publication(
                &mut owner,
                admitted,
                &cold_gate,
                on_admission,
            ))
            .await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        let mut points = [0; 36];
        for (index, slot) in data.wheel()["topology"]
            .as_array()
            .ok_or("topology")?
            .iter()
            .enumerate()
        {
            if slot["domain"] == "green" {
                points[index] = u16::try_from(slot["capacity"].as_u64().ok_or("capacity")?)?;
            }
        }
        points[20] = 50;
        points[21] = 50;
        if let Some(transition) = transition {
            let initial = h
                .root
                .read_character_atelier(&authority, fence.character_id)
                .await
                .map_err(debug)?
                .ok_or("initial Atelier")?;
            // Gems have no domain. The full green slice unlocks three Gem Vessel nodes, so the
            // Regular gem takes the first Regular slot; the legacy reply lists it first.
            let gem = initial
                .gems
                .values()
                .find(|gem| {
                    gem.quality == oteryn_gameplay_progression::atelier::GemQuality::Regular
                })
                .ok_or("regular initial gem")?;
            let vessels = [Some(gem.id.to_be_bytes()), None, None, None];
            let save = wire::WheelAllocationRequest {
                action: 1,
                occurrence: id(170),
                expected_revision: 0,
                points,
                vessels: Some(vessels),
            };
            let payload = wire::encode_wheel_request(&save).map_err(debug)?;
            let expected = |refused, revision, current_vessels| -> TestResult<_> {
                Ok((
                    CommandStatus::Accepted,
                    wire::encode_wheel_reply(&wire::WheelAllocationReply {
                        refused,
                        revision,
                        points,
                        vessels: Some(current_vessels),
                    })
                    .map_err(debug)?,
                ))
            };
            let original_fence = admitted.item_fence.ok_or("item fence")?;
            let mut stale = original_fence;
            stale.character_lease_generation += 1;
            admitted.item_fence = Some(stale);
            assert_eq!(
                send(&owner, &mut admitted, &payload).await?.0,
                CommandStatus::Rejected
            );
            admitted.item_fence = Some(original_fence);
            // Crystal permits vessel replacement anywhere. No retained temple evidence is
            // needed when points are only added or kept (player_wheel.cpp:1763-1772).
            let rooms = owner.rooms.clone();
            owner.rooms = SeamRooms::new(None, None);
            assert_eq!(
                send(&owner, &mut admitted, &payload).await?,
                expected(false, 1, vessels)?
            );
            let revision: String = sqlx::query_scalar("SELECT character_revision::text FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
                .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&h.pool).await?;
            assert_eq!(
                send(&owner, &mut admitted, &payload).await?,
                expected(false, 1, vessels)?
            );
            assert_eq!(sqlx::query_scalar::<_, String>("SELECT character_revision::text FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
                .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&h.pool).await?, revision,
                "replaying the socket does not create another Character change");
            let stored = h
                .root
                .read_character_atelier(&authority, fence.character_id)
                .await
                .map_err(debug)?
                .ok_or("socketed Atelier")?;
            assert!(stored.gems[&gem.id].vessel);
            assert_eq!(stored.gems.values().filter(|gem| gem.vessel).count(), 1);
            let socketed = gem.id.to_be_bytes();
            for (seed, cells) in [
                (171, [Some(socketed), Some(socketed), None, None]),
                (172, [Some(id(199)), None, None, None]),
            ] {
                next_fresh_wheel_action(&mut owner)?;
                let bad = wire::WheelAllocationRequest {
                    occurrence: id(seed),
                    expected_revision: 1,
                    vessels: Some(cells),
                    ..save.clone()
                };
                if seed == 171 {
                    // Duplicate identities are malformed on the wire, before the owner.
                    assert!(wire::encode_wheel_request(&bad).is_err());
                    let mut distinct = bad.clone();
                    distinct.vessels = Some([Some(socketed), Some(id(199)), None, None]);
                    let mut malformed = wire::encode_wheel_request(&distinct).map_err(debug)?;
                    let offset = malformed
                        .windows(16)
                        .position(|bytes| bytes == id(199))
                        .ok_or("second vessel identity")?;
                    malformed[offset..offset + 16].copy_from_slice(&socketed);
                    assert_eq!(
                        send(&owner, &mut admitted, &malformed).await?.0,
                        CommandStatus::Rejected,
                        "duplicated gems are rejected at ingress"
                    );
                } else {
                    assert_eq!(
                        send(
                            &owner,
                            &mut admitted,
                            &wire::encode_wheel_request(&bad).map_err(debug)?
                        )
                        .await?,
                        expected(true, 1, vessels)?,
                        "an unowned gem refuses atomically"
                    );
                }
                assert_eq!(sqlx::query_scalar::<_, String>("SELECT character_revision::text FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
                    .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&h.pool).await?, revision,
                    "neither refusal changes the Character");
            }
            let stored = h
                .root
                .read_character_atelier(&authority, fence.character_id)
                .await
                .map_err(debug)?
                .ok_or("socketed Atelier")?;
            assert_eq!(stored.gems.values().filter(|gem| gem.vessel).count(), 1);
            if let WheelExtensionCase::ReplaceVesselRefusal { mismatch } = transition {
                atelier_v2::refusal_replay(
                    &h,
                    &mut owner,
                    &mut admitted,
                    &gate,
                    &free,
                    socketed,
                    mismatch,
                )
                .await?;
                drop(owner);
                drop(authority);
                drop(seal);
                return h.cleanup().await;
            }
            if matches!(transition, WheelExtensionCase::ReplaceVessel) {
                atelier_v2::replace_vessel(&h, &mut owner, &mut admitted, socketed).await?;
                eprintln!("WHEEL_REPLACE_VESSEL POSTGRES_CASE_COMPLETED");
                drop(owner);
                drop(authority);
                drop(seal);
                return h.cleanup().await;
            }
            next_fresh_wheel_action(&mut owner)?;
            let stale_revision = wire::WheelAllocationRequest {
                occurrence: id(173),
                ..save.clone()
            };
            assert_eq!(
                send(
                    &owner,
                    &mut admitted,
                    &wire::encode_wheel_request(&stale_revision).map_err(debug)?
                )
                .await?,
                expected(true, 1, vessels)?
            );
            owner.premium_coordinator = Some(&free);
            next_fresh_wheel_action(&mut owner)?;
            let unpaid = wire::WheelAllocationRequest {
                occurrence: id(174),
                expected_revision: 1,
                vessels: Some([None; 4]),
                ..save.clone()
            };
            assert_eq!(
                send(
                    &owner,
                    &mut admitted,
                    &wire::encode_wheel_request(&unpaid).map_err(debug)?
                )
                .await?,
                expected(true, 1, vessels)?,
                "free accounts cannot change vessels"
            );
            owner.premium_coordinator = Some(&gate);
            if matches!(transition, WheelExtensionCase::GiftBusyJoin) {
                assert!(owner.refresh_wheel_vitals(deps.actor, session).await);
                assert_gift_survives_busy_join(&owner, admitted).await?;
                drop(owner);
                drop(authority);
                drop(seal);
                return h.cleanup().await;
            }
            let gift_remaining = if matches!(transition, WheelExtensionCase::Gift) {
                h.seed_pvp_target().await?;
                for target in [id(101), id(199)] {
                    assert_eq!(
                        send_kind(&owner, &mut admitted, 6378, &target).await?,
                        (CommandStatus::Rejected, b"Sorry, not possible.".to_vec())
                    );
                }
                let legacy_selection = admitted.continuity.selected_capabilities;
                let (status, _) = send_kind(
                    &owner,
                    &mut admitted,
                    wire::COMMAND_TYPE_WHEEL_GIFT_ACTIVATION,
                    &[],
                )
                .await?;
                assert_eq!(status, CommandStatus::Rejected);
                admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                    crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
                    &[
                        wire::CAPABILITY_WHEEL_ALLOCATION_V1,
                        oteryn_protocol_oteryn::world_object::CAPABILITY_GAMEPLAY_OCCURRENCES_V1,
                    ],
                )
                .ok_or("Gift capability")?;
                let (status, reply) = send_kind(
                    &owner,
                    &mut admitted,
                    wire::COMMAND_TYPE_WHEEL_GIFT_ACTIVATION,
                    &[],
                )
                .await?;
                assert_eq!(status, CommandStatus::Accepted);
                assert_eq!(
                    wire::GiftActivationReply::decode(&reply),
                    Some(wire::GiftActivationReply(None))
                );
                assert!(owner.load_wheel_gift(deps.actor, session).await);
                assert!(owner.refresh_wheel_vitals(deps.actor, session).await);
                let now = owner.owner_now().get();
                {
                    let runtime = deps.runtime.lock().await;
                    let mut states = owner.states.spell_states.lock().await;
                    let state = states
                        .get_mut(&runtime, deps.actor, session)
                        .ok_or("Gift actor")?;
                    let effects = state
                        .wheel_effects_at(now)
                        .ok_or("Gift requires current native generation, promotion and Premium")?;
                    assert_eq!(
                        effects.revelation_stages.get("gift_of_life"),
                        Some(&3),
                        "the committed Sorcerer allocation qualifies Gift III"
                    );
                    assert_eq!(
                        state.wheel_gift_save(now, true),
                        Some((0, 0)),
                        "the freshly loaded online cooldown is ready"
                    );
                    let facts = state.character_facts();
                    state.restore_saved_vitals((facts.max_health / 10).max(1), 0);
                    let damage = state.health + facts.max_health / 10;
                    let (next, hit) =
                        crate::spell::actor_conditions::stage_creature_hit(state, damage, now)
                            .map_err(debug)?;
                    assert!(
                        hit.health_after > 0,
                        "the production Wheel projection activates Gift before lethal damage"
                    );
                    assert_eq!(
                        next.vitals().mana,
                        (u64::from(facts.max_mana) * 30 / 100) as u32
                    );
                    assert_eq!(
                        next.wheel_gift_save(now, false),
                        Some((1, 10 * 60 * 60 * 1_000_000))
                    );
                    *state = next;
                }
                let (status, payload) = send_kind(&owner, &mut admitted, 6379, &[]).await?;
                assert_eq!(status, CommandStatus::Accepted);
                assert_eq!(payload.len(), 9);
                assert_eq!(payload[0], 3);
                let observed = u64::from_le_bytes(payload[1..].try_into()?);
                assert!(observed > 0 && observed <= 36_000_000);
                let (status, reply) = send_kind(
                    &owner,
                    &mut admitted,
                    wire::COMMAND_TYPE_WHEEL_GIFT_ACTIVATION,
                    &[],
                )
                .await?;
                assert_eq!(status, CommandStatus::Accepted);
                let activation = wire::GiftActivationReply::decode(&reply)
                    .and_then(|reply| reply.0)
                    .ok_or("confirmed Gift activation")?;
                assert!(owner.save_wheel_gift(deps.actor, session, false).await);
                let (status, reply) = send_kind(
                    &owner,
                    &mut admitted,
                    wire::COMMAND_TYPE_WHEEL_GIFT_ACTIVATION,
                    &[],
                )
                .await?;
                assert_eq!(status, CommandStatus::Accepted);
                assert_eq!(
                    wire::GiftActivationReply::decode(&reply),
                    Some(wire::GiftActivationReply(Some(activation)))
                );
                admitted.continuity.selected_capabilities = legacy_selection;
                let (snapshot_revision, remaining, occurrence): (i64, i64, String) = sqlx::query_as(
                    "SELECT revision,remaining_micros,occurrence::text FROM game_character_wheel_gift_state WHERE character_id=encode($1,'hex')::uuid")
                    .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&h.pool).await?;
                assert_eq!(snapshot_revision, 1);
                let remaining = u64::try_from(remaining)?;
                assert!(remaining > 0 && remaining <= 10 * 60 * 60 * 1_000_000);
                assert_eq!(
                    h.root
                        .read_character_wheel_gift(&authority, fence.character_id)
                        .await
                        .map_err(debug)?,
                    remaining
                );
                assert!(owner.save_wheel_gift(deps.actor, session, false).await);
                let occurrence = crate::durability::character_wheel::WheelOccurrence::from_bytes(
                    u128::from_str_radix(&occurrence.replace('-', ""), 16)?.to_be_bytes(),
                )
                .map_err(debug)?;
                let mut stale = original_fence;
                stale.character_lease_generation += 1;
                h.root
                    .save_character_wheel_gift(&authority, &h.node, stale, occurrence, remaining)
                    .await
                    .map_err(debug)?;
                assert!(matches!(
                    h.root.save_character_wheel_gift(&authority, &h.node, original_fence, occurrence, remaining - 1).await,
                    Err(crate::durability::character_progression::CharacterProgressionError::ConflictingOccurrence)
                ));
                let fresh_occurrence =
                    crate::durability::character_wheel::WheelOccurrence::from_bytes(id(176))
                        .map_err(debug)?;
                assert!(matches!(
                    h.root.save_character_wheel_gift(&authority, &h.node, stale, fresh_occurrence, remaining).await,
                    Err(crate::durability::character_progression::CharacterProgressionError::AuthorityRejected)
                ));
                assert!(matches!(
                    h.root.save_character_wheel_gift(&authority, &h.node, original_fence, fresh_occurrence, 30 * 60 * 60 * 1_000_000 + 1).await,
                    Err(crate::durability::character_progression::CharacterProgressionError::InvalidInput)
                ));
                assert_eq!(
                    h.root
                        .read_character_wheel_gift(&authority, fence.character_id)
                        .await
                        .map_err(debug)?,
                    remaining
                );
                let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_wheel_gift_receipts WHERE character_id=encode($1,'hex')::uuid")
                    .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&h.pool).await?;
                assert_eq!(
                    receipts, 1,
                    "replay and refusals leave exactly one cooldown receipt"
                );
                assert_eq!(sqlx::query_scalar::<_, String>("SELECT character_revision::text FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
                    .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&h.pool).await?, revision,
                    "cooldown snapshots do not mint a CharacterRevision");
                let mut tx = h.pool.begin().await?;
                assert!(sqlx::query("UPDATE game_character_wheel_gift_state SET revision=revision+1,remaining_micros=0 WHERE character_id=encode($1,'hex')::uuid")
                    .bind(fence.character_id.as_bytes().as_slice()).execute(&mut *tx).await.is_err(),
                    "the state guard refuses an unreceipted cooldown replacement");
                tx.rollback().await?;
                assert_gift_runtime_guards(&h).await?;
                Some(
                    assert_gift_snapshot_rollback(&h, &authority, original_fence, remaining)
                        .await?,
                )
            } else {
                None
            };
            let mut restarted = deps.owner(&h, &authority);
            restarted.active_generation = controller.active();
            restarted.clock_origin = owner.clock_origin;
            restarted.wheel_ruleset = Some(Arc::clone(&ruleset));
            restarted.premium_coordinator = Some(&gate);
            restarted.rooms = rooms;
            restarted.admit_premium(id(40), session);
            super::tutorial_vitals_fixture::admit(&restarted, &deps, &admission_request).await?;
            restarted.admit_wheel_session(session).await;
            admitted.continuity = crate::gameplay_transport::connection::SessionContinuity::FRESH;
            admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                restarted.offered_capabilities(),
                &[wire::CAPABILITY_WHEEL_ALLOCATION_V1],
            )
            .ok_or("Wheel selection")?;
            let reloaded = restarted
                .states
                .atelier_sessions
                .lock()
                .map_err(|_| "Atelier cache")?
                .get(&session)
                .cloned()
                .flatten()
                .ok_or("reloaded Atelier")?;
            assert!(reloaded.gems[&gem.id].vessel);
            assert_eq!(
                send(&restarted, &mut admitted, &[8, 0]).await?,
                reply(false, 1, points)?,
                "legacy query shape remains unchanged with socketed gems"
            );
            if let Some(remaining) = gift_remaining {
                assert!(restarted.load_wheel_gift(deps.actor, session).await);
                let now = restarted.owner_now().get();
                let runtime = deps.runtime.lock().await;
                let mut states = restarted.states.spell_states.lock().await;
                let state = states
                    .get_mut(&runtime, deps.actor, session)
                    .ok_or("reloaded Gift actor")?;
                let (generation, reloaded) = state
                    .wheel_gift_save(now, true)
                    .ok_or("loaded Gift remainder")?;
                assert!(reloaded > 0 && reloaded <= remaining);
                let effects = state
                    .wheel_effects_at(now)
                    .ok_or("reloaded Gift requires current promotion and Premium")?;
                assert_eq!(
                    effects.revelation_stages.get("gift_of_life"),
                    Some(&3),
                    "the reloaded cooldown, not lost eligibility, must prevent a second Gift"
                );
                let facts = state.character_facts();
                state.health = (facts.max_health / 10).max(1);
                // Native admission qualifies baseline mitigation. Use the same lethal
                // input as the ready-Gift case above, within Gift III's rescue range.
                let damage = state
                    .health
                    .checked_add(facts.max_health / 10)
                    .ok_or("reloaded Gift lethal damage")?;
                let (next, hit) =
                    crate::spell::actor_conditions::stage_creature_hit(state, damage, now)
                        .map_err(debug)?;
                assert_eq!(
                    hit.health_after, 0,
                    "relogin cannot refresh the Gift cooldown"
                );
                assert_eq!(
                    next.wheel_gift_save(now, true),
                    Some((generation, reloaded)),
                    "a cooldown refusal preserves the loaded generation and remaining time"
                );
            }
            if gift_remaining.is_some() {
                const STORED: &str = "SELECT revision FROM game_character_wheel_gift_state WHERE character_id=encode($1,'hex')::uuid";
                let stored: i64 = sqlx::query_scalar(STORED)
                    .bind(fence.character_id.as_bytes().as_slice())
                    .fetch_one(&h.pool)
                    .await?;
                restarted.open_list(true).await.ok_or("the list")?;
                restarted
                    .states
                    .journal
                    .get()
                    .ok_or("the open list")?
                    .drop_play_for_test(session);
                assert!(restarted.save_wheel_gift(deps.actor, session, true).await);
                let after: i64 = sqlx::query_scalar(STORED)
                    .bind(fence.character_id.as_bytes().as_slice())
                    .fetch_one(&h.pool)
                    .await?;
                assert_eq!(after, stored, "the cooldown of dropped play is not stored");
            }
            let (final_vessels, final_revision) = match transition {
                WheelExtensionCase::Socket | WheelExtensionCase::Gift => (vessels, 1),
                WheelExtensionCase::Unsocket => {
                    next_fresh_wheel_action(&mut restarted)?;
                    restarted.rooms = SeamRooms::new(None, None);
                    let clear = wire::WheelAllocationRequest {
                        occurrence: id(175),
                        expected_revision: 1,
                        vessels: Some([None; 4]),
                        ..save.clone()
                    };
                    let clear = wire::encode_wheel_request(&clear).map_err(debug)?;
                    assert_eq!(
                        send(&restarted, &mut admitted, &clear).await?,
                        expected(false, 2, [None; 4])?
                    );
                    assert_eq!(
                        send(&restarted, &mut admitted, &clear).await?,
                        expected(false, 2, [None; 4])?
                    );
                    restarted.admit_wheel_session(session).await;
                    let reloaded = restarted
                        .states
                        .atelier_sessions
                        .lock()
                        .map_err(|_| "Atelier cache")?
                        .get(&session)
                        .cloned()
                        .flatten()
                        .ok_or("reloaded cleared Atelier")?;
                    assert!(reloaded.gems.values().all(|gem| !gem.vessel));
                    assert_eq!(
                        send(&restarted, &mut admitted, &[8, 0]).await?,
                        reply(false, 2, points)?
                    );
                    ([None; 4], 2)
                }
                WheelExtensionCase::GiftBusyJoin
                | WheelExtensionCase::Capacity
                | WheelExtensionCase::CapacityPublication { .. }
                | WheelExtensionCase::ReplaceVessel
                | WheelExtensionCase::ReplaceVesselRefusal { .. } => {
                    return Err("case already handled".into());
                }
            };
            let conflicting = wire::WheelAllocationRequest {
                vessels: Some([None; 4]),
                ..save
            };
            assert_eq!(
                send(
                    &restarted,
                    &mut admitted,
                    &wire::encode_wheel_request(&conflicting).map_err(debug)?
                )
                .await?
                .0,
                CommandStatus::Rejected,
                "one receipt identity cannot be reused for another vessel vector"
            );
            let committed = h
                .root
                .read_character_wheel(&authority, fence.character_id, ruleset)
                .await
                .map_err(debug)?;
            assert_eq!(committed.wheel_revision, final_revision);
            let stored = h
                .root
                .read_character_atelier(&authority, fence.character_id)
                .await
                .map_err(debug)?
                .ok_or("final Atelier")?;
            assert_eq!(stored.gems[&gem.id].vessel, final_vessels[0].is_some());
            let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_wheel_receipts WHERE character_id=encode($1,'hex')::uuid")
                .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&h.pool).await?;
            assert_eq!(receipts, i64::try_from(final_revision)?);
            match transition {
                WheelExtensionCase::Socket => eprintln!("WHEEL_SOCKET POSTGRES_CASE_COMPLETED"),
                WheelExtensionCase::Unsocket => eprintln!("WHEEL_UNSOCKET POSTGRES_CASE_COMPLETED"),
                WheelExtensionCase::Gift => {
                    gift_battle_relogin(
                        &restarted,
                        &h,
                        admitted,
                        gift_remaining.ok_or("Gift remainder")?,
                    )
                    .await?;
                    eprintln!("WHEEL_GIFT POSTGRES_CASE_COMPLETED");
                }
                WheelExtensionCase::GiftBusyJoin
                | WheelExtensionCase::Capacity
                | WheelExtensionCase::CapacityPublication { .. }
                | WheelExtensionCase::ReplaceVessel
                | WheelExtensionCase::ReplaceVesselRefusal { .. } => {
                    return Err("case already handled".into());
                }
            }
            drop(restarted);
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        let request = wire::WheelAllocationRequest {
            action: 1,
            occurrence: id(160),
            expected_revision: 0,
            points,
            vessels: None,
        };
        let bytes = wire::encode_wheel_request(&request).map_err(debug)?;
        let original_fence = admitted.item_fence;
        let mut stale = original_fence.ok_or("item fence")?;
        stale.character_lease_generation += 1;
        admitted.item_fence = Some(stale);
        assert_eq!(
            send(&owner, &mut admitted, &bytes).await?.0,
            CommandStatus::Rejected
        );
        admitted.item_fence = original_fence;
        use crate::gameplay_transport::atelier::checkout_probe::{BUSY, Read};
        BUSY.scope((Read::Fence, std::cell::Cell::new(false)), async {
            let attempt =
                owner.wheel_allocation_wire(admitted, wire::COMMAND_TYPE_WHEEL_ALLOCATION, &bytes);
            assert!(
                crate::gameplay_transport::detect_parked_command(attempt)
                    .await
                    .is_err(),
                "Wheel must park when its Character fence cannot be read",
            );
            assert!(BUSY.with(|(_, fired)| fired.get()));
        })
        .await;
        let paid = BUSY
            .scope(
                (Read::GemBuildProjection, std::cell::Cell::new(false)),
                async {
                    let paid = send(&owner, &mut admitted, &bytes).await?;
                    assert!(BUSY.with(|(_, fired)| fired.get()));
                    Ok::<_, Box<dyn std::error::Error>>(paid)
                },
            )
            .await?;
        assert_eq!(paid, reply(false, 1, points)?);
        if let Some(case) = combat {
            let in_pz = matches!(case, WheelCombatCase::ProtectionZone);
            {
                let mut runtime = owner.runtime.lock().await;
                move_wheel_actor(
                    &mut runtime,
                    deps.actor,
                    if in_pz { 2 } else { 0 },
                    if in_pz { 0 } else { 5 },
                )?;
                assert_eq!(
                    crate::gameplay_transport::actor_spell::qualified_protection_zone(
                        &mut runtime,
                        owner.movement_cells(),
                        deps.actor,
                    ),
                    Some(in_pz),
                );
                let source = deps.room.source_world().ok_or("source world")?;
                assert!(
                    !source.permits_wheel_removal(
                        crate::content::LogicalCell {
                            x: if in_pz { 2 } else { 0 },
                            y: if in_pz { 0 } else { 5 },
                            z: -5,
                        },
                        oteryn_gameplay_progression::wheel::TEMPLE_REMOVAL_HORIZONTAL_RANGE,
                        oteryn_gameplay_progression::wheel::TEMPLE_REMOVAL_RADIUS,
                    ),
                    "case must be outside the legacy temple rectangle"
                );
                if matches!(case, WheelCombatCase::Pve | WheelCombatCase::ProtectionZone) {
                    owner.states.attack.lock().await.record_hit_taken(
                        &runtime,
                        deps.actor,
                        session,
                        owner.owner_now(),
                    );
                }
            }
            if matches!(case, WheelCombatCase::Pvp | WheelCombatCase::ProtectionZone) {
                crate::gameplay_transport::pvp_live::lock_mut(
                    &mut *owner.states.spell_states.lock().await,
                    deps.actor,
                    session,
                )
                .on_aggression(owner.owner_now());
            }
            let fact = owner.combat_lock_fact(deps.actor, session).await;
            assert_eq!(
                fact.pve_in_fight_until.is_some(),
                matches!(case, WheelCombatCase::Pve | WheelCombatCase::ProtectionZone)
            );
            assert_eq!(
                fact.pvp == crate::gameplay_transport::combat_lock_fact::PvpLockSource::LiveBlocked,
                matches!(case, WheelCombatCase::Pvp | WheelCombatCase::ProtectionZone)
            );
            next_fresh_wheel_action(&mut owner)?;
            let mut removal = wire::WheelAllocationRequest {
                action: 1,
                occurrence: id(180),
                expected_revision: 1,
                points: [0; 36],
                vessels: None,
            };
            let blocked = matches!(case, WheelCombatCase::Pve | WheelCombatCase::Pvp);
            assert_eq!(
                send(
                    &owner,
                    &mut admitted,
                    &wire::encode_wheel_request(&removal).map_err(debug)?
                )
                .await?,
                if blocked {
                    reply(true, 1, points)?
                } else {
                    reply(false, 2, [0; 36])?
                },
                "Wheel removal must follow the logout combat lock with the current PZ fact",
            );
            if blocked {
                owner.clock_origin = owner
                    .clock_origin
                    .checked_sub(std::time::Duration::from_secs(61))
                    .ok_or("expire combat lock")?;
                let expired = owner.combat_lock_fact(deps.actor, session).await;
                assert_eq!(expired.pve_in_fight_until, None);
                assert_ne!(
                    expired.pvp,
                    crate::gameplay_transport::combat_lock_fact::PvpLockSource::LiveBlocked
                );
                removal.action = 2;
                removal.occurrence = id(181);
                assert_eq!(
                    send(
                        &owner,
                        &mut admitted,
                        &wire::encode_wheel_request(&removal).map_err(debug)?
                    )
                    .await?,
                    reply(false, 2, [0; 36])?,
                    "reset is permitted as soon as the lock expires",
                );
            }
            eprintln!("WHEEL_PZ {case:?} POSTGRES_CASE_COMPLETED");
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        let (allocated_revision, allocated_vitals) = owner
            .observe_actor_vitals(deps.actor, session)
            .await
            .ok_or("allocated vitals")?;
        assert!(
            allocated_vitals.max_health > facts.max_health
                || allocated_vitals.max_mana > facts.max_mana,
            "the production allocation route installs dedication in the stats owner"
        );
        assert_eq!(
            send(&owner, &mut admitted, &bytes).await?,
            reply(false, 1, points)?,
            "receipt replay retains the committed allocation"
        );
        assert_eq!(
            owner.observe_actor_vitals(deps.actor, session).await,
            Some((allocated_revision, allocated_vitals)),
            "receipt replay does not stack dedication or change vitals"
        );
        owner.premium_coordinator = Some(&free);
        let before_refusal = {
            let runtime = owner.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            let state = states
                .get_mut(&runtime, deps.actor, session)
                .ok_or("live spell state")?;
            state.restore_saved_vitals(allocated_vitals.max_health, allocated_vitals.max_mana);
            (state.revision(), state.vitals())
        };
        assert!(
            before_refusal.1.mana > facts.max_mana,
            "the fixture can detect a mana clamp"
        );
        next_fresh_wheel_action(&mut owner)?;
        let stale = wire::WheelAllocationRequest {
            occurrence: id(166),
            ..request.clone()
        };
        // Use the command route without a new join snapshot, which independently refreshes vitals.
        let outcome = owner
            .wheel_allocation_command(
                admitted,
                wire::COMMAND_TYPE_WHEEL_ALLOCATION,
                &wire::encode_wheel_request(&stale).map_err(debug)?,
            )
            .await;
        let crate::gameplay_transport::wheel_allocation::WheelAllocationReply::Payload(payload) =
            outcome
        else {
            return Err(format!("stale Wheel save reply: {outcome:?}").into());
        };
        assert_eq!(payload, reply(true, 1, points)?.1);
        {
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            assert_eq!(
                crate::gameplay_transport::actor_spell::observe_vitals(
                    &runtime, &states, deps.actor, session
                ),
                Some(before_refusal),
                "stale Wheel saves must preserve all vitals and the revision used to publish them"
            );
        }
        assert_eq!(
            send(&owner, &mut admitted, &[8, 0]).await?,
            reply(false, 1, points)?
        );
        let unpaid_vitals = owner
            .observe_actor_vitals(deps.actor, session)
            .await
            .ok_or("unpaid vitals")?
            .1;
        assert_eq!(
            (unpaid_vitals.max_health, unpaid_vitals.max_mana),
            (facts.max_health, facts.max_mana),
            "Premium loss removes dedication without changing the allocation"
        );
        next_fresh_wheel_action(&mut owner)?;
        let mut unpaid = request.clone();
        unpaid.occurrence = id(165);
        unpaid.expected_revision = 1;
        assert_eq!(
            send(
                &owner,
                &mut admitted,
                &wire::encode_wheel_request(&unpaid).map_err(debug)?
            )
            .await?,
            reply(true, 1, points)?
        );
        owner.premium_coordinator = Some(&gate);
        assert_eq!(
            send(&owner, &mut admitted, &[8, 0]).await?,
            reply(false, 1, points)?
        );
        let restored_vitals = owner
            .observe_actor_vitals(deps.actor, session)
            .await
            .ok_or("restored vitals")?
            .1;
        assert_eq!(
            (restored_vitals.max_health, restored_vitals.max_mana),
            (allocated_vitals.max_health, allocated_vitals.max_mana),
            "Premium restoration reapplies dedication without relogin"
        );
        next_fresh_wheel_action(&mut owner)?;
        let mut invalid = request.clone();
        invalid.occurrence = id(161);
        invalid.expected_revision = 1;
        invalid.points[35] = 1; // Outer slice without a full predecessor.
        assert_eq!(
            send(
                &owner,
                &mut admitted,
                &wire::encode_wheel_request(&invalid).map_err(debug)?
            )
            .await?,
            reply(true, 1, points)?
        );
        next_fresh_wheel_action(&mut owner)?;
        invalid.occurrence = id(164);
        for (index, slot) in data.wheel()["topology"]
            .as_array()
            .ok_or("topology")?
            .iter()
            .enumerate()
        {
            invalid.points[index] = u16::try_from(slot["capacity"].as_u64().ok_or("capacity")?)?;
        }
        assert_eq!(
            send(
                &owner,
                &mut admitted,
                &wire::encode_wheel_request(&invalid).map_err(debug)?
            )
            .await?,
            reply(true, 1, points)?,
            "4000 points exceed level 2000's budget"
        );
        next_fresh_wheel_action(&mut owner)?;
        let mut reset = wire::WheelAllocationRequest {
            action: 2,
            occurrence: id(162),
            expected_revision: 1,
            points: [0; 36],
            vessels: None,
        };
        let rooms = owner.rooms.clone();
        owner.rooms = SeamRooms::new(None, None);
        {
            let mut runtime = owner.runtime.lock().await;
            move_wheel_actor(&mut runtime, deps.actor, 0, 5)?;
            owner.states.attack.lock().await.record_hit_taken(
                &runtime,
                deps.actor,
                session,
                owner.owner_now(),
            );
        }
        assert_eq!(
            send(
                &owner,
                &mut admitted,
                &wire::encode_wheel_request(&reset).map_err(debug)?
            )
            .await?,
            reply(true, 1, points)?,
            "reset action cannot bypass a running combat lock"
        );
        owner.rooms = rooms.clone();
        // A fresh composed owner reloads the committed allocation through admission.
        let mut restarted = deps.owner(&h, &authority);
        restarted.active_generation = controller.active();
        restarted.clock_origin = owner.clock_origin;
        restarted.wheel_ruleset = Some(ruleset);
        restarted.premium_coordinator = Some(&gate);
        restarted.rooms = rooms;
        restarted.admit_premium(id(40), session);
        super::tutorial_vitals_fixture::admit(&restarted, &deps, &admission_request).await?;
        restarted.admit_wheel_session(session).await;
        admitted.continuity = crate::gameplay_transport::connection::SessionContinuity::FRESH;
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            restarted.offered_capabilities(),
            &[wire::CAPABILITY_WHEEL_ALLOCATION_V1],
        )
        .ok_or("Wheel selection")?;
        assert_eq!(
            send(&restarted, &mut admitted, &[8, 0]).await?,
            reply(false, 1, points)?,
            "admission reloads the durable allocation"
        );
        let reloaded_vitals = restarted
            .observe_actor_vitals(deps.actor, session)
            .await
            .ok_or("reloaded vitals")?
            .1;
        assert_eq!(
            (reloaded_vitals.max_health, reloaded_vitals.max_mana),
            (allocated_vitals.max_health, allocated_vitals.max_mana),
            "reloaded allocation restores dedication in the stats owner"
        );
        next_fresh_wheel_action(&mut restarted)?;
        reset.occurrence = id(163);
        assert_eq!(
            send(
                &restarted,
                &mut admitted,
                &wire::encode_wheel_request(&reset).map_err(debug)?
            )
            .await?,
            reply(false, 2, [0; 36])?
        );
        let reset_vitals = restarted
            .observe_actor_vitals(deps.actor, session)
            .await
            .ok_or("reset vitals")?
            .1;
        assert_eq!(
            (reset_vitals.max_health, reset_vitals.max_mana),
            (facts.max_health, facts.max_mana),
            "replacement removes dedication from the existing stats wire"
        );
        assert_eq!(
            send(&restarted, &mut admitted, &[8, 0, 24, 1]).await?.0,
            CommandStatus::Rejected
        );
        admitted.continuity.selected_capabilities = SelectedCapabilities::NONE;
        assert_eq!(
            send(&restarted, &mut admitted, &[8, 0]).await?.0,
            CommandStatus::Rejected
        );
        eprintln!("WHEEL_ALLOCATION POSTGRES_CASE_COMPLETED");
        drop(restarted);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

async fn gift_battle_relogin(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    admitted: AdmittedSession,
    remaining: u64,
) -> TestResult {
    use crate::durability::fresh_admission::FreshAdmissionStore;
    use crate::gameplay_transport::connection::{
        ControllerBinding, FirstEntryOutcome, LogoutReply,
    };
    use oteryn_protocol_oteryn::logout::LogoutResult;
    use std::sync::atomic::Ordering;

    let actor = admitted.runtime_actor.ok_or("Gift actor")?;
    let session = admitted.game_session_id;
    let _clock = owner.freeze_owner_clock_for_test();
    let set_time = |at| {
        owner
            .states
            .test_owner_time
            .store(at + 1, Ordering::Relaxed)
    };
    let status = |admitted| async move {
        let payload = crate::gameplay_transport::wheel_presentation::gift_status(owner, admitted)
            .await
            .map_err(|()| "Gift status unavailable")?
            .ok_or("Gift status")?;
        Ok::<_, Box<dyn std::error::Error>>((
            payload[0],
            u64::from_le_bytes(payload[1..].try_into()?),
        ))
    };

    // Advancing the owner clock alone leaves the visible cooldown unchanged.
    let started = owner.owner_now().get();
    assert_eq!(status(admitted).await?, (3, remaining.div_ceil(1_000)));
    let hit_at = started + 2_000_000;
    set_time(hit_at);
    assert_eq!(status(admitted).await?, (3, remaining.div_ceil(1_000)));

    // A status read reloads the effects of a current allocation, so unallocate that too.
    let allocation = owner
        .states
        .wheel_sessions
        .lock()
        .map_err(|_| "Wheel sessions")?
        .remove(&session)
        .ok_or("current Wheel allocation")?;
    let (effects, battle_until) = {
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let player = states
            .get_mut(&runtime, actor, session)
            .ok_or("Gift actor")?;
        let effects = player
            .wheel_effects_at(hit_at)
            .ok_or("active Wheel effects")?
            .clone();
        player.install_wheel_effects_at(Default::default(), hit_at);
        let mut attack = owner.states.attack.lock().await;
        let now = owner.owner_now();
        attack.record_player_hit_taken(&runtime, &mut states, actor, session, now);
        (
            effects,
            attack
                .in_fight_until(actor, session, now)
                .ok_or("battle sign")?
                .get(),
        )
    };
    // An existing battle sign cannot spend time while the perk is unallocated.
    let enabled_at = hit_at + 2_000_000;
    set_time(enabled_at);
    assert_eq!(status(admitted).await?, (0, 0));
    owner
        .states
        .wheel_sessions
        .lock()
        .map_err(|_| "Wheel sessions")?
        .insert(session, allocation);
    {
        let runtime = owner.runtime.lock().await;
        owner
            .states
            .spell_states
            .lock()
            .await
            .get_mut(&runtime, actor, session)
            .ok_or("Gift actor")?
            .install_wheel_effects_at(effects, enabled_at);
    }
    assert_eq!(status(admitted).await?, (3, remaining.div_ceil(1_000)));
    let tick = enabled_at + 2_000_001;
    set_time(tick);
    assert_eq!(
        status(admitted).await?,
        (3, (remaining - (tick - enabled_at)).div_ceil(1_000))
    );

    // Let the battle sign expire with no intervening tick. Force-save at the
    // terminal release must deduct only the part where the two gates overlapped.
    let expected = remaining - (battle_until - enabled_at);
    set_time(battle_until + 10_000_000);
    assert_eq!(status(admitted).await?, (3, expected.div_ceil(1_000)));
    assert_eq!(
        owner.logout_session(admitted).await,
        LogoutReply::Result(LogoutResult::Accepted)
    );
    let character = admitted
        .item_fence
        .ok_or("previous Gift fence")?
        .character_id;
    assert_eq!(
        h.root
            .read_character_wheel_gift(owner.character, character)
            .await
            .map_err(debug)?,
        expected
    );

    let (session, request) = super::full_world_support::relogin_request(h).await?;
    assert_ne!(session, admitted.game_session_id);
    let transport = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await?
        .current_transport()
        .ok_or("relog transport")?;
    let next_actor = {
        let mut runtime = owner.runtime.lock().await;
        let reserved = runtime.reserve_fresh_session(session).map_err(debug)?;
        runtime.commit_fresh_session(reserved).map_err(debug)?
    };
    // Skip time between terminal logout and the fresh actor's initialization.
    set_time(battle_until + 30_000_000);
    owner.admit_premium(id(40), session);
    let (first_entry, item_fence, _) =
        Box::pin(owner.initialize_first_entry(&request, session, transport, next_actor)).await;
    assert!(matches!(
        first_entry,
        FirstEntryOutcome::Positioned | FirstEntryOutcome::Reconciled
    ));
    let next_fence = item_fence.ok_or("fresh relog fence")?;
    assert!(
        next_fence.character_lease_generation
            > admitted
                .item_fence
                .ok_or("original lease")?
                .character_lease_generation
    );
    let readmitted = AdmittedSession {
        game_session_id: session,
        runtime_actor: Some(next_actor),
        controller: Some(ControllerBinding {
            transport,
            account_id: id(40),
        }),
        item_fence,
        first_entry,
        ..admitted
    };
    owner.admit_wheel_session(session).await;
    assert!(owner.refresh_wheel_vitals(next_actor, session).await);
    assert_eq!(status(readmitted).await?, (3, expected.div_ceil(1_000)));
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    assert_eq!(
        states
            .get(&runtime, next_actor, session)
            .ok_or("fresh Gift actor")?
            .wheel_gift_save(owner.owner_now().get(), true),
        Some((0, expected)),
    );
    Ok(())
}

async fn assert_gift_survives_busy_join(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    use crate::gameplay_transport::connection::route_wheel_gift_status_for_test;
    use std::future::{Future, poll_fn};
    use std::task::Poll;
    let actor = admitted.runtime_actor.ok_or("Gift actor")?;
    let session = admitted.game_session_id;
    assert!(owner.refresh_pvp_locks(actor, session).await);
    let before = {
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let state = states
            .get_mut(&runtime, actor, session)
            .ok_or("Gift actor")?;
        let facts = state.character_facts();
        state.restore_saved_vitals(facts.max_health, facts.max_mana);
        state.vitals()
    };
    owner.root.maintain_ready_once().await?;
    let busy = crate::gameplay_transport::fixture_checkout(owner.root.checkout_semantic_pass())?;
    let _ = owner.observe_join_vitals(actor, admitted, false).await;
    {
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let state = states.get(&runtime, actor, session).ok_or("Gift actor")?;
        assert_eq!(
            state.vitals(),
            before,
            "a busy join preserves Wheel maxima and current vitals"
        );
    }
    busy.run(|_, _| Box::pin(async { Ok(()) })).await?;
    let (status, body) = route_wheel_gift_status_for_test(owner, &admitted)
        .await
        .ok_or("Gift status reply")?;
    assert_eq!(status, CommandStatus::Accepted);
    assert_eq!(
        body.first(),
        Some(&3),
        "the busy join still reports active Gift III"
    );

    // Model a join that loaded the timer but missed its first Wheel projection.
    {
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let state = states
            .get_mut(&runtime, actor, session)
            .ok_or("Gift actor")?;
        assert!(state.wheel_gift_loaded());
        state.install_wheel_effects(Default::default());
    }
    let busy = crate::gameplay_transport::fixture_checkout(owner.root.checkout_semantic_pass())?;
    let mut query = std::pin::pin!(route_wheel_gift_status_for_test(owner, &admitted));
    assert!(
        poll_fn(|cx| Poll::Ready(query.as_mut().poll(cx).is_pending())).await,
        "a loaded timer cannot turn unknown eligibility into inactive Gift"
    );
    busy.run(|_, _| Box::pin(async { Ok(()) })).await?;
    assert_eq!(query.await, Some((CommandStatus::Accepted, body)));
    Ok(())
}

async fn assert_gift_runtime_guards(h: &Harness) -> TestResult {
    for (table, can_update) in [
        ("public.game_character_wheel_gift_receipts", false),
        ("public.game_character_wheel_gift_state", true),
    ] {
        for (privilege, runtime_allowed) in [
            ("SELECT", true),
            ("INSERT", true),
            ("UPDATE", can_update),
            ("DELETE", false),
            ("TRUNCATE", false),
            ("REFERENCES", false),
            ("TRIGGER", false),
        ] {
            for (role, allowed) in [
                ("oteryn_game_runtime", runtime_allowed),
                ("oteryn_game_control", false),
            ] {
                let granted: bool = sqlx::query_scalar("SELECT has_table_privilege($1,$2,$3)")
                    .bind(role)
                    .bind(table)
                    .bind(privilege)
                    .fetch_one(&h.pool)
                    .await?;
                assert_eq!(granted, allowed, "{role} {privilege} on {table}");
            }
        }
        let public_grants: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM pg_class c CROSS JOIN LATERAL aclexplode(coalesce(c.relacl,acldefault('r',c.relowner))) a WHERE c.oid=$1::regclass AND a.grantee=0")
            .bind(table).fetch_one(&h.pool).await?;
        assert_eq!(public_grants, 0, "PUBLIC has no Gift table access");
    }
    for (role, allowed) in [
        ("oteryn_game_runtime", true),
        ("oteryn_game_control", false),
    ] {
        let granted: bool = sqlx::query_scalar(
            "SELECT has_function_privilege($1,'public.game_guard_wheel_gift_state()','EXECUTE')",
        )
        .bind(role)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(granted, allowed, "{role} Gift guard execution");
    }
    let (security_definer, settings): (bool, Option<Vec<String>>) = sqlx::query_as(
        "SELECT prosecdef,proconfig FROM pg_proc WHERE oid='public.game_guard_wheel_gift_state()'::regprocedure")
        .fetch_one(&h.pool).await?;
    assert!(security_definer);
    assert_eq!(
        settings,
        Some(vec!["search_path=pg_catalog, public, pg_temp".into()])
    );
    let public_grants: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_proc p CROSS JOIN LATERAL aclexplode(coalesce(p.proacl,acldefault('f',p.proowner))) a WHERE p.oid='public.game_guard_wheel_gift_state()'::regprocedure AND a.grantee=0")
        .fetch_one(&h.pool).await?;
    assert_eq!(
        public_grants, 0,
        "PUBLIC cannot execute the security-definer guard"
    );

    // Each real runtime statement must fail at the privilege boundary, rather than
    // incidentally hitting a constraint or the state-to-receipt foreign key.
    for statement in [
        "UPDATE game_character_wheel_gift_receipts SET remaining_micros=0",
        "DELETE FROM game_character_wheel_gift_receipts",
        "TRUNCATE game_character_wheel_gift_receipts",
    ] {
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
            .execute(&mut *tx)
            .await?;
        let result = sqlx::query(statement).execute(&mut *tx).await;
        tx.rollback().await?;
        let error = result
            .err()
            .ok_or("runtime changed immutable Gift receipts")?;
        assert_eq!(
            error.as_database_error().and_then(|e| e.code()).as_deref(),
            Some("42501"),
            "{statement}"
        );
    }
    Ok(())
}

async fn assert_gift_snapshot_rollback(
    h: &Harness,
    authority: &crate::durability::character_authority::ReconciledCharacterAuthority<'_, '_>,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    remaining: u64,
) -> TestResult<u64> {
    use crate::durability::character_progression::CharacterProgressionError;
    use crate::durability::character_wheel::WheelOccurrence;
    const STATE: &str = "SELECT revision,remaining_micros,occurrence::text FROM game_character_wheel_gift_state WHERE character_id=encode($1,'hex')::uuid";
    const RECEIPTS: &str = "SELECT count(*) FROM game_character_wheel_gift_receipts WHERE character_id=encode($1,'hex')::uuid";
    let character = fence.character_id.as_bytes().as_slice();
    let revision: String = sqlx::query_scalar("SELECT character_revision::text FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
        .bind(character).fetch_one(&h.pool).await?;
    let second = WheelOccurrence::from_bytes(id(177)).map_err(debug)?;
    h.root
        .save_character_wheel_gift(authority, &h.node, fence, second, remaining)
        .await
        .map_err(debug)?;
    let before: (i64, i64, String) = sqlx::query_as(STATE)
        .bind(character)
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(
        (before.0, before.1),
        (2, i64::try_from(remaining)?),
        "a fresh snapshot must update the existing timer row"
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>(RECEIPTS)
            .bind(character)
            .fetch_one(&h.pool)
            .await?,
        2
    );

    // Only this isolated test database receives the CHECK. The real writer inserts
    // its receipt first, so a rejected state successor must roll back that receipt.
    // Revision two remains valid; the next physical state write is refused.
    let third = WheelOccurrence::from_bytes(id(178)).map_err(debug)?;
    let next_remaining = remaining
        .checked_sub(1)
        .filter(|value| *value > 0)
        .ok_or("remaining online cooldown")?;
    sqlx::query("ALTER TABLE game_character_wheel_gift_state ADD CONSTRAINT wheel_gift_test_refuse_revision_three CHECK (revision <> 3)")
        .execute(&h.pool).await?;
    let refused = h
        .root
        .save_character_wheel_gift(authority, &h.node, fence, third, next_remaining)
        .await;
    // Remove the fixture restriction before inspecting the result, even if the
    // writer unexpectedly accepted the operation. No production seam is changed.
    sqlx::query("ALTER TABLE game_character_wheel_gift_state DROP CONSTRAINT wheel_gift_test_refuse_revision_three")
        .execute(&h.pool).await?;
    assert!(
        matches!(
            &refused,
            Err(CharacterProgressionError::Unavailable(
                crate::durability::DurabilityError::Database(_)
            ))
        ),
        "the physical state write must fail: {refused:?}"
    );
    let after: (i64, i64, String) = sqlx::query_as(STATE)
        .bind(character)
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(
        after, before,
        "a rejected state write preserves the previous snapshot"
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>(RECEIPTS)
            .bind(character)
            .fetch_one(&h.pool)
            .await?,
        2
    );
    let retained: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_wheel_gift_receipts WHERE character_id=encode($1,'hex')::uuid AND occurrence=encode($2,'hex')::uuid)")
        .bind(character).bind(third.as_bytes().as_slice()).fetch_one(&h.pool).await?;
    assert!(
        !retained,
        "the rejected state write cannot leave a success receipt"
    );
    assert_eq!(sqlx::query_scalar::<_, String>("SELECT character_revision::text FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
        .bind(character).fetch_one(&h.pool).await?, revision);

    // Unregistered database errors are intentionally classified at DurabilityRoot.
    // Repeating the identical request after removing only the CHECK proves the
    // failure was not stale authority, receipt rebinding, or the INSERT guard.
    h.root
        .save_character_wheel_gift(authority, &h.node, fence, third, next_remaining)
        .await
        .map_err(debug)?;
    let after: (i64, i64, bool) = sqlx::query_as("SELECT revision,remaining_micros,occurrence=encode($2,'hex')::uuid FROM game_character_wheel_gift_state WHERE character_id=encode($1,'hex')::uuid")
        .bind(character).bind(third.as_bytes().as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(after, (3, i64::try_from(next_remaining)?, true));
    assert_eq!(
        sqlx::query_scalar::<_, i64>(RECEIPTS)
            .bind(character)
            .fetch_one(&h.pool)
            .await?,
        3
    );
    assert_eq!(sqlx::query_scalar::<_, String>("SELECT character_revision::text FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
        .bind(character).fetch_one(&h.pool).await?, revision);
    Ok(next_remaining)
}
