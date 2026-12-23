use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_source};
use super::fixture::{Harness, debug, id};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session, resume_same_session};
use super::srx3_native_source_cast_fixtures::NativeOwnerClock;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildCommitOutcome, BuildOccurrence, DurableBuildState,
    convert_vocation,
};
use crate::durability::character_progression::{
    ExperienceAwardRequest, ExperienceRewardOccurrence,
};
use crate::foundation::{ChannelContentPin, CharacterId, CharacterLease, MovementLocalPosition};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority, LogoutReply,
};
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_gameplay_combat::ability::creature_bite::CreatureBiteVitals;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellCastIntent, SpellTarget};
use oteryn_protocol_oteryn::logout::LogoutResult;
use oteryn_protocol_oteryn::{CommandStatus, actor_spell_v2 as wire};
use std::num::NonZeroU32;

#[path = "client_e2e/c13.rs"]
mod c13;

#[test]
fn native_summon_reports_insufficient_creature_mana() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        scenario(admin, Case::OrdinaryLowMana).await
    })
}

#[test]
fn native_summon_protection_zone_refuses_before_creature_mana() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        scenario(admin, Case::OrdinaryLowManaPz).await
    })
}

#[test]
fn black_skull_refuses_named_summon_without_payment() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        scenario(admin, Case::OrdinaryBlackSkull).await
    })
}

#[test]
fn named_summon_reports_level_before_creature_mana() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        scenario(admin, Case::OrdinaryLowLevel).await
    })
}

#[test]
fn native_summon_charges_once_and_refuses_cap_illegal_species_and_no_room() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        scenario(admin, Case::Ordinary).await
    })
}

#[test]
fn native_familiar_cast_expires_at_fifteen_minutes_and_closes_its_checkpoint() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        scenario(admin, Case::Familiar(Finish::Expiry)).await
    })
}

#[test]
fn native_familiar_logout_removes_the_live_companion_and_saves_remaining_time() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        scenario(admin, Case::Familiar(Finish::Logout)).await
    })
}

#[test]
fn native_familiar_owner_death_removes_the_live_companion_and_clears_remaining_time() -> TestResult
{
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        scenario(admin, Case::Familiar(Finish::Death)).await
    })
}

#[test]
fn native_familiar_refuses_level_below_200_without_debit() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        scenario(admin, Case::LowLevel).await
    })
}

#[test]
fn native_familiar_refuses_expired_premium_without_debit() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        scenario(admin, Case::ExpiredPremium).await
    })
}

#[test]
fn native_familiar_refuses_a_caster_with_an_ordinary_summon_without_debit() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        scenario(admin, Case::ExistingSummon).await
    })
}

#[test]
fn familiar_reconnect_replays_lost_cast_reply_and_fences_retired_logout() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        scenario(admin, Case::Reconnect).await
    })
}

#[test]
fn familiar_returns_with_paused_lifetime_and_inherits_equipped_owner_speed() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        scenario(admin, Case::Familiar(Finish::Return)).await
    })
}

#[derive(Clone, Copy)]
enum Finish {
    Expiry,
    Logout,
    Death,
    Return,
}

#[derive(Clone, Copy)]
enum Case {
    ClientFamiliar,
    ClientLowLevel,
    Ordinary,
    OrdinaryLowMana,
    OrdinaryLowManaPz,
    OrdinaryLowLevel,
    OrdinaryBlackSkull,
    Familiar(Finish),
    LowLevel,
    ExpiredPremium,
    ExistingSummon,
    Reconnect,
}

