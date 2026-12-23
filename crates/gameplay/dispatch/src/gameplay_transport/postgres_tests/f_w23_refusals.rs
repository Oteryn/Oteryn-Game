use super::character_home_town_fixtures::towns;
use super::fixture::{Harness, debug, fence, id, run};
use super::house_transfer_fixtures::{
    RecoverySource, prepare_owned_session_request, resume_same_session,
};
use super::{ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session, reset};
use crate::foundation::{
    CharacterLease, ExactActorRef, GameSessionId, MessageType, MovementLocalPosition,
};
use crate::gameplay_transport::{
    AdmissionRetryBudget,
    capabilities::SelectedCapabilities,
    connection::{
        AdmissionRefusal, ConnectionEnd, ControlLossResult, FreshAdmissionAuthority, IDLE_LIVENESS,
        serve_admitted,
    },
    detect_parked_command,
    tcp_tls::{read_frame, write_frame},
    within_operation,
};
use oteryn_gameplay_combat::ability::creature_bite::CreatureBiteVitals;
use oteryn_protocol_oteryn::chat::{
    CAPABILITY_CHAT_V1, ChatLine, DELTA_TYPE_CHAT_LINE_V1, decode_chat_line,
};
use oteryn_protocol_oteryn::world_spatial::{
    COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection, StepDisposition, decode_step_result,
    encode_step_intent,
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, decode_state_delta,
    decode_wire_envelope, encode_client_command,
};

#[derive(Clone, Copy)]
enum Case {
    MissingTemple,
    AbsentQuest,
    UnavailableQuest,
    WireDeath,
    Matrix,
    PremiumDeath,
}

impl Case {
    fn name(self) -> &'static str {
        match self {
            Self::MissingTemple => "f_w23_missing_temple_keeps_citizenship",
            Self::AbsentQuest => "f_w23_absent_barbarian_progress_denies_citizenship",
            Self::UnavailableQuest => "f_w23_unavailable_quest_read_returns_to_the_step_origin",
            Self::Matrix => "f_w23_all_citizen_tiles_use_their_pinned_temples",
            Self::PremiumDeath => {
                "f_w23_premium_expiry_during_death_leaves_one_eligible_login_destination"
            }
            Self::WireDeath => "f_w23_wire_citizenship_replays_once_and_sets_the_death_temple",
        }
    }

    fn tag(self) -> &'static str {
        match self {
            Self::MissingTemple => "w23_no_temple",
            Self::AbsentQuest => "w23_no_progress",
            Self::UnavailableQuest => "w23_quest_unavailable",
            Self::WireDeath => "w23_wire_death",
            Self::Matrix => "w23_matrix",
            Self::PremiumDeath => "w23_premium_death",
        }
    }

    fn unique(self) -> u16 {
        // Crystal 201189f8 data-global/scripts/movements/teleport/citizen.lua:1-19.
        match self {
            Self::MissingTemple | Self::WireDeath | Self::Matrix => 9056,
            Self::PremiumDeath => 9063,
            Self::AbsentQuest | Self::UnavailableQuest => 9066,
        }
    }
}

#[test]
fn f_w23_missing_temple_keeps_citizenship() -> TestResult {
    on_large_stack(Case::MissingTemple)
}

#[test]
fn f_w23_absent_barbarian_progress_denies_citizenship() -> TestResult {
    on_large_stack(Case::AbsentQuest)
}

#[test]
fn f_w23_wire_citizenship_replays_once_and_sets_the_death_temple() -> TestResult {
    on_large_stack(Case::WireDeath)
}

#[test]
fn f_w23_all_citizen_tiles_use_their_pinned_temples() -> TestResult {
    on_large_stack(Case::Matrix)
}

#[test]
fn f_w23_premium_expiry_during_death_leaves_one_eligible_login_destination() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    on_large_stack(Case::PremiumDeath)
}

#[test]
fn f_w23_unavailable_quest_read_returns_to_the_step_origin() -> TestResult {
    on_large_stack(Case::UnavailableQuest)
}

fn on_large_stack(case: Case) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || scenario(case).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "W23 refusal PostgreSQL thread panicked")??;
    Ok(())
}

