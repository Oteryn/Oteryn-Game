//! W06 client commands through the composed dispatch seam and PostgreSQL owners.
use super::{
    Dependencies, TestResult, autowalk_fixtures as wire,
    fixture::{Harness, debug, fence, run},
    quest_world_callbacks_fixtures::{boxed_quest_connection, wire as command},
};
use crate::foundation::{
    CharacterId, CharacterLease, CommandId, CommandRef, ExactActorRef, MovementLocalPosition,
    OwnerDamageCommand,
};
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    connection::{AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority},
    item_view::{ItemViewContinuity, SessionItemView},
    kill_reward::DrainOutcome,
    world_map::{MapUpdate, SessionMapView},
};
use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
use oteryn_gameplay_domain::domain::echo_warden::EchoVariant;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_protocol_oteryn::{
    attack::{
        AttackIntentDisposition, COMMAND_TYPE_ATTACK_TARGET_INTENT, decode_attack_intent_result,
        encode_attack_target_intent,
    },
    world_map::{MapOrigin, decode_world_map_snapshot},
    world_spatial::{
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection, StepDisposition, decode_step_result,
        encode_step_intent,
    },
    world_spatial_entities::EntityRef,
};
use std::sync::atomic::Ordering::Relaxed;

const RAT: &str = "oteryn:creature.rat";
const START: MovementLocalPosition = MovementLocalPosition {
    x: 1,
    y: 1,
    floor: 7,
};
const PORTAL: MovementLocalPosition = MovementLocalPosition { x: 2, ..START };

#[test]
fn client_kill_steps_through_echo_portal_and_opens_one_earned_warden_corpse() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async |admin| {
                let h = Harness::create_with_admission_seed(admin, "f_w06_wire", true, false).await?;
                let result = Box::pin(lifecycle(&h)).await;
                h.cleanup().await?;
                result?;
                eprintln!("POSTGRES_CASE_COMPLETED client_kill_steps_through_echo_portal_and_opens_one_earned_warden_corpse");
                Ok(())
            }).map_err(|error| error.to_string())
        })?
        .join().map_err(|_| "W06 wire scenario thread panicked")?
        .map_err(Into::into)
}

