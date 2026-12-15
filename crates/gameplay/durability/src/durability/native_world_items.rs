//! Native runtime/Content adapter for the actual shared durable Item owner.
use crate::durability::item_mint::{GroundPlacement, TypedDefinitionRef};
pub use crate::durability::spell_items_abi::*;
/// Address qualifiers captured from the active pin for detached, read-only SQL.
#[derive(Clone, Copy)]
pub(super) struct TileReadPin {
    world: oteryn_protocol_oteryn::WorldId,
    pub(super) server: [u8; 32],
    frame: [u8; 32],
    map: [u8; 32],
}

impl From<&crate::content::channel_content_pin::ChannelContentPin> for TileReadPin {
    fn from(pin: &crate::content::channel_content_pin::ChannelContentPin) -> Self {
        Self {
            world: pin.world_id(),
            server: pin.server_artifact_digest(),
            frame: pin.frame_binding_digest(),
            map: pin.map_revision_digest(),
        }
    }
}

impl SpellGroundTarget {
    /// Read-only address for an independently qualified captured cell, including
    /// known source air. This does not prove a placed Ground or mint eligibility.
    pub fn for_native_tile_read(
        room: &crate::content::QualifiedNativeEntryRoom,
        runtime: &crate::foundation::ChannelRuntimeV1,
        position: crate::foundation::MovementLocalPosition,
    ) -> Result<Self, &'static str> {
        Self::for_pinned_tile_read(room, runtime.content_pin(), position)
    }

    /// A captured content pin supplies address data, never current ownership.
    pub fn for_pinned_tile_read(
        room: &crate::content::QualifiedNativeEntryRoom,
        pin: &crate::content::channel_content_pin::ChannelContentPin,
        position: crate::foundation::MovementLocalPosition,
    ) -> Result<Self, &'static str> {
        Self::for_captured_tile_read(room, pin.into(), position)
    }

    pub(super) fn for_captured_tile_read(
        room: &crate::content::QualifiedNativeEntryRoom,
        pin: TileReadPin,
        position: crate::foundation::MovementLocalPosition,
    ) -> Result<Self, &'static str> {
        if room.movement_cells().scope().world_id != pin.world
            || room.frame_binding().digest() != pin.frame
            || room.map_revision_digest() != pin.map
            || room.compiled().server_digest() != pin.server
        {
            return Err("native tile read generation mismatch");
        }
        let cell = crate::content::LogicalCell {
            x: position.x,
            y: position.y,
            z: i32::from(position.floor),
        };
        if let Some(source) = room.source_world() {
            if !source.contains_capture_cell(cell) {
                return Err("tile read is outside qualified source capture");
            }
        } else if let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(
            index,
        ) = room.movement_cells().index()
        {
            // A bounded absence in this pinned bundle is valid readonly probe space.
            // It never qualifies Ground placement: from_native_owner still requires a tile.
            if u16::try_from(cell.x).is_err()
                || u16::try_from(cell.y).is_err()
                || !(0..=15).contains(&cell.z)
                || !matches!(
                    index.lookup(room.movement_cells().scope(), cell),
                    Ok(_) | Err(crate::content::static_cell_engine::StaticCellEngineError::Absent)
                )
            {
                return Err("tile read is outside qualified bundle space");
            }
        } else {
            room.movement_cells()
                .index()
                .lookup(room.movement_cells().scope(), cell)
                .map_err(|_| "tile read is outside qualified placed room cells")?;
        }
        let hex = |bytes: [u8; 32]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let mut spatial_position = Vec::with_capacity(10);
        spatial_position.extend_from_slice(&position.x.to_be_bytes());
        spatial_position.extend_from_slice(&position.y.to_be_bytes());
        spatial_position.extend_from_slice(&position.floor.to_be_bytes());
        Ok(Self {
            spatial_position,
            map_revision: format!("sha256:{}", hex(room.map_revision_digest())),
            content_revision: format!("sha256:{}", hex(pin.server)),
            placement_context: room.frame_binding().digest().to_vec(),
            item_profile_source: room.item_profile_source(),
        })
    }
    /// Reuses the actual combat corpse-placement address codec: signed i32 x,
    /// signed i32 y, signed i16 floor, all big endian. Qualification binds the
    /// native room to this runtime's full activated frame/map/server pin.
    pub fn from_native_owner(
        room: &crate::content::QualifiedNativeEntryRoom,
        runtime: &crate::foundation::ChannelRuntimeV1,
        position: crate::foundation::MovementLocalPosition,
    ) -> Result<Self, &'static str> {
        let pin = runtime.content_pin();
        let scope = room.movement_cells().scope();
        if scope.world_id != pin.world_id()
            || room.frame_binding().digest() != pin.frame_binding_digest()
            || room.map_revision_digest() != pin.map_revision_digest()
            || room.compiled().server_digest() != pin.server_artifact_digest()
        {
            return Err("native Ground address generation mismatch");
        }
        room.movement_cells()
            .index()
            .lookup(
                scope,
                crate::content::LogicalCell {
                    x: position.x,
                    y: position.y,
                    z: i32::from(position.floor),
                },
            )
            .map_err(|_| "native Ground address is not a qualified placed cell")?;
        let hex =
            |value: [u8; 32]| -> String { value.iter().map(|b| format!("{b:02x}")).collect() };
        let mut spatial_position = Vec::with_capacity(10);
        spatial_position.extend_from_slice(&position.x.to_be_bytes());
        spatial_position.extend_from_slice(&position.y.to_be_bytes());
        spatial_position.extend_from_slice(&position.floor.to_be_bytes());
        Ok(Self {
            spatial_position,
            map_revision: format!("sha256:{}", hex(room.map_revision_digest())),
            content_revision: format!("sha256:{}", hex(pin.server_artifact_digest())),
            placement_context: room.frame_binding().digest().to_vec(),
            item_profile_source: room.item_profile_source(),
        })
    }
    pub fn placement(&self, source_reference: Vec<u8>) -> GroundPlacement {
        GroundPlacement {
            spatial_position: self.spatial_position.clone(),
            corpse_ref: source_reference,
            map_revision: self.map_revision.clone(),
            content_revision: self.content_revision.clone(),
            native_room_placement_context: self.placement_context.clone(),
        }
    }
}
impl crate::durability::item_loop_move::LoopGround {
    /// The ordinary item-loop address uses the bundle's raw map revision and
    /// native floor (-runtime z). Spell/corpse addresses use a different digest
    /// level and floor convention; they cannot be stored as ordinary Ground.
    pub fn from_native_owner(
        room: &crate::content::QualifiedNativeEntryRoom,
        runtime: &crate::foundation::ChannelRuntimeV1,
        position: crate::foundation::MovementLocalPosition,
        map_revision: &str,
    ) -> Result<Self, &'static str> {
        use sha2::Digest as _;
        if !matches!(
            room.movement_cells().index(),
            crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(_)
        ) {
            return Err("ordinary Ground requires the qualified bundle owner");
        }
        // Reuse the placed-cell and full world/frame/map/server qualification.
        let target = SpellGroundTarget::from_native_owner(room, runtime, position)?;
        let revision_digest: [u8; 32] = sha2::Sha256::digest(map_revision.as_bytes()).into();
        if revision_digest != room.map_revision_digest() {
            return Err("ordinary Ground raw map revision differs from the bundle pin");
        }
        let floor = position
            .floor
            .checked_neg()
            .ok_or("ordinary Ground floor overflow")?;
        let mut spatial_position = Vec::with_capacity(10);
        spatial_position.extend_from_slice(&position.x.to_be_bytes());
        spatial_position.extend_from_slice(&position.y.to_be_bytes());
        spatial_position.extend_from_slice(&floor.to_be_bytes());
        Ok(Self {
            spatial_position,
            map_revision: map_revision.to_owned(),
            content_revision: target.content_revision,
            placement_context: target.placement_context,
        })
    }
}
impl QualifiedItemDefinition {
    pub fn from_native_policy(
        policy: crate::content::native_gameplay::QualifiedItemPolicy<'_>,
    ) -> Result<Self, &'static str> {
        use crate::content::ReferenceItemField as F;
        use crate::content::native_gameplay::{
            NativeItemDestination as D, NativeItemStackClass as S,
        };
        let record = policy.record();
        let item = &record.authoring.item;
        if item.family != crate::content::ProjectV2Family::Item
            || !record.admission.materializable
            || policy.source_digest() == [0; 32]
        {
            return Err("native member is not an admitted materializable Item");
        }
        let movable = match &record.semantics.physical {
            F::Known(physical) => match physical.movable {
                F::Known(value) => value,
                _ => return Err("unknown native Item movable capability"),
            },
            _ => return Err("unknown native Item physical capabilities"),
        };
        let stackable = match &record.semantics.stack {
            F::Known(stack) => match stack.stackable {
                F::Known(value) => value,
                _ => return Err("unknown native Item stack class"),
            },
            _ => return Err("unknown native Item stack capabilities"),
        };
        if stackable != (record.admission.stack_class == S::StackCapable) {
            return Err("native Item stack admission conflicts with source");
        }
        let stack_maximum = match record.admission.stack_class {
            S::NonStackable => 1,
            S::StackCapable => match &record.semantics.stack {
                F::Known(stack) => match stack.stack_max {
                    F::Known(value) if value > 0 => u32::from(value),
                    _ => return Err("unknown native Item stack maximum"),
                },
                _ => return Err("unknown native Item stack capabilities"),
            },
        };
        let decay = match &record.semantics.temporal {
            F::NotApplicable => None,
            F::Known(temporal) => {
                let F::Known(crate::content::ReferenceTemporalMode::DurableAbsoluteDeadline) =
                    temporal.consumption_mode
                else {
                    return Err("native Item lifetime lacks an absolute owner policy");
                };
                let F::Known(crate::content::ReferenceMilliseconds(duration)) = temporal.duration
                else {
                    return Err("unknown native Item duration");
                };
                if !matches!(temporal.stop_duration, F::Known(false)) {
                    return Err("native Item pausable lifetime requires its time-budget owner");
                }
                let target = match &temporal.decay_target {
                    F::NotApplicable => None,
                    F::Known(target) => Some(TypedDefinitionRef {
                        family: "Item".into(),
                        production_key: target.key.clone(),
                        revision_ref: target.revision.clone(),
                    }),
                    _ => return Err("unknown native Item decay target"),
                };
                if duration == 0 {
                    if target.is_some() {
                        return Err("zero-duration Item transform");
                    }
                    None
                } else {
                    if stack_maximum != 1 {
                        return Err("stacked Item lifetime needs split-owner semantics");
                    }
                    Some(QualifiedItemDecay {
                        duration_millis: u32::try_from(duration)
                            .map_err(|_| "Item duration overflow")?,
                        target,
                    })
                }
            }
            _ => return Err("unknown native Item temporal capability"),
        };
        Ok(Self {
            definition: crate::durability::item_mint::TypedDefinitionRef {
                family: record.production_definition.family.clone(),
                production_key: record.production_definition.production_key.clone(),
                revision_ref: record.production_definition.revision_ref.clone(),
            },
            content_generation_digest: policy.source_digest(),
            materializable: true,
            movable,
            stack_maximum,
            container_capacity: match &record.semantics.container {
                F::Known(container) => match container.capacity {
                    F::Known(value) => Some(value),
                    _ => None,
                },
                _ => None,
            },
            inventory_destination: record
                .admission
                .legal_destinations
                .contains(&D::CharacterInventory),
            ground_destination: record.admission.legal_destinations.contains(&D::Ground),
            decay,
            decay_chain: Vec::new(),
            field_class: qualify_field_class(&record.semantics.classification)?,
        })
    }

    /// Qualification consumes the typed Content definition, not appearance
    /// membership or an inferred capability. The compositor additionally binds
    /// this digest to the currently compatible generation before writer use.
    pub fn from_content(
        definition: TypedDefinitionRef,
        digest: [u8; 32],
        item: &crate::content::ReferenceItemDefinition,
    ) -> Result<Self, &'static str> {
        use crate::content::{ReferenceItemField as F, ReferenceItemStackClass as S};
        crate::content::validate_item_definition(item).map_err(|_| "invalid Item Content")?;
        if definition.family != "Item" || !item.materializable || digest == [0; 32] {
            return Err("unqualified Item Content");
        }
        let movable = match &item.semantics.physical {
            F::Known(p) => match &p.movable {
                F::Known(value) => *value,
                _ => return Err("unknown movable capability"),
            },
            _ => return Err("unknown movable capability"),
        };
        let stack_maximum = match item.stack_class {
            S::NonStackable => 1,
            S::StackCapable => match &item.semantics.stack {
                F::Known(s) => match &s.stack_max {
                    F::Known(value) if *value > 0 => u32::from(*value),
                    _ => return Err("unknown stack maximum"),
                },
                _ => return Err("unknown stack maximum"),
            },
            S::Unknown => return Err("unknown stack class"),
        };
        Ok(Self {
            definition,
            content_generation_digest: digest,
            materializable: true,
            movable,
            stack_maximum,
            container_capacity: match &item.semantics.container {
                F::Known(c) => match c.capacity {
                    F::Known(value) => Some(value),
                    _ => None,
                },
                _ => None,
            },
            inventory_destination: item
                .legal_destinations
                .contains(&crate::content::ReferenceItemDestination::CharacterInventory),
            // The accepted Reference slice grants inventory custody only.
            // The native candidate has a separate explicit Ground policy.
            ground_destination: false,
            decay: None,
            decay_chain: Vec::new(),
            field_class: qualify_field_class(&item.semantics.classification)?,
        })
    }
}
fn qualify_field_class(
    classification: &crate::content::ReferenceItemField<
        crate::content::ReferenceItemClassification,
    >,
) -> Result<SpellFieldClass, &'static str> {
    use crate::content::{ReferenceItemField as F, ReferenceItemType};
    match classification {
        F::Known(classification) => match classification.item_type {
            F::Known(ReferenceItemType::MagicField) => Ok(SpellFieldClass::Field),
            F::Known(_) | F::NotApplicable => Ok(SpellFieldClass::NotField),
            _ => Err("unknown spell Item field classification"),
        },
        F::NotApplicable => Ok(SpellFieldClass::NotField),
        _ => Err("unknown spell Item classification"),
    }
}
impl DurableCorpseReservation {
    pub fn cell(
        &self,
        native_map_digest: &[u8; 32],
    ) -> Result<crate::content::LogicalCell, &'static str> {
        if self
            .placement
            .corpse_ref
            .strip_prefix(super::item_loop_move::ITEM_LOOP_DROP_REF_PREFIX)
            .is_some_and(|receipt| receipt.len() == 16)
        {
            return decode_corpse_action_cell(
                &self.placement.spatial_position,
                &self.placement.map_revision,
                native_map_digest,
            );
        }
        decode_ground_cell(&self.placement.spatial_position)
    }
}
pub fn decode_ground_cell(bytes: &[u8]) -> Result<crate::content::LogicalCell, &'static str> {
    let cell = crate::durability::spell_items_abi::decode_ground_cell(bytes)?;
    Ok(crate::content::LogicalCell {
        x: cell.x,
        y: cell.y,
        z: cell.z,
    })
}

