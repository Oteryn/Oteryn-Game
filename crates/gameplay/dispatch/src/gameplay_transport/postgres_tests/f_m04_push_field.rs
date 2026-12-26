use super::appearance_change_postgres_fixtures::observer_visibility_tests as observer;
use super::autowalk_fixtures::{at, place, read, send};
use super::creature_push_fixtures::{bundle, reference};
use super::death_ml_loss_composed_fixtures::production_generation_with_pin;
use super::f_m04_push_clock::prepare_push_policy;
use super::fixture::{Harness, debug, id, join_two, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::native_map_items_abi::{
    NativeMapInitializationProof, NativeMapItemPlacement, NativeMapOwnerBinding,
    map_initializer_seal,
};
use crate::foundation::{ChannelContentPin, ExactActorRef, GameSessionId};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    AdmittedSession, ControllerBinding, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS,
    serve_admitted,
};
use crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities;
use crate::map::boot::{BootPins, boot};
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::creature_push::{
    COMMAND_TYPE_CREATURE_PUSH_INTENT, CreaturePushDisposition, CreaturePushIntent,
    encode_creature_push_intent,
};
use oteryn_protocol_oteryn::world_spatial::{ActorPosition, STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY};
use oteryn_protocol_oteryn::world_spatial_entities::{
    DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2, EntityRef,
    decode_world_spatial_entities_delta_with_item_handles,
};
use oteryn_protocol_oteryn::{
    CommandStatus, MessageType, decode_command_result, decode_state_delta, decode_wire_envelope,
};
use std::time::Duration;
use tokio::io::{AsyncWriteExt, DuplexStream};

struct FieldPlacement {
    binding: NativeMapOwnerBinding,
    placement: [NativeMapItemPlacement; 1],
}

impl map_initializer_seal::Sealed for FieldPlacement {}

impl NativeMapInitializationProof for FieldPlacement {
    fn current_binding(&self) -> Result<NativeMapOwnerBinding, &'static str> {
        Ok(self.binding.clone())
    }

    fn placements(&self) -> &[NativeMapItemPlacement] {
        &self.placement
    }
}

