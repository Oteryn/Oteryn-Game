use super::super::browse_field_fixtures::{Case, FIELD, run_with_client};
use super::TestResult;
use super::support::{
    browse_open, count, count_for_item, move_for_player, runtime, wait_views, with_step_peer,
};
use runtime::container_tree::{ContainerViewIntent, feedback, send};
use runtime::inventory::ItemMoveDestination::Ground;

#[test]
fn client_e2e_i18c_ground_bag_up_keeps_window_and_root_up_refuses() -> TestResult {
    run_with_client(Case::Navigation, async |owner, admitted, h| {
        with_step_peer(owner, admitted, async |mut client| {
            let bag = client.inventory().and_then(|inventory|
                inventory.entries.iter().find(|entry| entry.count.get() == 1)
            ).ok_or("carried bag")?.handle;
            let panel = browse_open(&mut client, FIELD).await?;
            assert_eq!(panel.feedback.as_deref(), Some("Opened"));
            assert_eq!(move_for_player(&mut client, bag, Ground(FIELD)).await?, "Item moved");
            let dropped = wait_views(&mut client, |views| views.views.iter().any(|view| !view.entries.is_empty())).await?;
            let field = &dropped.views[0];
            let ground_bag = field.entries.first().ok_or("visible ground bag")?.handle;

            let open = ContainerViewIntent::Open { handle: ground_bag, replace_view: None };
            assert_eq!(feedback(send(&mut client, open).await?), "Opened");
            let ordinary = wait_views(&mut client, |views| views.views.len() == 2).await?;
            let bag_view = ordinary.views.iter().find(|view| view.container_handle == ground_bag).ok_or("visible bag window")?;
            assert!(bag_view.browse.is_none());
            let view_id = bag_view.view_id;
            assert_ne!(view_id, field.view_id);

            let up = ContainerViewIntent::Up { view_id };
            assert_eq!(feedback(send(&mut client, up).await?), "Opened");
            let parent = wait_views(&mut client, |views| views.views.len() == 2 && views.views.iter().all(|view| view.browse.is_some())).await?;
            assert_eq!(parent.views.len(), 2);
            for id in [field.view_id, view_id] {
                let view = parent.views.iter().find(|view| view.view_id == id).ok_or("retained field window")?;
                let page = view.browse.ok_or("visible field")?;
                assert_eq!((view.container_handle, page.position, page.total), (field.container_handle, FIELD, 1));
                assert_eq!(view.entries.first().map(|item| item.handle), Some(ground_bag));
            }

            assert_eq!(feedback(send(&mut client, up).await?), "Container is no longer visible");
            assert_eq!(client.container_views(), Some(&parent));
            assert_eq!(count_for_item(h, "SELECT count(*) FROM game_item_ground_locations WHERE item_instance_id=encode($1,'hex')::uuid", 72).await?, 1);
            assert_eq!(count(h, "SELECT count(*) FROM game_item_loop_move_receipts").await?, 1);
            Ok(())
        }).await?;
        Ok(None)
    })
}