fn scenario(case: Case) -> TestResult {
    run(async |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, case.tag(), false, false).await?;
        let (request, recovery) = if matches!(case, Case::WireDeath) {
            let recovery = RecoverySource::start(&h).await?;
            (prepare_owned_session_request(&h).await?, Some(recovery))
        } else {
            (prepare_current_session(&h).await?, None)
        };
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world_id = fence(1)?.runtime_scope.world_id();
        let (controller, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_source(
                world_id,
                "content-1",
                None,
            )?;
        let active = controller.active().ok_or("active generation")?;
        let bundle = world(world_id, case)?;
        let cells = bundle
            .movement_cells(pin.qualified_room().movement_cells())
            .map_err(debug)?;
        let room = pin
            .qualified_room()
            .bundle_view(
                cells.clone(),
                bundle.frame_binding_digest(world_id),
                bundle.map_revision_digest(),
                crate::content::NativeEntryStart {
                    x: 2,
                    y: 11,
                    floor: 7,
                },
            )
            .ok_or("bundle room")?;
        let channel_pin = crate::foundation::ChannelContentPin::from_activation(
            world_id,
            1,
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            room.frame_binding().digest(),
            room.map_revision_digest(),
            (2, 11, 7),
        );
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(channel_pin.server_artifact_digest().as_slice())
            .bind(channel_pin.client_artifact_digest().as_slice())
            .bind(channel_pin.frame_binding_digest().as_slice()).execute(&h.pool).await?;
        let mut deps = Dependencies::with_content(
            channel_pin.clone(),
            room,
            active
                .native_gameplay()
                .ok_or("native")?
                .spell_book()
                .clone(),
        )?;
        deps.combat_room = Some(deps.room.clone());
        let consumer = std::sync::Arc::new(crate::premium::PremiumConsumer::default());
        let coordinator =
            crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator::new(
                consumer.clone(),
                Some(std::sync::Arc::new(PremiumClock)),
                Some(
                    crate::gameplay_transport::spell_premium_coordinator::PremiumActivation {
                        activation_id: "w23-premium-death".into(),
                        switch_over_us: PREMIUM_NOW - 60_000_000,
                    },
                ),
                Some(h.root.clone()),
            );
        let mut owner = deps.owner(&h, &authority);
        if let Some(recovery) = &recovery {
            owner.evidence = &recovery.evidence;
        }
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        let actor = deps.actor;
        let session = deps.admitted.game_session_id;
        let mut admitted = deps.admitted;
        owner.admit_progression_session(&mut admitted).await;
        assert!(owner.progression_binding(session).is_some());
        {
            let mut runtime = deps.runtime.lock().await;
            runtime
                .initialize_first_entry_position(actor)
                .map_err(debug)?;
        }
        assert_eq!(owner.home_town(session, Some((actor, 8))).await, None);
        {
            let mut runtime = deps.runtime.lock().await;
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
        }
        deps.initialize(&owner).await;
        assert_eq!(owner.home_town(session, None).await, Some(8));
        owner
            .states
            .chat
            .admit(session, "Citizen", owner.owner_now());
        admitted.first_entry = crate::gameplay_transport::connection::FirstEntryOutcome::Positioned;
        admitted.item_fence = owner
            .current_quest_fence(session)
            .await
            .map_err(debug)?
            .map(|fence| fence.item_fence());
        h.root
            .initialize_admission_equipment(
                &authority,
                &h.node,
                &admitted.item_fence.ok_or("movement item fence")?,
                channel_pin.server_artifact_digest(),
                request.operation(),
            )
            .await
            .map_err(debug)?;
        if matches!(case, Case::PremiumDeath) {
            let scope = admitted
                .item_fence
                .ok_or("movement item fence")?
                .runtime_scope;
            super::full_world_support::publish_pvp_field_policy(&h, scope).await?;
            owner.premium_coordinator = Some(&coordinator);
        }
        super::first_step_statics::load_first_step_statics(&owner)?;
        let check = Box::pin(async {
            let (town, receipts) = if matches!(case, Case::WireDeath) {
                let lost = wire_step_and_replay(&owner, admitted).await?;
                let temple = MovementLocalPosition {
                    x: 8,
                    y: 11,
                    floor: 7,
                };
                assert_eq!(owner.home_temple(session).await, Some(temple));
                assert_eq!(
                    owner
                        .runtime
                        .lock()
                        .await
                        .read_actor_position(actor)
                        .map_err(debug)?
                        .position(),
                    temple
                );
                owner
                    .runtime
                    .lock()
                    .await
                    .place_respawned_player(
                        actor,
                        session,
                        MovementLocalPosition { x: 9, ..temple },
                    )
                    .map_err(debug)?;
                let death = kill_player(&owner, actor, session).await?;
                owner
                    .respawn_after_death(actor, session, death)
                    .await
                    .ok_or("temple respawn")?;
                let current = owner
                    .current_quest_fence(session)
                    .await
                    .map_err(debug)?
                    .ok_or("live fence")?;
                let saved = h
                    .root
                    .read_character_last_position(&authority, &h.node, current)
                    .await
                    .map_err(debug)?
                    .ok_or("saved respawn position")?;
                assert_eq!(
                    (
                        saved.record.cell.x,
                        saved.record.cell.y,
                        saved.record.cell.floor
                    ),
                    (temple.x, temple.y, temple.floor)
                );
                let mut stale = current;
                stale.character_lease_generation = 1;
                assert!(
                    h.root
                        .character_home_town(&authority, &h.node, stale, 8, Some(8), None)
                        .await
                        .is_err()
                );
                let mut fresh = Dependencies::with_content(
                    channel_pin,
                    deps.room.clone(),
                    deps.spells.clone(),
                )?;
                fresh.combat_room = deps.combat_room.clone();
                let rechecked = h
                    .root
                    .open_character_authority(&seal)
                    .await
                    .map_err(debug)?;
                let mut login = fresh.owner(&h, &rechecked);
                login.active_generation = Some(active);
                login.movement_cells = (&cells).into();
                let (outcome, _, _) = Box::pin(
                    login.initialize_first_entry(
                        &request,
                        session,
                        crate::foundation::AuthenticatedTransportRefV1::decode(&[9; 16])
                            .map_err(debug)?,
                        fresh.actor,
                    ),
                )
                .await;
                assert_eq!(
                    outcome,
                    crate::gameplay_transport::connection::FirstEntryOutcome::Positioned
                );
                assert_eq!(
                    fresh
                        .runtime
                        .lock()
                        .await
                        .read_actor_position(fresh.actor)
                        .map_err(debug)?
                        .position(),
                    temple
                );
                assert_eq!(
                    owner
                        .lose_control_for_cause(lost, std::time::Duration::ZERO, None)
                        .await,
                    ControlLossResult::Recorded
                );
                let token = RecoverySource::token(72)?;
                let resumed =
                    resume_same_session(&owner, session, &token, 72, &[CAPABILITY_CHAT_V1]).await?;
                let resumed_fence = resumed.item_fence.ok_or("resumed item fence")?;
                assert_eq!(resumed.game_session_id, session);
                assert_eq!(resumed.runtime_actor, Some(actor));
                assert_eq!(
                    resumed_fence.connection_generation.get(),
                    current.connection_generation.get() + 1
                );
                assert_eq!(
                    resumed_fence.character_lease_generation,
                    current.character_lease_generation
                );
                assert_eq!(
                    resumed.continuity.next_command_id,
                    lost.continuity.next_command_id
                );
                let mut stale_connection = owner
                    .current_quest_fence(session)
                    .await
                    .map_err(debug)?
                    .ok_or("current reconnect fence")?;
                assert_eq!(stale_connection.item_fence(), resumed_fence);
                stale_connection.connection_generation = current.connection_generation;
                assert!(
                    h.root
                        .character_home_town(
                            &authority,
                            &h.node,
                            stale_connection,
                            8,
                            Some(8),
                            None
                        )
                        .await
                        .is_err(),
                    "the old connection generation cannot change the new controller's town"
                );
                assert_eq!(owner.home_temple(session).await, Some(temple));
                assert_eq!(
                    owner
                        .runtime
                        .lock()
                        .await
                        .read_actor_position(actor)
                        .map_err(debug)?
                        .position(),
                    temple,
                );
                (6, 1)
            } else if matches!(case, Case::PremiumDeath) {
                // Crystal 201189f8 data-global/scripts/creaturescripts/others/login.lua:8-15.
                use crate::durability::premium_fence::EntitlementState;
                let edron = MovementLocalPosition {
                    x: 14,
                    y: 11,
                    floor: 7,
                };
                let thais = MovementLocalPosition {
                    x: 2,
                    y: 11,
                    floor: 7,
                };
                consumer.prove_for_test(premium_evidence(EntitlementState::Active, 7));
                let (outcome, _) = AdmissionRetryBudget::for_root(&session, &h.root)
                    .retry_unavailable(async || {
                        detect_parked_command(owner.ordinary_paced_step(
                            actor,
                            session,
                            StepDirection::East,
                            None,
                            None,
                        ))
                        .await
                        .map_err(|_| AdmissionRefusal::Unavailable)
                    })
                    .await
                    .map_err(debug)?;
                assert_eq!(outcome.disposition, StepDisposition::Moved);
                assert!(outcome.moved_to.is_some());
                // STEP can acknowledge the portal tile before publishing the citizenship teleport.
                let deadline =
                    tokio::time::Instant::now() + crate::durability::ROOT_RECOVERY_WINDOW;
                assert!(
                    within_operation(deadline, owner.settle_step_publications(actor, session))
                        .await?,
                    "Edron citizen step publication must settle"
                );
                let moved = owner
                    .runtime
                    .lock()
                    .await
                    .read_actor_position(actor)
                    .map_err(debug)?
                    .position();
                assert_eq!(
                    (moved.x, moved.y, moved.floor),
                    (edron.x, edron.y, edron.floor)
                );
                assert_eq!(owner.home_town(session, None).await, Some(11));
                assert_eq!(owner.premium_ended_temple(id(40), session).await, None);
                let death = kill_player(&owner, actor, session).await?;
                let (death_result, ()) =
                    tokio::join!(owner.settle_death(actor, session, death, false), async {
                        consumer.prove_for_test(premium_evidence(EntitlementState::Expired, 8));
                    },);
                assert!(matches!(
                    death_result.0,
                    crate::gameplay_transport::SessionDeath::Durable
                ));
                assert_eq!(
                    owner.premium_ended_temple(id(40), session).await,
                    Some(thais)
                );
                let mut fresh = Dependencies::with_content(
                    channel_pin,
                    deps.room.clone(),
                    deps.spells.clone(),
                )?;
                fresh.combat_room = deps.combat_room.clone();
                let mut login = fresh.owner(&h, &authority);
                login.active_generation = Some(active);
                login.movement_cells = (&cells).into();
                login.premium_coordinator = Some(&coordinator);
                let (outcome, _, decided) = Box::pin(
                    login.initialize_first_entry(
                        &request,
                        session,
                        crate::foundation::AuthenticatedTransportRefV1::decode(&[9; 16])
                            .map_err(debug)?,
                        fresh.actor,
                    ),
                )
                .await;
                assert_eq!(
                    outcome,
                    crate::gameplay_transport::connection::FirstEntryOutcome::Positioned
                );
                assert_eq!(
                    fresh
                        .runtime
                        .lock()
                        .await
                        .read_actor_position(fresh.actor)
                        .map_err(debug)?
                        .position(),
                    thais
                );
                let budget =
                    crate::gameplay_transport::AdmissionRetryBudget::for_root(&session, &h.root);
                assert!(
                    login
                        .consume_admitted_newhaven_arrival(
                            &budget,
                            session,
                            fresh.actor,
                            decided.as_ref()
                        )
                        .await
                );
                let pending: i64 =
                    sqlx::query_scalar("SELECT count(*) FROM game_character_pending_respawns")
                        .fetch_one(&h.pool)
                        .await?;
                assert_eq!(pending, 0);
                let last = h
                    .root
                    .read_character_last_position(
                        &authority,
                        &h.node,
                        owner
                            .current_quest_fence(session)
                            .await
                            .map_err(debug)?
                            .ok_or("login fence")?,
                    )
                    .await
                    .map_err(debug)?
                    .ok_or("settled login position")?;
                assert_eq!(
                    (
                        last.record.cell.x,
                        last.record.cell.y,
                        last.record.cell.floor
                    ),
                    (thais.x, thais.y, thais.floor)
                );
                (8, 2)
            } else if matches!(case, Case::Matrix) {
                check_matrix(&h, &owner, admitted).await?
            } else {
                refusal(&h, &owner, admitted, case).await?;
                (8, 0)
            };
            let stored: i32 = sqlx::query_scalar(
            "SELECT town_id FROM game_character_home_towns WHERE character_id=encode($1,'hex')::uuid",
        ).bind(id(41).as_slice()).fetch_one(&h.pool).await?;
            assert_eq!(stored, town);
            let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_character_home_town_receipts WHERE character_id=encode($1,'hex')::uuid",
        ).bind(id(41).as_slice()).fetch_one(&h.pool).await?;
            assert_eq!(count, receipts);
            Ok::<(), Box<dyn std::error::Error>>(())
        });
        tokio::select! {
            result = crate::durability::DurabilityRoot::with_holder_owner(check) => result?,
            result = super::item_craft_fixtures::maintain_ready(&owner) => {
                result?;
                return Err("test node maintenance ended early".into());
            }
        }
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        eprintln!("POSTGRES_CASE_COMPLETED {}", case.name());
        Ok(())
    })
}

