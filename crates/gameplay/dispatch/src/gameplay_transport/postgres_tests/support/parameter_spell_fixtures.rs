#![allow(clippy::expect_used)]

use super::appearance_change_postgres_fixtures::observer_visibility_tests as observer;
use tokio::io::AsyncWriteExt;

use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_source};

use super::fixture::{Harness, debug, id, join_two, run};

use super::{Dependencies, TestResult, prepare_current_session};

use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};

use crate::durability::character_progression::{
    ExperienceAwardRequest, ExperienceRewardOccurrence,
};

use crate::foundation::{
    ChannelContentPin, CharacterLease, CommandId, CommandRef, GameSessionId, MessageType,
    decode_wire_envelope,
};

use crate::gameplay_transport::capabilities::SelectedCapabilities;

use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
};

use crate::gameplay_transport::{ComposedFreshAdmission, item_fence_of};

use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, actor_spell, chat, decode_command_result,
    encode_client_command,
};

use std::time::Duration;

pub(super) const RUNTIME_STAFF_ACCESS: u8 = 17;
pub(super) const NAMED_SUMMON: u8 = 254;

pub(super) const UNSAVED_PARTY_CASE: u8 = 18;

pub(super) fn scenario(case: u8) -> TestResult {
    scenario_in_world(case, None)
}

pub(super) fn scenario_in_world(case: u8, world_type: Option<i16>) -> TestResult {
    scenario_with_cues(case, world_type, false)
}

pub(super) fn cast_cues_scenario() -> TestResult {
    scenario_with_cues(6, None, true)
}

fn scenario_with_cues(case: u8, world_type: Option<i16>, check_cues: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(128 << 20)
        .spawn(move || {
            run(async move |admin| scenario_inner(admin, case, world_type, check_cues, async |_, _, _| None).await)
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "parameter spell thread panicked")?
        .map_err(Into::into)
}

pub(super) fn find_fiend_client_scenario(
    drive: impl AsyncFnOnce(&Harness, &ComposedFreshAdmission<'_, '_, '_>, AdmittedSession) -> Option<TestResult>
        + Send
        + 'static,
) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        scenario_inner(admin, 111, None, false, drive).await
    })
}

