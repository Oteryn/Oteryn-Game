use super::super::fixture::{Harness, id};
use super::super::item_forge_fixtures::support::seed_items;
use super::{TestResult, support};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::{
    equipment::{EquipmentSlot, WorldTilePosition},
    inventory::{self, ItemMoveDestination, MoveRequest},
};

#[test]
fn client_e2e_add0012_equip_unequip_drop_and_wrong_slot() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    support::scenario(support::Case::Add0012)
}

async fn custody(h: &Harness) -> TestResult<(Option<i16>, bool, bool)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT slot FROM game_character_equipment_slots WHERE item_instance_id=encode($1,'hex')::uuid),
         EXISTS(SELECT FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid AND parent_item_instance_id=encode($2,'hex')::uuid),
         EXISTS(SELECT FROM game_item_ground_locations WHERE item_instance_id=encode($1,'hex')::uuid)",
    )
    .bind(id(90).as_slice())
    .bind(id(70).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    seed_items(h, &[(90, "oteryn:item.tibia.i3355", 1, 0)]).await?;
    support::play_selected(owner, admitted, async |mut session| {
        let helmet = |session: &support::Client| {
            session
                .inventory()?
                .entries
                .iter()
                .find(|item| item.appearance_id == 3355)
                .map(|item| item.handle)
        };
        let request = MoveRequest {
            source: helmet(&session).ok_or("carried leather helmet")?,
            destination: ItemMoveDestination::Equipment(EquipmentSlot::Feet),
            count: None,
        };
        assert_eq!(
            inventory::feedback(inventory::send(&mut session, request).await?),
            "This item does not fit this slot"
        );
        assert_eq!(helmet(&session), Some(request.source));
        assert_eq!(custody(h).await?, (None, true, false));

        let equip = MoveRequest {
            destination: ItemMoveDestination::Equipment(EquipmentSlot::Head),
            ..request
        };
        assert_eq!(
            inventory::feedback(inventory::send(&mut session, equip).await?),
            "Item moved"
        );
        let equipped = |session: &support::Client| {
            session
                .inventory()?
                .equipment
                .iter()
                .find(|item| item.slot == EquipmentSlot::Head && item.item.appearance_id == 3355)
                .map(|item| item.item.handle)
        };
        support::wait_for_session_events(&mut session, |session| equipped(session).is_some()).await?;
        assert_eq!(helmet(&session), None);
        assert_eq!(custody(h).await?, (Some(1), false, false));

        let unequip = MoveRequest {
            source: equipped(&session).ok_or("head slot")?,
            destination: ItemMoveDestination::MainBackpack,
            ..request
        };
        assert_eq!(
            inventory::feedback(inventory::send(&mut session, unequip).await?),
            "Item moved"
        );
        support::wait_for_session_events(&mut session, |session| helmet(session).is_some()).await?;
        assert_eq!(equipped(&session), None);
        assert_eq!(custody(h).await?, (None, true, false));

        let drop_item = MoveRequest {
            source: helmet(&session).ok_or("unequipped helmet")?,
            destination: ItemMoveDestination::Ground(WorldTilePosition {
                x: 7,
                y: 0,
                floor: 7,
            }),
            ..request
        };
        assert_eq!(
            inventory::feedback(inventory::send(&mut session, drop_item).await?),
            "Item moved"
        );
        support::wait_for_session_events(&mut session, |session| helmet(session).is_none()).await?;
        assert_eq!(custody(h).await?, (None, false, true));
        Ok(())
    })
    .await
}
