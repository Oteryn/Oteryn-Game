use super::super::fixture::Harness;
use super::TestResult;
use super::support::{self, Case, banker, count, item_ref, npc_line, wait_inventory, with_step_peer};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_ui::npc_dialogue::DialoguePanel;

const CONVERSIONS: &str = "SELECT count(*) FROM game_coin_exchange_receipts WHERE result=1";

#[test]
fn client_e2e_e02_banker_exchanges_carried_coins_and_refuses_shortfall() -> TestResult {
    support::scenario(Case::E02)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let npc = banker(owner, admitted).await?;
    let key = "oteryn:item.tibia.i3031";
    super::super::item_forge_fixtures::support::seed_items(h, &[(90, key, 100, 0)]).await?;
    let gold = item_ref(owner, key)?;
    let platinum = item_ref(owner, "oteryn:item.tibia.i3035")?;
    with_step_peer(owner, admitted, async |mut client| {
        let mut panel = DialoguePanel { selected: true, ..Default::default() };
        npc_line(owner, &mut client, &mut panel, npc, "hi").await?;
        assert_eq!(panel.target, Some(npc));
        for (text, expected) in [
            ("change gold", "How many platinum coins would you like to get?"),
            ("1", "So you would like me to change 100 of your gold coins into 1 platinum coins?"),
            ("yes", "Here you are."),
        ] {
            npc_line(owner, &mut client, &mut panel, npc, text).await?;
            assert_eq!(panel.lines, [expected]);
        }
        wait_inventory(&mut client, |inventory| inventory.entries.iter().any(|item| item.item_definition_ref == platinum && item.count.get() == 1)).await?;
        let carried = client.inventory().ok_or("post-exchange backpack")?.clone();
        assert_eq!(carried.entries.iter().filter(|item| item.item_definition_ref == gold).map(|item| item.count.get()).sum::<u32>(), 5);

        for text in ["change gold", "1", "yes"] {
            npc_line(owner, &mut client, &mut panel, npc, text).await?;
        }
        assert_eq!(panel.lines, ["Sorry, you do not have enough gold coins."]);
        assert_eq!(client.inventory(), Some(&carried));
        assert_eq!(count(h, CONVERSIONS).await?, 1);
        assert_eq!(count(h, "SELECT i.quantity FROM game_item_container_entries b JOIN game_item_instances i USING(item_instance_id) WHERE i.definition_production_key='oteryn:item.tibia.i3035'").await?, 1);
        Ok(())
    }).await
}
