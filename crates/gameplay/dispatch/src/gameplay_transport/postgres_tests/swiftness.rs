use super::death_ml_loss_composed_fixtures::production_generation_with_pin;
use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::fresh_admission::{ExpiredLossReleaseV1, FreshAdmissionStore};
use crate::foundation::{CharacterId, CharacterLease, ExactActorRef, GameSessionId, WorldId};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::actor_spell::actor_movement::spell_state_speed;
use oteryn_gameplay_domain::domain::condition::{ConditionValues, SpeedRange};
use oteryn_gameplay_foundation::foundation::condition::{
    ApplicationFacts, ConditionDefinition, ConditionSourceKind,
};
use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};

#[test]
fn swiftness_equipment_speed_survives_paralysis_and_disappears_without_a_live_worn_imbuement()
-> TestResult {
    run_async(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "swiftness_speed", false, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
        let world = WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) = production_generation_with_pin(world, "content-1")?;
        super::tutorial_vitals_fixture::publish_native_activation(&h, &pin).await?;
        let room = pin.qualified_room().clone();
        let (channel, _, _, _) = pin.into_channel_parts();
        let mut deps = Dependencies::with_content(
            channel,
            room.clone(),
            controller.active().and_then(|active| active.native_gameplay())
                .ok_or("native gameplay")?.spell_book().clone(),
        )?;
        deps.combat_room = Some(room);
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = controller.active();
        let actor = deps.actor;
        let session = deps.admitted.game_session_id;
        {
            let mut runtime = deps.runtime.lock().await;
            runtime.initialize_first_entry_position(actor).map_err(debug)?;
            runtime.bind_attacker_lease(
                actor, session, CharacterLease::new(CharacterId::decode(&id(41)).map_err(debug)?, 2)
                    .map_err(debug)?,
            ).map_err(debug)?;
        }
        deps.initialize(&owner).await;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1) ON CONFLICT DO NOTHING")
            .bind(id(41).as_slice()).execute(&h.pool).await?;
        let base = speed(&owner, actor, session, owner.owner_now().get()).await?;
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item','oteryn:item.tibia.i3554','definition-r1',1,1,encode($1,'hex')::uuid)")
            .bind(id(112).as_slice()).bind(id(42).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_character_equipment_slots(character_id,world_id,slot,item_instance_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,4,encode($3,'hex')::uuid,encode($3,'hex')::uuid)")
            .bind(id(41).as_slice()).bind(id(42).as_slice()).bind(id(112).as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;
        let boots = speed(&owner, actor, session, owner.owner_now().get()).await?;
        let donor: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../../rulesets/items/imbuements/catalogue.json"
        ))?;
        let tiers = donor["definitions"].as_array().ok_or("definitions")?.iter()
            .find(|row| row["candidate_key"] == "swiftness").ok_or("Swiftness")?["tiers"]
            .as_array().ok_or("tiers")?;
        let mut boosted = boots;
        for (index, row) in tiers.iter().enumerate() {
            let tier = i16::try_from(index + 1)?;
            let bonus = u16::try_from(row["effect"]["amount"].as_u64().ok_or("bonus")?)?;
            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
            sqlx::query("INSERT INTO game_item_imbuements(item_instance_id,slot,category,imbuement_key,imbuement_revision,tier,remaining_ms,applying_occurrence_id,applying_transaction_id) VALUES(encode($1,'hex')::uuid,0,9,'oteryn:imbuement.swiftness','r1',$2,72000000,game_character_uuid_v7(),game_character_uuid_v7()) ON CONFLICT (item_instance_id,slot) DO UPDATE SET tier=EXCLUDED.tier")
                .bind(id(112).as_slice()).bind(tier).execute(&mut *tx).await?;
            tx.commit().await?;
            boosted = boots + bonus;
            assert_eq!(speed(&owner, actor, session, owner.owner_now().get()).await?, boosted, "Swiftness tier {tier}");
        }
        let at = owner.owner_now().get();
        {
            let runtime = deps.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            let state = states.get_mut(&runtime, actor, session).ok_or("caster")?;
            let before = state.owned_conditions().clone();
            let mut next = before.clone();
            let slowed_to = i32::from(base) - 60;
            let condition = ConditionDefinition::new(
                "fixture.paralysis", 1,
                ConditionValues::Speed {
                    paralysis: true, duration_ms: 1000,
                    range: SpeedRange { a_min: 0, a_max: 0, b_min: slowed_to, b_max: slowed_to },
                },
            ).ok_or("paralysis definition")?;
            next.apply(&condition, None, ConditionSourceKind::Creature, &[], &ApplicationFacts {
                now: at, base_speed: u16::try_from(state.owned_base_speed())?,
                mana_shield_capacity: 0, target_reentry_protected: false,
                source_reentry_protected: false, target_is_player: true,
                decision_root: &GameplayDecisionRoot::from_bytes([1; 32]),
                occurrence: DecisionOccurrenceId::from_bytes([3; 16]),
            }).map_err(debug)?;
            state.apply_batch_conditions(&before, &next).map_err(debug)?;
        }
        assert_eq!(speed(&owner, actor, session, at).await?, boosted - 60, "during paralysis");
        assert_eq!(speed(&owner, actor, session, at + 1_000_000).await?, boosted, "after paralysis");
        drop(owner);

        let store = FreshAdmissionStore::from_root(h.root.clone());
        let current = store.current_session(session).await?;
        let transport = current.current_transport().ok_or("original transport")?;
        assert!(matches!(store.release_logout_session(
            session, &crate::gameplay_transport::canonical_uuid(&id(40)), transport,
        ).await.map_err(debug)?, ExpiredLossReleaseV1::Released { .. }));

        // The genuine successor admission gets a new lease and a fresh spell owner.
        let successor = super::full_world_support::relogin(&h).await?;
        let current = store.current_session(successor).await?;
        assert!(current.current_character_lease().generation() > 2);
        let actor = {
            let mut runtime = deps.runtime.lock().await;
            let reserved = runtime.reserve_fresh_session(successor).map_err(debug)?;
            let actor = runtime.commit_fresh_session(reserved).map_err(debug)?;
            runtime.initialize_first_entry_position(actor).map_err(debug)?;
            runtime.bind_attacker_lease(actor, successor, current.current_character_lease())
                .map_err(debug)?;
            actor
        };
        let session = successor;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = controller.active();
        deps.initialize_player(&owner, actor, session).await;
        assert_eq!(speed(&owner, actor, session, owner.owner_now().get()).await?, boosted, "after relog");

        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
        sqlx::query("UPDATE game_item_imbuements SET remaining_ms=0 WHERE item_instance_id=encode($1,'hex')::uuid")
            .bind(id(112).as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;
        assert_eq!(speed(&owner, actor, session, owner.owner_now().get()).await?, boots, "after expiry");

        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
        sqlx::query("UPDATE game_item_imbuements SET remaining_ms=72000000 WHERE item_instance_id=encode($1,'hex')::uuid")
            .bind(id(112).as_slice()).execute(&mut *tx).await?;
        sqlx::query("DELETE FROM game_character_equipment_slots WHERE item_instance_id=encode($1,'hex')::uuid")
            .bind(id(112).as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;
        assert_eq!(speed(&owner, actor, session, owner.owner_now().get()).await?, base, "after unequip");
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        eprintln!("SWIFTNESS_POSTGRES_CASE_COMPLETED");
        Ok(())
    })
}

async fn speed(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
    now: u64,
) -> TestResult<u16> {
    let read = owner.read_movement_equipment(actor, session).await.ok_or("movement read")?;
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    let delta = read.current_delta(&runtime, &states, actor, session).ok_or("equipment delta")?;
    let state = states.get(&runtime, actor, session).ok_or("player state")?;
    spell_state_speed(&runtime, state, actor, session, now, Some(delta), true)
        .ok_or_else(|| "qualified movement speed".into())
}
