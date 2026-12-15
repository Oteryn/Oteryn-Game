//! Environmental fire at Atrad's hideout is an immutable source-map field.
use super::*;
use crate::gameplay_transport::actor_spell::{NonPlayerFieldContact, NonPlayerFieldOrigin};

const FIRE: MovementLocalPosition = MovementLocalPosition {
    x: 32075,
    y: 32532,
    floor: 9,
};
const PERMANENT_FIRE: u32 = 2123;

pub(in crate::gameplay_transport) fn contact(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    destination: MovementLocalPosition,
) -> Option<NonPlayerFieldContact> {
    if destination != FIRE || owner.bundle_map().is_none() {
        return None;
    }
    let cells = owner.movement_cells();
    let tile = cells
        .spell_tiles()
        .lookup(
            cells.scope(),
            crate::content::LogicalCell {
                x: destination.x,
                y: destination.y,
                z: i32::from(destination.floor),
            },
        )
        .ok()?;
    if tile.flags().protection_zone || !tile.top_source_ids().contains(&PERMANENT_FIRE) {
        return None;
    }
    let source = owner.active_generation?.native_gameplay()?;
    let field = source
        .item_policy_for_source_id(PERMANENT_FIRE)?
        .record()
        .attributes
        .field_condition
        .as_ref()?;
    Some(NonPlayerFieldContact {
        origin: NonPlayerFieldOrigin::Environment,
        source: "environment:field:atrad-hideout".into(),
        definition: crate::foundation::ConditionDefinition::new(
            "native.field.i2123",
            1,
            field.condition_values().ok()??,
        )?,
        element: field.element().ok()?,
        content: source.source_digest(),
    })
}
