use super::super::fixture::Harness;
use super::TestResult;
use super::support::{
    self, Case, carried_handle, count, item_ref, use_on_carried, wait_inventory, with_step_peer,
};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};

#[test]
fn client_e2e_i11_chocolate_dough_mixes_and_refuses_reversed_inputs() -> TestResult {
    support::scenario(Case::I11)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let dough = "oteryn:item.tibia.i6276";
    let chocolate = "oteryn:item.tibia.i6574";
    let output = "oteryn:item.tibia.i8018";
    super::super::item_forge_fixtures::support::seed_items(
        h,
        &[(90, dough, 1, 0), (91, chocolate, 1, 0)],
    )
    .await?;
    let dough = item_ref(owner, dough)?;
    let chocolate = item_ref(owner, chocolate)?;
    let mixed = item_ref(owner, output)?;
    with_step_peer(owner, admitted, async |mut client| {
        let dough_handle = carried_handle(&client, dough)?;
        let chocolate_handle = carried_handle(&client, chocolate)?;
        let before = client.inventory().ok_or("ingredients")?.clone();
        assert_eq!(use_on_carried(&mut client, chocolate_handle, dough_handle).await?, "Use with: nothing to use here");
        assert_eq!(client.inventory(), Some(&before));
        assert_eq!(count(h, "SELECT count(*) FROM game_item_craft_records").await?, 0);

        tokio::time::sleep(crate::gameplay_transport::map_door::WORLD_USE_WITH_COOLDOWN).await;
        assert_eq!(use_on_carried(&mut client, dough_handle, chocolate_handle).await?, "Use with: completed");
        wait_inventory(&mut client, |inventory| inventory.entries.iter().any(|item| item.item_definition_ref == mixed)).await?;
        let inventory = client.inventory().ok_or("mixed dough")?;
        assert!(inventory.entries.iter().all(|item| ![dough, chocolate].contains(&item.item_definition_ref)));
        assert_eq!(inventory.entries.iter().find(|item| item.item_definition_ref == mixed).ok_or("chocolate dough")?.count.get(), 1);
        assert_eq!(count(h, "SELECT count(*) FROM game_item_craft_records WHERE outputs->0->>'key'='oteryn:item.tibia.i8018' AND outputs->0->>'count'='1'").await?, 1);
        Ok(())
    }).await
}