async fn scenario_inner(
    admin: String,
    case: u8,
    world_type: Option<i16>,
    check_cues: bool,
    drive: impl AsyncFnOnce(&Harness, &ComposedFreshAdmission<'_, '_, '_>, AdmittedSession) -> Option<TestResult>,
) -> TestResult {
    use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};

    let _clock = (case == 6).then(|| test_clock::set(Schedule::default(), 0));
    let h = Harness::create_with_admission_seed(
        admin,
        &format!("parameter_spell_{case}"),
        false,
        false,
    )
    .await?;
    eprintln!(
        "PARAM-CAST-WIRE-1 PostgreSQL harness created, case={case}, world_type={world_type:?}"
    );
    let recovery = if matches!(case, 104 | 106) {
        let source = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
        super::house_transfer_fixtures::prepare_owned_session(&h).await?;
        Some(source)
    } else {
        prepare_current_session(&h).await?;
        None
    };
    h.seed_pvp_target().await?;
    let same_floor_fiend_case = matches!(case, 19 | 20);
    let find_fiend_case = (109..=128).contains(&case);
    let cooldown_cast_replay_case = matches!(
        case,
        COOLDOWN_CASE | COOLDOWN_WITHOUT_PRESENTATION_CASE | PROTECTION_ZONE_CASE
    );
    let has_observer = !matches!(case, 1 | 5 | 6 | NAMED_SUMMON)
        && !same_floor_fiend_case
        && !cooldown_cast_replay_case;
    if has_observer {
        observer::admit(&h).await?;
    }
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = if matches!(case, 4..=6) {
        super::item_spell_augments_fixtures::activate(world, case == 6)?
    } else {
        production_generation_with_source(
            world,
            "content-1",
            Some(include_bytes!(
                "../../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
            )),
        )
        .map_err(debug)?
    };
    let active = controller.active().ok_or("active")?;
    let native = active.native_gameplay().ok_or("native")?;
    let room = pin.qualified_room().clone();
    let cp = ChannelContentPin::from_activation(
        world,
        1,
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        if cooldown_cast_replay_case {
            (12, 14, -7) // Walkable, ground-only protection-zone tile in the pinned Thalom map.
        } else {
            (2, 11, -7)
        },
    );
    let mut deps = Dependencies::with_content_and_capacity(
        cp,
        room.clone(),
        native.spell_book().clone(),
        if matches!(case, 5 | 6 | NAMED_SUMMON) || find_fiend_case || same_floor_fiend_case {
            4
        } else {
            2
        },
    )?;
    deps.combat_room = Some(room);
    let mut owner = deps.owner(&h, &authority);
    owner.active_generation = Some(active);
    if let Some(recovery) = &recovery {
        owner.evidence = &recovery.evidence;
    }
    let mut admitted = deps.admitted;
    let actor = deps.actor;
    let session = admitted.game_session_id;
    owner.admit_progression_session(&mut admitted).await;
    let progression = owner.progression_binding(session).ok_or("progression")?;
    let level = if case == NAMED_SUMMON {
        35
    } else if find_fiend_case || same_floor_fiend_case {
        25
    } else {
        20
    };
    let experience = progression
        .policy
        .thresholds
        .iter()
        .find(|threshold| threshold.level == level)
        .ok_or("caster level threshold")?
        .minimum_experience;
    let formula = native.training_formula().ok_or("training")?;
    let vocation = if case == PROTECTION_ZONE_CASE {
        "sorcerer"
    } else {
        "druid"
    };
    let build = convert_vocation(formula, &DurableBuildState::default(), vocation).map_err(debug)?;
    let cast_vocation = crate::spell::Vocation::from_key(vocation).ok_or("caster vocation")?;
    h.root
        .commit_character_build(
            &authority,
            &h.node,
            current_fence(&owner, session).await?,
            BuildChangeRequest {
                occurrence: BuildOccurrence::from_bytes(id(90)).map_err(debug)?,
                cause: BuildCause::VocationChoice,
                before: DurableBuildState::default(),
                after: build.clone(),
                pruned_stance: None,
            },
            formula,
        )
        .await
        .map_err(debug)?;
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
                reward_revision: progression.reward_revision.clone(),
                policy: progression.policy.clone(),
            },
        )
        .await
        .map_err(debug)?;
    let mut augment_target = None;
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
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
        if case == NAMED_SUMMON {
            runtime
                .install_companion_policies(native.policies().clone())
                .map_err(debug)?;
        }
        if matches!(case, 5 | 6) {
            // This equipment-projection case remains nonlethal, so actual HP
            // delta equals the admitted damage. Separate owner regressions
            // require uncapped overkill Leech.
            let p = runtime
                .read_actor_position(actor)
                .map_err(debug)?
                .position();
            let position = crate::foundation::MovementLocalPosition {
                x: p.x + 1,
                y: p.y,
                floor: p.floor,
            };
            runtime
                .install_companion_policies(native.policies().clone())
                .map_err(debug)?;
            let health = runtime
                .companion_policy("oteryn:creature.demon")
                .map_err(debug)?
                .maximum_health;
            runtime
                .realize_activation_spawns(vec![(
                    vec![(position.x, position.y, position.floor)],
                    60_000,
                    5_000,
                    "oteryn:creature.demon".into(),
                    u64::try_from(health)?,
                )])
                .map_err(debug)?;
            let target = runtime
                .visible_entities()
                .creatures
                .first()
                .ok_or("nonlethal leech target")?
                .actor;
            augment_target = Some((target, position));
        }
        if find_fiend_case {
            find_fiend::spawn(&mut runtime, native, actor, case)?;
        }
        let mut states = owner.states.spell_states.lock().await;
        assert!(
            states
                .initialize(
                    &runtime,
                    actor,
                    session,
                    crate::spell::cast::CharacterCastFacts {
                        vocation: cast_vocation,
                        level,
                        max_mana: if case == NAMED_SUMMON {
                            500
                        } else {
                            crate::gameplay_transport::actor_spell::tests::FACTS.max_mana
                        },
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
            .ok_or("caster")?
            .enable_owned_training(&build, formula)
            .map_err(debug)?;
    }
    let target_session = GameSessionId::decode(&id(110)).map_err(debug)?;
    let target_actor = if has_observer {
        Some(observer::initialize(&deps, &owner).await?)
    } else {
        None
    };
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1),(encode($2,'hex')::uuid,1)").bind(id(41).as_slice()).bind(id(101).as_slice()).execute(&h.pool).await?;
    if matches!(case, 4..=6) {
        let mut tx = h.pool.begin().await?;
        // Fixture custody only; tested equipment reads use the production fences.
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,'definition-r1',1,1,encode($1,'hex')::uuid)")
            .bind(id(112).as_slice()).bind(id(42).as_slice()).bind(if case == 6 { "oteryn:item.tibia.i6529" } else { "oteryn:item.tibia.i2854" }).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_character_equipment_slots(character_id,world_id,slot,item_instance_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$4,encode($3,'hex')::uuid,encode($3,'hex')::uuid)")
            .bind(id(41).as_slice()).bind(id(42).as_slice()).bind(id(112).as_slice()).bind(if case == 6 { 4_i16 } else { 3 }).execute(&mut *tx).await?;
        tx.commit().await?;
        let mut states = owner.states.spell_states.lock().await;
        crate::gameplay_transport::actor_spell::tests::wound(&mut states, actor, session, 1);
    }
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;
    for current_session in [
        Some(session),
        has_observer.then_some(target_session),
    ]
    .into_iter()
    .flatten()
    {
        h.root
            .initialize_familiar_group(
                &authority,
                &h.node,
                current_fence(&owner, current_session).await?,
            )
            .await
            .map_err(debug)?;
    }
    if matches!(case, 0 | 3 | RUNTIME_STAFF_ACCESS | 255) {
        allow_location(&owner, target_session, native.source_digest(), case != 3).await?;
    }
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(session)
            .await?
            .0;
    admitted.item_fence = item_fence_of(current);
    if case == 6 {
        // The fixture seeds custody after admission; install its derived abilities through
        // the same fenced reader and installer as a real equipment-bearing admission.
        let _permit = owner.optional_spell_lane_permit().await.ok_or("spell lane")?;
        let effects = owner
            .read_admission_effects(session)
            .await
            .map_err(|_| "equipment effects")?;
        let runtime = deps.runtime.lock().await;
        owner
            .install_admission_suppressions(&runtime, actor, session, effects)
            .await
            .ok_or("install equipment effects")?;
    }
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[6, 7])
            .ok_or("chat capabilities")?;
    if case == RUNTIME_STAFF_ACCESS {
        let result = verify_runtime_staff_access(
            &h,
            &owner,
            session,
            target_session,
            native.source_digest(),
        )
        .await;
        drop(owner);
        drop(authority);
        drop(seal);
        return result.and(h.cleanup().await);
    }
    if let Some(result) = drive(&h, &owner, admitted).await {
        drop(owner);
        drop(authority);
        drop(seal);
        return result.and(h.cleanup().await);
    }
    if find_fiend_case {
        find_fiend::exercise(&h, &owner, admitted, target_actor.ok_or("observer")?, case).await?;
        drop(owner);
        drop(authority);
        drop(seal);
        return h.cleanup().await;
    }
    if case == NAMED_SUMMON {
        let expected_key = "oteryn:creature.rat";
        let cost = {
            let runtime = deps.runtime.lock().await;
            assert!(
                runtime
                    .owned_companions(actor, session)
                    .map_err(debug)?
                    .is_empty()
            );
            let canonical = runtime.companion_policy(expected_key).map_err(debug)?;
            let alias = runtime
                .companion_policy("canary:creature/rat")
                .map_err(debug)?;
            assert_eq!(canonical.display_name, alias.display_name);
            assert!(
                runtime.companion_policy("rat").is_err(),
                "unqualified lookup must remain ambiguous"
            );
            canonical.mana_cost.ok_or("Rat mana cost")?
        };
        let before = owner
            .observe_vitals(actor, session)
            .await
            .ok_or("before vitals")?
            .1
            .mana;
        assert!(before >= cost, "summon fixture must afford the Rat");
        let command = chat::encode_chat_intent(&chat::ChatIntent::Say {
            mode: chat::ChatSpeechMode::Say,
            text: "utevo res \"rat\"".into(),
        })
        .map_err(debug)?;
        let (results, _) = exchange(
            &owner,
            &mut admitted,
            &[(chat::COMMAND_TYPE_CHAT_INTENT, command)],
            false,
            false,
        )
        .await?;
        let [(status, payload)] = results.as_slice() else {
            return Err("expected one summon result".into());
        };
        let result = chat::decode_chat_intent_result(payload).map_err(debug)?;
        assert_eq!(
            (*status, result.disposition),
            (CommandStatus::Accepted, chat::ChatDisposition::Ok)
        );
        let owned = deps
            .runtime
            .lock()
            .await
            .owned_companions(actor, session)
            .map_err(debug)?;
        let [summon] = owned.as_slice() else {
            return Err("expected one owned summon".into());
        };
        assert_eq!(summon.state.policy.definition_key, expected_key);
        assert_eq!(
            owner
                .observe_vitals(actor, session)
                .await
                .ok_or("after vitals")?
                .1
                .mana,
            before - cost
        );
        println!(
            "POSTGRES_CASE_COMPLETED named_summon_uses_canonical_rat_when_donor_alias_is_also_admitted"
        );
        drop(owner);
        drop(authority);
        drop(seal);
        return h.cleanup().await;
    }
    if case == 255 {
        use oteryn_protocol_oteryn::actor_spell_v2 as wire;
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 608])
                .ok_or("parameter cast capability")?;
        assert!(admitted.continuity.selected_capabilities.contains(608));
        let spell = (1..=deps.spells.source_len())
            .filter_map(|i| u32::try_from(i).ok().and_then(std::num::NonZeroU32::new))
            .find(|i| {
                deps.spells
                    .indexed(*i)
                    .is_some_and(|s| s.name == "Find Person")
            })
            .ok_or("find person index")?;
        let payload = wire::encode_parameter_spell_cast_intent(&wire::ParameterSpellCastIntent {
            intent: actor_spell::SpellCastIntent {
                spell,
                target: actor_spell::SpellTarget::None,
                aim_at_target: false,
            },
            parameter: Some("Fixture Watcher".into()),
        })
        .map_err(debug)?;
        let before = owner
            .observe_vitals(actor, session)
            .await
            .ok_or("before vitals")?
            .1
            .mana;
        let requests = [(6380, payload.clone()), (6380, payload)];
        let (results, unsolicited) =
            exchange(&owner, &mut admitted, &requests, true, false).await?;
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].1, results[1].1);
        assert_eq!(results[0].0, CommandStatus::Accepted);
        assert_eq!(results[1].0, CommandStatus::DuplicateReplay);
        let result = wire::decode_parameter_spell_cast_result(&results[0].1).map_err(debug)?;
        assert_eq!(result.disposition, actor_spell::SpellCastDisposition::Cast);
        assert_eq!(
            result.feedback.ok_or("private feedback")?.text,
            "Fixture Watcher is standing next to you."
        );
        assert!(unsolicited.is_empty());
        assert_eq!(
            owner
                .observe_vitals(actor, session)
                .await
                .ok_or("after vitals")?
                .1
                .mana,
            before - 20
        );
        drop(owner);
        drop(authority);
        drop(seal);
        return h.cleanup().await;
    }
    if cooldown_cast_replay_case {
        let result = if case == PROTECTION_ZONE_CASE {
            cooldown_cast_replay::check_protection_zone(&owner, admitted, native.spell_book()).await
        } else {
            cooldown_cast_replay::check(&owner, admitted, native.spell_book(), case == COOLDOWN_CASE)
                .await
        };
        drop(owner);
        drop(authority);
        drop(seal);
        return result.and(h.cleanup().await);
    }
    if matches!(case, 101..=108 | LATE_COOLDOWN_PUBLICATION_CASE) {
        let result = cooldowns::exercise(&owner, admitted, native.spell_book(), case).await;
        drop(owner);
        drop(authority);
        drop(seal);
        return result.and(h.cleanup().await);
    }
    if case == UNSAVED_PARTY_CASE {
        let result = exiva_settings::unsaved_party(&h, &owner, admitted).await;
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        return result;
    }
    if same_floor_fiend_case {
        let result = find_fiend(&owner, &mut admitted, native, case == 19).await;
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        return result;
    }
    if case >= 7 {
        return exiva_settings::exercise(
            &h,
            &owner,
            admitted,
            target_actor.ok_or("target actor")?,
            case,
            world_type,
        )
        .await;
    }
    let before = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("before vitals")?
        .1
        .mana;
    let words = if matches!(case, 5 | 6) {
        "exori vis"
    } else if matches!(case, 2 | 4) {
        "exura"
    } else {
        "  EXIVA prefix\"Fixture Watcher\"  "
    };
    let payload = chat::encode_chat_intent(&chat::ChatIntent::Say {
        mode: chat::ChatSpeechMode::Say,
        text: words.into(),
    })
    .map_err(debug)?;
    let mut commands = vec![
        (chat::COMMAND_TYPE_CHAT_INTENT, payload.clone()),
        (chat::COMMAND_TYPE_CHAT_INTENT, payload),
    ];
    if let Some((_, position)) = augment_target {
        assert_eq!(
            owner.states.attack.lock().await.in_fight_until(actor, session, owner.owner_now()),
            None
        );
        let index = (1..=deps.spells.source_len())
            .filter_map(|i| u32::try_from(i).ok().and_then(std::num::NonZeroU32::new))
            .find(|i| {
                deps.spells
                    .indexed(*i)
                    .is_some_and(|s| s.name == "Energy Strike")
            })
            .ok_or("energy strike")?;
        let payload = actor_spell::encode_spell_cast_intent(&actor_spell::SpellCastIntent {
            spell: index,
            target: actor_spell::SpellTarget::Position(actor_spell::SpellTargetPosition {
                x: position.x,
                y: position.y,
                floor: position.floor.abs(),
            }),
            aim_at_target: false,
        });
        commands = vec![
            (
                actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
                payload.clone(),
            ),
            (
                actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
                payload,
            ),
        ];
    }
    let cue_baseline = if check_cues {
        Some(owner.observe_sounds(actor, session, u64::MAX).await.ok_or("presentation cursor")?.0)
    } else {
        None
    };
    let (results, feedback) = exchange(
        &owner,
        &mut admitted,
        &commands,
        true,
        !matches!(case, 2 | 4 | 5 | 6),
    )
    .await?;
    assert_eq!(results[1].0, CommandStatus::DuplicateReplay);
    if let Some((target, _)) = augment_target {
        assert_eq!(
            actor_spell::decode_spell_cast_result(&results[0].1).map_err(debug)?,
            actor_spell::SpellCastDisposition::Cast
        );
        let (_, vitals) = owner
            .observe_vitals(actor, session)
            .await
            .ok_or("leech vitals")?;
        let runtime = deps.runtime.lock().await;
        let hp = runtime
            .creature_combat_facts(target, owner.owner_now().get() / 1000)
            .map_err(debug)?;
        assert!(
            hp.health > 0,
            "equipment projection fixture must be nonlethal"
        );
        let real = hp.maximum_health - hp.health;
        assert!(real > 0);
        assert_eq!(
            i64::from(vitals.health),
            (1 + real).min(i64::from(vitals.max_health))
        );
        assert_eq!(
            i64::from(vitals.mana),
            (i64::from(before) - 20 + real).min(i64::from(vitals.max_mana))
        );
        drop(runtime);
        assert!(
            owner.states.attack.lock().await
                .in_fight_until(actor, session, owner.owner_now()).is_some(),
            "the committed aggressive spell must start the fight window without a melee hit"
        );
        if let Some(after) = cue_baseline {
            let (cursor, events) = owner.observe_sounds(actor, session, after).await.ok_or("cast cues")?;
            use oteryn_protocol_oteryn::presentation::{PresentationEventKind as Kind, PresentationValueKind};
            let (decision, spell) = events.iter().find_map(|event| match event.kind {
                Kind::SpellWords { caster, spell, .. }
                    if caster.identity == actor.placement_identity()
                        && caster.generation == actor.actor_local_generation() =>
                {
                    Some((event.decision_ordinal, spell))
                }
                _ => None,
            }).ok_or_else(|| format!("committed cast did not publish the caster's SpellWords: {events:?}"))?;
            assert!(matches!(
                &deps.spells.indexed(std::num::NonZeroU32::new(spell).ok_or("spell index")?).ok_or("spell definition")?.carrier,
                crate::spell::Carrier::Instant { words, .. } if words == "exori vis"
            ));
            let actual_damage = u64::try_from(real)?;
            assert!(events.iter().any(|event| event.decision_ordinal == decision && matches!(
                event.kind,
                Kind::ValueText { kind: PresentationValueKind::DamageDealt, target: entity, attacker: Some(attacker), primary, .. }
                    if entity.identity == target.placement_identity()
                        && entity.generation == target.actor_local_generation()
                        && attacker.identity == actor.placement_identity()
                        && attacker.generation == actor.actor_local_generation()
                        && primary.value == actual_damage
                        && primary.color == oteryn_protocol_oteryn::presentation::PresentationColor::Purple
            )), "cast did not publish its committed HP loss: {events:?}");
            let refused = actor_spell::encode_spell_cast_intent(&actor_spell::SpellCastIntent {
                spell: std::num::NonZeroU32::new(u32::try_from(deps.spells.source_len())? + 1).ok_or("unknown spell index")?,
                target: actor_spell::SpellTarget::None,
                aim_at_target: false,
            });
            let (results, _) = exchange(
                &owner,
                &mut admitted,
                &[(actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT, refused)],
                false,
                false,
            ).await?;
            assert_ne!(
                actor_spell::decode_spell_cast_result(&results[0].1).map_err(debug)?,
                actor_spell::SpellCastDisposition::Cast
            );
            let (_, events) = owner.observe_sounds(actor, session, cursor).await.ok_or("refused cast cues")?;
            assert!(!events.iter().any(|event| matches!(event.kind, Kind::SpellWords { .. } | Kind::ValueText { .. })));
        }
        use oteryn_protocol_oteryn::presentation::{
            PresentationColor, PresentationEventKind, PresentationValue, PresentationValueKind,
        };
        let (_, events) = owner
            .observe_sounds(actor, session, 0)
            .await
            .ok_or("cast presentation")?;
        let damage: Vec<_> = events
            .iter()
            .filter_map(|event| match event.kind {
                PresentationEventKind::ValueText {
                    kind: PresentationValueKind::DamageDealt,
                    target: victim,
                    attacker: Some(source),
                    primary,
                    ..
                } if victim.identity == target.placement_identity()
                    && victim.generation == target.actor_local_generation()
                    && source.identity == actor.placement_identity()
                    && source.generation == actor.actor_local_generation() =>
                {
                    Some(primary)
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            damage,
            [PresentationValue {
                value: u64::try_from(real)?,
                color: PresentationColor::Purple
            }],
            "Energy Strike publishes the committed damage once in purple through cast dispatch"
        );
        if case == 6 {
            // Mana training checkpoints below its advance threshold; flush through the
            // production save owner, then prove the duplicate did not train twice.
            assert_eq!(
                owner.save_spell_training(actor, session, true).await,
                crate::gameplay_transport::actor_spell::TrainingSave::Saved
            );
            let durable = h
                .root
                .read_character_build_state(
                    &authority,
                    crate::domain::CharacterId::from_bytes(id(41)).map_err(debug)?,
                )
                .await
                .map_err(debug)?;
            assert_eq!(durable.magic(), (0, 20));
        }
        return Ok(());
    }
    let result = chat::decode_chat_intent_result(&results[0].1).map_err(debug)?;
    assert_eq!(
        result.disposition,
        if case == 1 || case == 3 {
            chat::ChatDisposition::Rejected
        } else {
            chat::ChatDisposition::Ok
        },
        "{results:?}"
    );
    let after = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("after vitals")?
        .1
        .mana;
    assert_eq!(before - after, if case == 1 || case == 3 { 0 } else { 20 });
    if !matches!(case, 2 | 4) {
        let expected = if case == 1 {
            "A player with this name is not online."
        } else if case == 3 {
            "The character you are trying to find with Exiva is currently protected from your spell."
        } else {
            "Fixture Watcher is standing next to you."
        };
        assert!(feedback.iter().any(|line| matches!(line, chat::ChatLine::Private { speaker_name, text } if speaker_name == "Game" && text == expected)), "{feedback:?}");
        assert!(owner.states.chat.drain(target_session).is_empty());
    }
    if case == 4 {
        let (_, vitals) = owner.observe_vitals(actor, session).await.ok_or("healed")?;
        assert!(vitals.health >= 100, "augmented healing {vitals:?}");
        let runtime = deps.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let state = states.get(&runtime, actor, session).ok_or("state")?;
        let spell = deps
            .spells
            .spells
            .iter()
            .find(|s| s.name == "Light Healing")
            .ok_or("spell")?;
        let ready = state
            .cooldowns
            .spell_ready_at(&spell.key)
            .ok_or("cooldown")?
            .get();
        assert!(ready <= owner.owner_now().get() + spell.cooldown_micros / 2);
        drop(states);
        drop(runtime);
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM game_character_equipment_slots WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(112).as_slice()).execute(&mut *tx).await?;
        sqlx::query("UPDATE game_character_equipment_state SET revision=revision+1 WHERE character_id=encode($1,'hex')::uuid").bind(id(41).as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;
        let mut states = owner.states.spell_states.lock().await;
        crate::gameplay_transport::actor_spell::tests::wound(&mut states, actor, session, 1);
    }
    // A second input after the source cooldown uses a new command, not another cast path.
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(5))
        .ok_or("clock advance")?;
    if case == 1 {
        commands = vec![(
            chat::COMMAND_TYPE_CHAT_INTENT,
            chat::encode_chat_intent(&chat::ChatIntent::Say {
                mode: chat::ChatSpeechMode::Say,
                text: "exiva Nobody".into(),
            })
            .map_err(debug)?,
        )];
    } else if matches!(case, 2 | 4) {
        let index = (1..=deps.spells.source_len())
            .filter_map(|i| u32::try_from(i).ok().and_then(std::num::NonZeroU32::new))
            .find(|i| {
                deps.spells
                    .indexed(*i)
                    .is_some_and(|s| s.name == "Light Healing")
            })
            .ok_or("exura index")?;
        commands = vec![(
            actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
            actor_spell::encode_spell_cast_intent(&actor_spell::SpellCastIntent {
                spell: index,
                target: actor_spell::SpellTarget::None,
                aim_at_target: false,
            }),
        )];
    } else {
        return Ok(());
    }
    assert_eq!(admitted.continuity.next_command_id, 2);
    let (next, _) = exchange(&owner, &mut admitted, &commands, false, case == 1).await?;
    if case == 1 {
        assert_eq!(
            chat::decode_chat_intent_result(&next[0].1)
                .map_err(debug)?
                .disposition,
            chat::ChatDisposition::Rejected
        );
        assert_eq!(
            owner
                .observe_vitals(actor, session)
                .await
                .ok_or("offline mana")?
                .1
                .mana,
            after
        );
    } else {
        assert_eq!(
            actor_spell::decode_spell_cast_result(&next[0].1).map_err(debug)?,
            actor_spell::SpellCastDisposition::Cast
        );
        assert_eq!(
            after
                - owner
                    .observe_vitals(actor, session)
                    .await
                    .ok_or("ordinary mana")?
                    .1
                    .mana,
            20
        );
    }
    if case == 4 {
        let (_, vitals) = owner
            .observe_vitals(actor, session)
            .await
            .ok_or("unequipped")?;
        assert!(vitals.health < 100, "unequipped healing {vitals:?}");
    }
    Ok(())
}

