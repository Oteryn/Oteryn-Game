use super::super::browse_field_fixtures::{Case, FIELD, run_with_client};
use super::super::client_e2e_combat_wait as combat_wait;
use super::TestResult;
use super::support::{browse_open, count, wait_views, with_step_peer};

#[test]
fn client_e2e_i18a_browse_walks_to_tile_and_refuses_other_floor() -> TestResult {
    run_with_client(Case::Autowalk, async |owner, admitted, h| {
        with_step_peer(owner, admitted, async |mut client| {
            let mut tile = FIELD;
            tile.x += 2;
            let start = client.world_spatial().actor_position;
            assert_eq!((start.x, start.y, start.floor), (6, 0, 7));
            let panel = browse_open(&mut client, tile).await?;
            assert_eq!(panel.feedback.as_deref(), Some("Opened"));
            let opened = wait_views(&mut client, |views| !views.views.is_empty()).await?;
            let page = opened.views[0].browse.ok_or("visible field")?;
            assert_eq!((page.position, page.index, page.total), (tile, 0, 0));
            combat_wait::for_client_state(&mut client, "walk next to the tile", |client| {
                let at = client.world_spatial().actor_position;
                at.floor == tile.floor && at.x.abs_diff(tile.x).max(at.y.abs_diff(tile.y)) == 1
            })
            .await?;

            tile.floor += 1;
            let panel = browse_open(&mut client, tile).await?;
            assert_eq!(panel.feedback.as_deref(), Some("Container is too far away"));
            assert_eq!(client.container_views(), Some(&opened));
            assert_eq!(
                count(h, "SELECT count(*) FROM game_item_loop_move_receipts").await?,
                0
            );
            assert_eq!(
                count(h, "SELECT count(*) FROM game_item_container_entries").await?,
                2
            );
            Ok(())
        })
        .await?;
        Ok(None)
    })
}