async fn scenario(admin: String, case: Case) -> TestResult {
    let (database, name, level, max_mana) = match case {
        Case::ClientFamiliar => (
            "client_c13_familiar",
            "client_e2e_c13_familiar_cast_and_level_refusal_are_visible",
            200,
            4_000,
        ),
        Case::ClientLowLevel => (
            "client_c13_level",
            "client_e2e_c13_familiar_cast_and_level_refusal_are_visible",
            199,
            4_000,
        ),
        Case::OrdinaryLowMana => ("f_c13_low_mana", "native_summon_reports_insufficient_creature_mana", 25, 199),
        Case::OrdinaryLowManaPz => (
            "f_c13_pz_low_mana",
            "native_summon_protection_zone_refuses_before_creature_mana",
            25,
            199,
        ),
        Case::OrdinaryBlackSkull => (
            "f_c13_black_skull",
            "black_skull_refuses_named_summon_without_payment",
            25,
            600,
        ),
        Case::OrdinaryLowLevel => (
            "f_c13_level_before_mana",
            "named_summon_reports_level_before_creature_mana",
            24,
            199,
        ),
        Case::Ordinary => (
            "f_c13_summon",
            "native_summon_charges_once_and_refuses_cap_illegal_species_and_no_room",
            25,
            600,
        ),
        Case::Familiar(Finish::Expiry) => (
            "f_c13_expiry",
            "native_familiar_cast_expires_at_fifteen_minutes_and_closes_its_checkpoint",
            200,
            4_000,
        ),
        Case::Familiar(Finish::Logout) => (
            "f_c13_logout",
            "native_familiar_logout_removes_the_live_companion_and_saves_remaining_time",
            200,
            4_000,
        ),
        Case::Familiar(Finish::Death) => (
            "f_c13_death",
            "native_familiar_owner_death_removes_the_live_companion_and_clears_remaining_time",
            200,
            4_000,
        ),
        Case::Familiar(Finish::Return) => (
            "f_c13_return",
            "familiar_returns_with_paused_lifetime_and_inherits_equipped_owner_speed",
            200,
            4_000,
        ),
        Case::LowLevel => (
            "f_c13_level",
            "native_familiar_refuses_level_below_200_without_debit",
            199,
            4_000,
        ),
        Case::ExpiredPremium => (
            "f_c13_premium",
            "native_familiar_refuses_expired_premium_without_debit",
            200,
            4_000,
        ),
        Case::ExistingSummon => (
            "f_c13_existing_summon",
            "native_familiar_refuses_a_caster_with_an_ordinary_summon_without_debit",
            200,
            4_000,
        ),
        Case::Reconnect => (
            "f_c13_reconnect",
            "familiar_reconnect_replays_lost_cast_reply_and_fences_retired_logout",
            200,
            4_000,
        ),
    };
    let h = Harness::create_with_admission_seed(admin, database, false, false).await?;
    super::kill_reward_e2e_fixtures::scenario_thread::with_fixture(h, async |h| run_fixture(h, case, level, max_mana).await).await?;
    println!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

async fn run_fixture(h: &Harness, case: Case, level: u32, max_mana: u32) -> TestResult {
    let recovery = if matches!(case, Case::Reconnect | Case::Familiar(Finish::Return)) {
        let source = RecoverySource::start(h).await?;
        prepare_owned_session(h).await?;
        Some(source)
    } else {
        prepare_current_session(h).await?;
        None
    };
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = super::fixture::fence(1)?.runtime_scope.world_id();
    let (generation, pin) = production_generation_with_source(
        world,
        "content-1",
        Some(include_bytes!(
            "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
        )),
    )?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &pin).await?;
    let active = generation.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let room = pin.qualified_room().clone();
    let channel = ChannelContentPin::from_activation(
        world,
        1,
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        if matches!(case, Case::OrdinaryLowManaPz) { (12, 14, -7) } else { (2, 11, -7) },
    );
    let mut deps = Dependencies::with_content_and_capacity(
        channel,
        room.clone(),
        native.spell_book().clone(),
        16,
    )?;
    deps.combat_room = Some(room);
    let mut expire_premium = None;
    let premium = if matches!(case, Case::ExpiredPremium) {
        let (coordinator, expire) = purchase_fixture::expiring_travel(id(40), &h.root).await?;
        expire_premium = Some(expire);
        Some(coordinator)
    } else if !matches!(
        case,
        Case::Ordinary | Case::OrdinaryLowMana | Case::OrdinaryLowManaPz | Case::OrdinaryBlackSkull | Case::OrdinaryLowLevel
    ) {
        let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
        h.root
            .latch_premium_activation(
                &activation.activation_id,
                activation.switch_over_us,
                activation.switch_over_us + 60_000_000,
            )
            .await
            .map_err(debug)?;
        Some(SpellPremiumCoordinator::new(
            consumer,
            Some(clock),
            Some(activation),
            Some(h.root.clone()),
        ))
    } else {
        None
    };
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    owner.premium_coordinator = premium.as_ref();
    if let Some(recovery) = &recovery {
        owner.evidence = &recovery.evidence;
    }
    let mut admitted = deps.admitted;
    let actor = deps.actor;
    let session = admitted.game_session_id;
    if premium.is_some() {
        owner.admit_premium(id(40), session);
    }
    owner.admit_progression_session(&mut admitted).await;
    let progression = owner.progression_binding(session).ok_or("progression")?;
    let experience = progression
        .policy
        .thresholds
        .iter()
        .find(|entry| entry.level == level)
        .ok_or("caster level threshold")?
        .minimum_experience;
    let formula = native.training_formula().ok_or("training formula")?;
    let druid = convert_vocation(formula, &DurableBuildState::default(), "druid").map_err(debug)?;
    let built = h
        .root
        .commit_character_build(
            &authority,
            &h.node,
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
    assert!(
        matches!(built, BuildCommitOutcome::Committed(_)),
        "{built:?}"
    );
    h.root
        .commit_character_experience(
            &authority,
            &h.node,
            current_fence(&owner, session).await?,
            ExperienceAwardRequest {
                occurrence: ExperienceRewardOccurrence::from_bytes(id(91)).map_err(debug)?,
                amount: experience,
                context: progression.context.clone(),
                policy_revision: progression.policy_revision.clone(),
                reward_revision: progression.policy.reward_revision.clone(),
                policy: progression.policy.clone(),
            },
        )
        .await
        .map_err(debug)?;
    let fence = current_fence(&owner, session).await?;
    h.root
        .initialize_familiar_group(&authority, &h.node, fence)
        .await
        .map_err(debug)?;
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&h.pool).await?;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence.item_fence());
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[4, 6, wire::CAPABILITY_ACTOR_SPELL_PARAMETERS_V2],
    )
    .ok_or("player summon capabilities")?;

    let clock = NativeOwnerClock::new(&owner);
    clock.set(0);
    let origin = {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                actor,
                session,
                CharacterLease::new(
                    CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?,
                    fence.character_lease_generation,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        let mut states = owner.states.spell_states.lock().await;
        assert!(
            states
                .initialize(
                    &runtime,
                    actor,
                    session,
                    crate::spell::cast::CharacterCastFacts {
                        level,
                        max_mana,
                        ..crate::gameplay_transport::actor_spell::tests::FACTS
                    },
                    (0, 0),
                    owner.owner_now(),
                )
                .is_some()
        );
        assert!(states.load_owned_build(&runtime, actor, session, &druid));
        states
            .get_mut(&runtime, actor, session)
            .ok_or("summoner")?
            .enable_owned_training(&druid, formula)
            .map_err(debug)?;
        runtime
            .read_actor_position(actor)
            .map_err(debug)?
            .position()
    };
    if matches!(
        case,
        Case::Familiar(Finish::Logout | Finish::Death | Finish::Return) | Case::Reconnect
    ) {
        super::track(&owner, &deps)?;
    }
    match case {
        Case::ClientFamiliar | Case::ClientLowLevel => {
            let spell = owner.active_familiar_index("druid").ok_or("Druid familiar")?;
            let expected = matches!(case, Case::ClientFamiliar);
            let character = fence.character_id;
            let before = h.root.read_character_familiar_state(&authority, character).await?;
            c13::exercise(&owner, admitted, spell, expected).await?;
            let after = h.root.read_character_familiar_state(&authority, character).await?;
            if expected {
                assert!(after.state().lifecycle.as_ref().is_some_and(|lifecycle| lifecycle.open && lifecycle.familiar_remaining_ms == 900_000));
                assert_eq!(after.state().familiar_definition.as_deref(), Some("canary:creature/druid_familiar"));
            } else {
                assert_eq!(after, before);
            }
        }
        Case::Ordinary | Case::OrdinaryLowMana | Case::OrdinaryLowManaPz | Case::OrdinaryBlackSkull | Case::OrdinaryLowLevel =>
            exercise_summon(h, &owner, admitted, origin, case).await?,
        Case::Familiar(finish) => exercise_familiar(h, &owner, admitted, finish).await?,
        Case::Reconnect => exercise_reconnect(h, &owner, admitted).await?,
        Case::ExistingSummon => {
            // Crystal 201189f8 data/libs/functions/player.lua:327-330 refuses a
            // familiar when a normal caster already controls even one summon.
            let position = MovementLocalPosition {
                x: origin.x + 2,
                ..origin
            };
            owner
                .runtime
                .lock()
                .await
                .create_companion(
                    actor,
                    session,
                    "oteryn:creature.rat",
                    position,
                    None,
                    None,
                    0,
                )
                .map_err(debug)?;
            exercise_familiar_refusal(
                h,
                &owner,
                admitted,
                1,
                (CommandStatus::Rejected, SpellCastDisposition::Rejected),
            )
            .await?;
        }
        Case::LowLevel | Case::ExpiredPremium => {
            if let Some(expire) = expire_premium {
                let coordinator = premium.as_ref().ok_or("premium coordinator")?;
                assert!(coordinator.premium_gate(id(40)).await.premium_current());
                expire();
                assert!(!coordinator.premium_gate(id(40)).await.premium_current());
            }
            // The level gate answers its typed disposition; Premium stays generic.
            let refusal = if matches!(case, Case::LowLevel) {
                (CommandStatus::Accepted, SpellCastDisposition::LevelTooLow)
            } else {
                (CommandStatus::Rejected, SpellCastDisposition::Rejected)
            };
            exercise_familiar_refusal(h, &owner, admitted, 0, refusal).await?;
        }
    }
    drop(clock);
    drop(owner);
    drop(authority);
    drop(seal);
    Ok(())
}