async fn lifecycle(h: &Harness) -> TestResult {
    use crate::map::{
        boot::{BootPins, boot},
        facts::ItemDefinition,
        overlay::map_revision,
    };
    super::prepare_current_session(h).await?;
    let mut seeded = fence(1)?;
    let (current, _) =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(seeded.game_session_id)
            .await?;
    seeded.character_lease_generation = current.current_character_lease().generation();
    let world = seeded.runtime_scope.world_id();
    let channel = seeded.runtime_scope.channel_id().ok_or("channel")?;
    let (controller, activation) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(
            world,
            Some(include_bytes!(
                "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
            )),
        );
    let active = controller.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let index = native.item_index().ok_or("item index")?;
    let item_ref = |key: &str| {
        index
            .revision(key)
            .and_then(|revision| index.definition_ref("Item", key, revision))
    };
    let (bytes, mut pins) = wire::bundle(
        item_ref(wire::DOOR).ok_or("door reference")?.get() - 1,
        item_ref(wire::COIN).ok_or("coin reference")?.get() - 1,
    )?;
    let mut authored = oteryn_world_bundle::bundle::read(&bytes)?;
    // Combat needs a source appearance for the walking fixture's ground.
    authored.manifest.palette[0].key = "oteryn:terrain.tibia.i100".to_owned();
    let bytes = oteryn_world_bundle::writer::write(
        &authored.manifest,
        &authored.sectors,
        &authored.spawns,
    )?;
    pins.digest = oteryn_world_bundle::bundle::read(&bytes)?.digest;
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    let bundle = boot(
        &bytes,
        &BootPins {
            map_revision: map_revision(&base),
            bundle: pins,
            start: wire::pos(1, 1),
        },
        world,
        channel,
        |key| {
            Some(ItemDefinition {
                reference: item_ref(key)?,
                solid: Some(key == wire::DOOR),
                blocks_projectile: key == wire::DOOR,
                pickupable: key == wire::COIN,
                door: key == wire::DOOR,
            })
        },
    )
    .map_err(debug)?;
    let cells = bundle
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let room = activation
        .qualified_room()
        .bundle_view(
            cells.clone(),
            bundle.frame_binding_digest(world),
            bundle.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: START.x,
                y: START.y,
                floor: START.floor,
            },
        )
        .ok_or("bundle room")?;
    for position in [START, PORTAL] {
        assert_eq!(
            crate::gameplay_transport::attack::in_protection_zone_rule(
                &room,
                crate::content::LogicalCell {
                    x: position.x,
                    y: position.y,
                    z: i32::from(position.floor),
                },
            ),
            Some(false),
        );
    }
    let pin = ChannelContentPin::from_activation(
        world,
        activation.activation_sequence(),
        activation.identity().server_artifact_digest(),
        activation.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (START.x, START.y, START.floor),
    );
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::text::numeric,NULL,$4,$5,$6)")
        .bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice()).bind(pin.activation_sequence().to_string())
        .bind(pin.server_artifact_digest().as_slice()).bind(pin.client_artifact_digest().as_slice())
        .bind(pin.frame_binding_digest().as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(seeded.character_id.as_bytes().as_slice()).execute(&h.pool).await?;

    let mut deps =
        Dependencies::with_content_and_capacity(pin, room, native.spell_book().clone(), 16)?;
    deps.combat_room = Some(deps.room.clone());
    let target = {
        let mut runtime = deps.runtime.lock().await;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                deps.actor,
                seeded.game_session_id,
                CharacterLease::new(
                    CharacterId::decode(seeded.character_id.as_bytes()).map_err(debug)?,
                    seeded.character_lease_generation,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        let maximum = runtime.companion_policy(RAT).map_err(debug)?.maximum_health;
        let target = runtime
            .admit_encounter_actor(RAT, maximum, PORTAL)
            .map_err(debug)?;
        runtime
            .install_creature_policy(target, RAT)
            .map_err(debug)?;
        runtime.set_test_creature_health(target, 1).map_err(debug)?;
        target
    };
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = (&cells).into();
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(seeded.item_fence());
    // Select the spatial item profile so the wire identifies each corpse on the shared tile.
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[4, 6, 11, 15, 17, 31, 42],
        )
        .ok_or("Echo wire capabilities")?;
    super::qengine_outfit_stories_fixtures::seed_production_progression_context(
        h,
        &owner,
        admitted.game_session_id,
    )
    .await?;
    Box::pin(owner.admit_progression_session(&mut admitted)).await;
    assert!(
        owner
            .progression_binding(admitted.game_session_id)
            .is_some()
    );
    deps.initialize(&owner).await;
    let peer = Box::pin(admit_party_peer(h, &deps, &owner, &mut admitted)).await?;
    let peer_actor = peer.runtime_actor.ok_or("positioned party peer")?;
    let peer_fence = peer.item_fence.ok_or("current party peer fence")?;

    owner
        .states
        .attack
        .lock()
        .await
        .kills()
        .enable_qualification_echo_portal();
    owner.states.test_owner_time.store(400_000_001, Relaxed);
    attack_until_dead(&owner, &mut admitted, target).await?;

    let visible_at = owner
        .runtime
        .lock()
        .await
        .next_echo_due_ms()
        .ok_or("portal scheduled by client kill")?;
    // The fixed owner clock encodes time plus one to reserve zero for real time.
    owner
        .states
        .test_owner_time
        .store(visible_at * 1_000 + 1, Relaxed);
    let stop = oteryn_foundation::CancellationToken::new();
    let observe_appearance = async {
        let appeared = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                if owner.runtime.lock().await.echo_portals(visible_at).count() == 1 {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await;
        stop.cancel();
        appeared
    };
    let (exit, appeared) = tokio::join!(owner.run_echo_wardens(&stop), observe_appearance);
    appeared?;
    assert_eq!(
        exit,
        crate::monster_owner_cycle::respawn_job::RespawnExit::Shutdown
    );
    assert_eq!(
        portals_on_wire(&owner, deps.actor, "portal-spawn.bin").await?,
        1
    );
    let step_id = admitted.continuity.next_command_id;
    let reply = command(
        &owner,
        &mut admitted,
        step_id,
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        encode_step_intent(StepDirection::East),
    )
    .await?;
    assert_eq!(
        decode_step_result(&reply).map_err(debug)?,
        StepDisposition::Moved
    );
    assert_eq!(
        portals_on_wire(&owner, deps.actor, "portal-entered.bin").await?,
        0
    );

    let formation = {
        let mut runtime = owner.runtime.lock().await;
        for delay in [400, 800, 1_200] {
            runtime
                .drive_echo_wardens(visible_at + delay, |position| position == PORTAL)
                .map_err(debug)?;
        }
        let formation = runtime.visible_entities().creatures;
        assert_eq!(formation.len(), 5);
        assert_eq!(
            formation
                .iter()
                .filter(|entry| runtime.echo_variant(entry.actor) == Some(EchoVariant::Warden))
                .count(),
            1
        );
        for entry in &formation {
            runtime
                .set_test_creature_health(entry.actor, 1)
                .map_err(debug)?;
        }
        formation
    };
    owner
        .states
        .test_owner_time
        .store((visible_at + 1_600) * 1_000 + 1, Relaxed);
    let step_id = admitted.continuity.next_command_id;
    let reply = command(
        &owner,
        &mut admitted,
        step_id,
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        encode_step_intent(StepDirection::West),
    )
    .await?;
    assert_eq!(
        decode_step_result(&reply).map_err(debug)?,
        StepDisposition::Moved
    );
    let warden = {
        let runtime = owner.runtime.lock().await;
        formation
            .iter()
            .find(|entry| runtime.echo_variant(entry.actor) == Some(EchoVariant::Warden))
            .ok_or("Warden in completed formation")?
            .actor
    };
    {
        let mut runtime = owner.runtime.lock().await;
        runtime.set_test_creature_health(warden, 3).map_err(debug)?;
        runtime
            .borrow_exact_actor_commit_at(visible_at + 1_600)
            .commit_damage_for_bound_attacker(
                warden,
                peer_actor,
                CommandRef::new(peer.game_session_id, CommandId::new(4).map_err(debug)?),
                0,
                OwnerDamageCommand {
                    target: RAT.as_bytes(),
                    occurrence: b"f-w06-party-warden-hit",
                    binding: b"f-w06-party-warden-hit-v1",
                    damage: 1,
                },
            )
            .map_err(debug)?;
        assert_eq!(runtime.live_creature_health(warden), Some(2));
    }
    for entry in formation {
        attack_until_dead(&owner, &mut admitted, entry.actor).await?;
    }
    let receipts: Vec<(Vec<u8>, i16)> = sqlx::query_as(
        "SELECT uuid_send(character_id), charm_points FROM game_character_echo_warden_kill_receipts
         ORDER BY character_id LIMIT 3",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        receipts,
        [
            (seeded.character_id.as_bytes().to_vec(), 2),
            (peer_fence.character_id.as_bytes().to_vec(), 2),
        ]
    );
    let credits: Vec<(Vec<u8>, i16)> = sqlx::query_as(
        "SELECT uuid_send(character_id), charm_points FROM game_character_echo_warden_rewards
         ORDER BY character_id LIMIT 3",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(credits, receipts);
    open_reward(&owner, admitted, warden).await
}

async fn admit_party_peer(
    h: &Harness,
    deps: &Dependencies,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    leader: &mut AdmittedSession,
) -> TestResult<AdmittedSession> {
    use crate::durability::fresh_admission::FreshAdmissionStore;
    use crate::gameplay_transport::{
        connection::ControllerBinding, item_fence_of, party_command::SessionPartyView,
    };
    use oteryn_protocol_oteryn::party::{
        COMMAND_TYPE_PARTY_INTENT, COMMAND_TYPE_PARTY_QUERY, PartyDisposition, PartyIntent,
        decode_party_result, encode_party_intent,
    };

    let source = super::house_transfer_fixtures::RecoverySource::start(h).await?;
    let session = super::boss_rewards_fixtures::privacy::admit_peer(h, &source.evidence, 1).await?;
    let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(session)
        .await?;
    let lease = current.current_character_lease();
    let transport = current
        .current_transport()
        .ok_or("current party transport")?;
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, lease)
            .map_err(debug)?;
        runtime
            .initialize_pinned_test_position(
                actor,
                MovementLocalPosition {
                    y: START.y + 1,
                    ..START
                },
            )
            .map_err(debug)?;
        actor
    };
    deps.initialize_player(owner, actor, session).await;
    let peer = AdmittedSession {
        game_session_id: session,
        runtime_actor: Some(actor),
        controller: Some(ControllerBinding {
            transport,
            account_id: super::fixture::id(121),
        }),
        item_fence: item_fence_of(current),
        ..*leader
    };
    let invite = encode_party_intent(PartyIntent::Invite(EntityRef {
        identity: actor.placement_identity(),
        generation: actor.actor_local_generation(),
    }))
    .map_err(debug)?;
    let command_id = leader.continuity.next_command_id;
    let sent = command(owner, leader, command_id, COMMAND_TYPE_PARTY_INTENT, invite).await?;
    assert_eq!(
        decode_party_result(&sent).map_err(debug)?.disposition,
        PartyDisposition::Ok
    );

    let mut peer_view = SessionPartyView::default();
    let query = owner
        .party_wire_command(peer, 1, COMMAND_TYPE_PARTY_QUERY, &[], &mut peer_view)
        .await
        .ok_or("party invitations reply")?;
    let query = decode_party_result(&query).map_err(debug)?;
    assert_eq!(query.disposition, PartyDisposition::Ok);
    assert_eq!(query.invitations.len(), 1);
    let accept =
        encode_party_intent(PartyIntent::Accept(query.invitations[0].handle)).map_err(debug)?;
    let joined = owner
        .party_wire_command(peer, 2, COMMAND_TYPE_PARTY_INTENT, &accept, &mut peer_view)
        .await
        .ok_or("party join reply")?;
    let joined = decode_party_result(&joined).map_err(debug)?;
    assert_eq!(joined.disposition, PartyDisposition::Ok);
    let membership = owner
        .party_wire_command(peer, 3, COMMAND_TYPE_PARTY_QUERY, &[], &mut peer_view)
        .await
        .ok_or("joined party membership reply")?;
    let membership = decode_party_result(&membership).map_err(debug)?;
    assert_eq!(membership.disposition, PartyDisposition::Ok);
    assert_eq!(membership.members.len(), 2);
    Ok(peer)
}

