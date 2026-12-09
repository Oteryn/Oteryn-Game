use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_pin};
use super::fixture::{Harness, debug, id, join_two, run};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session, resume_same_session};
use super::item_look_fixtures::{read_frame, seed_main_backpack};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{
    ChannelContentPin, CharacterLease, MessageType, MovementLocalPosition, decode_wire_envelope,
};
use crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority,
    LivenessPolicy, UseCommand, serve_admitted,
};
use crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities;
use crate::gameplay_transport::{SeamRooms, item_fence_of};
use crate::spell::cast::CharacterCastFacts;
use oteryn_protocol_oteryn::actor_spell::SpellTargetPosition;
use oteryn_protocol_oteryn::item_view::{
    STATE_DOMAIN_CHARACTER_INVENTORY, decode_character_inventory,
};
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, UseDisposition, UseIntent, UseTarget, decode_use_result,
    encode_item_use_intent,
};
use oteryn_protocol_oteryn::world_spatial::StepDirection;
use oteryn_protocol_oteryn::{
    CommandStatus, decode_command_result, decode_snapshot_chunk,
    world_map::{self, MapOrigin, MapViewHeader},
};
use std::time::Duration;
use tokio::io::{AsyncWriteExt, DuplexStream};

#[test]
fn field_rune_refuses_occupied_blocked_off_floor_unreachable_and_stale_targets() -> TestResult {
    postgres_case(
        "field_rune_refuses_occupied_blocked_off_floor_unreachable_and_stale_targets",
        async |admin| field_placement(admin, Scenario::Refusals).await,
    )
}

#[test]
fn native_fire_rune_contact_and_each_decay_stage_reach_the_server_reply() -> TestResult {
    postgres_case(
        "native_fire_rune_contact_and_each_decay_stage_reach_the_server_reply",
        async |admin| field_placement(admin, Scenario::Element(&FIRE, true)).await,
    )
}

#[test]
fn field_runes_schedule_reference_stages_and_apply_safe_or_harmful_contact() -> TestResult {
    postgres_case(
        "field_runes_schedule_reference_stages_and_apply_safe_or_harmful_contact",
        async |admin| {
            for element in [&FIRE, &SAFE_FIRE, &POISON, &ENERGY] {
                field_placement(admin.clone(), Scenario::Element(element, false)).await?;
            }
            Ok(())
        },
    )
}

#[test]
fn lost_field_placement_ack_replays_across_caster_generation_once() -> TestResult {
    postgres_case(
        "lost_field_placement_ack_replays_across_caster_generation_once",
        async |admin| field_placement(admin, Scenario::LostAck).await,
    )
}