#[test]
fn pushed_player_field_effect_and_position_are_saved_and_published() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async |admin| {
                let h = Harness::create_with_admission_seed(admin, "m04_durable_field", true, false).await?;
                prepare_current_session(&h).await?;
                h.seed_pvp_target().await?;
                observer::admit(&h).await?;
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
                let scope = super::fixture::fence(1)?.runtime_scope;
                let world_id = scope.world_id();
                let channel = crate::foundation::ChannelId::decode(&super::fixture::id(43)).map_err(debug)?;
                let (controller, native_pin) = production_generation_with_pin(world_id, "content-1")?;
                let active = controller.active().ok_or("active generation")?;
                let entry = native_pin.qualified_room();
                let (bytes, bundle) = bundle(None)?;
                let base = crate::map::load(&bytes, &bundle).map_err(debug)?;
                let world = boot(
                    &bytes,
                    &BootPins {
                        map_revision: crate::map::overlay::map_revision(&base),
                        bundle,
                        start: TilePos { x: 2, y: 2, floor: -7 },
                    },
                    world_id,
                    channel,
                    |key| {
                        Some(crate::map::facts::ItemDefinition {
                            reference: std::num::NonZeroU32::new(match key {
                                "oteryn:item.tibia.i3944" => 4,
                                "oteryn:item.tibia.i3945" => 5,
                                "oteryn:item.tibia.i12368" => 6,
                                "oteryn:item.tibia.i12369" => 7,
                                _ => return None,
                            })?,
                            solid: Some(false),
                            blocks_projectile: false,
                            pickupable: false,
                            door: false,
                        })
                    },
                ).map_err(debug)?;
                let cells = world.movement_cells(entry.movement_cells()).map_err(debug)?;
                let room = entry.bundle_view(
                    cells.clone(),
                    native_pin.frame_binding().digest(),
                    world.map_revision_digest(),
                    crate::content::NativeEntryStart { x: 2, y: 2, floor: 7 },
                ).ok_or("field room")?;
                let pin = ChannelContentPin::from_activation(
                    world_id,
                    native_pin.activation_sequence(),
                    native_pin.identity().server_artifact_digest(),
                    native_pin.identity().client_artifact_digest(),
                    room.frame_binding().digest(),
                    room.map_revision_digest(),
                    (2, 2, 7),
                );
                prepare_push_policy(&h, scope, &room).await?;
                let mut deps = Dependencies::with_content(
                    pin,
                    entry.clone(),
                    active.native_gameplay().ok_or("native content")?.spell_book().clone(),
                )?;
                deps.combat_room = Some(room.clone());
                let mut owner = deps.owner(&h, &authority);
                owner.active_generation = Some(active);
                owner.movement_cells = (&cells).into();
                deps.runtime.lock().await.initialize_first_entry_position(deps.actor).map_err(debug)?;
                owner.required_capabilities = BoundRequiredCapabilities::for_channel_boot(
                    &[11, 30],
                    scope,
                    1,
                    "policy-1",
                    BUNDLE_WORLD_OFFERED_CAPABILITIES,
                ).map_err(debug)?;
                let mut admitted = deps.admitted;
                admitted.first_entry = FirstEntryOutcome::Positioned;
                admitted.continuity.selected_capabilities =
                    SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 13, 30, 82])
                        .ok_or("push capability")?;
                let target = observer::initialize(&deps, &owner).await?;
                let target_session = GameSessionId::decode(&id(110)).map_err(debug)?;
                let account: Vec<u8> = sqlx::query_scalar(
                    "SELECT uuid_send(account_id) FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid"
                ).bind(id(101).as_slice()).fetch_one(&h.pool).await?;
                let mut peer = AdmittedSession {
                    runtime_actor: Some(target),
                    game_session_id: target_session,
                    controller: Some(ControllerBinding {
                        transport: crate::foundation::AuthenticatedTransportRefV1::decode(&[8; 16]).map_err(debug)?,
                        account_id: account.try_into().map_err(|_| "target account UUID")?,
                    }),
                    ..admitted
                };
                owner.admit_progression_session(&mut peer).await;
                let store = crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone());
                let current = store.current_session(admitted.game_session_id).await?;
                owner.runtime.lock().await.bind_attacker_lease(
                    deps.actor, admitted.game_session_id, current.current_character_lease(),
                ).map_err(debug)?;
                let landing = at(4, 2);
                place(&owner, peer, at(3, 2)).await?;
                let bound = owner.current_monk_fence(target_session).await
                    .map_err(|()| "target position fence unavailable")?
                    .ok_or("target position fence")?;
                assert!(owner.track_restored(
                    target_session,
                    target,
                    &crate::gameplay_transport::last_position::AdmissionPosition::FirstLogin,
                    bound,
                ));
                assert_eq!(owner.write_due_last_positions(true).await, 0);
                let baseline = stored_position(&h).await?;
                assert_eq!((baseline.0, baseline.1, baseline.2), (3, 2, 7));

                let proof = {
                    let runtime = owner.runtime.lock().await;
                    let field = crate::durability::native_world_items::SpellGroundTarget::for_native_tile_read(
                        &room, &runtime, landing,
                    )?;
                    let native = active.native_gameplay().ok_or("native content")?;
                    let key = "oteryn:item.tibia.i2126";
                    let revision = native.item_index().and_then(|items| items.revision(key))
                        .ok_or("energy field revision")?;
                    FieldPlacement {
                        binding: NativeMapOwnerBinding {
                            world: world_id,
                            channel,
                            scope_generation: runtime.binding().scope_generation().get(),
                            content_digest: runtime.content_pin().server_artifact_digest(),
                            map_digest: room.map_revision_digest(),
                            frame_digest: room.frame_binding().digest(),
                        },
                        placement: [NativeMapItemPlacement {
                            placement_key: "fixture:m04-energy-field".into(),
                            definition: crate::durability::item_mint::TypedDefinitionRef {
                                family: "Item".into(),
                                production_key: key.into(),
                                revision_ref: revision.into(),
                            },
                            quantity: 1,
                            ground: field.placement(b"fixture:m04-energy-field".to_vec()),
                            source_binding: br#"{"fixture":"m04-energy-field"}"#.to_vec(),
                            source_attributes: serde_json::json!({}),
                            blocks_movement: false,
                            blocks_projectile: false,
                            immovable_block_solid: false,
                            owner_kind: None,
                        }],
                    }
                };
                let permit = owner.optional_spell_lane_permit().await.ok_or("field initialization lane")?;
                let mut tx = h.pool.begin().await?;
                sqlx::query("SET LOCAL ROLE oteryn_game_runtime").execute(&mut *tx).await?;
                let minted = crate::durability::native_map_items::initialize_in_transaction(
                    &mut tx, &permit, &h.root, &authority, &h.node, &proof,
                ).await.map_err(debug)?;
                assert_eq!(minted.len(), 1);
                tx.commit().await?;
                drop(permit);

                // The push waits its real one-second delay (creature_push.rs PUSH_DELAY), so it
                // runs on the live clock; keep the first parse out of the forced STEP.
                super::first_step_statics::load_first_step_statics(&owner)?;
                let before = health(&owner, target, target_session).await?;
                let target_ref = reference(&owner, target).await?;
                let wire_landing = ActorPosition { x: landing.x, y: landing.y, floor: landing.floor };
                let intent = encode_creature_push_intent(&CreaturePushIntent {
                    target: target_ref,
                    destination: wire_landing,
                }).map_err(debug)?;
                let (mut pusher_server, mut pusher_client) = tokio::io::duplex(1 << 20);
                let (mut target_server, mut target_client) = tokio::io::duplex(1 << 20);
                let (_, result) = join_two(join_two(
                    serve_admitted(&mut pusher_server, admitted, &owner, IDLE_LIVENESS),
                    serve_admitted(&mut target_server, peer, &owner, IDLE_LIVENESS),
                ), async {
                    let result = tokio::time::timeout(Duration::from_secs(20), async {
                        joined(&mut pusher_client).await?;
                        joined(&mut target_client).await?;
                        send(&mut pusher_client, 1, COMMAND_TYPE_CREATURE_PUSH_INTENT, &intent).await?;
                        observed_push(&mut pusher_client, target_ref, wire_landing, false).await?;
                        observed_push(&mut target_client, target_ref, wire_landing, true).await?;
                        Ok::<(), Box<dyn std::error::Error>>(())
                    }).await;
                    pusher_client.shutdown().await?;
                    target_client.shutdown().await?;
                    result?
                }).await;
                result?;
                let after = health(&owner, target, target_session).await?;
                assert!(after < before, "environmental energy hit {before} -> {after}");
                assert_eq!(owner.write_due_last_positions(true).await, 0);
                assert_eq!(
                    stored_position(&h).await?,
                    (landing.x, landing.y, landing.floor, Some(i32::try_from(after)?)),
                );

                drop(owner);
                drop(authority);
                drop(seal);
                h.cleanup().await?;
                println!("POSTGRES_CASE_COMPLETED m04_durable_field");
                Ok(())
            }).map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "durable field push panicked")?
        .map_err(Into::into)
}

