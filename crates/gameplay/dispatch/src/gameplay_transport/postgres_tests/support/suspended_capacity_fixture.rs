use super::{TestResult, debug, id};
use crate::durability::imbuement::{ImbuementCheckpoint, ImbuementElapsed};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_transfer::ItemWeightLookup;
use crate::gameplay_transport::{
    ComposedFreshAdmission, connection::AdmittedSession, item_ref_admission::NativeItemWeights,
};
use std::time::Duration;

pub(super) async fn suspend(
    pool: &sqlx::PgPool,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    fill: bool,
) -> TestResult {
    let checkpoint = prepare(pool, owner, admitted, fill).await?;
    owner.seed_pending_imbuement_for_test(admitted.game_session_id, checkpoint);
    Ok(())
}

pub(super) async fn prepare(
    pool: &sqlx::PgPool,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    fill: bool,
) -> TestResult<ImbuementCheckpoint> {
    let fence = admitted.item_fence.ok_or("item fence")?;
    let character = fence.character_id.as_bytes().as_slice();
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE game_character_progression_state SET level=1 WHERE character_id=encode($1,'hex')::uuid")
        .bind(character).execute(&mut *tx).await?;
    let (item, occurrence): (String, String) = sqlx::query_as(
        "INSERT INTO game_item_imbuements(item_instance_id,slot,category,imbuement_key,imbuement_revision,tier,remaining_ms,applying_occurrence_id,applying_transaction_id)
         SELECT item_instance_id,0,8,'oteryn:imbuement.featherweight','r1',3,1,game_character_uuid_v7(),game_character_uuid_v7()
         FROM game_item_container_slots WHERE character_id=encode($1,'hex')::uuid
         RETURNING item_instance_id::text,applying_occurrence_id::text"
    ).bind(character).fetch_one(&mut *tx).await?;
    tx.commit().await?;
    if fill {
        let native = owner
            .active_generation
            .and_then(|g| g.native_gameplay())
            .ok_or("native items")?;
        let weights = NativeItemWeights(native);
        let house = owner.resident_origin(admitted).await;
        // The serving connection's cadence shares the one durability holder. This direct read
        // has no command retry, so a refused checkout is repeated at the holder's return.
        let (boosted, carried) = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                match owner
                    .root
                    .read_inventory_capacity(owner.character, owner.holder, fence, house, &weights)
                    .await
                {
                    Err(error) if error.is_holder_unavailable() => {}
                    result => return result.map_err(debug),
                }
                let now = tokio::time::Instant::now();
                owner
                    .root
                    .wait_holder_retry(now, now + Duration::from_millis(25))
                    .await;
            }
        })
        .await??
        .ok_or("fenced capacity")?;
        // Tier 3 adds floor(15% of base). Solve for the original centi-ounce capacity.
        let base = (boosted * 100).div_ceil(115);
        assert_eq!(boosted, base + base * 15 / 100);
        let mut remaining = base
            .checked_sub(carried)
            .ok_or("test inventory already overweight")?;
        let mut tx = pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        // Arrows take most of the rest after the armors: coins alone would need more
        // stacks than the backpack has slots, and a full backpack hides the weight refusal.
        for (key, max_stack) in [
            ("oteryn:item.tibia.i3357", 1),
            ("oteryn:item.tibia.i3447", 100),
            ("oteryn:item.tibia.i3031", 100),
        ] {
            let weight = u64::from(
                weights
                    .weight_of(&TypedDefinitionRef {
                        family: "Item".into(),
                        production_key: key.into(),
                        revision_ref: "definition-r1".into(),
                    })
                    .map_err(debug)?,
            );
            while remaining >= weight {
                let count = (remaining / weight).min(max_stack);
                let item = sqlx::query_scalar::<_, String>(
                    "INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
                     VALUES(game_character_uuid_v7(),encode($1,'hex')::uuid,'Item',$2,'definition-r1',$3,1,game_character_uuid_v7()) RETURNING item_instance_id::text"
                ).bind(id(42).as_slice()).bind(key).bind(i64::try_from(count)?).fetch_one(&mut *tx).await?;
                sqlx::query(
                    "INSERT INTO game_item_container_entries(character_id,world_id,parent_item_instance_id,item_instance_id,placement_ordinal,placed_transaction_id)
                     SELECT s.character_id,s.world_id,s.item_instance_id,$2::uuid,
                            (SELECT coalesce(max(e.placement_ordinal),0)+1 FROM game_item_container_entries e WHERE e.character_id=s.character_id),
                            game_character_uuid_v7()
                     FROM game_item_container_slots s WHERE s.character_id=encode($1,'hex')::uuid"
                ).bind(character).bind(item).execute(&mut *tx).await?;
                remaining -= count * weight;
            }
        }
        tx.commit().await?;
    }
    Ok(ImbuementCheckpoint {
        transaction_id: id(249),
        changes: vec![ImbuementElapsed {
            item,
            occurrence,
            before_ms: 1,
            after_ms: 0,
        }],
    })
}