async fn attack_until_dead(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    creature: ExactActorRef,
) -> TestResult {
    let id = admitted.continuity.next_command_id;
    let payload = encode_attack_target_intent(Some(&EntityRef {
        identity: creature.placement_identity(),
        generation: creature.actor_local_generation(),
    }))
    .map_err(debug)?;
    let reply = command(
        owner,
        admitted,
        id,
        COMMAND_TYPE_ATTACK_TARGET_INTENT,
        payload,
    )
    .await?;
    assert_eq!(
        decode_attack_intent_result(&reply).map_err(debug)?,
        AttackIntentDisposition::Ok
    );
    let attacker = admitted.runtime_actor.ok_or("wire player")?;
    for _ in 0..20 {
        owner.states.test_owner_time.fetch_add(3_000_000, Relaxed);
        owner
            .refresh_attack_weapon(attacker, admitted.game_session_id)
            .await;
        owner.drain_auto_attacks().await;
        if owner
            .runtime
            .lock()
            .await
            .live_creature_health(creature)
            .is_none_or(|health| health == 0)
        {
            assert_eq!(
                Box::pin(owner.drain_kill_rewards(admitted.game_session_id)).await,
                DrainOutcome::Drained
            );
            return Ok(());
        }
    }
    Err("wire attack did not kill the target in 20 swings".into())
}