fn postgres_case<F>(name: &'static str, test: F) -> TestResult
where
    F: AsyncFnOnce(String) -> TestResult + Send + 'static,
{
    std::thread::Builder::new()
        .name(name.into())
        .stack_size(64 << 20)
        .spawn(move || {
            run(async |admin| {
                tokio::time::timeout(Duration::from_secs(180), test(admin)).await??;
                println!("POSTGRES_CASE_COMPLETED {name}");
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| format!("{name} panicked"))??;
    Ok(())
}

#[derive(Clone, Copy)]
enum Scenario {
    Refusals,
    LostAck,
    Element(&'static Element, bool),
}

struct Element {
    rune: u32,
    world_type: i16,
    stages: &'static [(u32, i64)],
    contact: u32,
    first_tick: Option<(u64, u32)>,
}

// Crystal 201189f8 data/items/items.xml:4253-4291; TibiaWiki Fire Field Rune
// and Burning for Global contact. Hardcore uses the 50% player damage factor.
const FIRE: Element = Element {
    rune: 3188,
    world_type: 3,
    stages: &[(2118, 200_000), (2119, 148_000), (2120, 98_000)],
    contact: 10,
    first_tick: Some((9_000, 5)),
};
// Crystal 201189f8 data/items/items.xml:4386-4406; the live safe-rune
// projection uses the qualified yellow flame for the first 120 s stage.
const SAFE_FIRE: Element = Element {
    rune: 3188,
    world_type: 1,
    stages: &[(21465, 120_000), (2132, 120_000), (2133, 120_000)],
    contact: 0,
    first_tick: None,
};
// Crystal 201189f8 data/items/items.xml:33-44; TibiaWiki Poison Gas and
// Poisoned, with the 2026-10-30 Global measurement of 4 on entry.
const POISON: Element = Element {
    rune: 3172,
    world_type: 3,
    stages: &[(105, 248_000)],
    contact: 2,
    first_tick: Some((4_000, 2)),
};
// Crystal 201189f8 data/items/items.xml:4300-4310; TibiaWiki Energy Field
// (Field) and Energy Field Rune for the Global 100 s lifetime and 30 entry.
const ENERGY: Element = Element {
    rune: 3164,
    world_type: 3,
    stages: &[(2122, 100_000)],
    contact: 15,
    first_tick: Some((11_000, 12)),
};

async fn field_placement(admin: String, scenario: Scenario) -> TestResult {
    use crate::map::spell_tiles::tests as maps;
    let (rune, world_type) = match scenario {
        Scenario::Refusals => (3180, 2_i16),
        Scenario::Element(element, _) => (element.rune, element.world_type),
        Scenario::LostAck => (FIRE.rune, FIRE.world_type),
    };
    let (map, x, y) = if matches!(scenario, Scenario::Refusals) {
        (maps::world(), 1, 0)
    } else {
        (
            maps::movement_arena::rectangle((99, 99), (102, 101), -7),
            100,
            100,
        )
    };
    let start = MovementLocalPosition { x, y, floor: 7 };
    let harness = Harness::create_with_admission_seed(admin, "c07_fields", true, false).await?;
    let recovery = if matches!(scenario, Scenario::LostAck) {
        let source = RecoverySource::start(&harness).await?;
        prepare_owned_session(&harness).await?;
        Some(source)
    } else {
        prepare_current_session(&harness).await?;
        None
    };
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = production_generation_with_pin(world, "content-1")?;
    let active = controller.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let entry_room = pin.qualified_room();
    let cells = map
        .movement_cells(entry_room.movement_cells())
        .map_err(debug)?;
    let room = entry_room
        .bundle_view(
            cells.clone(),
            map.frame_binding_digest(world),
            map.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: start.x,
                y: start.y,
                floor: start.floor,
            },
        )
        .ok_or("bundle field room")?;
    let channel_pin = ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let dependencies =
        Dependencies::with_content(channel_pin, entry_room.clone(), native.spell_book().clone())?;
    let (actor, session) = (dependencies.actor, dependencies.admitted.game_session_id);
    {
        let mut runtime = dependencies.runtime.lock().await;
        runtime
            .bind_attacker_lease(
                actor,
                session,
                CharacterLease::new(
                    crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                    2,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
    }
    let mut owner = dependencies.owner(&harness, &authority);
    if let Some(recovery) = &recovery {
        owner.evidence = &recovery.evidence;
    }
    owner.active_generation = Some(active);
    owner.rooms = SeamRooms::new(None, Some(&room));
    owner.movement_cells = (&cells).into();
    // Client intents use the same sealed wire frame as the published map;
    // runtime positions above remain physical +z, while Bundle wire uses -z.
    let wire_frame = {
        let runtime = owner.runtime.lock().await;
        owner
            .wire_position_frame(&runtime)
            .ok_or("field wire frame")?
    };
    let wire_start = wire_frame.project(start).ok_or("project field caster")?;
    let wire_start = SpellTargetPosition {
        x: wire_start.x,
        y: wire_start.y,
        floor: wire_start.floor,
    };
    owner.required_capabilities = BoundRequiredCapabilities::for_channel_boot(
        &[11, 30],
        crate::foundation::RuntimeScopeRefV1::channel(world, dependencies.admitted.channel_id),
        1,
        "policy-1",
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
    )
    .map_err(debug)?;
    let formula = native.training_formula().ok_or("training formula")?;
    let druid = convert_vocation(formula, &DurableBuildState::default(), "druid").map_err(debug)?;
    harness
        .root
        .commit_character_build(
            &authority,
            &harness.node,
            current_fence(&owner, session).await?,
            BuildChangeRequest {
                occurrence: BuildOccurrence::from_bytes(id(90)).map_err(debug)?,
                cause: BuildCause::VocationChoice,
                before: DurableBuildState::default(),
                after: druid.clone(),
                pruned_stance: None,
            },
            formula,
        )
        .await
        .map_err(debug)?;
    // Use the real build writer and reload its durable magic level before USE.
    let trained =
        DurableBuildState::new(druid.vocation(), (10, 0), druid.skills()).map_err(debug)?;
    harness
        .root
        .commit_character_build(
            &authority,
            &harness.node,
            current_fence(&owner, session).await?,
            BuildChangeRequest {
                occurrence: BuildOccurrence::from_bytes(id(91)).map_err(debug)?,
                cause: BuildCause::Training,
                before: druid,
                after: trained.clone(),
                pruned_stance: None,
            },
            formula,
        )
        .await
        .map_err(debug)?;
    {
        let runtime = dependencies.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        assert!(
            states
                .initialize(
                    &runtime,
                    actor,
                    session,
                    CharacterCastFacts {
                        level: 50,
                        magic_level: 10,
                        ..crate::gameplay_transport::actor_spell::tests::FACTS
                    },
                    (0, 0),
                    owner.owner_now()
                )
                .is_some()
        );
        assert!(states.load_owned_build(&runtime, actor, session, &trained));
        let state = states.get_mut(&runtime, actor, session).ok_or("caster")?;
        state
            .enable_owned_training(&trained, formula)
            .map_err(debug)?;
        // Keep passive regeneration outside the test clock's field tick window.
        let monk = state.monk.take();
        crate::spell::actor_conditions::clear_on_lifecycle(state);
        state
            .make_playable(
                owner
                    .owner_now()
                    .checked_add(3_600_000_000)
                    .map_err(debug)?,
            )
            .map_err(debug)?;
        state.monk = monk;
    }
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&harness.pool).await?;

    let rune_key = format!("oteryn:item.tibia.i{rune}");
    seed_main_backpack(&harness, &[(rune_key.as_str(), 3)]).await?;

    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice())
        .bind(pin.identity().client_artifact_digest().as_slice()).bind(room.frame_binding().digest().as_slice()).execute(&harness.pool).await?;
    sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,'policy-1')")
        .bind(id(42).as_slice()).execute(&harness.pool).await?;
    sqlx::query("INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity) VALUES(encode($1,'hex')::uuid,'policy-1',$2,$3,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'c07-refusals')")
        .bind(id(42).as_slice()).bind(world_type).bind(20_i32).execute(&harness.pool).await?;
    let mut admitted = dependencies.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let (current, _) = FreshAdmissionStore::from_root(harness.root.clone())
        .current_session_at(session)
        .await?;
    admitted.item_fence = item_fence_of(current);
    admitted.continuity.selected_capabilities = owner
        .required_capabilities
        .authenticate_support(&[4, 6, 11, 15, 18, 22, 30, 91])
        .map_err(debug)?
        .selected();

    let (server, mut client) = tokio::io::duplex(1 << 20);
    let serving = serve_field_connection(server, admitted, &owner);
    let pool = &harness.pool;
    let owner_ref = &owner;
    let _clock = owner.freeze_owner_clock_for_test();
    let casting = async move {
        let (handle, snapshot) = read_snapshot(&mut client).await?;
        let mut map = world_map::decode_world_map_snapshot(&snapshot)
            .map_err(debug)?
            .header;
        let first_command = admitted.continuity.next_command_id;
        // Clear admission protection on the simulation clock while leaving
        // the immutable SQL timers on their original wall clock.
        owner_ref.states.test_owner_time.store(
            owner_ref.owner_now().get() + 10_000_000,
            std::sync::atomic::Ordering::Relaxed,
        );
        let intent = UseIntent {
            target: UseTarget::Item(handle),
            use_with: None,
            use_with_map_item: None,
            use_with_position: Some(SpellTargetPosition {
                x: wire_start.x + 1,
                y: wire_start.y,
                floor: wire_start.floor,
            }),
        };
        match scenario {
            Scenario::Refusals => {
                refusals(&mut client, pool, handle, first_command, wire_start).await?;
            }
            Scenario::Element(element, decay) => {
                assert_eq!(
                    use_rune(&mut client, first_command, &intent).await?,
                    (CommandStatus::Accepted, UseDisposition::Committed)
                );
                assert_eq!(placement_state(pool).await?.0, 2);
                assert_schedule(pool, element).await?;
                if decay {
                    capture("snapshot", &snapshot)?;
                    field_from_wire(&mut client, &mut map, wire_start, Some(element.stages[0].0))
                        .await?;
                    let health = caster_health(owner_ref, actor, session).await?;
                    step_onto_field(
                        &mut client,
                        1,
                        first_command + 1,
                        StepDirection::East,
                        health - element.contact,
                        true,
                    )
                    .await?;
                    assert_eq!(
                        caster_health(owner_ref, actor, session).await?,
                        health - element.contact
                    );
                    for (index, _) in element.stages.iter().enumerate() {
                        let stage = i32::try_from(index + 1)?;
                        let replacement = element.stages.get(index + 1).map(|&(next, _)| next);
                        decay_stage(owner_ref, pool, stage, replacement).await?;
                        field_from_wire(&mut client, &mut map, wire_start, replacement).await?;
                    }
                    assert_retired(pool).await?;
                }
            }
            Scenario::LostAck => {
                send_use(&mut client, 1, first_command, &intent).await?;
                // Wait for the actual receipt and drop the unread reply with
                // this endpoint. The next controller must recover the result.
                let mut poll = tokio::time::interval(Duration::from_millis(10));
                while placement_state(pool).await?.2 == 0 {
                    poll.tick().await;
                }
                drop(client);
                return TestResult::Ok(Some(intent));
            }
        }
        client.shutdown().await?;
        Ok(None)
    };
    let (resumed, result) = join_two(serving, casting).await;
    if let Some(intent) = result? {
        recover_field_placement(&owner, &harness, resumed?, intent).await?;
    } else {
        resumed?;
    }
    if let Scenario::Element(element, false) = scenario {
        // The idle connection also reads the map and ticks vitals. Settle
        // the owner's deadline checks after it returns the shared PG holder.
        owner
            .states
            .spell_states
            .lock()
            .await
            .next_item_deadline_pass_us = 0;
        owner.drain_source_item_deadlines().await;
        assert_eq!(live_field(pool).await?, Some(item_key(element.stages[0].0)));
        let early: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_spell_field_temporal_receipts")
                .fetch_one(pool)
                .await?;
        assert_eq!(early, 0, "an original deadline is still in the future");
        let before = caster_health(&owner, actor, session).await?;
        owner.root.await_ready().await?;
        let (entry, _) = owner
            .ordinary_paced_step(actor, session, StepDirection::East, None, None)
            .await;
        assert_eq!(
            entry.disposition,
            oteryn_protocol_oteryn::world_spatial::StepDisposition::Moved
        );
        let health = before - element.contact;
        assert_eq!(caster_health(&owner, actor, session).await?, health);
        if let Some((interval, damage)) = element.first_tick {
            while owner.actor_step_deadline_now(actor).await.is_some() {
                tokio::task::yield_now().await;
            }
            owner.root.await_ready().await?;
            let (exit, _) = owner
                .ordinary_paced_step(actor, session, StepDirection::North, None, None)
                .await;
            assert_eq!(
                exit.disposition,
                oteryn_protocol_oteryn::world_spatial::StepDisposition::Moved
            );
            check_first_tick(&owner, actor, session, health, interval, damage).await?;
        }
    }
    drop(owner);
    drop(authority);
    drop(seal);
    harness.cleanup().await
}

async fn serve_field_connection(
    mut server: DuplexStream,
    admitted: AdmittedSession,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
) -> TestResult<AdmittedSession> {
    let end = serve_admitted(
        &mut server,
        admitted,
        owner,
        LivenessPolicy {
            interval: Duration::from_secs(600),
            missed_limit: 3,
        },
    )
    .await;
    match end {
        ConnectionEnd::AdmittedThenDisconnected(admitted) => Ok(admitted),
        other => Err(format!("unexpected field connection end: {other:?}").into()),
    }
}

async fn recover_field_placement(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    lost: AdmittedSession,
    intent: UseIntent,
) -> TestResult {
    let session = lost.game_session_id;
    let actor = lost.runtime_actor.ok_or("caster")?;
    let former_fence = lost.item_fence.ok_or("caster item fence")?;
    let next = lost.continuity.next_command_id;
    assert_eq!(next, 2, "the first transport committed the placement");
    let paid = placement_state(&harness.pool).await?;
    assert_eq!((paid.0, paid.2), (2, 1));
    assert_schedule(&harness.pool, &FIRE).await?;

    assert_eq!(
        owner
            .lose_control_for_cause(lost, Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded
    );
    let admitted = resume_same_session(
        owner,
        session,
        &RecoverySource::token(11)?,
        11,
        lost.continuity.selected_capabilities.as_slice(),
    )
    .await?;
    let generation = admitted.continuity.connection_generation;
    assert_eq!(generation, lost.continuity.connection_generation + 1);
    assert_eq!(admitted.continuity.next_command_id, next);
    assert_eq!(admitted.runtime_actor, Some(actor));
    assert_ne!(admitted.item_fence, Some(former_fence));

    let stale = owner
        .use_rune(
            actor,
            UseCommand {
                game_session_id: session,
                command_id: next,
                item_fence: Some(former_fence),
            },
            intent.clone(),
            Some(crate::gameplay_transport::item_view::ItemKey::Instance(id(
                71,
            ))),
            true,
            true,
        )
        .await
        .ok_or("stale rune result")?;
    assert_eq!(stale.disposition, UseDisposition::Rejected);
    assert_eq!(placement_state(&harness.pool).await?, paid);

    let (server, mut client) = tokio::io::duplex(1 << 20);
    let serving = serve_field_connection(server, admitted, owner);
    let driving = async move {
        read_snapshot(&mut client).await?;
        send_use(&mut client, generation, next - 1, &intent).await?;
        assert_eq!(
            read_use(&mut client, next - 1).await?,
            (CommandStatus::DuplicateReplay, UseDisposition::Committed)
        );
        assert_eq!(placement_state(&harness.pool).await?, paid);
        let health = caster_health(owner, actor, session).await?;
        step_onto_field(
            &mut client,
            generation,
            next,
            StepDirection::East,
            health - FIRE.contact,
            true,
        )
        .await?;
        let after_entry = health - FIRE.contact;
        assert_eq!(caster_health(owner, actor, session).await?, after_entry);
        while owner.actor_step_deadline_now(actor).await.is_some() {
            tokio::task::yield_now().await;
        }
        step_onto_field(
            &mut client,
            generation,
            next + 1,
            StepDirection::North,
            after_entry,
            false,
        )
        .await?;
        client.shutdown().await?;
        TestResult::Ok(after_entry)
    };
    let (disconnected, result) = join_two(serving, driving).await;
    let after_entry = result?;
    disconnected?;
    let (interval, damage) = FIRE.first_tick.ok_or("fire tick recipe")?;
    check_first_tick(owner, actor, session, after_entry, interval, damage).await?;
    drive_decay(owner, &harness.pool, &FIRE).await?;
    owner
        .states
        .spell_states
        .lock()
        .await
        .next_item_deadline_pass_us = 0;
    owner.drain_source_item_deadlines().await;
    assert_eq!(live_field(&harness.pool).await?, None);
    let final_state = placement_state(&harness.pool).await?;
    assert_eq!((final_state.0, final_state.2), (2, 1));
    Ok(())
}

async fn refusals(
    client: &mut DuplexStream,
    pool: &sqlx::PgPool,
    handle: std::num::NonZeroU64,
    first_command: u64,
    wire_start: SpellTargetPosition,
) -> TestResult {
    let before = placement_state(pool).await?;
    assert_eq!((before.0, before.2), (3, 0));
    let cases = [
        (
            "occupied",
            wire_start.x,
            wire_start.floor,
            handle,
            UseDisposition::TargetIllegal,
        ),
        (
            "blocked",
            4,
            wire_start.floor,
            handle,
            UseDisposition::TargetIllegal,
        ),
        (
            "off-floor",
            wire_start.x + 1,
            wire_start.floor - 1,
            handle,
            UseDisposition::TargetIllegal,
        ),
        (
            "unreachable",
            20,
            wire_start.floor,
            handle,
            UseDisposition::TooFar,
        ),
        (
            "stale locator",
            wire_start.x,
            wire_start.floor,
            std::num::NonZeroU64::MAX,
            UseDisposition::StaleState,
        ),
    ];
    for (offset, (label, x, floor, handle, expected)) in cases.into_iter().enumerate() {
        let command_id = first_command + u64::try_from(offset)?;
        let intent = UseIntent {
            target: UseTarget::Item(handle),
            use_with: None,
            use_with_map_item: None,
            use_with_position: Some(SpellTargetPosition {
                x,
                y: wire_start.y,
                floor,
            }),
        };
        let result = use_rune(client, command_id, &intent).await?;
        assert_eq!(result, (CommandStatus::Accepted, expected), "{label}");
        assert_eq!(placement_state(pool).await?, before, "{label}");
    }
    Ok(())
}

async fn placement_state(pool: &sqlx::PgPool) -> TestResult<(i64, String, i64, String)> {
    Ok(sqlx::query_as(
        "SELECT quantity, state_revision::text,
             (SELECT count(*) FROM game_spell_item_receipts),
             (SELECT COALESCE(jsonb_agg(jsonb_build_array(g, i.state_revision)
                                       ORDER BY g.item_instance_id), '[]')::text
              FROM game_item_ground_locations g JOIN game_item_instances i USING (item_instance_id))
         FROM game_item_instances WHERE item_instance_id = encode($1, 'hex')::uuid",
    )
    .bind(id(71).as_slice())
    .fetch_one(pool)
    .await?)
}

async fn read_snapshot(client: &mut DuplexStream) -> TestResult<(std::num::NonZeroU64, Vec<u8>)> {
    let mut handle = None;
    let mut map = None;
    loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        match envelope.message_type() {
            MessageType::SnapshotChunk => {
                for domain in decode_snapshot_chunk(envelope.payload()).map_err(debug)?.1 {
                    if domain.domain_id == STATE_DOMAIN_CHARACTER_INVENTORY {
                        let inventory =
                            decode_character_inventory(domain.payload).map_err(debug)?;
                        assert_eq!(inventory.entries.len(), 1);
                        handle = inventory.entries.first().map(|item| item.handle);
                    }
                    if domain.domain_id == world_map::STATE_DOMAIN_WORLD_MAP_VIEW {
                        map = Some(domain.payload.to_vec());
                    }
                }
            }
            MessageType::SnapshotCommit => {
                return Ok((
                    handle.ok_or("rune handle missing")?,
                    map.ok_or("bundle map snapshot missing")?,
                ));
            }
            _ => (),
        }
    }
}

async fn use_rune(
    client: &mut DuplexStream,
    command_id: u64,
    intent: &UseIntent,
) -> TestResult<(CommandStatus, UseDisposition)> {
    send_use(client, 1, command_id, intent).await?;
    read_use(client, command_id).await
}

async fn send_use(
    client: &mut DuplexStream,
    generation: u64,
    command_id: u64,
    intent: &UseIntent,
) -> TestResult {
    let payload = encode_item_use_intent(intent).map_err(debug)?;
    send_command(
        client,
        generation,
        command_id,
        COMMAND_TYPE_USE_INTENT,
        &payload,
    )
    .await
}

async fn send_command(
    client: &mut DuplexStream,
    generation: u64,
    command_id: u64,
    command_type: u32,
    payload: &[u8],
) -> TestResult {
    let frame = oteryn_protocol_oteryn::encode_client_command(
        generation,
        &oteryn_protocol_oteryn::ClientCommandValue {
            command_id,
            command_type,
            payload,
        },
    )
    .map_err(debug)?;
    client.write_u32(u32::try_from(frame.len())?).await?;
    client.write_all(&frame).await?;
    Ok(())
}

async fn read_use(
    client: &mut DuplexStream,
    command_id: u64,
) -> TestResult<(CommandStatus, UseDisposition)> {
    loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        assert_ne!(envelope.message_type(), MessageType::ProtocolError);
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(result.command_id, command_id);
            return Ok((
                result.status,
                decode_use_result(result.payload).map_err(debug)?,
            ));
        }
    }
}

async fn assert_schedule(pool: &sqlx::PgPool, element: &Element) -> TestResult {
    type Stage = (i32, String, Option<String>, i64, i64);
    let rows: Vec<Stage> = sqlx::query_as(
        "SELECT source_stage, definition_production_key, target_production_key,
                duration_millis, expires_at_unix_ms - occurred_at_unix_ms
         FROM game_spell_field_temporal_schedules
         JOIN game_spell_item_receipts ON transaction_id = source_transaction_id
         ORDER BY source_stage",
    )
    .fetch_all(pool)
    .await?;
    let mut elapsed = 0;
    let mut expected = Vec::new();
    for (index, &(definition, duration)) in element.stages.iter().enumerate() {
        elapsed += duration;
        expected.push((
            i32::try_from(index + 1)?,
            item_key(definition),
            element
                .stages
                .get(index + 1)
                .map(|&(next, _)| item_key(next)),
            duration,
            elapsed,
        ));
    }
    assert_eq!(
        rows, expected,
        "rune {} in world type {}",
        element.rune, element.world_type
    );
    assert_eq!(live_field(pool).await?, Some(item_key(element.stages[0].0)));
    Ok(())
}

fn item_key(id: u32) -> String {
    format!("oteryn:item.tibia.i{id}")
}

async fn live_field(pool: &sqlx::PgPool) -> TestResult<Option<String>> {
    let fields: Vec<String> = sqlx::query_scalar(
        "SELECT i.definition_production_key FROM game_item_ground_locations g
         JOIN game_item_instances i USING (item_instance_id)
         JOIN game_spell_item_lines l USING (item_instance_id)
         WHERE l.operation_kind = 1 AND i.lifecycle = 1",
    )
    .fetch_all(pool)
    .await?;
    assert!(
        fields.len() <= 1,
        "a single-tile rune left multiple live fields: {fields:?}"
    );
    Ok(fields.into_iter().next())
}

async fn caster_health(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
) -> TestResult<u32> {
    let runtime = owner.runtime.lock().await;
    Ok(owner
        .states
        .spell_states
        .lock()
        .await
        .get(&runtime, actor, session)
        .ok_or("caster vitals")?
        .vitals()
        .health)
}

async fn step_onto_field(
    client: &mut DuplexStream,
    generation: u64,
    command_id: u64,
    direction: StepDirection,
    health: u32,
    changed: bool,
) -> TestResult {
    use oteryn_protocol_oteryn::actor_spell::{STATE_DOMAIN_ACTOR_VITALS, decode_actor_vitals};
    use oteryn_protocol_oteryn::world_spatial::{
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDisposition, decode_step_result,
        encode_step_intent,
    };
    send_command(
        client,
        generation,
        command_id,
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        &encode_step_intent(direction),
    )
    .await?;
    let mut moved = false;
    let mut saw_vitals = false;
    while !moved || (changed && !saw_vitals) {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        match envelope.message_type() {
            MessageType::CommandResult => {
                let result = decode_command_result(envelope.payload()).map_err(debug)?;
                assert_eq!(result.command_id, command_id);
                assert_eq!(result.status, CommandStatus::Accepted);
                assert_eq!(
                    decode_step_result(result.payload).map_err(debug)?,
                    StepDisposition::Moved
                );
                moved = true;
            }
            MessageType::StateDelta => {
                let delta = oteryn_protocol_oteryn::decode_state_delta(envelope.payload())
                    .map_err(debug)?;
                if delta.domain_id == STATE_DOMAIN_ACTOR_VITALS {
                    let vitals = decode_actor_vitals(delta.payload).map_err(debug)?;
                    saw_vitals |= vitals.health == health;
                }
            }
            kind => assert_ne!(kind, MessageType::ProtocolError),
        }
    }
    Ok(())
}

async fn drive_decay(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    pool: &sqlx::PgPool,
    element: &Element,
) -> TestResult {
    for (index, _) in element.stages.iter().enumerate() {
        let stage = i32::try_from(index + 1)?;
        let replacement = element.stages.get(index + 1).map(|&(next, _)| next);
        decay_stage(owner, pool, stage, replacement).await?;
    }
    assert_retired(pool).await
}

async fn decay_stage(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    pool: &sqlx::PgPool,
    stage: i32,
    replacement: Option<u32>,
) -> TestResult {
    // Move only the current deadline into the past, after the original
    // schedule has been asserted. The owner still transforms real custody.
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    assert_eq!(sqlx::query("UPDATE game_spell_field_temporal_schedules SET expires_at_unix_ms = source_stage WHERE source_stage = $1")
            .bind(stage).execute(&mut *tx).await?.rows_affected(), 1);
    tx.commit().await?;
    owner
        .states
        .spell_states
        .lock()
        .await
        .next_item_deadline_pass_us = 0;
    owner.drain_source_item_deadlines().await;
    assert_eq!(
        live_field(pool).await?,
        replacement.map(item_key),
        "after stage {stage}"
    );
    let stages: Vec<i32> = sqlx::query_scalar(
            "SELECT source_stage FROM game_spell_field_temporal_receipts ORDER BY occurred_at_unix_ms, source_stage"
        ).fetch_all(pool).await?;
    assert_eq!(stages, (1..=stage).collect::<Vec<_>>());
    Ok(())
}

async fn assert_retired(pool: &sqlx::PgPool) -> TestResult {
    let retired: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_item_instances i JOIN game_spell_item_lines l USING(item_instance_id)
         WHERE l.operation_kind=1 AND i.lifecycle=2 AND i.quantity=0",
    )
    .fetch_one(pool)
    .await?;
    assert_eq!(retired, 1);
    Ok(())
}