/// The pinned death owner encodes runtime floors. Loop and legacy Ground rows
/// store map floors, so their current addresses are converted before reach checks.
pub(crate) fn decode_corpse_action_cell(
    position: &[u8],
    map_revision: &str,
    native_map_digest: &[u8; 32],
) -> Result<crate::content::LogicalCell, &'static str> {
    use sha2::{Digest, Sha256};
    let mut cell = decode_ground_cell(position)?;
    if map_revision != super::map_item_mint_audit::map_revision_of(native_map_digest) {
        if Sha256::digest(map_revision.as_bytes()).as_slice() != native_map_digest {
            return Err("corpse map revision differs from the active pin");
        }
        cell.z = -cell.z;
    }
    Ok(cell)
}

impl QualifiedRuneDefinition {
    /// The active importer has established Rune classification and its exact
    /// production alias. Numeric carrier IDs are compared only with that alias;
    /// they never construct an Item DefinitionRef.
    pub fn from_native_policy(
        policy: crate::content::native_gameplay::QualifiedItemPolicy<'_>,
        carrier_item: u32,
        carrier_charges: u32,
    ) -> Result<Self, &'static str> {
        use crate::content::{ReferenceItemField as F, ReferenceItemType};
        let record = policy.record();
        let F::Known(classification) = &record.semantics.classification else {
            return Err("unknown Rune classification");
        };
        if record.attributes.rune_consumption
            != Some(crate::content::native_gameplay::NativeRuneConsumption::ItemCountOne)
        {
            return Err("Rune ItemCount consumption source policy unavailable");
        }
        if classification.item_type != F::Known(ReferenceItemType::Rune)
            || carrier_item == 0
            || carrier_charges == 0
            || record.production_binding.external_id != carrier_item.to_string()
        {
            return Err("Rune carrier/active production binding mismatch");
        }
        let item = QualifiedItemDefinition::from_native_policy(policy)?;
        if !item.movable
            || !item.inventory_destination
            || item.container_capacity.is_some()
            || item.stack_maximum <= 1
            || item.decay.is_some()
        {
            return Err("Rune ItemCount source policy unsupported");
        }
        Ok(Self {
            item,
            source_item_id: carrier_item,
        })
    }
}
pub fn source_magic_field(
    policy: crate::content::native_gameplay::QualifiedItemPolicy<'_>,
) -> Result<bool, crate::durability::spell_item_transaction::SpellItemError> {
    oteryn_gameplay_items::native_world_items::source_magic_field(policy)
        .map_err(crate::durability::spell_item_transaction::SpellItemError::Rejected)
}
pub fn qualify_source_field_chain(
    content: &crate::content::native_gameplay::NativeGameplayState,
    item: QualifiedItemDefinition,
) -> Result<QualifiedItemDefinition, crate::durability::spell_item_transaction::SpellItemError> {
    qualify_source_chain(content, item, true)
}

