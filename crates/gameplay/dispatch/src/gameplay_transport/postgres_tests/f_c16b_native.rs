//! Paralyze (3165) through the admitted USE connection and PostgreSQL.
use super::boss_encounter_fixtures::maintain_ready;
use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_source};
use super::e2e_eqp_wire::{disconnected, publish_loss, send_command};
use super::fixture::{Harness, debug, id, join_two};
use super::house_transfer_fixtures::RecoverySource;
use super::item_look_fixtures::{read_frame, seed_main_backpack};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::paralyze_rune_fixtures::{
    assert_paralyzed, initialize_player, login_protection_decided_at, prepare_target_state,
};
use super::rune_use_bridge_fixtures::{Case, VICTIM, set_expert_modes_when_ready};
use super::srx3_native_source_cast_fixtures::NativeOwnerClock;
use super::{Dependencies, TestResult, prepare_current_session, set_receipt_replay_generation};
use crate::durability::DurabilityRoot;
use crate::durability::pvp_live::login_protection_clock;

use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildCommitOutcome, BuildOccurrence, DurableBuildState,
    convert_vocation,
};
use crate::durability::character_progression::{
    ExperienceAwardRequest, ExperienceCommitOutcome, ExperienceRewardOccurrence,
};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{
    AuthenticatedTransportRefV1, ChannelContentPin, CharacterLease, ExactActorRef, GameSessionId,
    MessageType, MovementLocalPosition, decode_wire_envelope,
};
use crate::gameplay_transport::capabilities::{RUNE_USE_OFFERED, SelectedCapabilities};
use crate::gameplay_transport::connection::{
    AdmittedSession, ControllerBinding, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS,
    LogoutReply, ResumeAttempt, UseCommand, serve_admitted,
};
use crate::gameplay_transport::{AdmissionRetryBudget, ComposedFreshAdmission, item_fence_of};
use crate::spell::cast::CharacterCastFacts;
use oteryn_gameplay_domain::domain::condition::{ConditionType, ConditionValues, SpeedRange};
use oteryn_gameplay_foundation::foundation::condition::{
    ApplicationFacts, ConditionDefinition, ConditionStore,
};
use oteryn_protocol_oteryn::condition_status::ActiveCondition;
use oteryn_protocol_oteryn::item_view::{
    STATE_DOMAIN_CHARACTER_INVENTORY, decode_character_inventory,
};
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, UseDisposition, UseIntent, UseTarget, decode_use_result,
    encode_item_use_intent,
};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use oteryn_protocol_oteryn::{CommandStatus, decode_command_result, decode_snapshot_chunk};
use oteryn_simulation_determinism::{DecisionOccurrenceId, ExactI64, GameplayDecisionRoot};
use std::time::Duration;
use tokio::io::DuplexStream;

#[path = "client_e2e/c16b.rs"]
mod c16b;

const CAPS: &[u32] = &[4, 6, 15, 22];
const CASTER: MovementLocalPosition = at(2, 11);
const fn at(x: i32, y: i32) -> MovementLocalPosition {
    MovementLocalPosition { x, y, floor: -7 }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scenario {
    ClientPlayer,
    Player,
    PlayerDispel,
    Immune,
    CreatureHaste,
    CreatureDispel,
    LostResult,
}

#[test]
fn paralyze_rejoins_after_a_lost_result_and_preserves_later_haste() -> TestResult {
    run_case(
        "paralyze_rejoins_after_a_lost_result_and_preserves_later_haste",
        Scenario::LostResult,
    )
}

#[test]
fn creature_haste_replaces_rune_paralysis_within_its_window() -> TestResult {
    run_case(
        "creature_haste_replaces_rune_paralysis_within_its_window",
        Scenario::CreatureHaste,
    )
}

#[test]
fn creature_dispel_removes_rune_paralysis_within_its_window() -> TestResult {
    run_case(
        "creature_dispel_removes_rune_paralysis_within_its_window",
        Scenario::CreatureDispel,
    )
}

#[test]
fn player_dispel_removes_rune_paralysis_within_its_window() -> TestResult {
    run_case(
        "player_dispel_removes_rune_paralysis_within_its_window",
        Scenario::PlayerDispel,
    )
}

#[test]
fn paralyze_rejects_illegal_targets_and_replays_the_valid_cast_once() -> TestResult {
    run_case(
        "paralyze_rejects_illegal_targets_and_replays_the_valid_cast_once",
        Scenario::Player,
    )
}

#[test]
fn paralyze_spends_one_charge_without_applying_an_immune_condition() -> TestResult {
    run_case(
        "paralyze_spends_one_charge_without_applying_an_immune_condition",
        Scenario::Immune,
    )
}

fn run_case(name: &'static str, case: Scenario) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_with_stack("paralyze-postgres", 256 << 20, move || {
        super::fixture::run(async move |admin| {
            scenario(admin, case).await?;
            eprintln!("POSTGRES_CASE_COMPLETED {name}");
            Ok(())
        })
    })
}

