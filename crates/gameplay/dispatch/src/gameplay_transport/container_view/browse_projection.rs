//! The ephemeral full-tile item projection used by browse views.

#[cfg(test)]
use crate::content::{ReferenceItemField, ReferenceItemSemantics};
#[cfg(test)]
use crate::gameplay_transport::item_view::{ItemKey, ViewItem};
#[cfg(test)]
use crate::map::overlay::TilePos;
#[cfg(test)]
use oteryn_gameplay_dispatch_items::gameplay_transport::container_view::browse_projection::definition_facts;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_items::gameplay_transport::container_view::browse_projection::{project};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::native_gameplay::test_support::activated_with_loot_tables;
    use crate::content::{ReferenceItemContainer, ReferenceItemPhysical};
    use crate::foundation::{ChannelId, WorldId};
    use crate::map::boot::{BootPins, boot, tests::bundle_with_item_ids};
    use crate::map::facts::ItemDefinition;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn id(tag: u8) -> [u8; 16] {
        [1, 0x90, 0, 0, 0, tag, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, tag]
    }

    #[test]
    fn browse_projection_requires_movable_evidence_even_when_pickupable() {
        let semantics = ReferenceItemSemantics {
            physical: ReferenceItemField::Known(ReferenceItemPhysical {
                weight: ReferenceItemField::Unknown,
                movable: ReferenceItemField::Unknown,
                pickupable: ReferenceItemField::Known(true),
            }),
            ..ReferenceItemSemantics::default()
        };
        assert!(!super::super::browse_rules::eligible(definition_facts(
            &semantics
        )));
        // Native item admission identifies a container by a proven capacity, including zero.
        // Browse eligibility does not require that the displayed item can accept an insertion.
        for capacity in [0, 8] {
            let with_container = ReferenceItemSemantics {
                container: ReferenceItemField::Known(ReferenceItemContainer {
                    capacity: ReferenceItemField::Known(capacity),
                }),
                ..semantics.clone()
            };
            assert!(super::super::browse_rules::eligible(definition_facts(
                &with_container
            )));
        }
    }

    #[test]
    fn browse_projection_shows_full_stack_and_excludes_unique_without_hiding_other_bindings()
    -> TestResult {
        let world = WorldId::decode(&id(70)).map_err(|error| format!("{error:?}"))?;
        let channel = ChannelId::decode(&id(71)).map_err(|error| format!("{error:?}"))?;
        let (controller, _) = activated_with_loot_tables(world, None);
        let generation = controller.active().ok_or("active generation")?;
        let native = generation.native_gameplay().ok_or("native generation")?;
        let index = native.item_index().ok_or("item index")?;
        let bag = "oteryn:item.tibia.i2854";
        let coin = "oteryn:item.tibia.i3031";
        let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
        let (bytes, mut pins) = bundle_with_item_ids(
            (bag, reference(bag).ok_or("bag ref")?.get() - 1),
            (coin, reference(coin).ok_or("coin ref")?.get() - 1),
        );
        let mut decoded = oteryn_world_bundle::bundle::read(&bytes)?;
        let source = decoded.sectors[0]
            .tiles
            .iter_mut()
            .find(|tile| tile.x == 7)
            .ok_or("coin tile")?;
        let coin_item = source.items.last().ok_or("coin item")?.clone();
        source.items.extend(std::iter::repeat_n(coin_item, 39));
        source.items[1].attrs.unique = Some(9001);
        source.items[2].attrs.action = Some(9002);
        source.items[3].attrs.text = Some("bound but browseable".into());
        let bytes = oteryn_world_bundle_compiler::bundle::write(
            &decoded.manifest,
            &decoded.sectors,
            &decoded.spawns,
        )?;
        pins.digest = oteryn_world_bundle::bundle::read(&bytes)?.digest;
        let map_revision = format!(
            "sha256:{}",
            pins.digest
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        );
        let map = boot(
            &bytes,
            &BootPins {
                bundle: pins,
                map_revision,
                start: TilePos {
                    x: 2,
                    y: 0,
                    floor: -7,
                },
            },
            world,
            channel,
            |key| {
                let record = native.item_policy(key, "definition-r1")?.record();
                Some(ItemDefinition {
                    reference: reference(key)?,
                    solid: record.attributes.blocks_movement,
                    blocks_projectile: record.attributes.blocks_projectile.unwrap_or(true),
                    pickupable: key == coin,
                    door: false,
                })
            },
        )?;
        let pos = TilePos {
            x: 7,
            y: 0,
            floor: -7,
        };
        let entries = project(map.overlay(), &map.facts().pinned(), native, index, pos, 4)
            .ok_or("browse projection")?;
        assert_eq!(entries.len(), 39);
        let ordinal = |entry: &ViewItem| match entry.key {
            ItemKey::MapBase {
                placement_key,
                reset_epoch: 4,
                ..
            } => Some((placement_key & 0xFF) as u8),
            _ => None,
        };
        assert_eq!(entries.first().and_then(ordinal), Some(2));
        assert_eq!(entries.last().and_then(ordinal), Some(40));
        assert!(entries.iter().any(|entry| ordinal(entry) == Some(3)));
        let coin_reference = reference(coin).ok_or("coin ref")?;
        assert!(
            entries
                .iter()
                .all(|entry| entry.item_definition_ref == coin_reference)
        );
        let empty = project(
            map.overlay(),
            &map.facts().pinned(),
            native,
            index,
            TilePos {
                x: 2,
                y: 0,
                floor: -7,
            },
            4,
        )
        .ok_or("empty browse")?;
        assert!(empty.is_empty());
        Ok(())
    }
}