async fn find_fiend(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    native: &crate::content::native_gameplay::NativeGameplayState,
    spoken: bool,
) -> TestResult {
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 7])
            .ok_or("ordinary cast and chat capabilities")?;
    {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .install_companion_policies(native.policies().clone())
            .map_err(debug)?;
        let position = runtime
            .read_actor_position(admitted.runtime_actor.ok_or("caster")?)
            .map_err(debug)?
            .position();
        let key = "oteryn:creature.rat";
        let health = u64::try_from(runtime.companion_policy(key).map_err(debug)?.maximum_health)?;
        runtime
            .begin_activation_spawn_sources(vec![(
                vec![(
                    (position.x + 1, position.y, position.floor),
                    60_000,
                    key.into(),
                    health,
                    false,
                )],
                5_000,
            )])
            .map_err(debug)?;
        runtime.realize_activation_spawn_window(0).map_err(debug)?;
        // Activation leaves player headroom and schedules the first Forge turn later.
        let now = owner.owner_now().get() + u64::try_from(Duration::from_mins(1).as_micros())?;
        owner.states.test_owner_time.store(
            now + 1,
            std::sync::atomic::Ordering::Relaxed,
        );
        runtime
            .drive_spawn_respawns(now, |_, _| false)
            .map_err(debug)?;
        assert!(runtime.nearest_fiendish(position, now).is_some());
    }
    let command = if spoken {
        (
            chat::COMMAND_TYPE_CHAT_INTENT,
            chat::encode_chat_intent(&chat::ChatIntent::Say {
                mode: chat::ChatSpeechMode::Say,
                text: "exiva moe res".into(),
            })
            .map_err(debug)?,
        )
    } else {
        let spell = (1..=owner.spells.source_len())
            .filter_map(|i| u32::try_from(i).ok().and_then(std::num::NonZeroU32::new))
            .find(|i| {
                owner
                    .spells
                    .indexed(*i)
                    .is_some_and(|s| s.name == "Find Fiend")
            })
            .ok_or("Find Fiend index")?;
        (
            actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
            actor_spell::encode_spell_cast_intent(&actor_spell::SpellCastIntent {
                spell,
                target: actor_spell::SpellTarget::None,
                aim_at_target: false,
            }),
        )
    };
    let (results, feedback) = exchange(owner, admitted, &[command], false, true).await?;
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].0, CommandStatus::Accepted);
    if spoken {
        assert_eq!(
            chat::decode_chat_intent_result(&results[0].1)
                .map_err(debug)?
                .disposition,
            chat::ChatDisposition::Ok
        );
    } else {
        assert_eq!(
            actor_spell::decode_spell_cast_result(&results[0].1).map_err(debug)?,
            actor_spell::SpellCastDisposition::Cast
        );
    }
    let expected = "The monster is standing next to you. Be prepared to find a creature of difficulty level \"Unknown\".";
    assert!(
        feedback.iter().any(|line| matches!(
            line, chat::ChatLine::Private { speaker_name, text }
            if speaker_name == "Game" && text == expected
        )),
        "{feedback:?}"
    );
    eprintln!("POSTGRES_COMPLETED Find Fiend spoken={spoken}");
    Ok(())
}