async fn scenario(admin: String, case: Scenario) -> TestResult {
    let harness = Harness::create_with_admission_seed(admin, "rune_bridge", false, false).await?;
    super::kill_reward_e2e_fixtures::scenario_thread::with_fixture(harness, async |harness| {
        run_fixture(harness, case).await
    })
    .await
}

async fn run_fixture(harness: &Harness, case: Scenario) -> TestResult {
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = production_generation_with_source(
        world,
        "content-1",
        Some(include_bytes!(
            "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
        )),
    )?;
    let active = controller.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let room = pin.qualified_room().clone();
    prepare_current_session(harness).await?;
    let player = matches!(
        case,
        Scenario::ClientPlayer | Scenario::Player | Scenario::PlayerDispel | Scenario::LostResult
    );
    if player {
        harness.seed_pvp_target().await?;
        super::appearance_change_postgres_fixtures::observer_visibility_tests::admit(harness)
            .await?;
    }
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let recovery = if case == Scenario::LostResult {
        Some(RecoverySource::start(harness).await?)
    } else {
        None
    };
    let channel_pin = ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        pin.frame_binding().digest(),
        room.map_revision_digest(),
        (CASTER.x, CASTER.y, CASTER.floor),
    );
    let dependencies = Dependencies::with_content_and_capacity(
        channel_pin.clone(),
        room.clone(),
        native.spell_book().clone(),
        2,
    )?;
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
    let mut owner = dependencies.owner(harness, &authority);
    owner.active_generation = Some(active);
    if let Some(recovery) = &recovery {
        owner.evidence = &recovery.evidence;
    }
    super::quest_world_callbacks_fixtures::scenario::install_rooms(&mut owner, &room, true);
    let clock = NativeOwnerClock::new(&owner);
    clock.set(1_000_000);
    let victim = if !player {
        // The reference spell library describes native paralysis immunity.
        // https://tibia.fandom.com/wiki/Paralyse_Rune
        let mut policy = native
            .policies()
            .policies()
            .iter()
            .find(|policy| policy.definition_key == "oteryn:creature.rat")
            .ok_or("rat policy")?
            .as_ref()
            .clone();
        policy.forge_difficulty = None;
        if case == Scenario::Immune {
            policy.condition_immunities = vec![ConditionType::Paralysis];
        }
        let policies =
            crate::content::creature_policy::CompiledCreaturePolicies::from_active_artifact(
                native.source_digest(),
                vec![policy],
            )
            .map_err(debug)?;
        let mut runtime = owner.runtime.lock().await;
        runtime
            .install_companion_policies(policies)
            .map_err(debug)?;
        runtime
            .realize_native_qualification_spawn(channel_pin, "oteryn:creature.rat", VICTIM)
            .map_err(debug)?;
        let creature = runtime.visible_entities().creatures[0];
        EntityRef {
            identity: creature.actor.placement_identity(),
            generation: creature.generation,
        }
    } else {
        initialize_player(&dependencies, &owner).await?
    };
    let mut admitted = dependencies.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let (current, _) = FreshAdmissionStore::from_root(harness.root.clone())
        .current_session_at(session)
        .await?;
    admitted.item_fence = item_fence_of(current);
    owner.admit_progression_session(&mut admitted).await;
    seed_experience(&owner, session, 92, 2_347_900, 54).await?;
    let formula = native.training_formula().ok_or("training formula")?;
    if matches!(
        case,
        Scenario::ClientPlayer | Scenario::Player | Scenario::LostResult
    ) {
        use crate::gameplay_transport::spell_character_facts::{
            CastFactsLoad, load_character_cast_facts,
        };
        use crate::spell::cast::PlayerSpellState;

        let target_session = GameSessionId::decode(&id(110)).map_err(debug)?;
        seed_experience(&owner, target_session, 94, 4_200, 8).await?;
        let character = current_fence(&owner, target_session).await?.character_id;
        let CastFactsLoad::NoVocation { facts, .. } =
            load_character_cast_facts(&harness.root, &authority, character).await
        else {
            return Err("the observer fixture has a vocationless durable build".into());
        };
        let monk = owner
            .load_monk_state(character)
            .await
            .ok_or("target Monk facts")?;
        let mut state =
            PlayerSpellState::new(facts, monk.0, monk.1).ok_or("durable target state")?;
        state.make_playable(owner.owner_now()).map_err(debug)?;
        let runtime = owner.runtime.lock().await;
        let target = runtime
            .visible_entities()
            .players
            .into_iter()
            .find(|player| player.actor.placement_identity() == victim.identity)
            .ok_or("initial observer actor")?
            .actor;
        // The shared positioning fixture defaults to Monk. Seed the real owner
        // facts before the first cast so logout checkpoints the durable build.
        assert!(
            owner
                .states
                .spell_states
                .lock()
                .await
                .replace_owned_player_state_test_fixture(&runtime, target, target_session, state)
        );
    }
    let vocation = "druid";
    let build =
        convert_vocation(formula, &DurableBuildState::default(), vocation).map_err(debug)?;
    assert!(matches!(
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
                    after: build.clone(),
                    pruned_stance: None,
                },
                formula
            )
            .await
            .map_err(debug)?,
        BuildCommitOutcome::Committed(_)
    ));
    let build = {
        let trained =
            DurableBuildState::new(build.vocation(), (18, 0), build.skills()).map_err(debug)?;
        harness
            .root
            .commit_character_build(
                &authority,
                &harness.node,
                current_fence(&owner, session).await?,
                BuildChangeRequest {
                    occurrence: BuildOccurrence::from_bytes(id(91)).map_err(debug)?,
                    cause: BuildCause::Training,
                    before: build,
                    after: trained.clone(),
                    pruned_stance: None,
                },
                formula,
            )
            .await
            .map_err(debug)?;
        trained
    };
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
                        vocation: crate::spell::Vocation::from_key(build.vocation())
                            .ok_or("caster vocation")?,
                        level: 54,
                        magic_level: 18,
                        max_mana: 2000,
                        ..crate::gameplay_transport::actor_spell::tests::FACTS
                    },
                    (0, 0),
                    owner.owner_now()
                )
                .is_some()
        );
        assert!(states.load_owned_build(&runtime, actor, session, &build));
        states
            .get_mut(&runtime, actor, session)
            .ok_or("present caster")?
            .enable_owned_training(&build, formula)
            .map_err(debug)?;
    }
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&harness.pool).await?;

    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(RUNE_USE_OFFERED, CAPS).ok_or("capabilities")?;
    seed_main_backpack(harness, &[("oteryn:item.tibia.i3165", 3)]).await?;
    super::tutorial_vitals_fixture::publish_native_activation(harness, &pin).await?;
    if player {
        super::tutorial_vitals_fixture::native_asset_revisions(harness, active).await?;
        if matches!(case, Scenario::Player | Scenario::ClientPlayer) {
            publish_open_pvp(harness).await?;
        } else {
            prepare_target_state(&owner, harness, victim, Case::ParalyzePlayer).await?;
        }
    } else if case != Scenario::Immune {
        prepare_target_state(&owner, harness, victim, Case::ParalyzeMonster).await?;
    }
    let login_decision = if player {
        Some(login_protection_decided_at(harness, session).await?)
    } else {
        None
    };
    let _login_clock = login_decision.map(|decided_at| {
        login_protection_clock::at(
            if matches!(case, Scenario::Player | Scenario::ClientPlayer) {
                decided_at
            } else {
                decided_at + 10
            },
        )
    });
    let initialization = AdmissionRetryBudget::for_root(&session, &harness.root);
    assert!(
        crate::durability::with_holder_deadline(
            initialization.deadline,
            initialization.retry_until(async || {
                if owner.root.await_ready().await.is_err() {
                    return false;
                }
                // The frozen combat clock cannot advance the source-map retry gate.
                owner
                    .states
                    .spell_states
                    .lock()
                    .await
                    .next_map_initialization_pass_us = 0;
                owner.ensure_source_map_initialized().await
            }),
        )
        .await,
        "source map initialized within the holder recovery budget"
    );
    if case == Scenario::ClientPlayer {
        c16b::exercise(
            harness,
            &owner,
            admitted,
            victim,
            login_decision.ok_or("login protection time")?,
        )
        .await?;
        return Ok(());
    }
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await;
        drop(server);
        disconnected(end, "Paralyze source")
    };
    let driving = async {
        let result = drive(
            &mut client,
            &owner,
            harness,
            admitted,
            victim,
            case,
            login_decision,
        )
        .await;
        drop(client);
        result
    };
    let (lost, result) =
        tokio::time::timeout(Duration::from_secs(45), join_two(serving, driving)).await?;
    let lost = lost?;
    if let Some((intent, next_id)) = result? {
        if case == Scenario::LostResult {
            replay_after_lost_result(&owner, harness, lost, &intent, next_id - 1, victim).await?;
        }
        maintain_ready(&owner).await?;
        let fence = admitted.item_fence.ok_or("original rune source fence")?;
        if case == Scenario::Player {
            set_receipt_replay_generation(
                &harness.pool,
                fence,
                fence.connection_generation.get() + 1,
            )
            .await?;
        }
        let refused = owner
            .use_rune(
                actor,
                UseCommand {
                    game_session_id: session,
                    command_id: next_id,
                    item_fence: Some(fence),
                },
                intent,
                Some(crate::gameplay_transport::item_view::ItemKey::Instance(id(
                    71,
                ))),
                true,
                false,
            )
            .await
            .ok_or("superseded session must receive a terminal refusal")?;
        assert_eq!(refused.disposition, UseDisposition::Rejected);
        assert_durable(harness, (2, 1, 1)).await?;
    }
    drop(clock);
    drop(owner);
    drop(authority);
    drop(seal);
    Ok(())
}

