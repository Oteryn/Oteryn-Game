//! Replay original monster spell and field publications through the client session.
use super::super::TestResult;
use super::super::fixture::{debug, id, join_two};
use super::super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
use super::super::loop_monster_fixtures::fixture::{cell, dependencies, run_case};
use super::super::srx3_native_source_cast_fixtures::{
    NativeOwnerClock, drain_ready_monster_melee_at,
};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::gameplay_transport::{
    capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
    connection::{FirstEntryOutcome, LivenessPolicy, serve_admitted},
    item_fence_of,
};
use oteryn_protocol_oteryn::{
    MessageType, ServerAcceptedValue, actor_spell, decode_state_delta, decode_wire_envelope,
    encode_server_accepted, presentation, world_map,
};
use oteryn_session::{Admission, Session, SessionEvent, read_frame, write_frame};
use std::time::Duration;

#[derive(Debug, PartialEq, Eq)]
enum CombatEvent {
    Health(u32),
    Presentation(Vec<presentation::PresentationEvent>),
    MapRevision(u64),
}

#[test]
fn w01c_client_replays_hunter_arrow_and_health_in_original_wire_order_once() -> TestResult {
    replay_attack(
        "w01c_client_replays_hunter_arrow_and_health_in_original_wire_order_once",
        ReplayAttack::Arrow,
    )
}

#[test]
fn w01c_client_replays_one_fire_elemental_field_and_exact_health() -> TestResult {
    replay_attack(
        "w01c_client_replays_one_fire_elemental_field_and_exact_health",
        ReplayAttack::FireField,
    )
}

#[derive(Clone, Copy)]
enum ReplayAttack {
    Arrow,
    FireField,
}

