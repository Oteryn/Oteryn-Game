use super::super::fixture::Harness;
use super::TestResult;
use super::support::{
    self, Case, count_for_item, equip_for_player, item_ref, runtime, wait_inventory, with_step_peer,
};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};

#[test]
fn client_e2e_i17a_hotkey_equips_by_definition_and_refuses_missing_copy() -> TestResult {
    support::scenario(Case::I17a)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let helmet = "oteryn:item.tibia.i3355";
    super::super::item_forge_fixtures::support::seed_items(h, &[(90, helmet, 1, 0)]).await?;
    let equipped = item_ref(owner, helmet)?;
    let missing = item_ref(owner, "oteryn:item.tibia.i3264")?;
    with_step_peer(owner, admitted, async |mut client| {
        assert_eq!(equip_for_player(&mut client, equipped).await?, "Equipment updated");
        wait_inventory(&mut client, |inventory| inventory.equipment.len() == 1).await?;
        let inventory = client.inventory().ok_or("equipped inventory")?.clone();
        let head = &inventory.equipment[0];
        assert_eq!(head.slot, runtime::equipment::EquipmentSlot::Head);
        assert_eq!(head.item.item_definition_ref, equipped);
        assert!(inventory.entries.iter().all(|item| item.item_definition_ref != equipped));

        assert_eq!(equip_for_player(&mut client, missing).await?, "The item revision is stale; inspect the item again");
        assert_eq!(client.inventory(), Some(&inventory));
        assert_eq!(count_for_item(h, "SELECT count(*) FROM game_character_equipment_slots WHERE item_instance_id=encode($1,'hex')::uuid AND slot=1", 90).await?, 1);
        Ok(())
    }).await
}