async fn seed_experience(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: GameSessionId,
    occurrence: u8,
    experience: i64,
    level: u32,
) -> TestResult {
    let progression = owner
        .progression_binding(session)
        .ok_or("bound character progression")?;
    let outcome = owner
        .root
        .commit_character_experience(
            owner.character,
            owner.holder,
            current_fence(owner, session).await?,
            ExperienceAwardRequest {
                occurrence: ExperienceRewardOccurrence::from_bytes(id(occurrence))
                    .map_err(debug)?,
                amount: ExactI64::new(experience),
                context: progression.context.clone(),
                policy_revision: progression.policy_revision.clone(),
                reward_revision: progression.reward_revision.clone(),
                policy: progression.policy.clone(),
            },
        )
        .await
        .map_err(debug)?;
    let ExperienceCommitOutcome::Committed(award) = outcome else {
        return Err("the level seed must be a new award".into());
    };
    assert_eq!(award.level_after, level);
    Ok(())
}

async fn entity_intent(client: &mut DuplexStream, victim: EntityRef) -> TestResult<UseIntent> {
    let mut source = None;
    loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::SnapshotChunk {
            for domain in decode_snapshot_chunk(envelope.payload()).map_err(debug)?.1 {
                if domain.domain_id == STATE_DOMAIN_CHARACTER_INVENTORY {
                    source = decode_character_inventory(domain.payload)
                        .map_err(debug)?
                        .entries
                        .first()
                        .map(|item| item.handle);
                }
            }
        }
        if envelope.message_type() == MessageType::SnapshotCommit {
            break;
        }
    }
    Ok(UseIntent {
        target: UseTarget::Item(source.ok_or("admitted inventory exposes rune handle")?),
        use_with: Some(victim),
        use_with_map_item: None,
        use_with_position: None,
    })
}

