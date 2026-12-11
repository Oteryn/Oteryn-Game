use super::fixture::{Harness, debug};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::{TestResult, id, prepare_current_session};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{GameSessionId, WorldId};
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;

#[test]
fn featherweight_imbuement_raises_capacity() -> TestResult {
    run_async(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "featherweight", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
        let session = GameSessionId::decode(&id(50)).map_err(debug)?;
        let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(session)
            .await?;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
        super::item_look_fixtures::seed_main_backpack(&h, &[]).await?;
        let (controller, _) = super::death_ml_loss_composed::production_generation_with_pin(
            WorldId::decode(&id(42)).map_err(debug)?,
            "content-1",
        )?;
        let weights = NativeItemWeights(
            controller.active().and_then(|a| a.native_gameplay()).ok_or("native gameplay")?,
        );
        let capacity = async || -> TestResult<(u64, u64)> {
            h.root.read_inventory_capacity(&authority, &h.node, fence, None, &weights)
                .await
                .map_err(debug)?
                .ok_or_else(|| "fenced inventory capacity".into())
        };
        let (base, carried) = capacity().await?;
        assert!(base > 0);

        let catalogue: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../../rulesets/items/imbuements/catalogue.json"
        ))?;
        let featherweight = catalogue["definitions"].as_array().ok_or("imbuement catalogue")?
            .iter().find(|definition| definition["candidate_key"] == "featherweight")
            .ok_or("Featherweight definition")?;
        for tier in 1_i16..=3 {
            let bps = featherweight["tiers"][usize::try_from(tier - 1)?]["effect"]["increase_bps"]
                .as_u64().ok_or("Featherweight capacity bonus")?;
            let mut tx = h.pool.begin().await?;
            // Seed the lifetime here. Capacity itself is read through the durable owner.
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx).await?;
            sqlx::query(
                "INSERT INTO game_item_imbuements(item_instance_id,slot,category,imbuement_key,imbuement_revision,tier,remaining_ms,applying_occurrence_id,applying_transaction_id) \
                 VALUES(encode($1,'hex')::uuid,0,8,'oteryn:imbuement.featherweight','r1',$2,1,game_character_uuid_v7(),game_character_uuid_v7()) \
                 ON CONFLICT (item_instance_id,slot) DO UPDATE SET tier=EXCLUDED.tier",
            )
            .bind(id(70).as_slice()).bind(tier).execute(&mut *tx).await?;
            tx.commit().await?;
            assert_eq!(capacity().await?, (base + base * bps / 10_000, carried), "tier {tier}");
        }
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx).await?;
        sqlx::query("UPDATE game_item_imbuements SET remaining_ms=0 WHERE item_instance_id=encode($1,'hex')::uuid")
            .bind(id(70).as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;
        assert_eq!(capacity().await?, (base, carried), "expired Featherweight");
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