async fn portals_on_wire(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    observer: ExactActorRef,
    recording: &str,
) -> TestResult<usize> {
    let mut view = SessionMapView::default();
    let mut items = SessionItemView::resume(ItemViewContinuity::default()).with_map_view();
    let update = owner
        .observe_world_map(observer, &mut view, &mut items)
        .await
        .ok_or("map observation")?
        .map_err(debug)?
        .ok_or("map update")?;
    let MapUpdate::Snapshot(snapshot) = update else {
        return Err("first map update must be a snapshot".into());
    };
    capture(recording, &snapshot.payload)?;
    let map = decode_world_map_snapshot(&snapshot.payload).map_err(debug)?;
    let mut count = 0;
    for item in map
        .tiles
        .iter()
        .flat_map(|tile| &tile.items)
        .filter(|item| item.appearance_id == 54_133)
    {
        assert!(matches!(item.origin, MapOrigin::Handle(_)));
        assert_eq!(item.count, 1);
        count += 1;
    }
    Ok(count)
}

async fn open_reward(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    warden: ExactActorRef,
) -> TestResult {
    use oteryn_protocol_oteryn::{
        MessageType, decode_snapshot_chunk, decode_state_delta, decode_wire_envelope,
        item_view::{STATE_DOMAIN_OPEN_CONTAINER, decode_open_container},
        world_object::{
            COMMAND_TYPE_USE_INTENT, UseDisposition, decode_use_result, encode_use_item_intent,
        },
        world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
        world_spatial_entities::{
            EntityDetail, EntityFields, decode_world_spatial_entities_snapshot_with_fields,
        },
    };
    use tokio::io::AsyncWriteExt;

    let identity = warden.corpse_identity();
    let corpse = owner
        .runtime
        .lock()
        .await
        .bound_corpse(identity)
        .ok_or("durably bound Warden corpse")?;
    let contents = owner
        .root
        .read_corpse_contents(owner.character, corpse.item.item_instance_id)
        .await
        .map_err(debug)?
        .ok_or("persisted Warden corpse contents")?;
    let index = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|native| native.item_index())
        .ok_or("Item definition index")?;
    let mut expected = Vec::new();
    let mut callback_rewards = [0, 0];
    for entry in contents {
        let definition = entry.item.definition;
        let key = definition.production_key.as_str();
        let scroll = ("oteryn:item.tibia.i53751"..="oteryn:item.tibia.i53774").contains(&key);
        let catalyst = [
            "oteryn:item.tibia.i54266",
            "oteryn:item.tibia.i51588",
            "oteryn:item.tibia.i51589",
        ]
        .contains(&key);
        callback_rewards[0] += u32::from(scroll) * entry.item.quantity;
        callback_rewards[1] += u32::from(catalyst) * entry.item.quantity;
        let reference = index
            .definition_ref("Item", key, &definition.revision_ref)
            .ok_or("corpse loot definition")?;
        expected.push((reference.get(), entry.item.quantity));
    }
    assert_eq!(callback_rewards, [1, 1]);

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let driving = async {
        let handle = loop {
            let bytes = wire::read(&mut client).await?;
            let frame = decode_wire_envelope(&bytes).map_err(debug)?;
            if frame.message_type() != MessageType::SnapshotChunk {
                continue;
            }
            let (_, domains) = decode_snapshot_chunk(frame.payload()).map_err(debug)?;
            if let Some(domain) = domains
                .iter()
                .find(|domain| domain.domain_id == STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY)
            {
                let fields =
                    EntityFields::selected(admitted.continuity.selected_capabilities.as_slice());
                let (snapshot, _) =
                    decode_world_spatial_entities_snapshot_with_fields(domain.payload, fields)
                        .map_err(debug)?;
                let mut matches = snapshot
                    .entities
                    .iter()
                    .filter(|entity| entity.entity.identity == identity);
                let corpse = matches.next().ok_or("Warden corpse on visibility wire")?;
                assert!(matches.next().is_none());
                match corpse.detail {
                    EntityDetail::Object {
                        item_handle: Some(handle),
                        ..
                    }
                    | EntityDetail::ObjectWithAppearance {
                        item_handle: Some(handle),
                        ..
                    } => break handle,
                    _ => return Err("Warden corpse lacks a use handle".into()),
                }
            }
        };
        let id = admitted.continuity.next_command_id;
        wire::send(
            &mut client,
            id,
            COMMAND_TYPE_USE_INTENT,
            &encode_use_item_intent(handle),
        )
        .await?;
        let mut opened = None;
        let mut committed = false;
        while opened.is_none() || !committed {
            let bytes = wire::read(&mut client).await?;
            let frame = decode_wire_envelope(&bytes).map_err(debug)?;
            match frame.message_type() {
                MessageType::StateDelta => {
                    let delta = decode_state_delta(frame.payload()).map_err(debug)?;
                    if delta.domain_id == STATE_DOMAIN_OPEN_CONTAINER {
                        assert!(opened.is_none());
                        capture("open-reward.bin", frame.payload())?;
                        opened = Some(decode_open_container(delta.payload).map_err(debug)?);
                    }
                }
                MessageType::CommandResult => {
                    let result = oteryn_protocol_oteryn::decode_command_result(frame.payload())
                        .map_err(debug)?;
                    assert_eq!(result.command_id, id);
                    assert_eq!(
                        decode_use_result(result.payload).map_err(debug)?,
                        UseDisposition::Committed
                    );
                    committed = true;
                }
                _ => {}
            }
        }
        let open = opened.ok_or("Warden corpse open delta")?;
        assert_eq!(open.container_handle, Some(handle));
        assert_eq!(
            open.entries
                .iter()
                .map(|entry| (entry.item_definition_ref.get(), entry.count.get()))
                .collect::<Vec<_>>(),
            expected,
        );
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    tokio::try_join!(
        async {
            let _ = boxed_quest_connection(&mut server, admitted, owner).await;
            Ok(())
        },
        driving
    )?;
    Ok(())
}

// Record the protocol payloads only when preparing the client replay fixture.
fn capture(file: &str, bytes: &[u8]) -> TestResult {
    if let Some(directory) = std::env::var_os("OTERYN_W06_WIRE_CAPTURE_DIR") {
        std::fs::write(std::path::Path::new(&directory).join(file), bytes)?;
    }
    Ok(())
}
