use super::cyclopedia_fixtures::support::exchange;
use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_source};
use super::e2e_eqp_wire::publish_loss;
use super::fixture::{Harness, debug, id};
use super::house_transfer_fixtures::{RecoveryIdentifiers, RecoverySource};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::tutorial_vitals_fixture::publish_native_activation;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use crate::durability::character_progression::{
    CharacterProgressionError, ExperienceAwardRequest, ExperienceRewardOccurrence,
};
use crate::foundation::{ChannelContentPin, CharacterLease, MovementLocalPosition, WorldId};
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{FirstEntryOutcome, admit_frame};
use crate::gameplay_transport::kill_reward::DrainOutcome;
use crate::spell::Vocation;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};
use oteryn_protocol_oteryn::actor_spell_catalog::{self, CAPABILITY_ACTOR_SPELL_CATALOG_V1};
use oteryn_protocol_oteryn::recovery::{ClientResumeValue, encode_client_resume};
use oteryn_protocol_oteryn::world_spatial_entities::{
    CAPABILITY_WORLD_SPATIAL_ENTITIES, EntityRef,
};
use oteryn_protocol_oteryn::{CommandStatus, attack, skill_display};
use oteryn_simulation_determinism::ExactI64;
use std::time::Duration;

#[test]
fn native_lethal_hit_trains_fist_crosses_an_xp_threshold_and_refreshes_spell_knowledge()
-> TestResult {
    exercise(
        "native_lethal_hit_trains_fist_crosses_an_xp_threshold_and_refreshes_spell_knowledge",
        false,
    )
}

#[test]
fn reconnect_after_reward_commit_replays_attack_without_a_second_award_and_restores_catalog()
-> TestResult {
    exercise(
        "reconnect_after_reward_commit_replays_attack_without_a_second_award_and_restores_catalog",
        true,
    )
}

