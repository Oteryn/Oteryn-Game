//! Tutorial s1 slice. The bundle fixture supplies a level-one actor, backpack and
//! purse. Place the native target beside entry because there is no cave trigger.
//! Neither that purse nor the XP award stands in for the missing tutorial loot.
use super::full_world_support::*;
use std::time::Instant;

#[test]
fn tutorial_draptor_kill_stops_before_loot() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "tutorial-draptor",
        256 << 20,
        scenario,
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED tutorial-draptor duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn scenario() -> TestResult {
    world_scenario!(
        "tutorial_draptor",
        |h,
         request,
         seal,
         authority,
         world_id,
         native,
         world,
         cells,
         room,
         pin,
         deps,
         actor,
         session,
         owner,
         fence,
         admitted| {
            let _ = &request;
            let quests =
                oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                    .map_err(debug)?;
            owner.quest_catalogue = Some(Arc::new(quests.catalogue().clone()));
            owner.admit_quest_session(&admitted).await;
            let definitions: serde_json::Value = serde_json::from_str(include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/quests/definitions/quests-00200-00299.json"
            )))?;
            let quest = definitions["records"]
                .as_array()
                .ok_or("quest records")?
                .iter()
                .map(|record| &record["definition"])
                .find(|q| q["identity"]["key"] == "oteryn:quest.tutorial")
                .ok_or("Tutorial")?;
            let first = &quest["oteryn_recipe"]["payload"]["recipe"]["stages"][0];
            assert_eq!(first["kind"], "kill");
            let stage = first["key"].as_str().ok_or("first stage")?;
            let track = format!("oteryn:quest-progress/chosen-source/tutorial/{stage}");
            let character = id(41);
            let progress = || {
                sqlx::query_scalar::<_, i64>(
                    "SELECT value FROM game_character_quest_tracks
                     WHERE character_id=encode($1,'hex')::uuid AND track_key=$2",
                )
                .bind(character.as_slice())
                .bind(&track)
                .fetch_optional(&h.pool)
            };
            assert_eq!(progress().await?, None, "no credit before the kill");
            let name = first["targets"][0].as_str().ok_or("Tutorial kill target")?;
            assert_eq!(name, "Wounded Cave Draptor");
            let creature = format!(
                "oteryn:creature.{}",
                name.to_ascii_lowercase().replace(' ', "_")
            );
            let before = ledger(&h).await?;
            let at = position(&owner, actor).await?;
            let (target, entity) = {
                let mut runtime = owner.runtime.lock().await;
                runtime
                    .realize_native_qualification_spawn(
                        pin.clone(),
                        &creature,
                        MovementLocalPosition { x: at.x + 1, ..at },
                    )
                    .map_err(debug)?;
                let visible = runtime.visible_entities();
                let target = visible.creatures.first().ok_or("tutorial target")?;
                (
                    target.actor,
                    EntityRef {
                        identity: target.actor.placement_identity(),
                        generation: target.generation,
                    },
                )
            };
            // The player cannot loot the living target.
            let take = |command_id| UseCommand {
                game_session_id: session,
                command_id,
                item_fence: Some(fence),
            };
            assert!(matches!(
                owner
                    .take_corpse_entry(
                        actor,
                        take(1),
                        ItemKey::Entity(entity.identity),
                        ItemKey::Instance(before.backpack.first().ok_or("fixture purse")?.2)
                    )
                    .await,
                Err(
                    crate::gameplay_transport::item_move::CorpsePickupError::Transfer(
                        crate::durability::item_transfer::ItemTransferError::AuthorityRejected
                    )
                )
            ));
            assert_eq!(ledger(&h).await?, before);
            assert_eq!(
                owner
                    .select_attack_target(actor, session, 2, Some(entity))
                    .await,
                AttackIntentDisposition::Ok
            );
            for _ in 0..64 {
                owner.refresh_attack_weapon(actor, session).await;
                owner.drain_auto_attacks().await;
                if !owner.runtime.lock().await.contains_live_creature(target) {
                    break;
                }
                owner.clock_origin = owner
                    .clock_origin
                    .checked_sub(Duration::from_secs(3))
                    .ok_or("owner clock")?;
            }
            assert!(!owner.runtime.lock().await.contains_live_creature(target));
            assert_eq!(
                owner.drain_kill_rewards(session).await,
                DrainOutcome::Drained
            );
            let killed = ledger(&h).await?;
            let rewards = native.reward_table();
            let xp = rewards
                .corpse_free_progression(&creature)
                .ok_or("native XP")?
                .xp_amount
                .get();
            // Ordinary calendar and the level-one 100% bonus.
            assert_eq!(killed.xp_receipts, before.xp_receipts + 1);
            assert_eq!(killed.experience, before.experience + 2 * xp);
            assert_eq!(
                rewards.row(&creature).err().map(|reason| reason.as_str()),
                Some("corpse_item_missing")
            );
            assert!(owner.runtime.lock().await.visible_corpses().is_empty());
            assert_eq!((killed.corpse_mints, killed.corpse_entries), (0, 0));
            assert_eq!(killed.backpack, before.backpack);
            assert_eq!(progress().await?, Some(1), "single kill credit for {track}");
            eprintln!("Tutorial {stage}: base XP={xp}, one kill credit, no corpse or loot");
            assert_eq!(
                owner
                    .select_attack_target(actor, session, 3, Some(entity))
                    .await,
                AttackIntentDisposition::TargetNotVisible
            );
            assert_eq!(
                owner.drain_kill_rewards(session).await,
                DrainOutcome::Drained
            );
            assert_eq!(ledger(&h).await?, killed, "a dead target cannot pay twice");
            assert_eq!(progress().await?, Some(1), "no repeat kill credit");
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        }
    )
}
