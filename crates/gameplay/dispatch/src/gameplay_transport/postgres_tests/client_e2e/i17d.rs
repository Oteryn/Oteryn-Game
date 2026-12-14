use super::super::fixture::Harness;
use super::super::srx3_native_source_cast_fixtures::NativeOwnerClock;
use super::TestResult;
use super::support::{self, Case, count, equip_for_player, item_ref, play_selected, runtime};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};

use super::super::client_e2e_combat_wait as combat_wait;

#[test]
fn client_e2e_i17d_ring_equips_and_refuses_while_jewelry_cools_down() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    support::scenario(Case::I17d)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let ring = "oteryn:item.tibia.i3051";
    // Admit the equip before probing the jewelry cooldown.
    support::seed_build(h, "knight", 0).await?;
    super::super::item_forge_fixtures::support::seed_items(
        h,
        &[(90, ring, 1, 0), (91, ring, 1, 0)],
    )
    .await?;
    let definition = item_ref(owner, ring)?;
    let active = item_ref(owner, "oteryn:item.tibia.i3088")?;
    play_selected(owner, admitted, async |mut client| {
        // Hold the owner clock fixed across both requests, regardless of PostgreSQL latency.
        let clock = NativeOwnerClock::new(owner);
        let now = owner.owner_now().get();
        clock.set(now);
        assert_eq!(equip_for_player(&mut client, definition).await?, "Equipment updated");
        combat_wait::for_client_state(&mut client, "equipped ring", |client| {
            client.inventory().is_some_and(|inventory| inventory.equipment.len() == 1)
        }).await?;
        let equipped = client.inventory().ok_or("equipped ring")?.clone();
        assert_eq!(equipped.equipment[0].slot, runtime::equipment::EquipmentSlot::Ring);
        assert_eq!(equipped.equipment[0].item.item_definition_ref, active);
        assert_eq!(equipped.entries.iter().filter(|item| item.item_definition_ref == definition).count(), 1);

        assert_eq!(equip_for_player(&mut client, definition).await?, "The server refused the equip action");
        assert_eq!(client.inventory(), Some(&equipped));
        assert_eq!(count(h, "SELECT count(*) FROM game_character_equipment_slots s JOIN game_item_instances i USING(item_instance_id) WHERE s.slot=8 AND i.definition_production_key='oteryn:item.tibia.i3051'").await?, 1);
        assert_eq!(count(h, "SELECT count(*) FROM game_item_container_entries s JOIN game_item_instances i USING(item_instance_id) WHERE i.definition_production_key='oteryn:item.tibia.i3051'").await?, 1);
        assert_eq!(count(h, "SELECT count(*) FROM game_character_equipment_receipts").await?, 1);
        Ok(())
    }).await
}
