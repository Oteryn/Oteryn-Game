use super::super::fixture::Harness;
use super::TestResult;
use super::support::{
    self, Case, count, count_for_item, item_ref, use_carried, wait_inventory, with_step_peer,
};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};

#[test]
fn client_e2e_e03_coin_conversion_updates_backpack_and_refuses_short_stack() -> TestResult {
    support::scenario(Case::E03)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    const GOLD: &str = "oteryn:item.tibia.i3031";
    const PLATINUM: &str = "oteryn:item.tibia.i3035";
    const CONVERSIONS: &str = "SELECT count(*) FROM game_coin_exchange_receipts WHERE result=1";
    super::super::item_forge_fixtures::support::seed_items(h, &[(90, GOLD, 100, 0)]).await?;
    let gold = item_ref(owner, GOLD)?;
    let platinum = item_ref(owner, PLATINUM)?;
    with_step_peer(owner, admitted, async |mut client| {
        let inventory = client.inventory().ok_or("initial backpack")?;
        let full = inventory.entries.iter().find(|entry| entry.item_definition_ref == gold && entry.count.get() == 100).ok_or("full gold stack")?.handle;
        let short = inventory.entries.iter().find(|entry| entry.item_definition_ref == gold && entry.count.get() == 5).ok_or("short gold stack")?.handle;
        assert_eq!(use_carried(&mut client, short).await?, "Coin conversion: not possible");
        assert_eq!(client.inventory().ok_or("backpack after refusal")?.entries.iter().find(|entry| entry.handle == short).ok_or("retained gold stack")?.count.get(), 5);
        assert_eq!(count(h, CONVERSIONS).await?, 0);

        assert_eq!(use_carried(&mut client, full).await?, "Coin conversion: 100 gold coins became 1 platinum coin");
        wait_inventory(&mut client, |inventory| inventory.entries.iter().all(|entry| entry.handle != full)).await?;
        let inventory = client.inventory().ok_or("updated backpack")?;
        assert_eq!(inventory.entries.iter().filter(|entry| entry.item_definition_ref == platinum).map(|entry| entry.count.get()).sum::<u32>(), 1);
        assert_eq!(count_for_item(h, "SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid AND lifecycle=1", 72).await?, 5);
        assert_eq!(count(h, "SELECT coalesce(sum(i.quantity),0)::bigint FROM game_item_instances i JOIN game_item_container_entries b USING(item_instance_id) WHERE i.definition_production_key='oteryn:item.tibia.i3035' AND i.lifecycle=1").await?, 1);
        assert_eq!(count(h, CONVERSIONS).await?, 1);
        Ok(())
    }).await
}