async fn verify_runtime_staff_access(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: GameSessionId,
    target_session: GameSessionId,
    digest: [u8; 32],
) -> TestResult {
    use crate::durability::fresh_admission::FreshAdmissionStore;
    use crate::durability::spell_item_transaction as items;
    use crate::durability::spell_privacy::{
        ExivaDecision, read_exiva_decision_with_current_groups_in_transaction,
    };

    sqlx::query("INSERT INTO game_character_spell_access(character_id,staff_access,source_policy,source_policy_digest) VALUES(encode($1,'hex')::uuid,false,'fixture',$3),(encode($2,'hex')::uuid,true,'fixture',$3)")
        .bind(id(41).as_slice()).bind(id(101).as_slice()).bind([1_u8; 32].as_slice()).execute(&h.pool).await?;

    let fence = current_fence(owner, session).await?.item_fence();
    let permit = owner
        .optional_spell_lane_permit()
        .await
        .ok_or("spell lane")?;
    let command = CommandRef::new(session, CommandId::new(1).map_err(debug)?);
    let mut context = (owner, permit);
    crate::gameplay_transport::fixture_checkout(owner.root.checkout_semantic_pass())?
        .run_with_context(&mut context, move |holder, deadline, (owner, permit)| {
            Box::pin(async move {
                let mut tx = items::begin_spell_owner_transaction(holder, deadline).await?;
                let authority = items::assert_spell_item_authority_in_transaction(
                    &mut tx, permit, owner.root, owner.character, owner.holder, &fence, command,
                    digest,
                )
                .await
                .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
                sqlx::query("SET LOCAL ROLE oteryn_game_runtime").execute(&mut *tx).await?;
                let admissions = FreshAdmissionStore::from_root(owner.root.clone());
                let result = read_exiva_decision_with_current_groups_in_transaction(
                    &mut tx, &authority, id(101), &admissions, target_session,
                )
                .await;
                assert!(matches!(result, Ok(ExivaDecision::HiddenStaff)), "{result:?}");
                let projection_locked: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM pg_locks WHERE pid=pg_backend_pid() \
                     AND relation='game_character_spell_access'::regclass \
                     AND mode='ShareLock' AND granted)",
                )
                .fetch_one(&mut *tx)
                .await?;
                assert!(projection_locked, "control writes must wait until the cast ends");
                let can_update: bool = sqlx::query_scalar(
                    "SELECT has_column_privilege(current_user,'game_character_spell_access','staff_access','UPDATE')",
                )
                .fetch_one(&mut *tx)
                .await?;
                assert!(!can_update);
                eprintln!("POSTGRES_COMPLETED Exiva runtime staff projection lock");
                tx.rollback().await?;
                Ok(())
            })
        })
        .await?;
    Ok(())
}