/// Complete ordinary Item chain, including a final permanent transformed form.
pub fn qualify_source_item_chain(
    content: &crate::content::native_gameplay::NativeGameplayState,
    item: QualifiedItemDefinition,
) -> Result<QualifiedItemDefinition, crate::durability::spell_item_transaction::SpellItemError> {
    // No timer exists: preserve ordinary permanent stack/container grant rules.
    if item.decay.is_none() && item.decay_chain.is_empty() {
        return Ok(item);
    }
    qualify_source_chain(content, item, false)
}

fn qualify_source_chain(
    content: &crate::content::native_gameplay::NativeGameplayState,
    mut item: QualifiedItemDefinition,
    field_only: bool,
) -> Result<QualifiedItemDefinition, crate::durability::spell_item_transaction::SpellItemError> {
    let mut current = item.definition.clone();
    let mut seen = std::collections::BTreeSet::new();
    let mut stages = Vec::new();
    for _ in 0..=32 {
        if !seen.insert((current.production_key.clone(), current.revision_ref.clone())) {
            return Err(
                crate::durability::spell_item_transaction::SpellItemError::Rejected(
                    "cyclic field source decay",
                ),
            );
        }
        let policy = content
            .item_policy(&current.production_key, &current.revision_ref)
            .ok_or(
                crate::durability::spell_item_transaction::SpellItemError::Rejected(
                    "field decay target source missing",
                ),
            )?;
        if field_only && !source_magic_field(policy)? {
            return Err(
                crate::durability::spell_item_transaction::SpellItemError::Rejected(
                    "field decay target classification",
                ),
            );
        }
        let record = policy.record();
        let qualified = QualifiedItemDefinition::from_native_policy(policy)
            .map_err(crate::durability::spell_item_transaction::SpellItemError::Rejected)?;
        if (!field_only && qualified.field_class != SpellFieldClass::NotField)
            || qualified.definition != current
            || (!qualified.ground_destination && (field_only || !qualified.inventory_destination))
            || qualified.container_capacity.is_some()
            || qualified.content_generation_digest != content.source_digest()
        {
            return Err(
                crate::durability::spell_item_transaction::SpellItemError::Rejected(
                    "field source capability mismatch",
                ),
            );
        }
        let Some(decay) = qualified.decay.as_ref() else {
            // Permanent source fields have no schedule. A final permanent
            // transformation requires its own explicit immutable collision
            // closure; current supported source chains end by retiring.
            if field_only && !stages.is_empty() {
                return Err(
                    crate::durability::spell_item_transaction::SpellItemError::Rejected(
                        "permanent transformed field source unsupported",
                    ),
                );
            }
            item.decay_chain = stages;
            return Ok(item);
        };
        if qualified.stack_maximum != 1 {
            return Err(
                crate::durability::spell_item_transaction::SpellItemError::Rejected(
                    "stacked Item decay stage unsupported",
                ),
            );
        }
        let blocks = record.attributes.blocks_movement.ok_or(
            crate::durability::spell_item_transaction::SpellItemError::Rejected(
                "field source movement unknown",
            ),
        )?;
        let projectile = record.attributes.blocks_projectile.ok_or(
            crate::durability::spell_item_transaction::SpellItemError::Rejected(
                "field source projectile unknown",
            ),
        )?;
        let immovable = record.attributes.immovable_block_solid.ok_or(
            crate::durability::spell_item_transaction::SpellItemError::Rejected(
                "field source immovability unknown",
            ),
        )?;
        if stages.len() == 32 {
            return Err(
                crate::durability::spell_item_transaction::SpellItemError::Rejected(
                    "Item decay chain bound",
                ),
            );
        }
        stages.push(QualifiedItemDecayStage {
            definition: current.clone(),
            duration_millis: decay.duration_millis,
            target: decay.target.clone(),
            blocks_movement: blocks,
            blocks_projectile: projectile,
            immovable_block_solid: immovable,
        });
        match decay.target.as_ref() {
            Some(next) => current = next.clone(),
            None => {
                item.decay_chain = stages;
                return Ok(item);
            }
        }
    }
    Err(
        crate::durability::spell_item_transaction::SpellItemError::Rejected(
            "field decay chain bound",
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::decode_corpse_action_cell;

    #[test]
    fn corpse_reach_uses_the_native_death_or_loop_floor_codec() -> Result<(), &'static str> {
        use sha2::{Digest, Sha256};
        let map_digest: [u8; 32] = Sha256::digest(b"map-1").into();
        let native_map = super::super::map_item_mint_audit::map_revision_of(&map_digest);
        for (map, stored_floor) in [(native_map.as_str(), 7_i16), ("map-1", -7)] {
            let position = [
                3_i32.to_be_bytes().as_slice(),
                4_i32.to_be_bytes().as_slice(),
                stored_floor.to_be_bytes().as_slice(),
            ]
            .concat();
            let cell = decode_corpse_action_cell(&position, map, &map_digest)?;
            assert_eq!((cell.x, cell.y, cell.z), (3, 4, 7));
            let repinned = Sha256::digest(b"map-2").into();
            assert!(decode_corpse_action_cell(&position, map, &repinned).is_err());
        }
        Ok(())
    }
}
