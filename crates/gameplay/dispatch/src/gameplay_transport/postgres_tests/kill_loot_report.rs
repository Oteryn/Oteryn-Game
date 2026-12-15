//! The ordinary corpse loot report reaches its owner, also outside a party.
use super::full_world_support::*;

#[test]
fn p11_demon_kill_reports_loot_and_records_killer_as_corpse_owner() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    super::kill_reward_e2e_fixtures::scenario_thread::run("p11-demon-loot-report", demon_loot_report)
}

fn demon_loot_report() -> TestResult {
    use oteryn_protocol_oteryn::zones_nologout::ServerMessage;

    world_scenario!(
        "p11_demon_loot_report",
        |h, request, seal, authority, world_id, native, world, cells, room, pin, deps,
         actor, session, owner, fence, admitted| {
            let _ = &request;
            let generation = admitted.continuity.connection_generation;
            assert!(owner.states.server_messages.join(session, generation));
            let target = {
                let mut runtime = owner.runtime.lock().await;
                // Fixture attack strength makes a real swing lethal through the demon's
                // unchanged health, defence, armor and loot policy.
                owner.states.spell_states.lock().await
                    .get_mut(&runtime, actor, session).ok_or("killer state")?
                    .facts.level = 1_000_000;
                runtime
                    .realize_native_qualification_spawn(
                        pin.clone(),
                        "oteryn:creature.demon",
                        MovementLocalPosition { x: ENTRY.0 + 1, y: ENTRY.1, floor: 7 },
                    )
                    .map_err(debug)?
                    .actor
            };
            let entity = EntityRef {
                identity: target.placement_identity(),
                generation: target.actor_local_generation(),
            };
            assert_eq!(
                owner.select_attack_target(actor, session, 1, Some(entity)).await,
                AttackIntentDisposition::Ok
            );
            for _ in 0..32 {
                owner.refresh_attack_weapon(actor, session).await;
                owner.drain_auto_attacks().await;
                if !owner.runtime.lock().await.contains_live_creature(target) {
                    break;
                }
                owner.clock_origin = owner.clock_origin.checked_sub(Duration::from_secs(3))
                    .ok_or("owner clock")?;
            }
            assert!(!owner.runtime.lock().await.contains_live_creature(target));
            assert!(matches!(owner.drain_kill_rewards(session).await, DrainOutcome::Drained));
            let corpse = owner.runtime.lock().await.bound_corpse(target.corpse_identity())
                .ok_or("the slain demon's corpse")?;
            let owned_by_killer: bool = sqlx::query_scalar(
                "SELECT corpse_top_damage_character_id=encode($1,'hex')::uuid \
                 FROM game_item_mint_receipts WHERE item_instance_id=encode($2,'hex')::uuid"
            )
            .bind(fence.character_id.as_bytes().as_slice())
            .bind(corpse.item.item_instance_id.as_slice())
            .fetch_one(&h.pool)
            .await?;
            assert!(owned_by_killer, "the lethal attacker is the demon's only damage contributor");

            let notice = owner.states.server_messages.take(session, generation);
            let Some(ServerMessage::StatusText(text)) = notice else {
                return Err(format!("missing demon loot message: {notice:?}").into());
            };
            assert!(text.starts_with("Loot of a demon: "), "{text}");
            let children: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_item_corpse_container_entries \
                 WHERE parent_item_instance_id=encode($1,'hex')::uuid"
            )
            .bind(corpse.item.item_instance_id.as_slice())
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(text == "Loot of a demon: nothing.", children == 0);
            assert!(matches!(owner.drain_kill_rewards(session).await, DrainOutcome::Drained));
            assert!(!matches!(
                owner.states.server_messages.take(session, generation),
                Some(ServerMessage::StatusText(next)) if next.starts_with("Loot of a demon: ")
            ));
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        }
    )
}