async fn allow_location(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: GameSessionId,
    digest: [u8; 32],
    allowed: bool,
) -> TestResult {
    use crate::durability::spell_item_transaction as items;
    let fence = current_fence(owner, session).await?.item_fence();
    let permit = owner.optional_spell_lane_permit().await.ok_or("spell lane")?;
    let command = CommandRef::new(session, CommandId::new(1).map_err(debug)?);
    let mut context = (owner, permit);
    crate::gameplay_transport::fixture_checkout(owner.root.checkout_semantic_pass())?
        .run_with_context(&mut context, move |holder, deadline, (owner, permit)| {
            Box::pin(async move {
                let mut tx = items::begin_spell_owner_transaction(holder, deadline).await?;
                let authority = items::assert_spell_item_authority_in_transaction(
                    &mut tx,
                    permit,
                    owner.root,
                    owner.character,
                    owner.holder,
                    &fence,
                    command,
                    digest,
                )
                .await
                .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
                let mut preferences =
                    crate::durability::spell_privacy::ExivaPreferences::source_initial_preferences(
                    );
                preferences.allow_all = allowed;
                preferences.allow_own_guild = false;
                preferences.allow_own_party = false;
                preferences.allow_vip_list = false;
                crate::durability::spell_privacy::write_exiva_preferences_in_transaction(
                    &mut tx,
                    &authority,
                    None,
                    &preferences,
                )
                .await
                .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
                tx.commit().await?;
                Ok(())
            })
        })
        .await?;
    Ok(())
}

