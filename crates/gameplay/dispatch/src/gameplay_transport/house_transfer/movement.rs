//! Native STEP while the existing actor is in named House custody.
//! Current session, equipment and floor items are read under their original
//! owners; movement never constructs a Channel actor or substitutes its fence.
use super::super::house_query::host::StepDirection;
use super::*;
#[cfg(test)]
use crate::foundation::MovementLocalPosition;
use crate::foundation::{ExactActorRef, GameSessionId};
#[cfg(test)]
use crate::movement::CardinalStep;
#[cfg(test)]
use std::collections::BTreeMap;
#[cfg(test)]
use std::collections::BTreeSet;
use oteryn_gameplay_dispatch_house::gameplay_transport::house_transfer::movement::Reply;
#[cfg(test)]
use oteryn_gameplay_dispatch_house::gameplay_transport::house_transfer::movement::{
    house_step_duration, resolve_destination,
};
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_house::gameplay_transport::house_transfer::movement::{HOUSE_RESUME_COLLISION_BUSY, HOUSE_STEP_BUSY, HOUSE_STEP_PREPARED_LANE};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn plan_house_podium_approach(
        &self,
        admitted: AdmittedSession,
        item: [u8; 16],
    ) -> crate::gameplay_transport::house_podium::Approach {
        self.house()
            .plan_house_podium_approach(admitted, item)
            .await
    }

    pub(in crate::gameplay_transport) async fn house_paced_step(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        direction: StepDirection,
    ) -> Reply {
        self.house()
            .house_paced_step(actor, session, direction)
            .await
    }
}

/// Current House resume placement, including reconnectable residents. The caller
/// invokes this outside its own lane/runtime locks before restoring control.
impl ComposedFreshAdmission<'_, '_, '_> {
    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn validate_house_resume(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        self.house().validate_house_resume(actor, session).await
    }

    pub(in crate::gameplay_transport) async fn read_house_resume(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Result<bool, crate::durability::DurabilityError> {
        self.house().read_house_resume(actor, session).await
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {}

#[cfg(test)]
#[test]
fn q_m01d_house_step_uses_the_published_ground_speed() -> Result<(), Box<dyn std::error::Error>> {
    use super::super::house_query::host::{
        ActorPosition, MapUpdate, MapViewSource, SessionItemView, SessionMapView,
        moved_step_wait_ms,
    };
    use crate::content::native_cell_lookup::NativeMovementCollisionIndex;
    use crate::map::{
        boot::{self, BundleCollisionIndexExt},
        overlay::TilePos,
    };
    use oteryn_protocol_oteryn::world_map::decode_world_map_snapshot;
    let id = [1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 16];
    let world = crate::foundation::WorldId::decode(&id).map_err(|_| "world")?;
    let channel = crate::foundation::ChannelId::decode(&id).map_err(|_| "channel")?;
    let room = crate::content::qualify_native_entry_room(world).map_err(|_| "entry room")?;
    let (bytes, pins) = boot::tests::pacing_bundle();
    let start = TilePos {
        x: 32306,
        y: 32802,
        floor: -7,
    };
    let pins = boot::BootPins {
        start,
        ..boot::tests::floor_pins(pins)
    };
    let bundle = boot::boot(&bytes, &pins, world, channel, boot::tests::floor_items)?;
    let cells = bundle
        .movement_cells(room.movement_cells())
        .map_err(|_| "cells")?;
    let NativeMovementCollisionIndex::Bundle(index) = cells.index() else {
        return Err("bundle collision".into());
    };
    let map = index.map();
    let origin = MovementLocalPosition {
        x: i32::from(start.x),
        y: i32::from(start.y),
        floor: 7,
    };
    let direction = CardinalStep::East;
    let (onto, ..) = resolve_destination(
        &cells,
        origin,
        direction,
        &BTreeSet::new(),
        &BTreeMap::new(),
    )
    .map_err(|_| "house destination")?;
    assert_eq!(onto.x, origin.x + 1);
    let mut items = SessionItemView::resume(Default::default()).with_map_view();
    let source = MapViewSource {
        overlay: &map.overlay,
        facts: &map.facts.base_only(),
        content_generation: [1; 32],
        reset_epoch: 0,
    };
    let Some(MapUpdate::Snapshot(snapshot)) = SessionMapView::default()
        .update_house(
            &mut items,
            &source,
            ActorPosition {
                x: onto.x,
                y: onto.y,
                floor: -onto.floor,
            },
            &[],
        )
        .map_err(|_| "house view")?
    else {
        return Err("house snapshot".into());
    };
    let view = decode_world_map_snapshot(&snapshot.payload).map_err(|_| "decode house snapshot")?;
    let tile = view
        .tiles
        .iter()
        .find(|tile| tile.position == view.header.origin)
        .ok_or("house tile")?;
    assert_eq!(tile.items[0].appearance_id, 408);
    assert_eq!(tile.ground_speed, 100);
    let duration = house_step_duration(&cells, onto, 110, direction).ok_or("house duration")?;
    assert_eq!(moved_step_wait_ms(Some(duration)), 400);
    Ok(())
}
