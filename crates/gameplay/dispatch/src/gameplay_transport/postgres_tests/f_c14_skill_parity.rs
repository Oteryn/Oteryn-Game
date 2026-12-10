use super::cyclopedia_fixtures::support::exchange;
use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_pin};
use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::tutorial_vitals_fixture::publish_native_activation;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use crate::foundation::{ChannelContentPin, CharacterLease};
use crate::gameplay_transport::actor_spell::TrainingSave;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use oteryn_gameplay_progression::hit_training::SkillFamily;
use oteryn_protocol_oteryn::{CommandStatus, skill_display as wire};

#[test]
fn saved_fist_tries_carry_across_thresholds_before_loyalty_and_current_bonuses() -> TestResult {
    run_async(async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "f_c14_skill_parity", false, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) = production_generation_with_pin(world, "content-1")?;
        let active = controller.active().ok_or("active generation")?;
        let native = active.native_gameplay().ok_or("native generation")?;
        let formula = native.training_formula().ok_or("training formula")?;
        let room = pin.qualified_room();
        let channel_pin = ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            room.frame_binding().digest(),
            room.map_revision_digest(),
            (2, 0, 7),
        );
        let deps =
            Dependencies::with_content(channel_pin, room.clone(), native.spell_book().clone())?;
        publish_native_activation(&h, &pin).await?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
            .bind(id(41).as_slice()).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_account_loyalty_projections(account_id,loyalty_points,platform_revision)
                    SELECT account_id,3600,1 FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
            .bind(id(41).as_slice()).execute(&h.pool).await?;

        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        let mut admitted = deps.admitted;
        let session = admitted.game_session_id;
        let actor = deps.actor;
        Box::pin(owner.admit_progression_session(&mut admitted)).await;
        let seed = DurableBuildState::default();
        let druid = convert_vocation(formula, &seed, "druid").map_err(debug)?;
        h.root
            .commit_character_build(
                &authority,
                &h.node,
                current_fence(&owner, session).await?,
                BuildChangeRequest {
                    occurrence: BuildOccurrence::from_bytes(id(90)).map_err(debug)?,
                    cause: BuildCause::VocationChoice,
                    before: seed,
                    after: druid.clone(),
                    pruned_stance: None,
                },
                formula,
            )
            .await
            .map_err(debug)?;
        let fence = current_fence(&owner, session).await?;
        {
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
            let mut states = owner.states.spell_states.lock().await;
            states
                .initialize(
                    &runtime,
                    actor,
                    session,
                    crate::spell::cast::CharacterCastFacts {
                        level: 1,
                        vocation: crate::spell::Vocation::Druid,
                        ..crate::gameplay_transport::actor_spell::tests::FACTS
                    },
                    (0, 0),
                    owner.owner_now(),
                )
                .ok_or("spell state")?;
            assert!(states.load_owned_build(&runtime, actor, session, &druid));
            let player = states
                .get_mut(&runtime, actor, session)
                .ok_or("live player")?;
            player
                .enable_owned_training(&druid, formula)
                .map_err(debug)?;
            player.install_equipped_imbuement_bonuses([2, 0, 0, 0, 0, 0, 0, 0], 0);
        }
        admitted.item_fence = Some(fence.item_fence());
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &[wire::CAPABILITY_SKILL_DISPLAY_V1],
        )
        .ok_or("skill display negotiation")?;

        // Crystal 201189f8 src/creatures/players/vocations/vocation.cpp:347,376
        // and data/XML/vocations.xml give Druid fist requirements of 50, 75 and
        // 112 at target levels 11, 12 and 13. TibiaWiki Loyalty System applies
        // 50% to cumulative points at 3600 loyalty points, so 84 gives 126
        // and crosses the second threshold before the trained skill does.
        for (command, gain, level, carry, required, loyalty) in [
            (1, 49, 10, 49, 50, 11),
            (2, 1, 11, 0, 75, 11),
            (3, 34, 11, 34, 75, 12),
            (4, 40, 11, 74, 75, 12),
            (5, 5, 12, 4, 112, 12),
        ] {
            let result = {
                let runtime = owner.runtime.lock().await;
                let mut states = owner.states.spell_states.lock().await;
                states
                    .get_mut(&runtime, actor, session)
                    .ok_or("live player")?
                    .train_skill(SkillFamily::Fist, owner.owner_now().get(), formula, |_| {
                        gain
                    })
                    .map_err(debug)?
            };
            assert_eq!(result.tries, gain);
            assert_eq!(result.checkpoint_due, matches!(command, 2 | 5));
            assert_eq!(
                owner.save_spell_training(actor, session, true).await,
                TrainingSave::Saved
            );
            let build = h
                .root
                .read_character_build_state(&authority, fence.character_id)
                .await
                .map_err(debug)?;
            assert_eq!(build.skills()[0], (level, carry));
            let (status, bytes) = exchange(
                &owner,
                &mut admitted,
                command,
                wire::COMMAND_TYPE_SKILL_DISPLAY_QUERY,
                &[],
            )
            .await?;
            assert_eq!(status, CommandStatus::Accepted);
            let snapshot = wire::SkillDisplay::decode(&bytes).ok_or("complete skills")?;
            let fist = snapshot.trained.skills[1];
            assert_eq!(
                (fist.level, fist.progress, fist.required),
                (level, carry, required)
            );
            assert_eq!(snapshot.loyalty_bonus_percent, 50);
            assert_eq!(snapshot.loyalty_levels[1], loyalty);
            assert_eq!(
                snapshot.current_levels.ok_or("current skills")?[1],
                u32::from(loyalty) + 2
            );
        }
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED saved_fist_tries_carry_across_thresholds_before_loyalty_and_current_bonuses"
        );
        Ok(())
    })
}
