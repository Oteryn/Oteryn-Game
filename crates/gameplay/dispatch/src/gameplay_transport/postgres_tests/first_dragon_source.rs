//! Verify the terminal receipt through the production fenced quest writer.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::{
    character_progression::ExperienceRewardOccurrence,
    quest_state::{
        QuestCause, QuestTransitionOutcome,
        native_kills::{NativeDeathSource, NativeQuestDeath},
        source_deaths::SourceDeathContext,
    },
};
use std::sync::Arc;

#[test]
fn first_dragon_source_victory_fences_and_replays_eligibility_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("first-dragon-source", || {
        run(async |admin| {
            super::reset();
            let harness = Harness::create_with_admission_seed(
                admin,
                "first_dragon_source_receipt",
                true,
                false,
            )
            .await?;
            prepare_current_session(&harness).await?;
            let seal = harness.recovery.seal_current().map_err(debug)?;
            let authority = harness
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let deps = Dependencies::new()?;
            let owner = deps.owner(&harness, &authority);
            let session = deps.admitted.game_session_id;
            let fence = owner
                .current_quest_fence(session)
                .await
                .map_err(|()| "quest fence unavailable")?
                .ok_or("quest fence")?;
            let catalogue = Arc::new(
                oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                    .map_err(debug)?
                    .catalogue()
                    .clone(),
            );
            let rule = oteryn_gameplay_quests::quest::source_deaths::rule(
                "oteryn:quest-transition/first-dragon/source-victory",
            )
            .ok_or("generated source rule")?;
            let [left, top, _, _, floor] = rule.room.ok_or("defeat room")?;
            let make_death = |position| NativeQuestDeath {
                transition: rule.transition.clone(),
                creature: rule.creature.clone(),
                observed_revision: fence.expected_character_revision.get(),
                definition_hash: None,
                source: NativeDeathSource::Source(SourceDeathContext {
                    protected_victory: None,
                    scope: fence.runtime_scope,
                    scope_generation: fence.scope_ownership_generation.get(),
                    character: *fence.character_id.as_bytes(),
                    session,
                    lease_generation: fence.character_lease_generation,
                    position,
                    dealt_damage: false,
                    protected_victory: None,
                    top_damage_character: None,
                }),
            };
            let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
            let death = make_death([left, top, floor + 1]);
            let occurrence = ExperienceRewardOccurrence::from_bytes(id(110)).map_err(debug)?;
            let rejected = slot
                .commit_native_quest_kill_with_admission(
                    owner.root,
                    owner.character,
                    owner.holder,
                    fence,
                    QuestCause::CreatureDeath(occurrence),
                    &death,
                    Arc::clone(&catalogue),
                    &owner.premium_coordinator,
                    None,
                )
                .await;
            assert!(!matches!(
                rejected,
                Ok(QuestTransitionOutcome::Committed(_))
            ));
            let death = make_death([left, top, floor]);
            let occurrence = ExperienceRewardOccurrence::from_bytes(id(111)).map_err(debug)?;
            for replay in [false, true] {
                let outcome = slot
                    .commit_native_quest_kill_with_admission(
                        owner.root,
                        owner.character,
                        owner.holder,
                        fence,
                        QuestCause::CreatureDeath(occurrence),
                        &death,
                        Arc::clone(&catalogue),
                        &owner.premium_coordinator,
                        None,
                    )
                    .await
                    .map_err(debug)?;
                assert!(matches!(
                    (replay, outcome),
                    (false, QuestTransitionOutcome::Committed(_))
                        | (true, QuestTransitionOutcome::AlreadyCommitted(_))
                ));
            }
            let track = &rule.effects[0].track;
            let progress: i64 = sqlx::query_scalar(
                "SELECT value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$2",
            ).bind(fence.character_id.as_bytes().as_slice()).bind(track)
                .fetch_one(&harness.pool).await?;
            assert_eq!(progress, 1);
            drop(slot);
            drop(owner);
            drop(authority);
            drop(seal);
            harness.cleanup().await
        })
    })
}