fn exercise(name: &'static str, reconnect: bool) -> TestResult {
    run_async(async move |admin| {
        let _clock = test_clock::set(Schedule::parse(r#"{"events":[]}"#).map_err(debug)?, 0);
        let h =
            Harness::create_with_admission_seed(admin, "f_c14_native_reward", false, false).await?;
        let source = RecoverySource::start(&h).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) = production_generation_with_source(
            world,
            "content-1",
            Some(include_bytes!(
                "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
            )),
        )?;
        let active = controller.active().ok_or("active generation")?;
        let native = active.native_gameplay().ok_or("native generation")?;
        let formula = native.training_formula().ok_or("formula")?;
        let room = pin.qualified_room();
        let channel_pin = ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            room.frame_binding().digest(),
            room.map_revision_digest(),
            (2, 11, -7),
        );
        let mut deps = Dependencies::with_content(
            channel_pin.clone(),
            room.clone(),
            native.spell_book().clone(),
        )?;
        deps.combat_room = Some(room.clone());
        publish_native_activation(&h, &pin).await?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
            .bind(id(41).as_slice()).execute(&h.pool).await?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        owner.evidence = &source.evidence;
        let mut admitted = deps.admitted;
        let session = admitted.game_session_id;
        let actor = deps.actor;
        Box::pin(owner.admit_progression_session(&mut admitted)).await;
        let binding = owner.progression_binding(session).ok_or("XP binding")?;

        let seed = DurableBuildState::default();
        let druid = convert_vocation(formula, &seed, "druid").map_err(debug)?;
        let mut skills = druid.skills();
        skills[0] = (10, 49);
        let trained = DurableBuildState::new("druid", druid.magic(), skills).map_err(debug)?;
        for (tag, cause, before, after) in [
            (90, BuildCause::VocationChoice, seed, druid.clone()),
            (91, BuildCause::Training, druid, trained.clone()),
        ] {
            h.root
                .commit_character_build(
                    &authority,
                    &h.node,
                    current_fence(&owner, session).await?,
                    BuildChangeRequest {
                        occurrence: BuildOccurrence::from_bytes(id(tag)).map_err(debug)?,
                        cause,
                        before,
                        after,
                        pruned_stance: None,
                    },
                    formula,
                )
                .await
                .map_err(debug)?;
        }
        let award = ExperienceAwardRequest {
            occurrence: ExperienceRewardOccurrence::from_bytes(id(92)).map_err(debug)?,
            amount: ExactI64::new(4199),
            context: binding.context.clone(),
            policy_revision: binding.policy_revision.clone(),
            reward_revision: binding.reward_revision.clone(),
            policy: binding.policy.clone(),
        };
        h.root
            .commit_character_experience(
                &authority,
                &h.node,
                current_fence(&owner, session).await?,
                award.clone(),
            )
            .await
            .map_err(debug)?;
        let fence = current_fence(&owner, session).await?;
        let target = {
            let mut runtime = owner.runtime.lock().await;
            runtime
                .initialize_first_entry_position(actor)
                .map_err(debug)?;
            runtime
                .bind_attacker_lease(
                    actor,
                    session,
                    CharacterLease::new(
                        crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                        fence.character_lease_generation,
                    )
                    .map_err(debug)?,
                )
                .map_err(debug)?;
            native
                .install_companion_policies(&mut runtime)
                .map_err(debug)?;
            runtime
                .realize_native_qualification_spawn(
                    channel_pin,
                    "oteryn:creature.rat",
                    MovementLocalPosition {
                        x: 1,
                        y: 11,
                        floor: -7,
                    },
                )
                .map_err(debug)?;
            let rat = runtime
                .visible_entities()
                .creatures
                .first()
                .copied()
                .ok_or("rat")?;
            runtime
                .set_test_creature_health(rat.actor, 1)
                .map_err(debug)?;
            let mut states = owner.states.spell_states.lock().await;
            states
                .initialize(
                    &runtime,
                    actor,
                    session,
                    crate::spell::cast::CharacterCastFacts {
                        level: 7,
                        vocation: Vocation::Druid,
                        ..crate::gameplay_transport::actor_spell::tests::FACTS
                    },
                    (0, 0),
                    owner.owner_now(),
                )
                .ok_or("spell state")?;
            assert!(states.load_owned_build(&runtime, actor, session, &trained));
            states
                .get_mut(&runtime, actor, session)
                .ok_or("live player")?
                .enable_owned_training(&trained, formula)
                .map_err(debug)?;
            EntityRef {
                identity: rat.actor.placement_identity(),
                generation: rat.generation,
            }
        };
        admitted.item_fence = Some(fence.item_fence());
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let caps = [
            CAPABILITY_WORLD_SPATIAL_ENTITIES,
            attack::CAPABILITY_ATTACK_V1,
            CAPABILITY_ACTOR_SPELL_CATALOG_V1,
            skill_display::CAPABILITY_SKILL_DISPLAY_V1,
        ];
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &caps)
                .ok_or("attack and skills negotiation")?;
        owner.states.command_ingress.admit(session);
        let initial = owner
            .actor_spell_catalog(actor, session)
            .await
            .ok_or("initial catalog")?;
        let light = initial
            .iter()
            .find(|entry| entry.words == "exura")
            .ok_or("Light Healing")?;
        assert!(!light.learned && !light.available);

        let (status, before_skills) = exchange(
            &owner,
            &mut admitted,
            1,
            skill_display::COMMAND_TYPE_SKILL_DISPLAY_QUERY,
            &[],
        )
        .await?;
        assert_eq!(status, CommandStatus::Accepted);
        let before = skill_display::SkillDisplay::decode(&before_skills).ok_or("initial skills")?;
        assert_eq!((before.level, before.experience), (7, 4199));
        assert_eq!(
            (
                before.trained.skills[1].level,
                before.trained.skills[1].progress
            ),
            (10, 49)
        );

        let attack = attack::encode_attack_target_intent(Some(&target)).map_err(debug)?;
        let before_attack_sequence = admitted.continuity.server_sequence;
        let reply = exchange(
            &owner,
            &mut admitted,
            2,
            attack::COMMAND_TYPE_ATTACK_TARGET_INTENT,
            &attack,
        )
        .await?;
        assert_eq!(reply.0, CommandStatus::Accepted);
        assert_eq!(
            attack::decode_attack_intent_result(&reply.1).map_err(debug)?,
            attack::AttackIntentDisposition::Ok
        );
        for _ in 0..64 {
            // The swing and its training checkpoint must read the same owner clock.
            owner.clock_origin = owner
                .clock_origin
                .checked_sub(Duration::from_secs(3))
                .ok_or("attack owner clock")?;
            owner.refresh_attack_weapon(actor, session).await;
            owner.drain_auto_attacks().await;
            if owner
                .states
                .attack
                .lock()
                .await
                .kills()
                .has_session(session)
            {
                break;
            }
        }
        assert!(
            owner
                .states
                .attack
                .lock()
                .await
                .kills()
                .has_session(session),
            "native swing killed the rat"
        );
        let mut drained = false;
        for _ in 0..8 {
            if owner.drain_kill_rewards(session).await == DrainOutcome::Drained {
                drained = true;
                break;
            }
            h.root.maintain_ready_once().await.map_err(debug)?;
        }
        assert!(drained);
        let earned = h
            .root
            .read_character_progression(&authority, fence.character_id)
            .await
            .map_err(debug)?
            .ok_or("earned XP")?;
        // TibiaWiki Experience Point, rev 1161628. The five base XP at normal
        // stamina gain 89 7/12 percent at level 7, for nine total.
        assert_eq!((earned.level, earned.total_experience.get()), (8, 4208));
        assert_eq!(
            h.root
                .read_character_build_state(&authority, fence.character_id)
                .await
                .map_err(debug)?
                .skills()[0],
            (11, 0)
        );
        let key = &deps
            .spells
            .spoken("exura")
            .ok_or("Light Healing definition")?
            .spell
            .key;
        assert!(
            !h.root
                .read_character_known_spells(&authority, fence.character_id)
                .await
                .map_err(debug)?
                .contains(key)
        );

        if reconnect {
            let lost = admitted;
            assert!(lost.continuity.server_sequence > before_attack_sequence);
            publish_loss(&owner, lost).await?;
            let token = RecoverySource::token(93)?;
            let request = encode_client_resume(&ClientResumeValue {
                game_session_id: session,
                reconnect_material: token.as_bytes(),
                last_applied_server_sequence: before_attack_sequence,
                schema_revision: 1,
                client_build_id: "c14-reconnect",
                supported_capabilities: &caps,
            })
            .map_err(debug)?;
            let (mut stream, _peer) = tokio::io::duplex(1 << 20);
            admitted = admit_frame(&mut stream, &request, &owner, &RecoveryIdentifiers(93))
                .await
                .map_err(debug)?;
            assert_eq!(
                admitted.continuity.connection_generation,
                lost.continuity.connection_generation + 1
            );
            assert_eq!(admitted.runtime_actor, Some(actor));
            let mut stale = current_fence(&owner, session).await?;
            stale.connection_generation = fence.connection_generation;
            let stale_award = ExperienceAwardRequest {
                occurrence: ExperienceRewardOccurrence::from_bytes(id(93)).map_err(debug)?,
                amount: ExactI64::new(1),
                ..award
            };
            let denied = h
                .root
                .commit_character_experience(&authority, &h.node, stale, stale_award)
                .await;
            assert!(
                matches!(denied, Err(CharacterProgressionError::AuthorityRejected)),
                "{denied:?}"
            );
            assert_eq!(
                exchange(
                    &owner,
                    &mut admitted,
                    2,
                    attack::COMMAND_TYPE_ATTACK_TARGET_INTENT,
                    &attack
                )
                .await?,
                (CommandStatus::DuplicateReplay, reply.1),
            );
        }

        Box::pin(owner.refresh_level_up_vitals(actor, session)).await;
        assert!(
            h.root
                .read_character_known_spells(&authority, fence.character_id)
                .await
                .map_err(debug)?
                .contains(key)
        );
        let payload = crate::gameplay_transport::spell_catalog::observe(&owner, actor, &admitted)
            .await
            .ok_or("refreshed catalogue payload")?;
        let catalog = actor_spell_catalog::decode_catalog_for_session(&payload, false, false)
            .map_err(debug)?;
        let mut matching = catalog
            .iter()
            .filter(|entry| entry.cast_index == light.cast_index);
        let learned = matching.next().ok_or("learned Light Healing")?;
        assert!(matching.next().is_none());
        assert!(learned.learned && learned.available);
        let (status, skills) = exchange(
            &owner,
            &mut admitted,
            3,
            skill_display::COMMAND_TYPE_SKILL_DISPLAY_QUERY,
            &[],
        )
        .await?;
        assert_eq!(status, CommandStatus::Accepted);
        let after = skill_display::SkillDisplay::decode(&skills).ok_or("refreshed skills")?;
        let fist = after.trained.skills[1];
        assert_eq!((after.level, after.experience), (8, 4208));
        assert_eq!((fist.level, fist.progress), (11, 0));
        if !reconnect {
            let before_spell =
                actor_spell_catalog::encode_catalog(std::slice::from_ref(light)).map_err(debug)?;
            let after_spell = actor_spell_catalog::encode_catalog(std::slice::from_ref(learned))
                .map_err(debug)?;
            // Emit the exact skills replies and scoped Light Healing catalog payloads
            // so the client replay's byte fixtures can be recaptured from this case.
            for (part, bytes) in [
                ("skills_before", before_skills),
                ("skills_after", skills),
                ("catalog_before", before_spell),
                ("catalog_after", after_spell),
            ] {
                eprint!("C14_WIRE_CAPTURE {part} ");
                for byte in bytes {
                    eprint!("{byte:02x}");
                }
                eprintln!();
            }
        }
        let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_xp_receipts")
            .fetch_one(&h.pool)
            .await?;
        assert_eq!(receipts, 2, "one seed and one native reward");
        let training: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_character_build_receipts WHERE cause='training'",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(training, 2, "one seed and one native hit checkpoint");
        assert_eq!(
            h.root
                .read_character_progression(&authority, fence.character_id)
                .await
                .map_err(debug)?,
            Some(earned)
        );
        let grants: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_character_known_spells WHERE spell_key=$1",
        )
        .bind(key)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(grants, 1);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        eprintln!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}