async fn kill_player(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
) -> TestResult<crate::gameplay_transport::actor_spell::PlayerDeath> {
    let mut runtime = owner.runtime.lock().await;
    let mut states = owner.states.spell_states.lock().await;
    states
        .apply_creature_damage(
            &mut runtime,
            actor,
            session,
            100_000,
            crate::foundation::owner_timer::SemanticTimeMicros::from_micros(
                owner.owner_now().get(),
            ),
        )
        .ok_or("damage")?;
    Ok(states
        .player_death(&runtime, actor, session)
        .ok_or("death")?)
}

const PREMIUM_NOW: i64 = 1_790_812_800_000_000;

struct PremiumClock;

impl crate::gameplay_transport::spell_premium_coordinator::clock_registration::Registered
    for PremiumClock
{
}

impl crate::gameplay_transport::spell_premium_coordinator::RegisteredPremiumClock for PremiumClock {
    fn read_current_window(&self) -> Option<crate::premium::TrustedNow> {
        crate::premium::TrustedNow::new(PREMIUM_NOW, 1_000_000)
    }
}

fn premium_evidence(
    state: crate::durability::premium_fence::EntitlementState,
    authority_revision: u64,
) -> crate::durability::premium_fence::PremiumEvidence {
    crate::durability::premium_fence::PremiumEvidence {
        account_id: id(40),
        producer_revision: "1".repeat(40),
        producer_profile: crate::premium::PRODUCER_PROFILE.to_owned(),
        product_id: crate::premium::PRODUCT_ID.to_owned(),
        product_version: crate::premium::PRODUCT_VERSION,
        entitlement_id: Some("01926c1e-8a40-7c3b-9f2e-5a1d3c4b6e70".into()),
        state,
        lifecycle_revision: 1,
        authority_revision,
        effective_from_us: PREMIUM_NOW - 60_000_000,
        effective_until_us: PREMIUM_NOW + 3_600_000_000,
        authority_issued_at_us: PREMIUM_NOW,
        authority_valid_until_us: PREMIUM_NOW + 3_600_000_000,
        refresh_after_us: PREMIUM_NOW + 1_800_000_000,
    }
}

