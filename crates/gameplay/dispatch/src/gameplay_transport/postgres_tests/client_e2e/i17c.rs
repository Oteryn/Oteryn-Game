use super::super::fixture::{Harness, id};
use super::TestResult;
use super::support::{
    self, Case, count_for_item, equip_for_player, item_ref, runtime, wait_inventory, wait_views,
    with_step_peer,
};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use runtime::container_tree::{ContainerViewIntent, feedback, send};

#[test]
fn client_e2e_i17c_hotkey_routes_ammo_to_quiver_and_refuses_missing_stack() -> TestResult {
    support::scenario(Case::I17c)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let arrow = "oteryn:item.tibia.i3447";
    let quiver = "oteryn:item.tibia.i35562";
    super::super::item_forge_fixtures::support::seed_items(
        h,
        &[(90, arrow, 20, 0), (91, quiver, 1, 0)],
    )
    .await?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(91).as_slice())
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO game_character_equipment_slots(character_id,slot,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,6,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($2,'hex')::uuid)")
        .bind(id(41).as_slice()).bind(id(91).as_slice()).bind(id(42).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;

    let definition = item_ref(owner, arrow)?;
    let quiver_definition = item_ref(owner, quiver)?;
    with_step_peer(owner, admitted, async |mut client| {
        let slots = &client.inventory().ok_or("equipped inventory")?.equipment;
        let worn = slots.iter().find(|entry| entry.item.item_definition_ref == quiver_definition).ok_or("worn quiver")?.item.handle;
        assert_eq!(feedback(send(&mut client, ContainerViewIntent::Open { handle: worn, replace_view: None }).await?), "Opened");
        let empty = wait_views(&mut client, |views| views.views.iter().any(|view| view.container_handle == worn)).await?;
        assert!(empty.views[0].entries.is_empty());

        assert_eq!(equip_for_player(&mut client, definition).await?, "Equipment updated");
        let loaded = wait_views(&mut client, |views| views.views.iter().any(|view| view.container_handle == worn && !view.entries.is_empty())).await?;
        assert_eq!(loaded.views[0].entries.len(), 1);
        let item = loaded.views[0].entries[0];
        assert_eq!((item.item_definition_ref, item.count.get()), (definition, 20));
        wait_inventory(&mut client, |inventory| inventory.entries.iter().all(|entry| entry.item_definition_ref != definition)).await?;

        assert_eq!(equip_for_player(&mut client, definition).await?, "The item revision is stale; inspect the item again");
        assert_eq!(client.container_views(), Some(&loaded));
        let quantity: i64 = sqlx::query_scalar("SELECT i.quantity FROM game_item_nested_entries n JOIN game_item_instances i USING(item_instance_id) WHERE n.parent_item_instance_id=encode($1,'hex')::uuid AND n.item_instance_id=encode($2,'hex')::uuid")
            .bind(id(91).as_slice()).bind(id(90).as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(quantity, 20);
        assert_eq!(count_for_item(h, "SELECT count(*) FROM game_character_equipment_slots WHERE item_instance_id=encode($1,'hex')::uuid AND slot=6", 91).await?, 1);
        Ok(())
    }).await
}
