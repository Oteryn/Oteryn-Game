use super::TestResult;
use super::death_ml_loss_composed_fixtures::current_fence;
use super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack;
use super::m39_bone_journey_fixtures::stage;
use super::quest_world_callbacks_fixtures::{callback, scenario::museum_lever_scenario};
use super::rottin_rewards_fixtures::seed_tracks;
use crate::durability::quest_state::QuestCause;
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::connection::UseCommand;
use crate::gameplay_transport::session_ingress::{CommandAction, SessionCommandStream};
use crate::map::view::MapFacts;
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget, encode_use_intent};
use std::sync::atomic::Ordering;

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
                let ordinal = admitted.continuity.next_command_id;
                let reference = CommandRef::new(
                    session,
                    CommandId::new(ordinal).map_err(super::fixture::debug)?,
                );
                let ingress = &owner.states.command_ingress;
                ingress.admit(session);
                let mut stream = SessionCommandStream::open(Some(ingress), admitted)
                    .ok_or("museum USE stream")?;
                assert!(matches!(
                    stream.begin(
                        ordinal,
                        admitted.continuity.connection_generation,
                        admitted.continuity.server_sequence,
                        false
                    ),
                    Ok(CommandAction::Execute)
                ));
                let wire = encode_use_intent(&target).map_err(super::fixture::debug)?;
                ingress
                    .remember_use_wire(reference, &wire)
                    .ok_or("original museum USE")?;
                let command = UseCommand {
                    game_session_id: session,
                    command_id: ordinal,
                    item_fence: Some(current_fence(owner, session).await?.item_fence()),
                };
                let actor = admitted.runtime_actor.ok_or("museum actor")?;
                let interrupt = &owner.states.quest_callbacks.interrupt_after_commit;
                interrupt.store(true, Ordering::Release);
                let _ = owner.use_quest_callback(actor, command, map, &target).await;
                assert!(
                    !interrupt.load(Ordering::Acquire),
                    "the callback reached COMMIT"
                );
                assert_eq!(stage(h, MISSION).await?, Some(13));
                assert!(owner.has_pending_quest_callback(session));
                // A recovery that still cannot read the result keeps the turn for the next one.
                owner
                    .quests()
                    .settle_recovered_step(
                        &row.key,
                        QuestCause::Use(reference),
                        UseDisposition::Rejected,
                    )
                    .await;
                drop(stream);
                super::maintain_ready(owner.root).await?;
                assert!(owner.reconcile_quest_callbacks(session).await);
                assert!(ingress.original_terminalized(reference));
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
