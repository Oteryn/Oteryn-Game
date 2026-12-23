use super::super::fixture::Harness;
use super::TestResult;
use super::support::{
    self, Case, carried_handle, count, item_ref, use_on_carried, wait_inventory, with_step_peer,
};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};

#[test]
fn client_e2e_i19_enchanted_gem_changes_weapon_and_refuses_invalid_target() -> TestResult {
    support::scenario(Case::I19)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let gem = "oteryn:item.tibia.i676";
    // Weapon enchanting was retired in 11.40: an enchanted gem still turns the
    // rainbow shield into its fiery form.
    let shield = "oteryn:item.tibia.i8077";
    let output = "oteryn:item.tibia.i8078";
    super::super::item_forge_fixtures::support::seed_items(
        h,
        &[(90, gem, 1, 0), (91, shield, 1, 0)],
    )
    .await?;
    let gem = item_ref(owner, gem)?;
    let shield = item_ref(owner, shield)?;
    let enchanted = item_ref(owner, output)?;
    let gold = item_ref(owner, "oteryn:item.tibia.i3031")?;
    with_step_peer(owner, admitted, async |mut client| {
        let source = carried_handle(&client, gem)?;
        let invalid = carried_handle(&client, gold)?;
        let target = carried_handle(&client, shield)?;
        let before = client.inventory().ok_or("enchanting ingredients")?.clone();
        assert_eq!(use_on_carried(&mut client, source, invalid).await?, "Use with: nothing to use here");
        assert_eq!(client.inventory(), Some(&before));
        assert_eq!(count(h, "SELECT count(*) FROM game_item_craft_records").await?, 0);

        tokio::time::sleep(crate::gameplay_transport::map_door::WORLD_USE_WITH_COOLDOWN).await;
        assert_eq!(use_on_carried(&mut client, source, target).await?, "Use with: completed");
        wait_inventory(&mut client, |inventory| inventory.entries.iter().any(|item| item.item_definition_ref == enchanted)).await?;
        let inventory = client.inventory().ok_or("enchanted inventory")?;
        assert!(inventory.entries.iter().all(|item| ![gem, shield].contains(&item.item_definition_ref)));
        assert_eq!(count(h, "SELECT count(*) FROM game_item_instances i JOIN game_spell_item_temporal_schedules s USING(item_instance_id) WHERE i.definition_production_key='oteryn:item.tibia.i8078' AND i.lifecycle=1 AND i.quantity=1 AND s.duration_millis=900000 AND s.target_production_key='oteryn:item.tibia.i8077'").await?, 1);
        assert_eq!(count(h, "SELECT count(*) FROM game_item_craft_records").await?, 1);
        Ok(())
    }).await
}
