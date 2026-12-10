use super::super::fixture::{Harness, debug, id};
use super::super::kill_reward_e2e_fixtures::scenario_thread;
use super::super::{Dependencies, TestResult, prepare_current_session};
use super::support;
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{FirstEntryOutcome, FreshAdmissionAuthority},
};
use oteryn_client_runtime::{spell, spell_catalog};
use oteryn_client_ui::spell_catalog as panel_ui;
use oteryn_session::SpellCastDisposition;
use std::{collections::BTreeSet, num::NonZeroU32};

#[test]
fn client_e2e_add0287_catalog_updates_from_durable_grant_and_shows_level_refusal() -> TestResult {
    scenario_thread::run_async(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "client_catalog", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let owner = deps.owner(&h, &authority);
        deps.initialize(&owner).await;
        deps.bind_current_lease(&owner).await?;
        deps.runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        owner.admit_progression_session(&mut admitted).await;
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[6, 7, 287])
                .ok_or("spell capabilities")?;
        assert!(admitted.continuity.selected_capabilities.contains(287));
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|()| "spell fence")?
            .ok_or("spell fence")?;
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

            h.root
                .acquire_automatic_spells(
                    &authority,
                    &h.node,
                    fence,
                    &BTreeSet::from([key.to_owned()]),
                )
                .await
                .map_err(debug)?;
            let mut panel = panel_ui::Panel {
                selected: true,
                ..Default::default()
            };
            panel_ui::protocol::apply(&mut panel, initial);
            while panel.catalog.revision() == Some(1) {
                for event in session.wait_for_events(support::WAIT).await? {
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
