//! Targuna payment, durable arrival, and replay through the Character travel owner.
use super::fixture::{Harness, debug, id, run};
use super::npcfix_m38_travel_guards_fixtures::NoPremium;
use super::npcfix_m38_travel_return_fixtures::{commit, complete, request};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::npc_travel::TravelRefusal;

#[test]
fn targuna_travel_redeems_one_carried_pass_and_replay_preserves_the_stack_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("s10-targuna-sail-pass", || {
        run(async |admin| {
            let harness = Harness::create_with_admission_seed(admin, "s10_sail_pass", true, false).await?;
            let result: TestResult = async {
                prepare_current_session(&harness).await?;
                let seal = harness.recovery.seal_current().map_err(debug)?;
                let authority = harness.root.open_character_authority(&seal).await.map_err(debug)?;
                let deps = Dependencies::new()?;
                let (digest, client_digest, frame_digest) = {
                    let mut runtime = deps.runtime.lock().await;
                    runtime.initialize_first_entry_position(deps.actor).map_err(debug)?;
                    let pin = runtime.content_pin();
                    (pin.server_artifact_digest(), pin.client_artifact_digest(), pin.frame_binding_digest())
                };
                sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
                    .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
                sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
                    .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(digest.as_slice()).bind(client_digest.as_slice()).bind(frame_digest.as_slice()).execute(&harness.pool).await?;
                sqlx::query("INSERT INTO game_type2_audit_activation VALUES(1,now())")
                    .execute(&harness.pool).await?;

                let owner = deps.owner(&harness, &authority);
                let session = deps.admitted.game_session_id;
                let mut crossing = request(&owner, &deps, 6483, "captain_bluebear").await?;
                crossing.route.route.key = "targuna".into();
                crossing.route.keyword = "targuna".into();
                crossing.route.route.price = 5000;
                crossing.sail_pass_content_digest = Some(digest);
                let fence = owner.current_quest_fence(session).await.map_err(|()| "fence")?.ok_or("fence")?;
                assert_eq!(owner.root.quote_npc_travel(owner.character, owner.holder, fence, crossing.route.clone(), &NoPremium).await.map_err(debug)?, Ok(5000));
                let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
                assert_eq!(slot.commit_npc_travel(owner.root, owner.character, owner.holder, fence, crossing.clone(), &NoPremium).await.map_err(debug)?, Err(TravelRefusal::StaleQuote));
                drop(slot);
                super::item_look_fixtures::seed_main_backpack(&harness, &[("oteryn:item.tibia.i53167", 2)]).await?;
                assert_eq!(owner.root.quote_npc_travel(owner.character, owner.holder, fence, crossing.route.clone(), &NoPremium).await.map_err(debug)?, Ok(0));
                commit(&owner, session, crossing.clone()).await?;
                complete(&owner, &deps, crossing.arrival.occurrence).await?;

                let fence = owner.current_quest_fence(session).await.map_err(|()| "fence")?.ok_or("fence")?;
                let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
                let replay = slot.commit_npc_travel(owner.root, owner.character, owner.holder, fence, crossing, &NoPremium).await.map_err(debug)?;
                assert!(matches!(replay, Ok(None)), "completed replay: {replay:?}");
                let proof: (i64, i64, i64) = sqlx::query_as("SELECT
                    (SELECT quantity FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i53167'),
                    (SELECT count(*) FROM game_item_craft_records WHERE recipe='oteryn:npc-handoff.targuna-sail-pass'),
                    (SELECT count(*) FROM game_newhaven_travel_receipts WHERE fare_gold_units=0 AND arrived_at IS NOT NULL)")
                    .fetch_one(&harness.pool).await?;
                assert_eq!(proof, (1, 1, 1));
                Ok(())
            }.await;
            harness.cleanup().await?;
            result
        })
    })
}
