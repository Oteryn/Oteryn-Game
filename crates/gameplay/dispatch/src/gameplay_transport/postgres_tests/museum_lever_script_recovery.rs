use super::TestResult;
use super::death_ml_loss_composed_fixtures::current_fence;
use super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack;
use super::m39_bone_journey_fixtures::stage;
use super::quest_world_callbacks_fixtures::{callback, scenario::museum_lever_scenario};
use super::rottin_rewards_fixtures::seed_tracks;
use crate::gameplay_transport::connection::UseCommand;
use crate::map::view::MapFacts;
use oteryn_protocol_oteryn::world_object::WorldObjectTarget;

#[test]
fn museum_lever_recovery_runs_the_original_script_once() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let row = callback("museum_lever_33299")?;
    let at = row.selector.native.ok_or("museum lever selector")?.position;
    run_with_stack("museum-lever-script-recovery", 256 << 20, move || {
        museum_lever_scenario(at, |owner, admitted, h| {
            Box::pin(async move {
                const MISSION: &str =
                    "oteryn:quest-progress/quest/u11_40/cults_of_tibia/mot_a/mission";
                seed_tracks(h, owner, admitted, &[(MISSION, 12)]).await?;
                let row = callback("museum_lever_33299")?;
                let selector = row.selector.native.ok_or("museum selector")?;
                let at = selector.position;
                let key = oteryn_world_bundle::bundle::placement_key(
                    at.floor,
                    at.x,
                    at.y,
                    selector.ordinal,
                )
                .ok_or("museum lever placement")?;
                let map = owner.bundle_map().ok_or("museum map")?;
                let mut placement = map.overlay.base().digest().to_vec();
                placement.extend_from_slice(&key.to_be_bytes());
                let target = WorldObjectTarget {
                    placement,
                    expected_revision: map.facts.object_revision(key),
                };
                let session = admitted.game_session_id;
                let command = UseCommand {
                    game_session_id: session,
                    command_id: 600,
                    item_fence: Some(current_fence(owner, session).await?.item_fence()),
                };
                let actor = admitted.runtime_actor.ok_or("museum actor")?;
                let (_, lost) = crate::durability::with_single_stalled_commit_response(
                    2,
                    owner.use_quest_callback(actor, command, map, &target),
                )
                .await;
                assert!(lost, "the callback reached COMMIT");
                assert_eq!(stage(h, MISSION).await?, Some(13));
                assert!(owner.has_pending_quest_callback(session));
                super::maintain_ready(owner.root).await?;
                assert!(owner.reconcile_quest_callbacks(session).await);
                assert_eq!(
                    owner.open_script_debts(),
                    1,
                    "the committed museum lever owes a stone"
                );
                assert!(owner.reconcile_quest_callbacks(session).await);
                assert_eq!(owner.open_script_debts(), 1);
                eprintln!("PG_EXECUTED museum_lever_recovery_runs_the_original_script_once");
                Ok(())
            })
        })
    })
}
