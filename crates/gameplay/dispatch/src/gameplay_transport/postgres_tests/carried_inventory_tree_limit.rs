use super::fixture::{Harness, debug, id, run};
use super::{TestResult, prepare_current_session};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::item_loop_move::ITEM_LOOP_TREE_ITEMS_MAX;
use crate::durability::item_use::ItemUseError;
use crate::foundation::GameSessionId;
use sqlx::types::Uuid;

#[test]
fn carried_inventory_matches_sql_descendant_limit_through_one_over() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("carried-tree-limit", || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "carried_tree_limit", true, false).await?;
            prepare_current_session(&h).await?;
            super::item_look_fixtures::seed_main_backpack(&h, &[]).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
            let session = GameSessionId::decode(&id(50)).map_err(debug)?;
            let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(session).await?;
            let fence = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
            let character = Uuid::from_bytes(id(41));

            for descendants in 0..=ITEM_LOOP_TREE_ITEMS_MAX + 1 {
                if descendants > 0 {
                    add_descendant(&h, character, descendants).await?;
                }
                let sql_count: i64 = sqlx::query_scalar("SELECT game_item_loop_tree_size($1)")
                    .bind(character).fetch_one(&h.pool).await?;
                assert_eq!(sql_count, descendants);

                let result = h.root.read_item_use_inventory(&authority, &h.node, fence).await;
                if descendants <= ITEM_LOOP_TREE_ITEMS_MAX {
                    let inventory = result.map_err(|error| format!("carried read at {descendants} descendants: {error:?}"))?;
                    let bag = inventory.backpack.ok_or("main backpack")?;
                    assert_eq!(bag.backpack.item_instance_id, id(70));
                    assert_eq!(bag.entries.len(), usize::try_from(descendants.min(20))?);
                    assert_eq!(bag.entries.len() + inventory.nested.len(), usize::try_from(sql_count)?);
                } else {
                    assert!(matches!(result, Err(ItemUseError::StaleState)), "{result:?}");
                }
            }

            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })
}

async fn add_descendant(h: &Harness, character: Uuid, number: i64) -> TestResult {
    let uid = |number: i64| {
        let mut bytes = id(120);
        bytes[8..].copy_from_slice(&number.to_be_bytes());
        bytes[8] |= 0x80;
        Uuid::from_bytes(bytes)
    };
    let parent_index = (number - 1) / 20;
    let ordinal = (number - 1) % 20 + 1;
    let item = uid(number);
    let world = Uuid::from_bytes(id(42));
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO game_item_instances(item_instance_id, world_id, definition_family,
            definition_production_key, definition_revision_ref, quantity, lifecycle, minted_transaction_id)
         VALUES ($1, $2, 'Item', 'oteryn:item.tibia.i2854', 'definition-r1', 1, 1, $1)",
    ).bind(item).bind(world).execute(&mut *tx).await?;
    if parent_index == 0 {
        sqlx::query(
            "INSERT INTO game_item_container_entries(item_instance_id, world_id, parent_item_instance_id,
                placement_ordinal, placed_transaction_id, character_id)
             VALUES ($1, $2, $3, $4, $1, $5)",
        ).bind(item).bind(world).bind(Uuid::from_bytes(id(70))).bind(ordinal).bind(character)
            .execute(&mut *tx).await?;
    } else {
        sqlx::query(
            "INSERT INTO game_item_nested_entries(item_instance_id, world_id, parent_item_instance_id,
                placement_ordinal, placed_transaction_id)
             VALUES ($1, $2, $3, $4, $1)",
        ).bind(item).bind(world).bind(uid(parent_index)).bind(ordinal).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}