/// STEP acknowledges the portal tile before its pending publication commits the citizenship
/// teleport.
async fn settle_citizen_step(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
) -> TestResult<MovementLocalPosition> {
    let deadline = tokio::time::Instant::now() + crate::durability::ROOT_RECOVERY_WINDOW;
    assert!(
        within_operation(deadline, owner.settle_step_publications(actor, session)).await?,
        "citizen step publication must settle"
    );
    Ok(owner
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?
        .position())
}

async fn refusal(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: super::AdmittedSession,
    case: Case,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("admitted actor")?;
    let session = admitted.game_session_id;
    if matches!(case, Case::UnavailableQuest) {
        sqlx::query(
            "ALTER TABLE game_character_quest_tracks RENAME TO w23_unavailable_quest_tracks",
        )
        .execute(&h.pool)
        .await?;
    }
    let (outcome, _) = owner
        .ordinary_paced_step(actor, session, StepDirection::East, None, None)
        .await;
    if matches!(case, Case::UnavailableQuest) {
        // STEP may acknowledge the portal tile before its pending publication reads the
        // quest; drain it while the read is still unavailable.
        settle_citizen_step(owner, actor, session).await?;
        sqlx::query(
            "ALTER TABLE w23_unavailable_quest_tracks RENAME TO game_character_quest_tracks",
        )
        .execute(&h.pool)
        .await?;
    }
    let landed = outcome.moved_to.ok_or("citizen step")?.actor_position;
    let actual = owner
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?
        .position();
    if !matches!(case, Case::UnavailableQuest) {
        assert_eq!(
            (landed.x, landed.y, landed.floor),
            (actual.x, actual.y, actual.floor)
        );
    }
    let settled = if matches!(case, Case::AbsentQuest) {
        settle_citizen_step(owner, actor, session).await?
    } else {
        actual
    };
    let messages = owner.states.chat.drain(session);
    match case {
        Case::MissingTemple => {
            assert_eq!((landed.x, landed.y, landed.floor), (3, 11, 7));
            assert!(messages.is_empty(), "{messages:?}");
        }
        Case::UnavailableQuest => {
            assert_eq!((settled.x, settled.y, settled.floor), (2, 11, 7));
            assert!(messages.is_empty(), "{messages:?}");
        }
        Case::AbsentQuest => {
            assert_eq!((settled.x, settled.y, settled.floor), (8, 11, 7));
            assert!(
                matches!(
                    messages.as_slice(),
                    [ChatLine::Private { text, .. }]
                        if text == "You first need to absolve the Barbarian Test Quest to become citizen!"
                ),
                "{messages:?}"
            );
        }
        Case::WireDeath | Case::Matrix | Case::PremiumDeath => {
            return Err("wire case passed to refusal".into());
        }
    }
    Ok(())
}