async fn check_first_tick(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
    health: u32,
    interval_ms: u64,
    damage: u32,
) -> TestResult {
    let started = {
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let state = states
            .get(&runtime, actor, session)
            .ok_or("field target state")?;
        let mut conditions = state
            .owned_conditions()
            .instances()
            .iter()
            .filter(|condition| {
                condition
                    .provenance()
                    .source
                    .as_deref()
                    .is_some_and(|source| source.starts_with("player:field:"))
            });
        let started = conditions
            .next()
            .ok_or("one installed field condition")?
            .started_at();
        assert!(
            conditions.next().is_none(),
            "contact installed a second field tick sequence"
        );
        started
    };
    let due_us = started.div_ceil(1_000) * 1_000 + interval_ms * 1_000;
    let due = oteryn_simulation_determinism::SemanticTimeMicros::from_micros(due_us);
    let before = oteryn_simulation_determinism::SemanticTimeMicros::from_micros(due_us - 1_000);
    owner.root.await_ready().await?;
    let _ = owner.tick_spell_periodic_at(actor, session, before).await;
    assert_eq!(caster_health(owner, actor, session).await?, health);
    owner.root.await_ready().await?;
    let (_, vitals) = owner
        .tick_spell_periodic_at(actor, session, due)
        .await
        .ok_or("due field tick")?;
    assert_eq!(vitals.health, health - damage);
    let _ = owner.tick_spell_periodic_at(actor, session, due).await;
    assert_eq!(caster_health(owner, actor, session).await?, health - damage);
    Ok(())
}

