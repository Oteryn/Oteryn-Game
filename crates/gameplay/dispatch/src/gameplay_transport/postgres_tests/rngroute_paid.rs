//! The paid-travel receipt must replay an alternate arrival before it is consumed.
use super::fixture::{Harness, debug, run};
use super::npcfix_m38_travel_guards_fixtures::NoPremium;
use super::npcfix_m38_travel_return_fixtures::request;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::npc_travel::PaidTravelRequest;

#[test]
fn rngroute_travel_commit_replays_the_pending_destination_and_keeps_one_receipt() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("rngroute-replay", || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "rngroute_replay", true, false).await?;
            let result: TestResult = async {
                prepare_current_session(&h).await?;
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
                let deps = Dependencies::new()?;
                deps.runtime.lock().await.initialize_first_entry_position(deps.actor).map_err(debug)?;
                let owner = deps.owner(&h, &authority);
                let session = deps.admitted.game_session_id;
                let fence = owner.current_quest_fence(session).await
                    .map_err(|()| "fence")?.ok_or("live fence")?;
                let mut selected = request(&owner, &deps, 11, "captain_fearless").await?;
                selected.route.route.key = "darashia".into();
                selected.route.keyword = "darashia".into();
                let ordinary = selected.arrival.destination;
                selected.arrival.destination = PaidTravelRequest::GHOSTSHIP_DESTINATION;
                let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
                let first = slot.commit_npc_travel(
                    owner.root, owner.character, owner.holder, fence, selected.clone(), &NoPremium,
                ).await.map_err(debug)?.map_err(debug)?;
                assert_eq!(first, Some(selected.arrival));

                let replay = slot.commit_npc_travel(
                    owner.root, owner.character, owner.holder, fence, selected.clone(), &NoPremium,
                ).await.map_err(debug)?.map_err(debug)?;
                assert_eq!(replay, first);

                selected.arrival.destination = ordinary;
                assert!(matches!(
                    slot.commit_npc_travel(
                        owner.root, owner.character, owner.holder, fence, selected, &NoPremium,
                    ).await,
                    Err(crate::durability::character_progression::CharacterProgressionError::ConflictingOccurrence)
                ));
                let counts: (i64, i64) = sqlx::query_as(
                    "SELECT (SELECT count(*) FROM game_newhaven_travel_receipts),
                            (SELECT count(*) FROM game_character_pending_arrivals)",
                ).fetch_one(&h.pool).await?;
                assert_eq!(counts, (1, 1));
                Ok(())
            }.await;
            h.cleanup().await?;
            result
        })
    })?;
    eprintln!("POSTGRES_CASE_COMPLETED rngroute pending destination replay");
    Ok(())
}
