use oteryn_client_runtime::cui3::depot_search::{self as wire, Request};
use oteryn_client_runtime::server_mechanic::{CommandStatus, ServerMechanicResponse};
use oteryn_client_ui::depot_search::{
    DepotSearchPanel, apply_result, command, panel_text, request, search,
};

// Reply payloads captured from the PostgreSQL dispatch case
// depot_search_reports_no_room_and_preserves_all_instances.
const SEARCH_RESULT: &[u8] = &[
    8, 1, 26, 16, 8, 245, 161, 2, 16, 3, 24, 0, 32, 2, 42, 4, 8, 0, 16, 5,
];
const CAPACITY_REFUSAL: &[u8] = &[8, 4];

fn accepted(command_id: u64, payload: &[u8]) -> ServerMechanicResponse {
    ServerMechanicResponse {
        command_id,
        status: CommandStatus::Accepted,
        server_sequence: command_id,
        payload: payload.to_vec(),
    }
}

#[test]
fn depot_search_capacity_refusal_keeps_mixed_counts_and_retrieve_available()
-> Result<(), Box<dyn std::error::Error>> {
    let mut panel = DepotSearchPanel {
        selected: true,
        item_id: 37109,
        ..Default::default()
    };
    search(&mut panel).ok_or("search command was disabled")?;
    apply_result(&mut panel, &accepted(1, SEARCH_RESULT));
    let rows = panel.reply.as_ref().ok_or("search reply")?.results.clone();
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(
        (row.client_id, row.depot, row.stash, row.inbox),
        (37109, 3, 0, 2)
    );

    let retrieve = command(
        wire::encode_request(Request::Retrieve {
            client_id: 37109,
            all: true,
        })
        .map_err(|error| format!("{error:?}"))?,
    );
    request(&mut panel, retrieve.clone()).ok_or("retrieve was disabled")?;
    assert!(panel.pending);
    apply_result(&mut panel, &accepted(2, CAPACITY_REFUSAL));
    assert!(panel.selected);
    assert!(!panel.pending);
    let reply = panel.reply.as_ref().ok_or("capacity refusal reply")?;
    assert_eq!(reply.retrieved, 0);
    assert_eq!(reply.results, rows);
    let text = panel_text(&panel);
    assert!(text.contains("Not enough inventory room to retrieve the items"));
    assert!(text.contains("depot 3, stash 0, inbox 2; total 5"));
    assert!(request(&mut panel, retrieve).is_some());
    Ok(())
}
