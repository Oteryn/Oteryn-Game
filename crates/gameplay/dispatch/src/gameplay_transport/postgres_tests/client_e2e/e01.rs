use super::super::client_e2e_combat_wait as client_wait;
use super::super::fixture::Harness;
use super::TestResult;
use super::support::{
    self, Case, banker, count, count_for_item, item_ref, npc_line,
};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_ui::npc_dialogue::DialoguePanel;

const GOLD: &str = "oteryn:item.tibia.i3031";
const GOLD_INSTANCE: u8 = 72;

#[test]
fn client_e2e_e01_bank_dialogue_deposits_and_refuses_zero_amount() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    support::scenario(Case::E01)
}

pub(super) async fn seed_coins(h: &Harness) -> TestResult {
    super::super::item_look_fixtures::seed_character_backpack(h, 41, GOLD_INSTANCE - 1, &[(GOLD, 5)])
        .await
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let npc = banker(owner, admitted).await?;
    let gold = item_ref(owner, GOLD)?;
    super::super::client_e2e_runtime::play(owner, admitted, async |mut client| {
        let mut panel = DialoguePanel { selected: true, ..Default::default() };
        npc_line(owner, &mut client, &mut panel, npc, "hi").await?;
        assert_eq!(panel.target, Some(npc));
        npc_line(owner, &mut client, &mut panel, npc, "deposit 0").await?;
        assert_eq!(panel.lines, ["You do not have enough gold."]);
        assert_eq!(count(h, "SELECT count(*) FROM game_account_bank_entries").await?, 0);

        npc_line(owner, &mut client, &mut panel, npc, "deposit 3").await?;
        assert_eq!(panel.lines, ["Do you want to deposit 3 gold?"]);
        npc_line(owner, &mut client, &mut panel, npc, "yes").await?;
        assert_eq!(panel.lines, ["You have deposited 3 gold."]);
        client_wait::for_client_state(&mut client, "bank deposit inventory", |client| {
            client.inventory().is_some_and(|inventory| {
                inventory.entries.iter().any(|item| item.item_definition_ref == gold && item.count.get() == 2)
            })
        }).await?;
        assert_eq!(count(h, "SELECT balance FROM game_account_bank_balances").await?, 3);
        assert_eq!(count_for_item(h, "SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid", GOLD_INSTANCE).await?, 2);
        assert_eq!(count(h, "SELECT count(*) FROM game_account_bank_entries WHERE amount=3 AND balance_after=3").await?, 1);
        Ok(())
    }).await
}
