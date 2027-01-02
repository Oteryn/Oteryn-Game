//! An item that a hurt Ugly Monster lost is saved once, however often the commit is asked.
use super::fixture::{Harness, debug, run};
use super::{Dependencies, TestResult, reset};
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::encounter_phases::LostItem;
use oteryn_foundation::CancellationToken;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;

const GEM: &str = "oteryn:item.tibia.i30060";

#[test]
fn ugly_monster_drop_is_one_ground_item_postgres() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("ugly-monster-drop", move || {
        run(async |admin| {
            reset();
            let brain_head =
                crate::content::bosses::activity_template::PinnedActivitySourceRoom::BrainHead;
            let at = MovementLocalPosition {
                x: 31953,
                y: 32325,
                floor: 10,
            };
            let scene = super::srx3_activity_source_fixture::SourceScene::new(brain_head, at)?;
            let deps = Dependencies::with_content_and_capacity(
                scene.pin.clone(),
                scene.room.clone(),
                crate::spell::cast::v1_spell_book().map_err(debug)?,
                8,
            )?;
            let h = Harness::create_with_admission_seed(admin, "ugly_monster_drop", false, false)
                .await?;
            let evidence = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
            super::house_transfer_fixtures::prepare_owned_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let mut owner = deps.owner(&h, &authority);
            owner.evidence = &evidence.evidence;
            super::srx3_activity_source_fixture::install_scene(&mut owner, &scene, brain_head)?;
            super::boss_activity_fixtures::issue_content_and_reset(&h, &scene.pin).await?;

            // The drop needs no player near the monster.
            let actor = {
                let active = scene.controller.active().ok_or("native activation")?;
                let native = active.native_gameplay().ok_or("native gameplay")?;
                let mut runtime = owner.runtime.lock().await;
                native
                    .install_companion_policies(&mut runtime)
                    .map_err(debug)?;
                runtime
                    .spawn_arena_opponent("oteryn:creature.ugly_monster", at, |runtime, tile| {
                        Some(tile == at && runtime.native_summon_cell_free(tile))
                    })
                    .map_err(debug)?
            };
            let lost = |item, hit| LostItem {
                actor,
                creature: "oteryn:creature.ugly_monster",
                item,
                at,
                hit,
            };
            let shutdown = CancellationToken::new();
            // The second time stands for a commit whose answer was lost.
            for _ in 0..2 {
                assert!(owner.save_lost_item(lost(GEM, 7), &shutdown).await);
            }
            // Another hit drops another item; an item outside the closed list never exists.
            assert!(owner.save_lost_item(lost(GEM, 8), &shutdown).await);
            assert!(
                owner
                    .save_lost_item(lost("oteryn:item.tibia.i3031", 9), &shutdown)
                    .await
            );
            let (items, quantity): (i64, i64) = sqlx::query_as(
                "SELECT count(*), coalesce(sum(i.quantity),0)::bigint \
                 FROM game_item_ground_locations g JOIN game_item_instances i USING(item_instance_id) \
                 JOIN game_spell_item_receipts r ON r.transaction_id=i.minted_transaction_id \
                 WHERE g.scope_kind=1 AND g.channel_id=encode($1,'hex')::uuid AND i.lifecycle=1 \
                 AND i.definition_production_key=$2 AND r.cause_kind=3 \
                 AND convert_from(r.intent,'UTF8')::jsonb->'source_event'->>'rule'='w01.ugly-monster.drop'",
            )
            .bind(owner.channel_id.as_bytes().as_slice())
            .bind(GEM)
            .fetch_one(&h.pool)
            .await?;
            assert_eq!((items, quantity), (2, 2));
            let receipts: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_spell_item_receipts WHERE cause_kind=3 \
                 AND convert_from(intent,'UTF8')::jsonb->'source_event'->>'rule'='w01.ugly-monster.drop'",
            )
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(receipts, 2);
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })
}