fn replay_attack(name: &'static str, attack: ReplayAttack) -> TestResult {
    run_case(async move |h| {
        prepare_owned_session(h).await?;
        let recovery = RecoverySource::start(h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (content, pin) =
            crate::content::native_gameplay::test_support::activated_loop_monster(world, false);
        let active = content.active().ok_or("active native generation")?;
        let (deps, rat) = dependencies(active, &pin)?;
        let mut owner = deps.owner(h, &authority);
        owner.evidence = &recovery.evidence;
        owner.active_generation = Some(active);
        owner.movement_cells = deps.room.movement_cells().into();
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let (key, capabilities) = match attack {
            ReplayAttack::Arrow => ("oteryn:creature.hunter", [6, 17, 23].as_slice()),
            ReplayAttack::FireField => (
                "oteryn:creature.fire_elemental",
                [4, 6, 17, 18, 23].as_slice(),
            ),
        };
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, capabilities)
                .ok_or("monster attack observation capabilities")?;
        let field = if matches!(attack, ReplayAttack::FireField) {
            let items = active
                .native_gameplay()
                .and_then(|native| native.item_index())
                .ok_or("committed content item index")?;
            let key = "oteryn:item.tibia.i2118";
            Some(world_map::MapDefinition::Item(
                items
                    .definition_ref(
                        "Item",
                        key,
                        items.revision(key).ok_or("fire field revision")?,
                    )
                    .ok_or("fire field reference")?,
            ))
        } else {
            None
        };
        let session = admitted.game_session_id;
        admitted.item_fence = item_fence_of(
            FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(session)
                .await?
                .0,
        );
        let fence = admitted.item_fence.ok_or("admitted Character fence")?;
        let character =
            crate::foundation::CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?;
        let lease =
            crate::foundation::CharacterLease::new(character, fence.character_lease_generation)
                .map_err(debug)?;
        let monster = {
            let mut runtime = owner.runtime.lock().await;
            runtime
                .bind_attacker_lease(deps.actor, session, lease)
                .map_err(debug)?;
            runtime.remove_encounter_actor(rat).map_err(debug)?;
            let pin = runtime.content_pin().clone();
            runtime
                .realize_native_qualification_spawn(pin, key, cell(-2))
                .map_err(debug)?
                .actor
        };
        owner.states.command_ingress.admit(session);
        if matches!(attack, ReplayAttack::FireField) {
            let runtime = owner.runtime.lock().await;
            owner
                .states
                .spell_states
                .lock()
                .await
                .initialize(
                    &runtime,
                    deps.actor,
                    session,
                    crate::spell::cast::CharacterCastFacts {
                        max_health: 20_000,
                        ..crate::gameplay_transport::actor_spell::tests::FACTS
                    },
                    (0, 0),
                    owner.owner_now(),
                )
                .ok_or("field target vitals")?;
        } else {
            deps.initialize_player(&owner, deps.actor, session).await;
        }
        let clock = NativeOwnerClock::new(&owner);
        let start = owner.owner_now().get();
        clock.set(start);
        let (server, mut capture) = tokio::io::duplex(256 << 10);
        let mut server = super::super::wire_ready_fixtures::ready_input(server, owner.root);
        let serving = async {
            let policy = LivenessPolicy {
                interval: Duration::from_secs(1),
                missed_limit: 20,
            };
            let _ = serve_admitted(&mut server, admitted, &owner, policy).await;
            drop(server);
        };
        let recording = async {
            let mut frames = Vec::new();
            // The first probe proves that join completed and presentation cursors were installed.
            loop {
                let frame = read_frame(&mut capture).await?;
                let kind = decode_wire_envelope(&frame).map_err(debug)?.message_type();
                frames.push(frame);
                if kind == MessageType::LivenessProbe {
                    break;
                }
            }
            let health = async || {
                let runtime = owner.runtime.lock().await;
                let states = owner.states.spell_states.lock().await;
                states
                    .get(&runtime, deps.actor, session)
                    .map(|state| state.vitals().health)
                    .ok_or("admitted player vitals")
            };
            let initial = health().await?;
            let receipts = async || {
                sqlx::query_scalar::<_, i64>(
                    "SELECT count(*) FROM game_spell_item_receipts WHERE cause_kind=1 AND creature_placement=$1 AND spell_production_key=$2"
                ).bind(monster.placement_identity().as_slice())
                    .bind("oteryn:ability.creature.fire_elemental.attack-3")
                    .fetch_one(&h.pool).await
            };
            let mut settled = None;
            let turn_limit = if field.is_some() { 128 } else { 32 };
            for tick in 1..=turn_limit {
                let now = start + tick * 1_000_000;
                clock.set(now);
                {
                    let mut runtime = owner.runtime.lock().await;
                    crate::movement::relocate::relocate_creature(
                        &mut runtime,
                        monster,
                        deps.room.movement_cells(),
                        &std::collections::BTreeSet::new(),
                        cell(-2),
                    )
                    .map_err(debug)?;
                }
                drain_ready_monster_melee_at(&owner, now).await?;
                let hit = health().await?;
                if field.is_some() {
                    if receipts().await? == 1 {
                        settled = Some(hit);
                        break;
                    }
                } else if hit < initial {
                    // https://tibia.fandom.com/wiki/Hunter (Arrow, 0–100 physical damage).
                    assert!((1..=100).contains(&(initial - hit)));
                    settled = Some(hit);
                    break;
                }
            }
            let hit = settled.ok_or("the native monster attack never settled")?;
            let mut observed = Vec::new();
            let mut probes_after_attack = 0;
            while probes_after_attack < 2 {
                let frame = read_frame(&mut capture).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                if let Some(event) = combat_event(&frame)? {
                    observed.push(event);
                }
                let saw_health = hit == initial || observed.contains(&CombatEvent::Health(hit));
                let saw_attack = if field.is_some() {
                    observed
                        .iter()
                        .any(|event| matches!(event, CombatEvent::MapRevision(_)))
                } else {
                    observed
                        .iter()
                        .any(|event| matches!(event, CombatEvent::Presentation(_)))
                };
                if saw_health && saw_attack && envelope.message_type() == MessageType::LivenessProbe
                {
                    probes_after_attack += 1;
                }
                frames.push(frame);
            }
            assert_eq!(health().await?, hit);
            if field.is_some() {
                assert_eq!(receipts().await?, 1);
                assert_eq!(
                    observed
                        .iter()
                        .filter(|event| matches!(event, CombatEvent::MapRevision(_)))
                        .count(),
                    1
                );
            } else {
                assert_eq!(observed.len(), 2, "one HP delta and one presentation batch");
                assert!(observed.contains(&CombatEvent::Health(hit)));
                assert!(observed.iter().any(|event| matches!(
                    event,
                    CombatEvent::Presentation(events)
                        if matches!(events.as_slice(), [event] if matches!(
                            event.kind, presentation::PresentationEventKind::Missile { .. }
                        ))
                )));
            }
            drop(capture);
            Ok::<_, Box<dyn std::error::Error>>((frames, initial, hit, observed))
        };
        let ((), recorded) =
            tokio::time::timeout(Duration::from_secs(15), join_two(serving, recording)).await?;
        let (frames, initial, hit, observed) = recorded?;

        let selected = admitted.continuity.selected_capabilities.as_slice();
        let accepted = encode_server_accepted(&ServerAcceptedValue {
            game_session_id: session,
            world_id: admitted.world_id,
            channel_id: admitted.channel_id,
            connection_generation: admitted.continuity.connection_generation,
            current_server_sequence: admitted.continuity.server_sequence,
            next_command_id: admitted.continuity.next_command_id,
            schema_revision: 1,
            selected_capabilities: selected,
        })
        .map_err(debug)?;
        let (client, mut replay_peer) = tokio::io::duplex(256 << 10);
        let (applied, wait_for_apply) = tokio::sync::oneshot::channel();
        let replay = async {
            let bootstrap = read_frame(&mut replay_peer).await?;
            assert_eq!(
                decode_wire_envelope(&bootstrap)
                    .map_err(debug)?
                    .message_type(),
                MessageType::ClientBootstrap
            );
            write_frame(&mut replay_peer, &accepted).await?;
            for frame in &frames {
                write_frame(&mut replay_peer, frame).await?;
            }
            wait_for_apply.await?;
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let apply = async {
            let mut view = Session::admit(
                client,
                Admission {
                    schema_revision: 1,
                    appearance_items: None,
                    character_id: oteryn_protocol_oteryn::CharacterId::decode(character.as_bytes())
                        .map_err(debug)?,
                    admission_material: b"w01c Hunter wire replay",
                    client_build_id: "w01c-hunter-replay",
                    supported_capabilities: selected,
                    deadline: Duration::from_secs(5),
                },
            )
            .await?;
            assert_eq!(view.actor_vitals().map(|v| v.health), Some(initial));
            if let Some(field) = field {
                let map = view.world_map_snapshot().ok_or("field baseline map")?;
                assert!(
                    !map.tiles
                        .iter()
                        .flat_map(|tile| &tile.items)
                        .any(|item| item.definition == field)
                );
            }
            let mut actual = Vec::new();
            while actual.len() < observed.len() {
                for event in view.wait_for_events(Duration::from_secs(5)).await? {
                    match event {
                        SessionEvent::ActorVitals(delta) => {
                            actual.push(CombatEvent::Health(delta.value.health))
                        }
                        SessionEvent::Presentation(delta) => {
                            actual.push(CombatEvent::Presentation(delta.value))
                        }
                        SessionEvent::WorldMap(delta) => {
                            if let Some(field) = field {
                                assert_eq!(
                                    delta
                                        .value
                                        .tiles
                                        .iter()
                                        .flat_map(|tile| &tile.items)
                                        .filter(|item| item.definition == field)
                                        .count(),
                                    1
                                );
                            }
                            actual.push(CombatEvent::MapRevision(delta.new_revision));
                        }
                        _ => {}
                    }
                }
            }
            assert_eq!(actual, observed);
            assert_eq!(view.actor_vitals().map(|v| v.health), Some(hit));
            applied.send(()).map_err(|()| "wire replay peer dropped")?;
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (sent, checked) =
            tokio::time::timeout(Duration::from_secs(10), join_two(replay, apply)).await?;
        sent?;
        checked?;
        eprintln!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

fn combat_event(frame: &[u8]) -> TestResult<Option<CombatEvent>> {
    let envelope = decode_wire_envelope(frame).map_err(debug)?;
    if envelope.message_type() != MessageType::StateDelta {
        return Ok(None);
    }
    let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
    match delta.domain_id {
        actor_spell::STATE_DOMAIN_ACTOR_VITALS => Ok(Some(CombatEvent::Health(
            actor_spell::decode_actor_vitals(delta.payload)
                .map_err(debug)?
                .health,
        ))),
        presentation::STATE_DOMAIN_WORLD_PRESENTATION => Ok(Some(CombatEvent::Presentation(
            presentation::decode_presentation_batch(delta.payload).map_err(debug)?,
        ))),
        world_map::STATE_DOMAIN_WORLD_MAP_VIEW => {
            Ok(Some(CombatEvent::MapRevision(delta.new_revision)))
        }
        _ => Ok(None),
    }
}
