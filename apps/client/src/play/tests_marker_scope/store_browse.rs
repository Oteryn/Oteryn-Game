use super::*;
use crate::play::capture_test_support::Error;
use oteryn_client_runtime::{
    cui3::store::browse,
    server_mechanic::{CommandStatus, ServerMechanicResponse},
};

#[test]
fn cyclo5_store_refused_query_keeps_next_bound_to_the_displayed_page() -> Result<(), Error> {
    let (link, mut commands, outbox) = play_channel();
    let mut read_query = || -> Result<browse::Query, Error> {
        let PlayCommand::ServerMechanic(request) = commands.try_recv()? else {
            return Err("expected Store browse command".into());
        };
        assert_eq!(request.command_type, browse::COMMAND_TYPE);
        browse::Query::decode(&request.payload).map_err(|error| format!("{error:?}").into())
    };
    let reply = |status, payload| {
        outbox.store_result(&ServerMechanicResponse {
            command_id: 1,
            server_sequence: 1,
            status,
            payload,
        });
    };

    outbox.store_initialize(true, false);
    link.store_set_open(true);
    let first_query = read_query()?;
    let first_page = browse::Page {
        categories: vec![],
        products: vec![],
        next: "featured-next".into(),
        total: 0,
        transferable: 0,
        transferable_known: true,
    };
    let encoded = first_page.encode().map_err(|error| format!("{error:?}"))?;
    reply(CommandStatus::Accepted, encoded);

    for (category, sort, status) in [
        ("cosmetics", first_query.sort, CommandStatus::Rejected),
        (first_query.category.as_str(), 1, CommandStatus::Rejected),
        ("cosmetics", 1, CommandStatus::Accepted),
    ] {
        link.store_browse(category, "outfit", sort, 0);
        let proposed = read_query()?;
        assert_eq!(
            (proposed.category.as_str(), proposed.sort),
            (category, sort)
        );
        assert_eq!(proposed.search, "outfit");
        assert!(proposed.cursor.is_empty());
        // In the Accepted case an empty payload cannot decode to a page.
        reply(status, Vec::new());

        let shown = link.store_panel().browser;
        assert_eq!(shown.page.as_ref(), Some(&first_page));
        link.store_browse(&shown.category, &shown.search, shown.sort, 1);
        let next = read_query()?;
        assert_eq!(next.cursor, first_page.next);
        assert_eq!(
            (next.category, next.search, next.sort),
            (
                first_query.category.clone(),
                first_query.search.clone(),
                first_query.sort
            ),
            "Next must use the query that issued the displayed cursor"
        );
        reply(CommandStatus::Rejected, Vec::new());
    }

    link.store_browse("cosmetics", "outfit", 1, 0);
    let proposed = read_query()?;
    let replacement = browse::Page {
        next: "cosmetics-next".into(),
        ..first_page
    };
    let encoded = replacement.encode().map_err(|error| format!("{error:?}"))?;
    reply(CommandStatus::Accepted, encoded);
    let shown = link.store_panel().browser;
    assert_eq!(shown.page, Some(replacement));
    assert_eq!(
        (shown.category, shown.search, shown.sort),
        (proposed.category, proposed.search, proposed.sort)
    );
    Ok(())
}
