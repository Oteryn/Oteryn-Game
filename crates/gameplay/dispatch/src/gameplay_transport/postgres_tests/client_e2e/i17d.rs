use super::super::fixture::Harness;
use super::TestResult;
use super::support::{
    self, Case, count, equip_for_player, item_ref, runtime, wait_inventory, with_step_peer,
};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use std::sync::atomic::Ordering;

#[test]
fn client_e2e_i17d_ring_equips_and_refuses_while_jewelry_cools_down() -> TestResult {
    support::scenario(Case::I17d)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let ring = "oteryn:item.tibia.i3051";
    super::super::item_forge_fixtures::support::seed_items(
        h,
        &[(90, ring, 1, 0), (91, ring, 1, 0)],
    )
    .await?;
    let definition = item_ref(owner, ring)?;
    with_step_peer(owner, admitted, async |mut client| {
        // Hold the owner clock fixed across both requests, regardless of PostgreSQL latency.
        owner.states.test_owner_time.store(owner.owner_now().get() + 1, Ordering::Relaxed);
        assert_eq!(equip_for_player(&mut client, definition).await?, "Equipment updated");
        wait_inventory(&mut client, |inventory| inventory.equipment.len() == 1).await?;
        let equipped = client.inventory().ok_or("equipped ring")?.clone();
        assert_eq!(equipped.equipment[0].slot, runtime::equipment::EquipmentSlot::Ring);
        assert_eq!(equipped.entries.iter().filter(|item| item.item_definition_ref == definition).count(), 1);

        assert_eq!(equip_for_player(&mut client, definition).await?, "The server refused the equip action");
        assert_eq!(client.inventory(), Some(&equipped));
        assert_eq!(count(h, "SELECT count(*) FROM game_character_equipment_slots s JOIN game_item_instances i USING(item_instance_id) WHERE s.slot=8 AND i.definition_production_key='oteryn:item.tibia.i3088'").await?, 1);
        assert_eq!(count(h, "SELECT count(*) FROM game_item_container_entries s JOIN game_item_instances i USING(item_instance_id) WHERE i.definition_production_key='oteryn:item.tibia.i3051'").await?, 1);
        assert_eq!(count(h, "SELECT count(*) FROM game_character_equipment_receipts").await?, 1);
        Ok(())
    }).await
}
