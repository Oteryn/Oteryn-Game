use super::super::fixture::Harness;
use super::TestResult;
use super::support::{
    self, Case, count, count_for_item, equip_for_player, item_ref, wait_inventory, with_step_peer,
};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};

#[test]
fn client_e2e_i17b_toggle_returns_worn_item_and_refuses_full_backpack() -> TestResult {
    support::scenario(Case::I17b)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    use super::super::item_forge_fixtures::support::seed_items;

    let sword = "oteryn:item.tibia.i3264";
    seed_items(h, &[(90, sword, 1, 0)]).await?;
    let definition = item_ref(owner, sword)?;
    with_step_peer(owner, admitted, async |mut client| {
        assert_eq!(equip_for_player(&mut client, definition).await?, "Equipment updated");
        wait_inventory(&mut client, |inventory| inventory.equipment.len() == 1).await?;
        let filler: Vec<_> = (100..119).map(|seed| (seed, "oteryn:item.tibia.i3577", 1, 0)).collect();
        seed_items(h, &filler).await?;
        assert_eq!(equip_for_player(&mut client, definition).await?, "There is not enough room");
        let still_worn = client.inventory().ok_or("inventory after refusal")?;
        assert_eq!(still_worn.equipment.len(), 1);
        assert_eq!(still_worn.equipment[0].item.item_definition_ref, definition);
        assert_eq!(count_for_item(h, "SELECT count(*) FROM game_character_equipment_slots WHERE item_instance_id=encode($1,'hex')::uuid", 90).await?, 1);

        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
        assert_eq!(sqlx::query("DELETE FROM game_item_container_entries e USING game_item_instances i WHERE i.item_instance_id=e.item_instance_id AND i.definition_production_key='oteryn:item.tibia.i3577'")
            .execute(&mut *tx).await?.rows_affected(), 19);
        tx.commit().await?;

        assert_eq!(equip_for_player(&mut client, definition).await?, "Equipment updated");
        wait_inventory(&mut client, |inventory| inventory.equipment.is_empty() && inventory.entries.iter().any(|item| item.item_definition_ref == definition)).await?;
        assert_eq!(count(h, "SELECT count(*) FROM game_character_equipment_slots").await?, 0);
        assert_eq!(count_for_item(h, "SELECT count(*) FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid", 90).await?, 1);
        Ok(())
    }).await
}
