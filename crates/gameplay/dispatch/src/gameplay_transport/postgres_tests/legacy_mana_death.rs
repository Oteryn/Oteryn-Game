use super::{TestResult, legacy_mana_fixture};
use crate::bestiary_postgres_harness::{self as harness, Harness, fence, id};
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use crate::durability::character_revision_sequencer::CharacterRevisionSequencer;
use crate::gameplay_transport::death_ml_loss_postgres::death;
use crate::spell::mana_training::CompiledTrainingFormula;

#[test]
fn death_and_respawn_keep_historical_banked_mana_without_pending_training_postgres() -> TestResult {
    let Some(admin) = harness::configured_admin() else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run("legacy-mana-death", || {
        harness::runtime()?.block_on(async {
            let h = Harness::create(admin, "legacy_mana_death", true).await?;
            let formula = CompiledTrainingFormula::from_profile(
                include_bytes!(
                    "../../../../../../tools/content-schema/native-gameplay/build-training.json"
                ),
                &harness::context().content,
            )
            .map_err(super::debug)?;
            let seal = h.recovery.seal_current().map_err(super::debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(super::debug)?;
            let before = DurableBuildState::default();
            let after = convert_vocation(&formula, &before, "monk")?;
            h.root
                .commit_character_build(
                    &authority,
                    &h.node,
                    fence(1)?,
                    BuildChangeRequest {
                        occurrence: BuildOccurrence::from_bytes(id(80))?,
                        cause: BuildCause::VocationChoice,
                        before,
                        after,
                        pruned_stance: None,
                    },
                    &formula,
                )
                .await?;
            legacy_mana_fixture::training(
                (&h.root, &authority, &h.node),
                &h.pool,
                fence(2)?,
                BuildOccurrence::from_bytes(id(81))?,
                &formula,
                (1, 2040),
            )
            .await?;
            let request = death(82)?;
            let occurrence = request.occurrence;
            let committed = h
                .root
                .settle_runtime_player_death(
                    &CharacterRevisionSequencer::new(),
                    &authority,
                    &h.node,
                    fence(3)?,
                    request,
                    Some(&formula),
                    None,
                )
                .await?;
            assert!(committed.build_loss.is_none());
            assert!(
                h.root
                    .consume_pending_respawn(&authority, &h.node, fence(4)?, Some(occurrence))
                    .await?
                    .is_some()
            );
            assert_eq!(
                h.root
                    .read_character_build_state(&authority, fence(4)?.character_id)
                    .await?
                    .magic(),
                (1, 2040)
            );
            eprintln!("LEGACY_MANA_DEATH_POSTGRES_CASE_EXECUTED");
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })
}