async fn field_from_wire(
    client: &mut DuplexStream,
    header: &mut MapViewHeader,
    start: SpellTargetPosition,
    field: Option<u32>,
) -> TestResult {
    loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        assert_ne!(envelope.message_type(), MessageType::ProtocolError);
        if envelope.message_type() != MessageType::StateDelta {
            continue;
        }
        let delta =
            oteryn_protocol_oteryn::decode_state_delta(envelope.payload()).map_err(debug)?;
        if delta.domain_id != world_map::STATE_DOMAIN_WORLD_MAP_VIEW {
            continue;
        }
        let decoded = world_map::decode_world_map_delta(header, delta.payload).map_err(debug)?;
        *header = decoded.header;
        let Some(tile) = decoded
            .tiles
            .iter()
            .find(|tile| (tile.position.x, tile.position.y) == (start.x + 1, start.y))
        else {
            continue;
        };
        assert_eq!(tile.items.len(), 1 + usize::from(field.is_some()));
        if let Some(appearance) = field {
            assert!(matches!(tile.items[1].origin, MapOrigin::Handle(_)));
            assert_eq!(tile.items[1].appearance_id, u16::try_from(appearance)?);
        }
        capture(
            &field.map_or_else(|| "expired".into(), |id| id.to_string()),
            delta.payload,
        )?;
        return Ok(());
    }
}

// Reproduce the client fixture by running the native fire test with this
// variable pointing at a scratch directory. Only domain-17 payloads are saved.
fn capture(name: &str, payload: &[u8]) -> TestResult {
    if let Some(root) = std::env::var_os("F_C07_MAP_CAPTURE") {
        std::fs::write(std::path::Path::new(&root).join(name), payload)?;
    }
    Ok(())
}
