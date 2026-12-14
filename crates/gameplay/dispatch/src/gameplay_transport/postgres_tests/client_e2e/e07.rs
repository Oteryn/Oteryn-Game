use super::super::fixture::Harness;
use super::TestResult;
use super::support::{self, Case, Client, count, runtime, with_step_peer};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_ui::stash::{Intent, StashPanel, apply_result, request};
use runtime::stash::{send, stash::CAPABILITY_STASH_V1};

const COIN: &str = "oteryn:item.tibia.i3028";

#[test]
fn client_e2e_e07_stow_and_chosen_withdraw_refuses_excess() -> TestResult {
    support::scenario(Case::E07)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    super::super::item_forge_fixtures::support::seed_items(h, &[(90, COIN, 100, 0)]).await?;
    with_step_peer(owner, admitted, async |mut client| {
        let inventory = runtime::inventory::initial(&client).ok_or("carried inventory")?;
        let item = inventory.entries.iter().find(|item| item.count.get() == 100).ok_or("stow stack")?;
        let mut panel = StashPanel {
            selected: client.is_selected(CAPABILITY_STASH_V1),
            carried: runtime::inventory::rows(&inventory),
            ..Default::default()
        };
        apply(&mut client, &mut panel, Intent::Refresh).await?;
        assert!(panel.rows.is_empty());
        assert_eq!(panel.feedback, None);
        apply(&mut client, &mut panel, Intent::Stow(item.handle)).await?;
        assert_eq!(panel.feedback.as_deref(), Some("Stowed 100 objects."));
        assert_eq!(panel.rows.len(), 1);
        assert_eq!((panel.rows[0].definition_key.as_str(), panel.rows[0].quantity), (COIN, 100));
        assert_eq!(quantity(h).await?, 100);

        apply(&mut client, &mut panel, Intent::Withdraw { row: 0, amount: 101 }).await?;
        assert_eq!(panel.feedback.as_deref(), Some("You do not have enough items in your stash."));
        assert_eq!(panel.rows[0].quantity, 100);
        assert_eq!(quantity(h).await?, 100);

        apply(&mut client, &mut panel, Intent::Withdraw { row: 0, amount: 37 }).await?;
        assert_eq!(panel.feedback, None);
        assert_eq!(panel.rows[0].quantity, 63);
        assert_eq!(quantity(h).await?, 63);
        assert_eq!(count(h, "SELECT count(*) FROM game_character_stash_entries WHERE definition_key='oteryn:item.tibia.i3028'").await?, 2);
        Ok(())
    }).await
}

async fn apply(client: &mut Client, panel: &mut StashPanel, intent: Intent) -> TestResult {
    let command = request(panel, intent).ok_or("stash command")?;
    apply_result(panel, &send(client, &command).await?);
    Ok(())
}

async fn quantity(h: &Harness) -> TestResult<i64> {
    count(h, "SELECT quantity FROM game_character_stash_balances WHERE definition_key='oteryn:item.tibia.i3028'").await
}