async fn wire_step_and_replay(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: super::AdmittedSession,
) -> TestResult<super::AdmittedSession> {
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[CAPABILITY_CHAT_V1])
            .ok_or("legacy private chat capability")?;
    let generation = admitted.continuity.connection_generation;
    let command_id = admitted.continuity.next_command_id;
    let frame = encode_client_command(
        generation,
        &ClientCommandValue {
            command_id,
            command_type: COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
            payload: &encode_step_intent(StepDirection::East),
        },
    )
    .map_err(debug)?;
    let (mut client, mut server) = tokio::io::duplex(1 << 20);
    let serving = async move { serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await };
    let drive = async {
        write_frame(&mut client, &frame).await?;
        let mut confirmation = None;
        let mut position = None;
        let mut next_status = Some(CommandStatus::Accepted);
        while next_status.is_some() || confirmation.is_none() || position.is_none() {
            let bytes = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&bytes).map_err(debug)?;
            match envelope.message_type() {
                MessageType::CommandResult => {
                    let result = decode_command_result(envelope.payload()).map_err(debug)?;
                    assert_eq!(result.command_id, command_id);
                    assert_eq!(Some(result.status), next_status);
                    assert_eq!(
                        decode_step_result(result.payload).map_err(debug)?,
                        StepDisposition::Moved
                    );
                    if result.status == CommandStatus::Accepted {
                        // Retransmit without acknowledging the first result.
                        write_frame(&mut client, &frame).await?;
                        next_status = Some(CommandStatus::DuplicateReplay);
                    } else {
                        next_status = None;
                    }
                }
                MessageType::StateDelta => {
                    use oteryn_protocol_oteryn::world_spatial::{
                        STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY, decode_world_spatial,
                    };
                    let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                    if delta.domain_id == 12 && delta.delta_type == DELTA_TYPE_CHAT_LINE_V1 {
                        assert!(
                            confirmation
                                .replace(decode_chat_line(delta.payload).map_err(debug)?)
                                .is_none()
                        );
                        eprintln!("W23_WIRE_PRIVATE {:?}", delta.payload);
                    } else if delta.domain_id == STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY {
                        let at = decode_world_spatial(delta.payload)
                            .map_err(debug)?
                            .actor_position;
                        assert_eq!((at.x, at.y, at.floor), (8, 11, 7));
                        position = Some(at);
                        eprintln!("W23_WIRE_POSITION {:?}", delta.payload);
                    }
                }
                _ => {}
            }
        }
        // Crystal 201189f8 data-global/scripts/movements/teleport/citizen.lua:46-49.
        assert_eq!(
            confirmation,
            Some(ChatLine::Private {
                speaker_name: "Game".into(),
                text: "You are now a citizen of Carlin.".into(),
            })
        );
        drop(client);
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, checked) = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        tokio::join!(Box::pin(serving), drive)
    })
    .await?;
    checked?;
    match end {
        ConnectionEnd::AdmittedThenDisconnected(lost) => Ok(lost),
        end => Err(format!("unexpected citizenship connection end: {end:?}").into()),
    }
}