type WireResults = (Vec<(CommandStatus, Vec<u8>)>, Vec<chat::ChatLine>);

pub(super) async fn exchange(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    commands: &[(u32, Vec<u8>)],
    replay: bool,
    feedback_expected: bool,
) -> TestResult<WireResults> {
    exchange_from(
        owner,
        admitted,
        commands,
        replay,
        feedback_expected,
        admitted.continuity.next_command_id,
    )
    .await
}

pub(super) async fn exchange_from(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    commands: &[(u32, Vec<u8>)],
    replay: bool,
    feedback_expected: bool,
    first_command_id: u64,
) -> TestResult<WireResults> {
    let (results, _) = exchange_with_effects(
        owner, admitted, commands, replay, feedback_expected, first_command_id, 0,
    ).await?;
    Ok(results)
}

pub(super) async fn exchange_with_effects(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    commands: &[(u32, Vec<u8>)],
    replay: bool,
    feedback_expected: bool,
    first_command_id: u64,
    effect_count: usize,
) -> TestResult<(WireResults, Vec<(u32, oteryn_protocol_oteryn::world_spatial::ActorPosition)>)> {
    use oteryn_protocol_oteryn::presentation::{
        PresentationEventKind, STATE_DOMAIN_WORLD_PRESENTATION, decode_presentation_batch,
    };
    let session = *admitted;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async move { serve_admitted(&mut server, session, owner, IDLE_LIVENESS).await };
    let driving = async move {
        let mut effects = Vec::new();
        fn append_effects(
            effects: &mut Vec<(u32, oteryn_protocol_oteryn::world_spatial::ActorPosition)>,
            delta: &oteryn_protocol_oteryn::StateDeltaView<'_>,
        ) -> TestResult {
            if delta.domain_id == STATE_DOMAIN_WORLD_PRESENTATION {
                for event in decode_presentation_batch(delta.payload).map_err(debug)? {
                    if let PresentationEventKind::MagicEffect { effect_id, position, .. } = event.kind {
                        effects.push((effect_id, position));
                    }
                }
            }
            Ok(())
        }
        loop {
            let frame = super::item_look_fixtures::read_frame(&mut client).await?;
            if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                == MessageType::SnapshotCommit
            {
                break;
            }
        }
        let mut results = Vec::new();
        let mut feedback = Vec::new();
        for (offset, (kind, payload)) in commands.iter().enumerate() {
            let command_id = first_command_id + if replay { 0 } else { offset as u64 };
            let frame = encode_client_command(
                session.continuity.connection_generation,
                &ClientCommandValue {
                    command_id,
                    command_type: *kind,
                    payload,
                },
            )
            .map_err(debug)?;
            client.write_u32(u32::try_from(frame.len())?).await?;
            client.write_all(&frame).await?;
            loop {
                let frame = super::item_look_fixtures::read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                if envelope.message_type() == MessageType::StateDelta {
                    let delta = oteryn_protocol_oteryn::decode_state_delta(envelope.payload())
                        .map_err(debug)?;
                    if effect_count != 0 {
                        append_effects(&mut effects, &delta)?;
                    }
                    if delta.domain_id == 12 && delta.delta_type == 1 {
                        feedback.push(chat::decode_chat_line(delta.payload).map_err(debug)?);
                    }
                }
                if envelope.message_type() == MessageType::CommandResult {
                    let result = decode_command_result(envelope.payload()).map_err(debug)?;
                    results.push((result.status, result.payload.to_vec()));
                    break;
                }
            }
        }
        while (feedback_expected && feedback.is_empty()) || effects.len() < effect_count {
            let frame = if effects.len() < effect_count {
                tokio::time::timeout(
                    Duration::from_secs(5),
                    super::item_look_fixtures::read_frame(&mut client),
                )
                .await
                .map_err(|_| format!("expected {effect_count} presentation effects, got {effects:?}"))??
            } else {
                super::item_look_fixtures::read_frame(&mut client).await?
            };
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::StateDelta {
                let delta = oteryn_protocol_oteryn::decode_state_delta(envelope.payload())
                    .map_err(debug)?;
                if effect_count != 0 {
                    append_effects(&mut effects, &delta)?;
                }
                if delta.domain_id == 12 && delta.delta_type == 1 {
                    feedback.push(chat::decode_chat_line(delta.payload).map_err(debug)?);
                }
            }
        }
        client.shutdown().await?;
        Ok(((results, feedback), effects))
    };
    let (end, results): (_, TestResult<_>) =
        tokio::time::timeout(Duration::from_secs(45), join_two(serving, driving)).await?;
    let results = results?;
    match end {
        crate::gameplay_transport::connection::ConnectionEnd::AdmittedThenDisconnected(current) => {
            *admitted = current
        }
        other => return Err(format!("parameter serving ended: {other:?}").into()),
    }
    Ok(results)
}

#[path = "parameter_spell/exiva_settings.rs"]
pub(super) mod exiva_settings;

#[path = "parameter_spell/cooldown_cast_replay.rs"]
mod cooldown_cast_replay;

#[path = "parameter_spell/cooldowns.rs"]
mod cooldowns;

#[path = "parameter_spell/find_fiend.rs"]
mod find_fiend;

pub(super) const LATE_COOLDOWN_PUBLICATION_CASE: u8 = 251;
pub(super) const PROTECTION_ZONE_CASE: u8 = 252;
pub(super) const COOLDOWN_WITHOUT_PRESENTATION_CASE: u8 = 253;
pub(super) const COOLDOWN_CASE: u8 = 254;