async fn cast(
    client: &mut DuplexStream,
    id: u64,
    intent: &UseIntent,
    generation: u64,
    status: CommandStatus,
    code: UseDisposition,
) -> TestResult {
    let payload = encode_item_use_intent(intent).map_err(debug)?;
    send_command(client, generation, id, COMMAND_TYPE_USE_INTENT, &payload).await?;
    loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        assert_ne!(envelope.message_type(), MessageType::ProtocolError);
        if envelope.message_type() != MessageType::CommandResult {
            continue;
        }
        let result = decode_command_result(envelope.payload()).map_err(debug)?;
        assert_eq!(envelope.connection_generation(), generation);
        assert_eq!(result.command_id, id);
        assert_eq!(
            (
                result.status,
                decode_use_result(result.payload).map_err(debug)?
            ),
            (status, code),
            "Paralyze command {id}",
        );
        return Ok(());
    }
}

async fn drive(
    client: &mut DuplexStream,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    admitted: AdmittedSession,
    victim: EntityRef,
    case: Scenario,
    login_decision: Option<i64>,
) -> TestResult<Option<(UseIntent, u64)>> {
    use CommandStatus::{Accepted, DuplicateReplay};
    use UseDisposition::{Committed, TargetIllegal, TooFar};
    let mut command_id = admitted.continuity.next_command_id;
    let intent = entity_intent(client, victim).await?;
    if case == Scenario::Immune {
        cast(client, command_id, &intent, 1, Accepted, Committed).await?;
        assert_durable(harness, (2, 1, 0)).await?;
        let runtime = owner.runtime.lock().await;
        let creature = runtime.visible_entities().creatures[0];
        let snapshot = runtime.companion_snapshot(creature.actor).map_err(debug)?;
        assert!(snapshot.state.conditions.instances().is_empty());
        return Ok(None);
    }

    if matches!(case, Scenario::CreatureHaste | Scenario::CreatureDispel) {
        cast(client, command_id, &intent, 1, Accepted, Committed).await?;
        creature_speed_order(owner, harness, victim, case).await?;
        return Ok(None);
    }
    let actor = admitted.runtime_actor.ok_or("admitted caster")?;
    let session = admitted.game_session_id;
    let target = owner
        .runtime
        .lock()
        .await
        .visible_entities()
        .players
        .into_iter()
        .find(|player| player.actor.placement_identity() == victim.identity)
        .ok_or("visible target")?
        .actor;
    let target_session = GameSessionId::decode(&id(110)).map_err(debug)?;
    let mut modes = oteryn_protocol_oteryn::pvp_expert::ExpertFightModes::default();
    modes.modes.secure = false;
    modes.expert = oteryn_protocol_oteryn::pvp_expert::ExpertMode::RedFist;
    assert_eq!(
        set_expert_modes_when_ready(owner, actor, session, command_id, modes).await?,
        oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok,
    );
    if case == Scenario::LostResult {
        let payload = encode_item_use_intent(&intent).map_err(debug)?;
        send_command(client, 1, command_id, COMMAND_TYPE_USE_INTENT, &payload).await?;
        // Observe the committed effect through its owner and leave the result
        // unread in the old transport.
        tokio::time::timeout(Duration::from_secs(15), async {
            while paralysis(owner, target, target_session, owner.owner_now().get())
                .await?
                .is_none()
            {
                tokio::task::yield_now().await;
            }
            Ok::<(), Box<dyn std::error::Error>>(())
        })
        .await??;
        assert_durable(harness, (2, 1, 1)).await?;
        return Ok(Some((intent, command_id + 1)));
    }
    if case == Scenario::PlayerDispel {
        cast(client, command_id, &intent, 1, Accepted, Committed).await?;
        player_dispel(owner, target, target_session).await?;
        assert_durable(harness, (2, 1, 1)).await?;
        return Ok(None);
    }
    let decided_at = login_decision.ok_or("caster admission decision time")?;
    assert!(
        login_protected(harness, session, decided_at).await?,
        "the caster is still in the committed login window"
    );
    cast(client, command_id, &intent, 1, Accepted, TargetIllegal).await?;
    assert_durable(harness, (3, 0, 0)).await?;
    assert_eq!(
        paralysis(owner, target, target_session, owner.owner_now().get()).await?,
        None
    );
    command_id += 1;
    let expires_at = decided_at + 10;
    let _expired = login_protection_clock::at(expires_at);
    assert!(!login_protected(harness, session, expires_at).await?);

    let stale = UseIntent {
        use_with: Some(EntityRef {
            generation: victim.generation + 1,
            ..victim
        }),
        ..intent.clone()
    };
    cast(client, command_id, &stale, 1, Accepted, TargetIllegal).await?;
    assert_durable(harness, (3, 0, 0)).await?;
    assert_eq!(
        paralysis(owner, target, target_session, owner.owner_now().get()).await?,
        None
    );
    command_id += 1;

    // Native Thalom cells: (1,10) is PZ, x4/y9..15 is a clear column,
    // and the wall at (5,12) separates the two open cells.
    for (caster_tile, target_tile, expected) in [
        (CASTER, at(1, 10), TargetIllegal),
        (at(4, 15), at(4, 9), TooFar),
        (at(4, 12), at(6, 12), TargetIllegal),
    ] {
        place(owner, actor, caster_tile).await?;
        place(owner, target, target_tile).await?;
        cast(client, command_id, &intent, 1, Accepted, expected).await?;
        assert_durable(harness, (3, 0, 0)).await?;
        assert_eq!(
            paralysis(owner, target, target_session, owner.owner_now().get()).await?,
            None
        );
        command_id += 1;
    }
    place(owner, actor, CASTER).await?;
    place(owner, target, VICTIM).await?;
    cast(client, command_id, &intent, 1, Accepted, Committed).await?;
    assert_paralyzed(owner, victim, Case::ParalyzePlayer).await?;
    assert_durable(harness, (2, 1, 1)).await?;

    let now = owner.owner_now().get();
    let original = paralysis(owner, target, target_session, now).await?;
    // Crystal 201189f8 data/scripts/runes/paralyze_rune.lua:5.
    assert_eq!(original, Some((now, 6_000, 40)));
    cast(client, command_id, &intent, 1, DuplicateReplay, Committed).await?;
    assert_eq!(
        paralysis(owner, target, target_session, now).await?,
        original
    );
    assert_durable(harness, (2, 1, 1)).await?;

    let clock = NativeOwnerClock::new(owner);
    let later = now + 1_000_000;
    clock.set(later);
    // The caster's serving future and this driver share a task. Target admission
    // needs its own holder identity to wait while a caster refresh holds the spell lane.
    let (target, target_session) = DurabilityRoot::with_holder_owner(readmit_target(
        owner,
        harness,
        admitted,
        target,
        target_session,
    ))
    .await?;
    assert_eq!(
        paralysis(owner, target, target_session, later)
            .await?
            .map(|(_, ms, speed)| (ms, speed)),
        Some((5_000, 40))
    );
    let successor = replace_with_haste(owner, target, target_session, later).await?;
    cast(client, command_id, &intent, 1, DuplicateReplay, Committed).await?;
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    let state = states
        .get(&runtime, target, target_session)
        .ok_or("target state after replay")?;
    assert_eq!(
        state.owned_conditions(),
        &successor,
        "duplicate must preserve later haste"
    );
    drop(states);
    drop(runtime);
    assert_durable(harness, (2, 1, 1)).await?;
    Ok(Some((intent, command_id + 1)))
}