async fn exercise_summon(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    origin: MovementLocalPosition,
    case: Case,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("summoner")?;
    let session = admitted.game_session_id;
    let fence = current_fence(owner, session).await?;
    let spell = (1..=owner.spells.source_len())
        .filter_map(|index| u32::try_from(index).ok().and_then(NonZeroU32::new))
        .find(|index| {
            owner
                .spells
                .indexed(*index)
                .is_some_and(|spell| spell.name == "Summon Creature")
        })
        .ok_or("native Summon Creature index")?;
    let request = |name: &str| wire::ParameterSpellCastIntent {
        intent: SpellCastIntent {
            spell,
            target: SpellTarget::None,
            aim_at_target: false,
        },
        parameter: Some(name.into()),
    };
    let before = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("initial vitals")?
        .1;
    // TibiaWiki, Summon Creature: https://tibia.fandom.com/wiki/Summon_Creature
    // Druids and sorcerers can control at most two normal summons.
    let offered = crate::gameplay_transport::native_cue_offer::offered(owner.offered_capabilities(), true);
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        &offered, &[4, 6, wire::CAPABILITY_ACTOR_SPELL_PARAMETERS_V2,
            oteryn_protocol_oteryn::presentation::CAPABILITY_PRESENTATION_V1],
    ).ok_or("summon presentation capabilities")?;
    if matches!(case, Case::OrdinaryLowMana | Case::OrdinaryLowManaPz | Case::OrdinaryBlackSkull | Case::OrdinaryLowLevel) {
        if matches!(case, Case::OrdinaryBlackSkull) {
            assert_eq!(before.mana, 600);
            sqlx::query(
                "INSERT INTO game_character_pvp_state(character_id,world_id,skull,skull_until)
                 VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,2,clock_timestamp()+interval '1 day')",
            )
            .bind(id(41).as_slice())
            .bind(id(42).as_slice())
            .execute(&h.pool)
            .await?;
        } else {
            assert_eq!(before.mana, 199);
        }
        let rat = (
            wire::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_PARAMETERS_V2,
            wire::encode_parameter_spell_cast_intent(&request("Rat")).map_err(debug)?,
        );
        let (results, _) = super::parameter_spell_fixtures::exchange(
            owner, &mut admitted, &[rat], false, false,
        ).await?;
        let [(status, payload)] = results.as_slice() else {
            return Err("expected one named summon reply".into());
        };
        let expected = if matches!(case, Case::OrdinaryLowManaPz | Case::OrdinaryBlackSkull) {
            (CommandStatus::Rejected, SpellCastDisposition::Rejected)
        } else if matches!(case, Case::OrdinaryLowLevel) {
            (CommandStatus::Accepted, SpellCastDisposition::LevelTooLow)
        } else {
            (CommandStatus::Accepted, SpellCastDisposition::NotEnoughMana)
        };
        let reply = wire::decode_parameter_spell_cast_result(payload).map_err(debug)?;
        assert_eq!((*status, reply.disposition), expected);
        assert_eq!(owner.observe_vitals(actor, session).await.ok_or("refused vitals")?.1, before);
        assert!(owner.runtime.lock().await.owned_companions(actor, session).map_err(debug)?.is_empty());
        let receipts: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_spell_direct_companion_acquisition_receipts",
        ).fetch_one(&h.pool).await?;
        assert_eq!(receipts, 0);
        return Ok(());
    }
    let second = {
        let mut runtime = owner.runtime.lock().await;
        let at = MovementLocalPosition {
            x: origin.x + 2,
            ..origin
        };
        runtime
            .create_companion(actor, session, "oteryn:creature.rat", at, None, None, 0)
            .map_err(debug)?
    };
    let command = admitted.continuity.next_command_id;
    let rat = (
        wire::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_PARAMETERS_V2,
        wire::encode_parameter_spell_cast_intent(&request("Rat")).map_err(debug)?,
    );
    let ((outcomes, _), effects) = super::parameter_spell_fixtures::exchange_with_effects(
        owner,
        &mut admitted,
        &[rat.clone(), rat],
        true,
        false,
        command,
        2,
    )
    .await?;
    assert_eq!(outcomes.len(), 2);
    assert_eq!(outcomes[0].0, CommandStatus::Accepted, "{outcomes:?}");
    assert_eq!(outcomes[1].0, CommandStatus::DuplicateReplay);
    assert_eq!(outcomes[0].1, outcomes[1].1);
    assert_eq!(
        wire::decode_parameter_spell_cast_result(&outcomes[0].1)
            .map_err(debug)?
            .disposition,
        SpellCastDisposition::Cast
    );
    let runtime = owner.runtime.lock().await;
    let owned = runtime.owned_companions(actor, session).map_err(debug)?;
    assert_eq!(owned.len(), 2);
    assert!(owned.iter().any(|entry| entry.actor == second));
    let summoned = owned
        .iter()
        .find(|entry| entry.actor != second)
        .ok_or("native summon")?;
    // Named summons prefer the active `oteryn:` registration (`summon_companion_policy`).
    assert_eq!(summoned.state.policy.definition_key, "oteryn:creature.rat");
    let frame = owner.wire_position_frame(&runtime).ok_or("summon wire frame")?;
    let spawn = runtime.read_actor_position(summoned.actor).map_err(debug)?.position();
    assert_eq!(effects, [(13, frame.project(origin).ok_or("caster wire position")?),
        (11, frame.project(spawn).ok_or("summon wire position")?)]);
    drop(runtime);
    let after = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("charged vitals")?
        .1;
    // TibiaWiki, Rat lists its summon mana as 200. https://tibia.fandom.com/wiki/Rat
    assert_eq!(before.mana.checked_sub(after.mana), Some(200));
    assert_eq!(before.soul, after.soul);
    let clock = NativeOwnerClock::new(owner);
    clock.set(3_000_000);

    let (refusal, _) = owner
        .complete_parameter_spell(actor, session, command + 1, request("Rat"))
        .await
        .ok_or("terminal cap refusal")?;
    assert_eq!(refusal.disposition, SpellCastDisposition::TargetIllegal);
    assert_eq!(
        owner
            .observe_vitals(actor, session)
            .await
            .ok_or("cap refusal vitals")?
            .1,
        after
    );
    let current = owner
        .runtime
        .lock()
        .await
        .owned_companions(actor, session)
        .map_err(debug)?;
    assert_eq!(
        current.iter().map(|entry| entry.actor).collect::<Vec<_>>(),
        owned.iter().map(|entry| entry.actor).collect::<Vec<_>>()
    );
    let receipt: (String, Vec<u8>, String) = sqlx::query_as(
        "SELECT d.creature_key, uuid_send(d.actor_placement_identity),
                r.command_id::text
           FROM game_spell_direct_companion_acquisition_receipts d
           JOIN game_spell_item_receipts r USING(transaction_id)
          WHERE d.master_game_session_id=encode($1,'hex')::uuid",
    )
    .bind(session.as_bytes().as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(receipt.0, "oteryn:creature.rat");
    assert_eq!(receipt.1, summoned.actor.placement_identity());
    assert_eq!(receipt.2, command.to_string());

    let blockers = {
        let mut runtime = owner.runtime.lock().await;
        for companion in current {
            runtime
                .despawn_companion(actor, session, &companion)
                .map_err(debug)?;
        }
        let mut blockers = Vec::new();
        for dx in -1..=1 {
            for dy in -1..=1 {
                let at = MovementLocalPosition {
                    x: origin.x + dx,
                    y: origin.y + dy,
                    ..origin
                };
                if runtime.companion_creation_available(at).map_err(debug)? {
                    blockers.push(runtime.admit_pinned_test_creature(at).map_err(debug)?);
                }
            }
        }
        assert!(!blockers.is_empty());
        blockers
    };
    let before_refusal = h
        .root
        .read_character_build_state(owner.character, fence.character_id)
        .await?;
    let (refusal, _) = owner
        .complete_parameter_spell(actor, session, command + 2, request("Rat"))
        .await
        .ok_or("terminal placement refusal")?;
    assert_eq!(refusal.disposition, SpellCastDisposition::TargetIllegal);
    {
        let mut runtime = owner.runtime.lock().await;
        assert!(
            runtime
                .owned_companions(actor, session)
                .map_err(debug)?
                .is_empty()
        );
        for blocker in blockers {
            runtime.remove_test_actor(blocker).map_err(debug)?;
        }
    }
    let (refusal, _) = owner
        .complete_parameter_spell(actor, session, command + 3, request("Demon"))
        .await
        .ok_or("terminal species refusal")?;
    assert_eq!(refusal.disposition, SpellCastDisposition::TargetIllegal);
    assert_eq!(
        owner
            .observe_vitals(actor, session)
            .await
            .ok_or("refusal vitals")?
            .1,
        after
    );
    assert!(
        owner
            .runtime
            .lock()
            .await
            .owned_companions(actor, session)
            .map_err(debug)?
            .is_empty()
    );
    assert_eq!(
        h.root
            .read_character_build_state(owner.character, fence.character_id)
            .await?,
        before_refusal
    );
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_spell_direct_companion_acquisition_receipts")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(count, 1);
    Ok(())
}

