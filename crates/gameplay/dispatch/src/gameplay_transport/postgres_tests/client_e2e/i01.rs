use super::super::fixture::Harness;
use super::TestResult;
use super::support::{
    self, Case, count, count_for_item, item_ref, runtime, wait_inventory, with_step_peer,
};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use runtime::inventory::{ItemMoveDestination, MoveRequest, WorldTilePosition, feedback, send};

#[test]
fn client_e2e_i01_counted_drop_updates_inventory_and_refuses_excess() -> TestResult {
    support::scenario(Case::I01)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let definition = item_ref(owner, "oteryn:item.tibia.i3031")?;
    with_step_peer(owner, admitted, async |mut client| {
        let entry = client.inventory().ok_or("initial inventory")?.entries.iter()
            .find(|entry| entry.item_definition_ref == definition).copied().ok_or("carried gold stack")?;
        assert_eq!(entry.count.get(), 5);
        let request = MoveRequest {
            source: entry.handle,
            destination: ItemMoveDestination::Ground(WorldTilePosition { x: 7, y: 0, floor: 7 }),
            count: Some(2),
        };
        assert_eq!(feedback(send(&mut client, request).await?), "Item moved");
        wait_inventory(&mut client, |inventory| inventory.entries.iter().any(|entry| entry.item_definition_ref == definition && entry.count.get() == 3)).await?;
        let after = client.inventory().ok_or("remaining gold stack")?.clone();
        let remainder = after.entries.iter().find(|entry| entry.item_definition_ref == definition).ok_or("remainder")?;
        let request = MoveRequest { count: Some(4), source: remainder.handle, ..request };
        assert_eq!(feedback(send(&mut client, request).await?), "Item move refused");
        assert_eq!(client.inventory(), Some(&after));
        assert_eq!(count_for_item(h, "SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid AND lifecycle=1", 72).await?, 3);
        assert_eq!(count(h, "SELECT i.quantity FROM game_item_ground_locations g JOIN game_item_instances i USING(item_instance_id) WHERE i.definition_production_key='oteryn:item.tibia.i3031' AND g.spatial_position=int4send(7)||int4send(0)||int2send(-7::smallint)").await?, 2);
        assert_eq!(count(h, "SELECT count(*) FROM game_item_loop_move_receipts").await?, 1);
        Ok(())
    }).await
}