// Crystal 201189f8 data-global/scripts/movements/teleport/citizen.lua:1-19,39-49.
const CITIZEN_TOWNS: [(u16, u32); 17] = [
    (9059, 5),
    (9056, 6),
    (9060, 7),
    (9057, 8),
    (9058, 9),
    (9061, 13),
    (9062, 10),
    (9063, 11),
    (9068, 12),
    (9064, 14),
    (9065, 15),
    (9066, 16),
    (9067, 17),
    (9240, 18),
    (9510, 20),
    (9500, 21),
    (9515, 22),
];

fn source_towns() -> TestResult<Vec<oteryn_world_bundle::subarea::Area>> {
    // Coordinates pinned to the repository's reviewed Crystal 00ce02a5 world town extract.
    let snapshot: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../tools/content-schema/area-authoring/samples/crystal-world-towns-00ce02a5.json"
    )))?;
    let towns = snapshot["towns"].as_array().ok_or("source towns")?;
    CITIZEN_TOWNS
        .iter()
        .enumerate()
        .map(|(index, (_, town))| {
            let row = towns
                .iter()
                .find(|row| row["town_id"].as_u64() == Some(u64::from(*town)))
                .ok_or("pinned town id")?;
            let name = row["name"].as_str().ok_or("pinned town name")?;
            let temple = &row["temple"];
            Ok(oteryn_world_bundle::subarea::Area {
                id: u32::try_from(index)? + 2,
                key: format!("oteryn:content.area.citizen{town}"),
                name: name.to_owned(),
                parent: Some(1),
                source_record_sha256: "a".repeat(64),
                town_id: Some(*town),
                hometown: true,
                temple: Some(oteryn_world_bundle::subarea::Temple {
                    x: u16::try_from(temple["x"].as_u64().ok_or("temple x")?)?,
                    y: u16::try_from(temple["y"].as_u64().ok_or("temple y")?)?,
                    floor: -i8::try_from(temple["z"].as_u64().ok_or("temple floor")?)?,
                }),
            })
        })
        .collect()
}

