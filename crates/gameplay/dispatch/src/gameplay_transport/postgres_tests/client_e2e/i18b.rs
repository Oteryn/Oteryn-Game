use super::super::browse_field_fixtures::{Case, FIELD, run_with_client};
use super::TestResult;
use super::support::{
    browse_open, count, count_for_item, move_for_player, runtime, wait_views, with_step_peer,
};
use runtime::inventory::ItemMoveDestination::{Container, Ground, MainBackpack};

#[test]
fn client_e2e_i18b_ground_round_trip_and_locked_window_refusal() -> TestResult {
    run_with_client(Case::Nested, async |owner, admitted, h| {
        with_step_peer(owner, admitted, async |mut client| {
            let item = client.inventory().and_then(|inventory|
                inventory.entries.iter().find(|entry| entry.count.get() == 7)
            ).copied().ok_or("carried coin stack")?;
            let panel = browse_open(&mut client, FIELD).await?;
            assert_eq!(panel.feedback.as_deref(), Some("Opened"));
            let opened = wait_views(&mut client, |views| !views.views.is_empty()).await?;
            assert!(opened.views[0].entries.is_empty());

            let locked = Container(opened.views[0].container_handle, None);
            assert_eq!(move_for_player(&mut client, item.handle, locked).await?, "This item cannot be moved there");
            assert_eq!(client.container_views(), Some(&opened));
            assert_eq!(count(h, "SELECT count(*) FROM game_item_loop_move_receipts").await?, 0);

            assert_eq!(move_for_player(&mut client, item.handle, Ground(FIELD)).await?, "Item moved");
            let dropped = wait_views(&mut client, |views| views.views.iter().any(|view| !view.entries.is_empty())).await?;
            let ground = dropped.views[0].entries.first().ok_or("visible ground stack")?;
            assert_eq!((ground.item_definition_ref, ground.count), (item.item_definition_ref, item.count));
            assert_eq!(count_for_item(h, "SELECT count(*) FROM game_item_ground_locations WHERE item_instance_id=encode($1,'hex')::uuid", 71).await?, 1);

            assert_eq!(move_for_player(&mut client, ground.handle, MainBackpack).await?, "Item moved");
            let picked = wait_views(&mut client, |views| views.views.first().is_some_and(|view| view.entries.is_empty())).await?;
            assert_eq!(picked.views[0].browse.ok_or("visible field")?.total, 0);
            assert_eq!(count_for_item(h, "SELECT count(*) FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid", 71).await?, 1);
            assert_eq!(count(h, "SELECT count(*) FROM game_item_loop_move_receipts").await?, 2);
            Ok(())
        }).await?;
        Ok(None)
    })
}
