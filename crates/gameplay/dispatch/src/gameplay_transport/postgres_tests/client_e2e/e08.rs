use super::super::fixture::{Harness, debug};
use super::TestResult;
use super::support::{
    self, Case, Client, count, count_for_item, runtime, send_command, with_step_peer,
};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_ui::depot_search::{self as ui, DepotSearchPanel};
use runtime::cui3::depot_search::{CAPABILITY_DEPOT_SEARCH_V1, Request, encode_request};
use runtime::server_mechanic::ServerMechanicCommand;

#[test]
fn client_e2e_e08_retrieve_all_updates_custody_and_refuses_empty_retrieval() -> TestResult {
    support::scenario(Case::E08)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    super::depot_search::seed_slivers(h).await?;
    with_step_peer(owner, admitted, async |mut client| {
        let mut panel = DepotSearchPanel {
            selected: client.is_selected(CAPABILITY_DEPOT_SEARCH_V1),
            item_id: 37109,
            ..Default::default()
        };
        let search = ui::search(&mut panel).ok_or("search command")?;
        apply(&mut client, &mut panel, &search).await?;
        assert!(ui::panel_text(&panel).contains("Item 37109: depot 3, stash 0, inbox 0; total 3"));

        let detail = ui::detail(&mut panel).ok_or("detail command")?;
        apply(&mut client, &mut panel, &detail).await?;
        assert!(ui::panel_text(&panel).contains("Selected item tier details"));

        let payload = encode_request(Request::Retrieve { client_id: panel.item_id, all: true }).map_err(debug)?;
        let retrieve = ui::request(&mut panel, ui::command(payload)).ok_or("retrieve all command")?;
        apply(&mut client, &mut panel, &retrieve).await?;
        assert!(ui::panel_text(&panel).contains("Result: Items retrieved\nRetrieved: 3"));
        assert_eq!(count(h, "SELECT count(*) FROM game_item_character_depot_locations").await?, 0);
        assert_eq!(count_for_item(h, "SELECT count(*) FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid", 90).await?, 1);

        let retrieve = ui::request(&mut panel, retrieve).ok_or("second retrieve all command")?;
        apply(&mut client, &mut panel, &retrieve).await?;
        assert!(ui::panel_text(&panel).contains("Result: No matching items in depot, stash or inbox\nRetrieved: 0"));
        assert_eq!(count_for_item(h, "SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid AND lifecycle=1", 90).await?, 3);
        assert_eq!(count(h, "SELECT count(*) FROM game_item_loop_move_receipts").await?, 1);
        Ok(())
    }).await
}

async fn apply(
    client: &mut Client,
    panel: &mut DepotSearchPanel,
    command: &ServerMechanicCommand,
) -> TestResult {
    ui::apply_result(panel, &send_command(client, command).await?);
    Ok(())
}