async fn check_matrix(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: super::AdmittedSession,
) -> TestResult<(i32, i64)> {
    let session = admitted.game_session_id;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let mut current = 8;
    let mut receipts = 0;
    for (index, area) in source_towns()?.into_iter().enumerate() {
        let town = area.town_id.ok_or("pinned town")?;
        let temple = area.temple.ok_or("pinned temple")?;
        let progress: &[Option<i64>] = if town == 16 {
            &[None, Some(7), Some(8)]
        } else {
            &[None]
        };
        for &value in progress {
            if let Some(value) = value {
                let mut tx = h.pool.begin().await?;
                sqlx::query("SET LOCAL session_replication_role=replica")
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("INSERT INTO game_character_quest_tracks(character_id,track_key,quest_key,value,committed_character_revision) VALUES(encode($1,'hex')::uuid,$2,$3,$4,2) ON CONFLICT(character_id,track_key) DO UPDATE SET value=EXCLUDED.value")
                    .bind(id(41).as_slice())
                    .bind(oteryn_gameplay_quests::quest::barbarian_mead::TRACKS[0])
                    .bind("oteryn:quest.the_ice_islands_quest")
                    .bind(value)
                    .execute(&mut *tx).await?;
                tx.commit().await?;
            }
            owner
                .runtime
                .lock()
                .await
                .place_respawned_player(
                    actor,
                    session,
                    MovementLocalPosition {
                        x: 2,
                        y: 11 + i32::try_from(index)?,
                        floor: 7,
                    },
                )
                .map_err(debug)?;
            let (outcome, _) = owner
                .ordinary_paced_step(actor, session, StepDirection::East, None, None)
                .await;
            outcome.moved_to.ok_or("citizen step")?;
            let settled = settle_citizen_step(owner, actor, session).await?;
            assert_eq!(
                (settled.x, settled.y, settled.floor),
                (
                    i32::from(temple.x),
                    i32::from(temple.y),
                    -i16::from(temple.floor)
                ),
                "town {town}, qualification {value:?}"
            );
            let accepted = town != 16 || value == Some(8);
            let text = if accepted {
                if current != town {
                    current = town;
                    receipts += 1;
                }
                format!("You are now a citizen of {}.", area.name)
            } else {
                "You first need to absolve the Barbarian Test Quest to become citizen!".to_owned()
            };
            assert_eq!(
                owner.states.chat.drain(session),
                [ChatLine::Private {
                    speaker_name: "Game".into(),
                    text,
                }]
            );
            assert_eq!(owner.home_town(session, None).await, Some(current));
        }
    }
    Ok((i32::try_from(current)?, receipts))
}