async fn assert_durable(harness: &Harness, expected: (i64, i64, i64)) -> TestResult {
    let actual: (i64, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT quantity,
            (SELECT count(*) FROM game_spell_item_receipts WHERE game_session_id=encode($2,'hex')::uuid),
            (SELECT count(*) FROM game_character_pvp_harm WHERE game_session_id=encode($2,'hex')::uuid),
            (SELECT COALESCE(sum(damage),0)::bigint FROM game_character_pvp_harm WHERE game_session_id=encode($2,'hex')::uuid),
            (SELECT count(*) FROM game_character_xp_receipts WHERE character_id=encode($3,'hex')::uuid)
         FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
    ).bind(id(71).as_slice()).bind(id(50).as_slice()).bind(id(41).as_slice()).fetch_one(&harness.pool).await?;
    assert_eq!(
        actual,
        (expected.0, expected.1, expected.2, 0, 1),
        "(quantity, use receipts, harm rows, damage, caster XP receipts)"
    );
    Ok(())
}

async fn paralysis(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
    now: u64,
) -> TestResult<Option<(u64, i64, i64)>> {
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    let state = states.get(&runtime, actor, session).ok_or("target state")?;
    let store = state.owned_conditions();
    let Some(instance) = store
        .instances()
        .iter()
        .find(|instance| instance.definition().condition_type() == ConditionType::Paralysis)
    else {
        return Ok(None);
    };
    let remaining_ms = i64::from(
        instance
            .remaining_duration_ms(now)
            .ok_or("timed paralysis")?,
    );
    let status = crate::gameplay_transport::condition_status::snapshot(
        &runtime, &states, actor, session, now,
    )
    .ok_or("target condition status")?;
    assert!(
        status.conditions.contains(&ActiveCondition {
            icon: 14,
            sub_id: 0,
            remaining_ms
        }),
        "{status:?}"
    );
    Ok(Some((
        instance.started_at(),
        remaining_ms,
        i64::from(
            crate::gameplay_transport::actor_spell::actor_movement::spell_state_speed(
                &runtime,
                state,
                actor,
                session,
                now,
                Some(0),
                true,
            )
            .ok_or("target effective movement speed")?,
        ),
    )))
}