async fn exercise_familiar(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    finish: Finish,
) -> TestResult {
    use crate::gameplay_transport::spell_access_facts::UnavailableAccessOwner;
    let actor = admitted.runtime_actor.ok_or("familiar owner")?;
    let session = admitted.game_session_id;
    let character = current_fence(owner, session).await?.character_id;
    if matches!(finish, Finish::Return) {
        seed_swiftness_boots(h).await?;
    }
    let before = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("pre-cast vitals")?
        .1;
    assert_eq!(
        cast_familiar(owner, &mut admitted).await?,
        (CommandStatus::Accepted, SpellCastDisposition::Cast)
    );
    let after = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("paid cast vitals")?
        .1;
    // TibiaWiki, Summon Grovebeast. https://tibia.fandom.com/wiki/Summon_Grovebeast
    assert_eq!(before.mana.checked_sub(after.mana), Some(3_000));
    // Crystal 201189f8 config.lua.dist:294,724 divides the configured 30 minutes in half.
    const LIFETIME_MS: u64 = 15 * 60 * 1_000;
    let cast = h
        .root
        .read_character_familiar_state(owner.character, character)
        .await?;
    let lifecycle = cast.state().lifecycle.as_ref().ok_or("cast checkpoint")?;
    assert!(lifecycle.open);
    assert_eq!(lifecycle.familiar_remaining_ms, LIFETIME_MS);
    // Crystal 201189f8 data/libs/functions/player.lua:340-356, duration doubled for cooldown.
    assert_eq!(
        cast.state().cooldowns,
        [
            crate::durability::character_familiar::FamiliarCooldownSnapshot {
                reference_spell_id: 197,
                remaining_micros: 2 * LIFETIME_MS * 1_000,
            }
        ]
    );
    assert_eq!(
        cast.state().familiar_definition.as_deref(),
        Some("canary:creature/druid_familiar")
    );
    let creature = {
        let runtime = owner.runtime.lock().await;
        let companions = runtime.owned_companions(actor, session).map_err(debug)?;
        let [companion] = companions.as_slice() else {
            return Err(format!("expected one familiar after cast: {companions:?}").into());
        };
        assert_eq!(
            companion.state.lifecycle_epoch,
            cast.state().lifecycle_epoch
        );
        assert_eq!(
            companion.state.expires_at_unix,
            Some(cast.state().saved_expiry_unix)
        );
        companion.actor
    };
    assert_familiar_speed(owner, admitted, creature, matches!(finish, Finish::Return)).await?;
    let clock = NativeOwnerClock::new(owner);
    let remaining = match finish {
        Finish::Expiry => {
            clock.set(LIFETIME_MS * 1_000 - 1);
            assert_eq!(
                owner
                    .drain_familiar_deaths(actor, session, &UnavailableAccessOwner)
                    .await
                    .map_err(|()| "expiry check before deadline")?,
                0
            );
            assert_eq!(
                h.root
                    .read_character_familiar_state(owner.character, character)
                    .await?,
                cast
            );
            assert!(
                owner
                    .runtime
                    .lock()
                    .await
                    .companion_snapshot(creature)
                    .is_ok()
            );

            clock.set(LIFETIME_MS * 1_000);
            assert_eq!(
                owner
                    .drain_familiar_deaths(actor, session, &UnavailableAccessOwner)
                    .await
                    .map_err(|()| "expiry at deadline")?,
                1
            );
            0
        }
        Finish::Logout | Finish::Return => {
            const ELAPSED_MS: u64 = 15_000;
            clock.set(ELAPSED_MS * 1_000);
            admitted.item_fence = Some(current_fence(owner, session).await?.item_fence());
            assert_eq!(
                owner.logout_session(admitted).await,
                LogoutReply::Result(LogoutResult::Accepted)
            );
            LIFETIME_MS - ELAPSED_MS
        }
        Finish::Death => {
            {
                let mut runtime = owner.runtime.lock().await;
                let mut states = owner.states.spell_states.lock().await;
                let hit = states
                    .apply_creature_damage(
                        &mut runtime,
                        actor,
                        session,
                        100_000,
                        crate::foundation::owner_timer::SemanticTimeMicros::from_micros(
                            owner.owner_now().get(),
                        ),
                    )
                    .ok_or("lethal owner damage")?;
                assert_eq!(hit.damage.health_after, 0);
                assert!(states.player_death(&runtime, actor, session).is_some());
            }
            let (revision, lethal) = owner
                .tick_actor_vitals(actor, session, &admitted.continuity)
                .await
                .ok_or("lethal vitals publication")?;
            assert_eq!(lethal.health, 0);
            admitted.continuity.vitals_revision = revision;
            let (_, vitals) = owner
                .tick_actor_vitals(actor, session, &admitted.continuity)
                .await
                .ok_or("respawn after familiar cleanup")?;
            assert_eq!(vitals.health, vitals.max_health);
            0
        }
    };
    let closed = h
        .root
        .read_character_familiar_state(owner.character, character)
        .await?;
    let ended = closed
        .state()
        .lifecycle
        .as_ref()
        .ok_or("expired checkpoint")?;
    assert!(!ended.open);
    assert_eq!(ended.familiar_remaining_ms, remaining);
    assert_eq!(
        closed.state().familiar_definition,
        cast.state().familiar_definition
    );
    assert!(
        owner
            .runtime
            .lock()
            .await
            .companion_snapshot(creature)
            .is_err()
    );
    let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_familiar_receipts WHERE character_id=encode($1,'hex')::uuid")
        .bind(character.as_bytes().as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(
        receipts, 2,
        "one cast receipt and one lifecycle end receipt"
    );
    if matches!(finish, Finish::Return) {
        let fresh = super::hireling_lifecycle_fixtures::bed_rest_fresh(owner, admitted).await?;
        // The direct harness has no node pump to replenish a holder retired by admission.
        h.root.await_ready().await?;
        let fresh_actor = fresh.runtime_actor.ok_or("fresh familiar owner")?;
        assert_ne!(fresh.game_session_id, admitted.game_session_id);
        assert_ne!(fresh_actor, actor);
        let returned = {
            let runtime = owner.runtime.lock().await;
            let companions = runtime
                .owned_companions(fresh_actor, fresh.game_session_id)
                .map_err(debug)?;
            let [companion] = companions.as_slice() else {
                return Err(format!("expected one returned familiar: {companions:?}").into());
            };
            assert_ne!(companion.actor, creature);
            assert_eq!(
                companion.state.lifecycle_epoch,
                cast.state().lifecycle_epoch + 1
            );
            companion.actor
        };
        let reopened = h
            .root
            .read_character_familiar_state(owner.character, character)
            .await?;
        let lifecycle = reopened
            .state()
            .lifecycle
            .as_ref()
            .ok_or("return checkpoint")?;
        assert!(lifecycle.open);
        assert_eq!(lifecycle.familiar_remaining_ms, remaining);
        assert_eq!(
            reopened.state().lifecycle_epoch,
            cast.state().lifecycle_epoch + 1
        );
        assert_eq!(
            reopened.state().familiar_definition,
            cast.state().familiar_definition
        );
        assert_familiar_speed(owner, fresh, returned, true).await?;
        let before_stale_cast = owner
            .observe_vitals(fresh_actor, fresh.game_session_id)
            .await
            .ok_or("successor vitals")?;
        let stale = owner
            .complete_actor_spell(
                actor,
                fresh.game_session_id,
                fresh.continuity.next_command_id,
                SpellCastIntent {
                    spell: owner
                        .active_familiar_index("druid")
                        .ok_or("active Druid familiar")?,
                    target: SpellTarget::None,
                    aim_at_target: false,
                },
            )
            .await
            .ok_or("terminal stale actor refusal")?;
        assert_eq!(stale.disposition, SpellCastDisposition::Rejected);
        assert_eq!(
            owner
                .observe_vitals(fresh_actor, fresh.game_session_id)
                .await
                .ok_or("successor vitals after refusal")?,
            before_stale_cast,
        );
        assert_eq!(
            owner.logout_session(admitted).await,
            LogoutReply::Result(LogoutResult::Busy)
        );
        assert!(
            owner
                .runtime
                .lock()
                .await
                .companion_snapshot(returned)
                .is_ok()
        );
        assert_eq!(
            h.root
                .read_character_familiar_state(owner.character, character)
                .await?,
            reopened
        );
    }
    Ok(())
}

async fn seed_swiftness_boots(h: &Harness) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item','oteryn:item.tibia.i3554','definition-r1',1,1,encode($1,'hex')::uuid)")
        .bind(id(112).as_slice()).bind(id(42).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_character_equipment_slots(character_id,world_id,slot,item_instance_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,4,encode($3,'hex')::uuid,encode($3,'hex')::uuid)")
        .bind(id(41).as_slice()).bind(id(42).as_slice()).bind(id(112).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_imbuements(item_instance_id,slot,category,imbuement_key,imbuement_revision,tier,remaining_ms,applying_occurrence_id,applying_transaction_id) VALUES(encode($1,'hex')::uuid,0,9,'oteryn:imbuement.swiftness','r1',3,72000000,game_character_uuid_v7(),game_character_uuid_v7())")
        .bind(id(112).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn assert_familiar_speed(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    creature: crate::foundation::ExactActorRef,
    equipped: bool,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("speed owner")?;
    let session = admitted.game_session_id;
    let now = owner.owner_now().get();
    let movement = owner
        .read_movement_equipment(actor, session)
        .await
        .ok_or("movement equipment")?;
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    let delta = movement
        .current_delta(&runtime, &states, actor, session)
        .ok_or("equipment speed")?;
    assert_eq!(delta > 0, equipped);
    let player = states
        .get(&runtime, actor, session)
        .ok_or("owner spell state")?;
    let speed = crate::gameplay_transport::actor_spell::actor_movement::spell_state_speed(
        &runtime,
        player,
        actor,
        session,
        now,
        Some(delta),
        true,
    )
    .ok_or("owner movement speed")?;
    let companion = runtime.companion_snapshot(creature).map_err(debug)?;
    // Crystal 201189f8 data/libs/functions/player.lua:372-381 applies the same
    // clamped owner speed bonus at initial creation and at login recreation.
    assert_eq!(
        companion.state.current_speed(now).map_err(debug)?,
        i32::from(speed).max(companion.state.policy.base_speed),
    );
    Ok(())
}

async fn cast_familiar(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult<(CommandStatus, SpellCastDisposition)> {
    use oteryn_protocol_oteryn::actor_spell as core_wire;

    let (outcomes, _) = super::parameter_spell_fixtures::exchange(
        owner,
        admitted,
        &[familiar_command(owner)?],
        false,
        false,
    )
    .await?;
    let [(status, payload)] = outcomes.as_slice() else {
        return Err(format!("expected one familiar result: {outcomes:?}").into());
    };
    // Rejections can omit the payload under the core spell result contract.
    let disposition = if *status == CommandStatus::Rejected && payload.is_empty() {
        SpellCastDisposition::Rejected
    } else {
        core_wire::decode_spell_cast_result(payload).map_err(debug)?
    };
    Ok((*status, disposition))
}

async fn exercise_familiar_refusal(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    expected_companions: usize,
    refusal: (CommandStatus, SpellCastDisposition),
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("refused familiar owner")?;
    let session = admitted.game_session_id;
    let character = current_fence(owner, session).await?.character_id;
    // Install the entitlement projection before measuring changes caused by the cast.
    let _access = owner.refresh_and_apply_spell_access(actor, session).await;
    let before = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("pre-refusal vitals")?;
    let checkpoint = h
        .root
        .read_character_familiar_state(owner.character, character)
        .await?;
    let build = h
        .root
        .read_character_build_state(owner.character, character)
        .await?;

    let owned = owner
        .runtime
        .lock()
        .await
        .owned_companions(actor, session)
        .map_err(debug)?;
    assert_eq!(owned.len(), expected_companions);

    assert_eq!(cast_familiar(owner, &mut admitted).await?, refusal);
    assert_eq!(
        owner
            .observe_vitals(actor, session)
            .await
            .ok_or("refused cast vitals")?,
        before
    );
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .owned_companions(actor, session)
            .map_err(debug)?,
        owned,
    );
    assert_eq!(
        h.root
            .read_character_familiar_state(owner.character, character)
            .await?,
        checkpoint
    );
    assert_eq!(
        h.root
            .read_character_build_state(owner.character, character)
            .await?,
        build
    );
    Ok(())
}

fn familiar_command(owner: &ComposedFreshAdmission<'_, '_, '_>) -> TestResult<(u32, Vec<u8>)> {
    use oteryn_protocol_oteryn::actor_spell as wire;

    let spell = owner
        .active_familiar_index("druid")
        .ok_or("active Druid familiar")?;
    let intent = SpellCastIntent {
        spell,
        target: SpellTarget::None,
        aim_at_target: false,
    };
    Ok((
        wire::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
        wire::encode_spell_cast_intent(&intent),
    ))
}

async fn exercise_reconnect(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    use super::autowalk_fixtures::{read, send};
    use crate::foundation::{MessageType, decode_wire_envelope};
    use crate::gameplay_transport::connection::{
        ConnectionEnd, ControlLossResult, IDLE_LIVENESS, serve_admitted,
    };
    use oteryn_protocol_oteryn::actor_spell::decode_spell_cast_result;
    use std::time::Duration;
    use tokio::io::AsyncWriteExt;

    let actor = admitted.runtime_actor.ok_or("original familiar owner")?;
    let session = admitted.game_session_id;
    let character = current_fence(owner, session).await?.character_id;
    let original_id = admitted.continuity.next_command_id;
    let command = familiar_command(owner)?;
    let before_mana = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("before lost reply")?
        .1
        .mana;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS);
    let driving = async {
        loop {
            if decode_wire_envelope(&read(&mut client).await?)
                .map_err(debug)?
                .message_type()
                == MessageType::SnapshotCommit
            {
                break;
            }
        }
        send(&mut client, original_id, command.0, &command.1).await?;
        // Drop the result at the transport boundary. The controller never receives the
        // acknowledgement, even though the server has sent it and can retain the receipt.
        loop {
            if decode_wire_envelope(&read(&mut client).await?)
                .map_err(debug)?
                .message_type()
                == MessageType::CommandResult
            {
                break;
            }
        }
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, driven) = tokio::time::timeout(
        Duration::from_secs(45),
        super::fixture::join_two(serving, driving),
    )
    .await?;
    driven?;
    drop(client);
    let ConnectionEnd::AdmittedThenDisconnected(retired) = end else {
        return Err(format!("expected lost controller: {end:?}").into());
    };
    assert_eq!(retired.continuity.next_command_id, original_id + 1);
    let read_receipts = || {
        sqlx::query_as::<_, (String, Vec<u8>)>(
            "SELECT familiar_occurrence_id::text, command_binding
             FROM game_character_familiar_receipts WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(character.as_bytes().as_slice())
        .fetch_all(&h.pool)
    };
    let original_receipts = read_receipts().await?;
    assert_eq!(original_receipts.len(), 1);
    let original = h
        .root
        .read_character_familiar_state(owner.character, character)
        .await?;
    assert!(
        original
            .state()
            .lifecycle
            .as_ref()
            .is_some_and(|lifecycle| lifecycle.open)
    );
    let mana = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("paid familiar cast")?
        .1
        .mana;
    assert_eq!(before_mana.checked_sub(mana), Some(3_000));
    let original_companions = owner
        .runtime
        .lock()
        .await
        .owned_companions(actor, session)
        .map_err(debug)?;
    assert_eq!(original_companions.len(), 1);

    assert_eq!(
        owner
            .lose_control_for_cause(retired, Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded
    );
    let token = RecoverySource::token(92)?;
    let mut resumed = resume_same_session(
        owner,
        session,
        &token,
        92,
        retired.continuity.selected_capabilities.as_slice(),
    )
    .await?;
    assert_eq!(
        resumed.continuity.connection_generation,
        retired.continuity.connection_generation + 1
    );
    assert_eq!(resumed.runtime_actor, Some(actor));

    let (result, _) = super::parameter_spell_fixtures::exchange_from(
        owner,
        &mut resumed,
        &[command],
        true,
        false,
        original_id,
    )
    .await?;
    let [(status, payload)] = result.as_slice() else {
        return Err(format!("expected replay of original cast: {result:?}").into());
    };
    assert_eq!(*status, CommandStatus::DuplicateReplay);
    assert_eq!(
        decode_spell_cast_result(payload).map_err(debug)?,
        SpellCastDisposition::Cast
    );
    assert_eq!(
        owner.logout_session(retired).await,
        LogoutReply::Result(LogoutResult::Busy)
    );

    let current = h
        .root
        .read_character_familiar_state(owner.character, character)
        .await?;
    assert_eq!(current, original);
    assert_eq!(
        owner
            .observe_vitals(actor, session)
            .await
            .ok_or("resumed familiar owner")?
            .1
            .mana,
        mana
    );
    let owned = owner
        .runtime
        .lock()
        .await
        .owned_companions(actor, session)
        .map_err(debug)?;
    assert_eq!(owned.len(), 1);
    assert_eq!(owned[0].actor, original_companions[0].actor);
    assert_eq!(
        owned[0].state.lifecycle_epoch,
        original.state().lifecycle_epoch
    );
    assert_eq!(read_receipts().await?, original_receipts);
    Ok(())
}