fn world(
    world: crate::foundation::WorldId,
    case: Case,
) -> TestResult<crate::map::boot::BundleWorld> {
    use oteryn_world_bundle::sector::{Attrs, Item, Tile};
    use oteryn_world_bundle::writer::{
        self, BuildClass, Extent, Family, Identity, Manifest, PaletteEntry, Sector, Terrain,
        TerrainKind,
    };
    let mut subareas = towns();
    if matches!(case, Case::AbsentQuest | Case::UnavailableQuest) {
        let area = subareas
            .areas
            .iter_mut()
            .find(|area| area.town_id == Some(6))
            .ok_or("citizenship fixture town")?;
        area.town_id = Some(16);
    } else if matches!(case, Case::MissingTemple) {
        subareas.areas.retain(|area| area.town_id != Some(6));
    }
    if matches!(case, Case::WireDeath) {
        let carlin = subareas
            .areas
            .iter_mut()
            .find(|area| area.town_id == Some(6))
            .ok_or("Carlin fixture area")?;
        carlin.name = "Carlin".into();
    }
    if matches!(case, Case::Matrix) {
        subareas.areas.truncate(1);
        subareas.areas.extend(source_towns()?);
        subareas.masks[0].subarea = 5;
        subareas.masks[0].asset = subareas.masks[0]
            .asset
            .replace("subarea-0002-", "subarea-0005-");
        subareas.runs[0].subarea = 5;
    }
    let mut manifest = Manifest {
        subareas,
        format: writer::FORMAT.into(),
        min_reader_version: writer::VERSION,
        projection_class: "server".into(),
        compiler_version: "pvp-live-test".into(),
        build_class: BuildClass::Production,
        identity: Identity {
            project_format_version: "OTERYN_WORLD_PROJECT/v2".into(),
            world_schema_version: "world-schema-1".into(),
            content_revision: "rev-1".into(),
            ..Default::default()
        },
        world: Extent {
            min_x: 0,
            min_y: 0,
            max_x: 32,
            max_y: 32,
            floors: vec![-7],
        },
        palette: vec![PaletteEntry {
            family: Family::Terrain,
            key: "oteryn:item.tibia.i100".into(),
            id: 0,
            terrain: Some(Terrain {
                kind: TerrainKind::Ground,
                walkable: Some(true),
                ground_speed: Some(150),
                blocks_projectile: None,
            }),
        }],
        draft_areas: vec![],
        skipped_provisional_keys: vec![],
        dropped_teleports: vec![],
        spawns: Default::default(),
        npcs: Default::default(),
    };
    let tiles = [(2, 0), (3, 0), (8, 0), (9, 0), (14, 0)]
        .into_iter()
        .map(|(x, flags)| Tile {
            x,
            y: 11,
            flags,
            house: 0,
            zones: vec![],
            items: vec![Item {
                palette: 0,
                depth: 0,
                attrs: Attrs {
                    action: (x == 9).then_some(4253),
                    unique: (x == 3).then_some(case.unique()),
                    ..Attrs::default()
                },
            }],
        })
        .collect();
    let sectors = if matches!(case, Case::Matrix) {
        let mut sectors = std::collections::BTreeMap::<_, Vec<_>>::new();
        for (index, (unique, _)) in CITIZEN_TOWNS.iter().copied().enumerate() {
            let y = 11 + u16::try_from(index)?;
            for (x, unique) in [(2, None), (3, Some(unique))] {
                sectors
                    .entry((-7, 0, 0))
                    .or_default()
                    .push(matrix_tile(x, y, unique));
            }
        }
        let mut floors = std::collections::BTreeSet::from([-7]);
        for area in &manifest.subareas.areas {
            if let Some(temple) = area.temple {
                floors.insert(temple.floor);
                sectors
                    .entry((
                        temple.floor,
                        temple.y / oteryn_world_bundle::sector::SECTOR_SIZE,
                        temple.x / oteryn_world_bundle::sector::SECTOR_SIZE,
                    ))
                    .or_default()
                    .push(matrix_tile(temple.x, temple.y, None));
            }
        }
        manifest.world.max_x = 34_000;
        manifest.world.max_y = 33_000;
        manifest.world.floors = floors.into_iter().collect();
        sectors
            .into_iter()
            .map(|((floor, sy, sx), tiles)| Sector {
                floor,
                sx,
                sy,
                tiles,
            })
            .collect()
    } else {
        vec![Sector {
            floor: -7,
            sx: 0,
            sy: 0,
            tiles,
        }]
    };
    let bytes = writer::write(&manifest, &sectors, &Default::default()).map_err(debug)?;
    let pins = crate::map::BundlePins {
        digest: oteryn_world_bundle::bundle::read(&bytes)
            .map_err(debug)?
            .digest,
        project_format_version: "OTERYN_WORLD_PROJECT/v2".into(),
        world_schema_version: "world-schema-1".into(),
        content_revision: "rev-1".into(),
        production: false,
    };
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    crate::map::boot::boot(
        &bytes,
        &crate::map::boot::BootPins {
            bundle: pins,
            map_revision: crate::map::overlay::map_revision(&base),
            start: crate::map::overlay::TilePos {
                x: 2,
                y: 11,
                floor: -7,
            },
        },
        world,
        crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?,
        |_| None,
    )
    .map_err(debug)
}

fn matrix_tile(x: u16, y: u16, unique: Option<u16>) -> oteryn_world_bundle::sector::Tile {
    use oteryn_world_bundle::sector::{Attrs, Item, Tile};
    Tile {
        x,
        y,
        flags: 0,
        house: 0,
        zones: vec![],
        items: vec![Item {
            palette: 0,
            depth: 0,
            attrs: Attrs {
                unique,
                ..Attrs::default()
            },
        }],
    }
}