async fn place(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    destination: MovementLocalPosition,
) -> TestResult {
    let mut runtime = owner.runtime.lock().await;
    let mut previous = runtime.read_actor_position(actor).map_err(debug)?;
    assert_eq!(previous.position().floor, destination.floor);
    while previous.position() != destination {
        let mut next = previous.position();
        next.x += (destination.x - next.x).signum();
        next.y += (destination.y - next.y).signum();
        previous = runtime
            .borrow_movement_position()
            .commit_adjacent(previous, next)
            .map_err(debug)?;
    }
    Ok(())
}

async fn publish_open_pvp(harness: &Harness) -> TestResult {
    // Authorize this world independently while the real fresh receipt is still active.
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(101).as_slice()).execute(&harness.pool).await?;
    sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,'policy-1')")
        .bind(id(42).as_slice()).execute(&harness.pool).await?;
    sqlx::query("INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity) VALUES(encode($1,'hex')::uuid,'policy-1',2,8,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'paralyze-fixture')")
        .bind(id(42).as_slice()).execute(&harness.pool).await?;
    Ok(())
}

async fn login_protected(harness: &Harness, session: GameSessionId, now: i64) -> TestResult<bool> {
    Ok(sqlx::query_scalar(
        "SELECT r.authorization_decided_at > $2::bigint - 10
         FROM game_durability_fresh_admission_receipts r
         JOIN game_durability_reconnect_sessions s
           ON COALESCE(s.fresh_replay_key,s.initial_fresh_replay_key)=r.replay_key
         WHERE s.game_session_id=encode($1,'hex')::uuid",
    )
    .bind(session.as_bytes().as_slice())
    .bind(now)
    .fetch_one(&harness.pool)
    .await?)
}

async fn readmit_target(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    template: AdmittedSession,
    target: ExactActorRef,
    session: GameSessionId,
) -> TestResult<(ExactActorRef, GameSessionId)> {
    use crate::gameplay_transport::last_position::AdmissionPosition;
    use oteryn_protocol_oteryn::logout::LogoutResult;

    let store = FreshAdmissionStore::from_root(harness.root.clone());
    // The caster can still be serving and using the holder during this read too.
    let current = AdmissionRetryBudget::for_root(&session, owner.root)
        .retry_durability("target_session", || store.try_current_session(session))
        .await?;
    let fence = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Ok(fence) = owner.current_quest_fence(session).await {
                return fence;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .map_err(|_| "target position fence unavailable")?
    .ok_or("target position fence")?;
    assert!(owner.track_restored(session, target, &AdmissionPosition::FirstLogin, fence));
    place(owner, target, at(1, 10)).await?;
    let admitted = AdmittedSession {
        game_session_id: session,
        runtime_actor: Some(target),
        item_fence: Some(fence.item_fence()),
        controller: Some(ControllerBinding {
            transport: current.current_transport().ok_or("target transport")?,
            account_id: id(100),
        }),
        ..template
    };
    assert_eq!(
        owner.logout_session(admitted).await,
        LogoutReply::Result(LogoutResult::Accepted)
    );
    maintain_ready(owner).await?;
    let (session, request) =
        super::full_world_support::relogin_into(harness, id(101), id(100), id(111), None).await?;
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        runtime.commit_fresh_session(reservation).map_err(debug)?
    };
    // The caster can still be serving and using the holder during target entry.
    // Use the same bounded first-entry retry as a real admission.
    let budget = AdmissionRetryBudget::for_root(&session, owner.root);
    let (entry, fence, _) = Box::pin(owner.enter_committed_actor(
        &budget,
        &request,
        session,
        request.operation().authorization.transport,
        actor,
    ))
    .await;
    assert_eq!(entry, FirstEntryOutcome::Positioned);
    assert_eq!(
        fence
            .ok_or("readmitted target fence")?
            .character_lease_generation,
        3
    );
    Ok((actor, session))
}

