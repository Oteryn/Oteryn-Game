use super::super::death_ml_loss_composed_fixtures::{
    current_fence, production_generation_with_pin,
};
use super::super::fixture::{Harness, debug, fence, id};
use super::super::kill_reward_e2e_fixtures::scenario_thread;
use super::super::tutorial_vitals_fixture::{admit, publish_native_activation};
use super::super::{Dependencies, TestResult, prepare_current_session};
use super::support;
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use crate::durability::character_progression::{
    CharacterProgressionError, ExperienceAwardRequest, ExperienceRewardOccurrence,
};
use crate::gameplay_transport::{
    AdmissionRetryBudget,
    capabilities::SelectedCapabilities,
    connection::{FirstEntryOutcome, FreshAdmissionAuthority},
};
use oteryn_client_runtime::{spell, spell_catalog};
use oteryn_client_ui::spell_catalog as panel_ui;
use oteryn_protocol_oteryn::{
    actor_spell_catalog::CAPABILITY_ACTOR_SPELL_CATALOG_V1,
    world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
};
use oteryn_session::SpellCastDisposition;
use std::{collections::BTreeSet, num::NonZeroU32, time::Duration};

#[test]
fn client_e2e_add0287_catalog_updates_from_durable_grant_and_shows_level_refusal() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_async(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "client_catalog", false, false).await?;
        let request = prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = fence(1)?.runtime_scope.world_id();
        let (controller, pin) = production_generation_with_pin(world, "content-1")?;
        let active = controller.active().ok_or("active generation")?;
        let native = active.native_gameplay().ok_or("native gameplay")?;
        publish_native_activation(&h, &pin).await?;
        let room = pin.qualified_room().clone();
        let mut deps = Dependencies::with_content(
            pin.into_channel_pin(),
            room.clone(),
            native.spell_book().clone(),
        )?;
        deps.combat_room = Some(room);
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        let mut admitted = deps.admitted;
        let game_session = admitted.game_session_id;
        owner.admit_progression_session(&mut admitted).await;
        let progression = owner
            .progression_binding(game_session)
            .ok_or("progression binding")?;
        let formula = native.training_formula().ok_or("training formula")?;
        let before = DurableBuildState::default();
        let after = convert_vocation(formula, &before, "druid").map_err(debug)?;
        h.root
            .commit_character_build(
                &authority,
                &h.node,
                current_fence(&owner, game_session).await?,
                BuildChangeRequest {
                    occurrence: BuildOccurrence::from_bytes(id(90)).map_err(debug)?,
                    cause: BuildCause::VocationChoice,
                    before,
                    after,
                    pruned_stance: None,
                },
                formula,
            )
            .await
            .map_err(debug)?;
        let light_healing = deps.spells.spoken("exura").ok_or("Light Healing")?.spell;
        let experience = progression
            .policy
            .thresholds
            .iter()
            .find(|threshold| threshold.level == light_healing.level)
            .ok_or("Light Healing level threshold")?
            .minimum_experience;
        h.root
            .commit_character_experience(
                &authority,
                &h.node,
                current_fence(&owner, game_session).await?,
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

        // Install cast facts from the durable build and level, then seed the empty equipment owner.
        owner.active_generation = None;
        admit(&owner, &deps, &request).await?;
        owner.active_generation = Some(active);
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
            .bind(id(41).as_slice()).execute(&h.pool).await?;
        let fence = current_fence(&owner, game_session).await?;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence.item_fence());
        let capabilities = &[
            CAPABILITY_WORLD_SPATIAL_ENTITIES,
            CAPABILITY_ACTOR_SPELL_CATALOG_V1,
        ];
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), capabilities)
                .ok_or("spell capabilities")?;
        assert_eq!(
            admitted.continuity.selected_capabilities.as_slice(),
            capabilities
        );
        let key = "candidate:spell/light_healing";
        let stored = async || -> TestResult<Vec<String>> {
            Ok(sqlx::query_scalar("SELECT spell_key FROM game_character_known_spells WHERE character_id=encode($1,'hex')::uuid ORDER BY spell_key").bind(id(41).as_slice()).fetch_all(&h.pool).await?)
        };
        support::play_selected(&owner, admitted, async |mut session| {
            let initial = spell_catalog::snapshot(&session)?.ok_or("spell catalogue")?;
            let healing = initial
                .entries
                .iter()
                .find(|entry| entry.name == "Light Healing")
                .ok_or("Light Healing row")?;
            assert_eq!(
                (
                    healing.words.as_str(),
                    healing.mana,
                    healing.learned,
                    healing.available
                ),
                ("exura", 20, false, true)
            );
            let gated = initial
                .entries
                .iter()
                .find(|entry| entry.name == "Cure Poison")
                .ok_or("Cure Poison row")?;
            assert_eq!((gated.level, gated.available), (10, false));
            assert!(stored().await?.is_empty());
            let mut feedback = spell::SpellFeedback::default();
            let refused = spell::cast_selected(
                &mut session,
                &mut feedback,
                NonZeroU32::new(gated.cast_index).ok_or("cast index")?,
                false,
            )
            .await?;
            assert_eq!(refused.disposition, SpellCastDisposition::LevelTooLow);
            assert_eq!(feedback.text(), Some("Level too low"));
            assert!(stored().await?.is_empty());

            let eligible = BTreeSet::from([key.to_owned()]);
            AdmissionRetryBudget::for_root(&game_session, &h.root)
                .retry_command_guard(async || {
                    match h
                        .root
                        .acquire_automatic_spells(&authority, &h.node, fence, &eligible)
                        .await
                    {
                        Err(CharacterProgressionError::Unavailable(error)) => Err(error),
                        result => Ok(result),
                    }
                })
                .await
                .map_err(debug)?
                .map_err(debug)?;
            let mut panel = panel_ui::Panel {
                selected: true,
                ..Default::default()
            };
            panel_ui::protocol::apply(&mut panel, initial);
            // The full spell list spans multiple pages. Keep the grant's row on the rendered page.
            panel_ui::protocol::navigate(&mut panel, "Light Healing", 0);
            let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
            while !panel
                .visible_spells()
                .any(|entry| entry.name == "Light Healing" && entry.learned && entry.available)
            {
                let remaining = deadline
                    .checked_duration_since(tokio::time::Instant::now())
                    .ok_or("timed out waiting for the durable spell grant")?;
                for event in session.wait_for_events(remaining).await? {
                    if let Some(replacement) = spell_catalog::replacement(&event, false, false) {
                        panel_ui::protocol::apply(&mut panel, replacement?);
                    }
                }
            }
            let known = panel
                .visible_spells()
                .find(|entry| entry.name == "Light Healing")
                .ok_or("granted spell row")?;
            assert!(known.learned && known.available);
            assert!(
                panel_ui::panel_text(&panel)
                    .lines()
                    .any(|line| line.contains("Light Healing")
                        && line.contains("Learned true | Available true"))
            );
            assert_eq!(stored().await?, [key]);
            Ok(())
        })
        .await?;
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
