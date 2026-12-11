use super::super::fixture::{Harness, id};
use super::TestResult;
use super::support::{
    self, Case, carried_handle, count, count_for_item, item_ref, use_on_carried, wait_inventory,
    with_step_peer,
};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};

#[test]
fn client_e2e_i10_pour_swaps_visible_fluid_subtypes_and_refuses_self() -> TestResult {
    support::scenario(Case::I10)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let vial = "oteryn:item.tibia.i2874";
    let mug = "oteryn:item.tibia.i2880";
    super::super::item_forge_fixtures::support::seed_items(h, &[(90, vial, 1, 0), (91, mug, 1, 0)])
        .await?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_item_fluid_states SELECT item_instance_id,world_id,1,minted_transaction_id FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(id(90).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    let vial = item_ref(owner, vial)?;
    let mug = item_ref(owner, mug)?;
    with_step_peer(owner, admitted, async |mut client| {
        let from = carried_handle(&client, vial)?;
        let to = carried_handle(&client, mug)?;
        let subtype = |inventory: &oteryn_session::CharacterInventory, definition| inventory.entries.iter()
            .find(|item| item.item_definition_ref == definition).map(|item| item.sub_type);
        let before = client.inventory().ok_or("visible fluid containers")?;
        assert_eq!((subtype(before, vial), subtype(before, mug)), (Some(1), Some(0)));
        assert_eq!(use_on_carried(&mut client, from, to).await?, "Use with: completed");
        wait_inventory(&mut client, |inventory| subtype(inventory, mug) == Some(1)).await?;
        let after = client.inventory().ok_or("fluid delta")?.clone();
        assert_eq!(subtype(&after, vial), Some(0));

        tokio::time::sleep(crate::gameplay_transport::map_door::WORLD_USE_WITH_COOLDOWN).await;
        let filled = carried_handle(&client, mug)?;
        assert_eq!(use_on_carried(&mut client, filled, filled).await?, "Use with: nothing to use here");
        assert_eq!(client.inventory(), Some(&after));
        assert_eq!(count_for_item(h, "SELECT fluid_subtype::bigint FROM game_item_fluid_states WHERE item_instance_id=encode($1,'hex')::uuid", 91).await?, 1);
        assert_eq!(count_for_item(h, "SELECT count(*) FROM game_item_fluid_states WHERE item_instance_id=encode($1,'hex')::uuid", 90).await?, 0);
        assert_eq!(count(h, "SELECT count(*) FROM game_item_fluid_transitions").await?, 2);
        Ok(())
    }).await
}