async fn replace_with_haste(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    target: ExactActorRef,
    session: GameSessionId,
    now: u64,
) -> TestResult<ConditionStore<String>> {
    let runtime = owner.runtime.lock().await;
    let mut states = owner.states.spell_states.lock().await;
    let state = states
        .get_mut(&runtime, target, session)
        .ok_or("target condition owner")?;
    let base_speed = u16::try_from(state.owned_base_speed())?;
    let before = state.owned_conditions().clone();
    let mut next = before.clone();
    apply_reference_haste(&mut next, base_speed, now, true)?;
    state
        .apply_batch_conditions(&before, &next)
        .map_err(debug)?;
    Ok(next)
}

fn apply_reference_haste<S: Clone>(
    conditions: &mut ConditionStore<S>,
    base_speed: u16,
    now: u64,
    player: bool,
) -> TestResult {
    // docs/reference/spells/r21-local-candidate/bundles/instant-haste/spell.json:61
    // captures the caster formula and :95 records opposite-condition removal.
    let definition = ConditionDefinition::new(
        "f-c16b.haste",
        1,
        ConditionValues::Speed {
            paralysis: false,
            duration_ms: 30_000,
            range: SpeedRange {
                a_min: 1300,
                a_max: 1300,
                b_min: 40,
                b_max: 40,
            },
        },
    )
    .ok_or("reference haste")?;
    conditions
        .apply_spell_haste(
            &definition,
            None,
            &[],
            &ApplicationFacts {
                now,
                base_speed,
                mana_shield_capacity: 0,
                target_reentry_protected: false,
                source_reentry_protected: false,
                target_is_player: player,
                decision_root: &GameplayDecisionRoot::from_bytes([1; 32]),
                occurrence: DecisionOccurrenceId::from_bytes([3; 16]),
            },
        )
        .map_err(debug)?;
    assert_eq!(
        conditions.visible_statuses(now).collect::<Vec<_>>(),
        vec![(ConditionType::Haste, 30_000)]
    );
    let speed = ((f32::from(base_speed) - 40.0) * 1.3 + 40.0).trunc() as i64;
    assert_eq!(
        i64::from(base_speed) + conditions.active_speed_delta(now),
        speed
    );
    Ok(())
}

async fn replay_after_lost_result(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    lost: AdmittedSession,
    intent: &UseIntent,
    command_id: u64,
    victim: EntityRef,
) -> TestResult {
    let actor = owner
        .runtime
        .lock()
        .await
        .visible_entities()
        .players
        .into_iter()
        .find(|player| player.actor.placement_identity() == victim.identity)
        .ok_or("original target")?
        .actor;
    let target_session = GameSessionId::decode(&id(110)).map_err(debug)?;
    let clock = NativeOwnerClock::new(owner);
    let now = owner.owner_now().get() + 1_000_000;
    clock.set(now);
    let (target, target_session) =
        readmit_target(owner, harness, lost, actor, target_session).await?;

    publish_loss(owner, lost).await?;
    let token = RecoverySource::token(2)?;
    let resumed = owner
        .resume(ResumeAttempt {
            game_session_id: lost.game_session_id,
            recovery_material: token.as_bytes(),
            transport: AuthenticatedTransportRefV1::decode(&[2; 16]).map_err(debug)?,
            last_applied_server_sequence: 0,
            supported_capabilities: CAPS,
        })
        .await
        .map_err(debug)?;
    let generation = resumed.continuity.connection_generation;
    assert_eq!(generation, lost.continuity.connection_generation + 1);
    assert_eq!(resumed.continuity.next_command_id, command_id + 1);

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = serve_admitted(&mut server, resumed, owner, IDLE_LIVENESS).await;
        drop(server);
        disconnected(end, "Paralyze successor")
    };
    let driving = async {
        let result = async {
            entity_intent(&mut client, victim).await?;
            let expected = paralysis(owner, target, target_session, now).await?;
            assert_eq!(
                expected.map(|(_, ms, speed)| (ms, speed)),
                Some((5_000, 40))
            );
            cast(
                &mut client,
                command_id,
                intent,
                generation,
                CommandStatus::DuplicateReplay,
                UseDisposition::Committed,
            )
            .await?;
            assert_eq!(
                paralysis(owner, target, target_session, now).await?,
                expected
            );
            assert_durable(harness, (2, 1, 1)).await?;
            let haste = replace_with_haste(owner, target, target_session, now).await?;
            cast(
                &mut client,
                command_id,
                intent,
                generation,
                CommandStatus::DuplicateReplay,
                UseDisposition::Committed,
            )
            .await?;
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            let state = states
                .get(&runtime, target, target_session)
                .ok_or("target after recovered replay")?;
            assert_eq!(state.owned_conditions(), &haste);
            drop(states);
            drop(runtime);
            assert_durable(harness, (2, 1, 1)).await
        }
        .await;
        drop(client);
        result
    };
    let (end, result) =
        tokio::time::timeout(Duration::from_secs(30), join_two(serving, driving)).await?;
    result?;
    end?;
    Ok(())
}