async fn health(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
) -> TestResult<u32> {
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    Ok(states
        .get(&runtime, actor, session)
        .ok_or("target spell state")?
        .vitals()
        .health)
}

async fn stored_position(h: &Harness) -> TestResult<(i32, i32, i16, Option<i32>)> {
    Ok(sqlx::query_as(
        "SELECT tile_x,tile_y,tile_floor,health FROM game_character_last_positions WHERE character_id=encode($1,'hex')::uuid"
    ).bind(id(101).as_slice()).fetch_one(&h.pool).await?)
}

async fn joined(client: &mut DuplexStream) -> TestResult {
    loop {
        let frame = read(client).await?;
        if decode_wire_envelope(&frame)?.message_type() == MessageType::SnapshotCommit {
            return Ok(());
        }
    }
}

async fn observed_push(
    client: &mut DuplexStream,
    target: EntityRef,
    landing: ActorPosition,
    own: bool,
) -> TestResult {
    let mut published = false;
    let mut accepted = own;
    while !published || !accepted {
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        match envelope.message_type() {
            MessageType::StateDelta => {
                let delta = decode_state_delta(envelope.payload())?;
                if delta.domain_id == STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY
                    && delta.delta_type == DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2
                {
                    let view = decode_world_spatial_entities_delta_with_item_handles(delta.payload)
                        .map_err(debug)?;
                    if own {
                        published |= view.actor_position == landing;
                    } else {
                        published |= view
                            .update
                            .iter()
                            .any(|entity| entity.entity == target && entity.position == landing);
                    }
                }
            }
            MessageType::CommandResult => {
                let reply = decode_command_result(envelope.payload())?;
                assert_eq!(reply.command_id, 1);
                assert_eq!(reply.status, CommandStatus::Accepted);
                assert_eq!(reply.payload, [8, CreaturePushDisposition::Moved as u8]);
                accepted = true;
            }
            _ => {}
        }
    }
    Ok(())
}
