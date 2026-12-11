//! Automatic spells through the live level refresh, with durable replay and stale fences.
use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_pin};
use super::fixture::{Harness, debug, fence, id, run};
use super::tutorial_vitals_fixture::{admit, publish_native_activation};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use crate::durability::character_progression::{
    CharacterProgressionError, ExperienceAwardRequest, ExperienceRewardOccurrence,
};
use crate::gameplay_transport::AdmissionRetryBudget;
use crate::gameplay_transport::spell_character_facts::{CastFactsLoad, load_character_cast_facts};
use crate::spell::Vocation;
use oteryn_simulation_determinism::ExactI64;

#[path = "client_e2e/c14.rs"]
mod c14;

#[test]
fn automatic_spell_known_spell_level_up_replay_and_fence_postgres() -> TestResult {
    scenario(false)
}

fn scenario(client: bool) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("automatic-spell", move || {
        run(async move |admin| {
            let h = Harness::create_with_admission_seed(admin, "automatic_spell", false, false).await?;
            let request = prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
            let world = fence(1)?.runtime_scope.world_id();
            let (controller, pin) = production_generation_with_pin(world, "content-1")?;
            let active = controller.active().ok_or("active generation")?;
            let native = active.native_gameplay().ok_or("native gameplay")?;
            let deps = if client {
                publish_native_activation(&h, &pin).await?;
                let room = pin.qualified_room().clone();
                let mut deps = Dependencies::with_content(
                    pin.into_channel_pin(), room.clone(), native.spell_book().clone(),
                )?;
                deps.combat_room = Some(room);
                deps
            } else {
                Dependencies::new()?
            };
            let session = deps.admitted.game_session_id;
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = Some(active);
            let mut admitted = deps.admitted;
            Box::pin(owner.admit_progression_session(&mut admitted)).await;
            let progression = owner.progression_binding(session).ok_or("progression")?;
            let formula = native.training_formula().ok_or("formula")?;
            let fence = current_fence(&owner, session).await?;
            h.root.commit_character_build(&authority, &h.node, fence, BuildChangeRequest {
                occurrence: BuildOccurrence::from_bytes(id(90)).map_err(debug)?,
                cause: BuildCause::VocationChoice,
                before: DurableBuildState::default(),
                after: convert_vocation(formula, &DurableBuildState::default(), "druid").map_err(debug)?,
                pruned_stance: None,
            }, formula).await.map_err(debug)?;
            // Match the existing vitals fixture: it has no activated equipment catalogue.
            owner.active_generation = None;
            admit(&owner, &deps, &request).await?;
            owner.active_generation = Some(active);
            let fence = current_fence(&owner, session).await?;
            let spell = if client {
                deps.spells.spoken("exana pox").map(|row| row.spell)
            } else {
                deps.spells.spells.iter().find(|s| !s.learning_required && s.level > 1 && s.level <= 20 && s.vocations.contains(&Vocation::Druid))
            }.ok_or("level gated druid spell")?;
            let award = ExperienceAwardRequest {
                occurrence: ExperienceRewardOccurrence::from_bytes(id(91)).map_err(debug)?,
                amount: ExactI64::new(98_800),
                context: progression.context.clone(),
                policy_revision: progression.policy_revision.clone(),
                reward_revision: progression.reward_revision.clone(),
                policy: progression.policy.clone(),
            };
            let award_level = async || -> TestResult {
                let keys: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_known_spells").fetch_one(&h.pool).await?;
                assert_eq!(keys, 0);
                let outcome = AdmissionRetryBudget::for_root(&session, &h.root)
                    .retry_command_guard(async || {
                        match h.root.commit_character_experience(&authority, &h.node, fence, award.clone()).await {
                            Err(CharacterProgressionError::Unavailable(error)) => Err(error),
                            result => Ok(result),
                        }
                    })
                    .await.map_err(debug)?.map_err(debug)?;
                owner.states.level_refresh.mark(crate::gameplay_transport::level_up_live::leveled_character(&outcome));
                Ok(())
            };
            if client {
                use crate::gameplay_transport::{
                    capabilities::SelectedCapabilities,
                    connection::{FirstEntryOutcome, FreshAdmissionAuthority},
                };
                sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
                    .bind(id(41).as_slice()).execute(&h.pool).await?;
                admitted.first_entry = FirstEntryOutcome::Positioned;
                admitted.item_fence = Some(fence.item_fence());
                let capabilities = &[6, oteryn_protocol_oteryn::actor_spell_catalog::CAPABILITY_ACTOR_SPELL_CATALOG_V1];
                admitted.continuity.selected_capabilities =
                    SelectedCapabilities::select(owner.offered_capabilities(), capabilities)
                        .ok_or("spell catalog capability")?;
                assert_eq!(admitted.continuity.selected_capabilities.as_slice(), capabilities);
                let index = (1..=deps.spells.source_len())
                    .filter_map(|index| std::num::NonZeroU32::new(u32::try_from(index).ok()?))
                    .find(|index| deps.spells.indexed(*index).is_some_and(|row| row.key == spell.key))
                    .ok_or("automatic spell index")?;
                c14::check_catalog(&owner, admitted, index, award_level).await?;
                eprintln!("POSTGRES_CASE_COMPLETED client_e2e_c14_level_up_changes_the_player_spell_catalog");
            } else {
                award_level().await?;
                Box::pin(owner.refresh_level_up_vitals(deps.actor, session)).await;
            }
            let first: Vec<(String, String)> = sqlx::query_as("SELECT spell_key, learned_at::text FROM game_character_known_spells ORDER BY spell_key").fetch_all(&h.pool).await?;
            assert!(first.iter().any(|(key, _)| key == &spell.key));
            let CastFactsLoad::Ready { facts, character_revision } = load_character_cast_facts(&h.root, &authority, fence.character_id).await else { return Err("cast facts".into()); };
            for definition in &deps.spells.spells {
                assert_eq!(
                    first.iter().any(|(key, _)| key == &definition.key),
                    !definition.learning_required && definition.level <= facts.level
                        && definition.vocations.contains(&facts.vocation),
                    "catalogue eligibility: {}", definition.key,
                );
            }
            let replay = h.root.commit_character_experience(&authority, &h.node, fence, award).await.map_err(debug)?;
            owner.states.level_refresh.mark(crate::gameplay_transport::level_up_live::leveled_character(&replay));
            Box::pin(owner.refresh_level_up_vitals(deps.actor, session)).await;
            assert!(owner.reconcile_automatic_spells(fence.character_id, session, character_revision, facts.level, facts.vocation).await);
            // A stale snapshot or connection must never persist another grant.
            assert!(h.root.acquire_automatic_spells(&authority, &h.node, fence, &std::collections::BTreeSet::from(["stale".into()])).await.is_err());
            let mut current = current_fence(&owner, session).await?;
            current.connection_generation = crate::foundation::ConnectionGeneration::new(999).map_err(debug)?;
            assert!(h.root.acquire_automatic_spells(&authority, &h.node, current, &std::collections::BTreeSet::from(["stale-session".into()])).await.is_err());
            let after: Vec<(String, String)> = sqlx::query_as("SELECT spell_key, learned_at::text FROM game_character_known_spells ORDER BY spell_key").fetch_all(&h.pool).await?;
            assert_eq!(after, first, "replay keeps both identities and original timestamps");
            eprintln!("AUTOSPELL PostgreSQL live refresh, replay and stale fences verified");
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })
}