async fn creature_speed_order(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    victim: EntityRef,
    case: Scenario,
) -> TestResult {
    assert_paralyzed(owner, victim, Case::ParalyzeMonster).await?;
    assert_durable(harness, (2, 1, 0)).await?;
    let clock = NativeOwnerClock::new(owner);
    let before_expiry = owner.owner_now().get() + 1_000_000;
    clock.set(before_expiry);
    let mut runtime = owner.runtime.lock().await;
    let actor = runtime.visible_entities().creatures[0].actor;
    let before = runtime.companion_snapshot(actor).map_err(debug)?;
    let mut next = before.state.clone();
    let base = u16::try_from(next.policy.base_speed)?;
    let current = next
        .conditions
        .visible_statuses(before_expiry)
        .collect::<Vec<_>>();
    assert_eq!(current, vec![(ConditionType::Paralysis, 5_000)]);
    assert_eq!(
        i64::from(base) + next.conditions.active_speed_delta(before_expiry),
        40
    );

    if case == Scenario::CreatureHaste {
        apply_reference_haste(&mut next.conditions, base, before_expiry, false)?;
        let expected = next.conditions.clone();
        runtime
            .compare_companion_state(&before, next)
            .map_err(debug)?;
        let applied = runtime.companion_snapshot(actor).map_err(debug)?;
        assert_eq!(applied.state.conditions, expected);
    } else {
        // This is the creature heal owner used by source callbacks.
        // https://tibia.fandom.com/wiki/Paralyse_Rune
        let digest = runtime.content_pin().server_artifact_digest();
        runtime
            .commit_source_creature_heal_and_cure(digest, &[], &[actor], before_expiry)
            .map_err(debug)?;
        let applied = runtime.companion_snapshot(actor).map_err(debug)?;
        assert_eq!(
            applied.state.conditions.active_speed_delta(before_expiry),
            0
        );
        assert!(
            applied
                .state
                .conditions
                .visible_statuses(before_expiry)
                .next()
                .is_none()
        );
    }
    drop(runtime);
    assert_durable(harness, (2, 1, 0)).await
}

async fn player_dispel(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    target: ExactActorRef,
    session: GameSessionId,
) -> TestResult {
    let clock = NativeOwnerClock::new(owner);
    let now = owner.owner_now().get() + 1_000_000;
    clock.set(now);
    assert_eq!(
        paralysis(owner, target, session, now)
            .await?
            .map(|(_, ms, speed)| (ms, speed)),
        Some((5_000, 40))
    );
    let runtime = owner.runtime.lock().await;
    let mut states = owner.states.spell_states.lock().await;
    let before = states
        .get(&runtime, target, session)
        .ok_or("target spell state")?;
    let mut next = before.clone();
    // This is the source condition operation used by healing callbacks.
    // https://tibia.fandom.com/wiki/Paralyse_Rune
    assert!(
        crate::spell::actor_conditions::remove_condition_at(&mut next, "paralyze", now)
            .map_err(debug)?
    );
    next.source_set_batch_revision(
        before
            .revision()
            .checked_add(1)
            .ok_or("condition revision overflow")?,
    );
    assert!(states.commit(&runtime, target, session, next));
    let cured = states
        .get(&runtime, target, session)
        .ok_or("target spell state after cure")?;
    assert_eq!(cured.owned_conditions().active_speed_delta(now), 0);
    let status = crate::gameplay_transport::condition_status::snapshot(
        &runtime, &states, target, session, now,
    )
    .ok_or("condition status after cure")?;
    assert!(
        status
            .conditions
            .iter()
            .all(|condition| condition.icon != 14)
    );
    Ok(())
}
