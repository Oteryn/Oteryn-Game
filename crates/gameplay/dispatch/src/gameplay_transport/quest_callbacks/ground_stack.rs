//! Read the same Channel overlay used by native movement and pickup.
use super::*;
#[cfg(test)]
use crate::content::item_ref::ItemDefinitionIndex;
#[cfg(test)]
use crate::map::overlay::AddedItem;
#[cfg(test)]
use crate::map::overlay::ChannelOverlay;
#[cfg(test)]
use crate::map::overlay::quest_ground::snapshot;
#[cfg(test)]
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::ground_stack::{
    advisory_requirements_match, matches,
};
#[cfg(test)]
use oteryn_gameplay_quests::quest::ground_stack::GroundStackSnapshot;
#[cfg(test)]
use oteryn_gameplay_quests::quest::world_callbacks::Position;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn retain_ground_candidates(
        &self,
        permit: &SpellLanePermit,
        map: &BundleMap,
        candidates: &mut Vec<&Callback>,
    ) -> bool {
        self.quests()
            .retain_ground_candidates(permit, map, candidates)
            .await
    }

    pub(super) fn ground_requirements_match(
        &self,
        runtime: &ChannelRuntimeV1,
        map: &BundleMap,
        callback: &Callback,
    ) -> bool {
        self.quests()
            .ground_requirements_match(runtime, map, callback)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::durability::item_mint::{GroundItemInstance, GroundPlacement, TypedDefinitionRef};
    use crate::foundation::{ChannelId, WorldId};
    use crate::map::view::EntryFacts;
    use oteryn_gameplay_quests::quest::world_callbacks::GroundStackEntry;

    struct Facts;
    impl MapFacts for Facts {
        fn base_entry(&self, _: TilePos, _: u8, _: u32) -> Option<EntryFacts> {
            Some(EntryFacts {
                definition: oteryn_protocol_oteryn::world_map::MapDefinition::Item(
                    std::num::NonZeroU32::MIN,
                ),
                terrain_kind: None,
                appearance_id: 100,
                blocks_projectile: false,
                pickupable: false,
                bound: false,
                count: 1,
                sub_type: 0,
            })
        }
        fn added_entry(&self, _: &AddedItem) -> Option<EntryFacts> {
            None
        }
        fn house_tile(&self, _: TilePos) -> bool {
            false
        }
        fn base_text(&self, _: u64) -> Option<&str> {
            None
        }
        fn object_revision(&self, _: u64) -> u64 {
            0
        }
    }

    #[test]
    fn ape_city_saved_route_selects_each_overlapping_map_object_once() -> Result<(), String> {
        use oteryn_gameplay_quests::quest::loader::load_embedded_quest_state;
        let state = load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let callbacks = world_callbacks::load_for(state.catalogue())?;
        let saved_stage = "oteryn:quest-progress/chosen/ape-city/stage";
        let mut tested = 0;
        for authored in callbacks.iter().filter(|callback| {
            let key = callback.key.as_str();
            key == "oteryn:quest-callback/authored-ape-city-holy-hair"
                || key.starts_with("oteryn:quest-callback/authored-ape-city-lever-")
                || matches!(
                    key,
                    "oteryn:quest-callback/authored-ape-city-gate"
                        | "oteryn:quest-callback/authored-ape-city-exit-gate"
                )
        }) {
            let supplemental = callbacks
                .iter()
                .find(|callback| {
                    callback.key.starts_with("oteryn:quest-callback/ape-city-")
                        && callback.selector.native.as_ref().is_some_and(|source| {
                            Some(source.position) == authored.selector.position
                                && Some(u16::from(source.ordinal)) == authored.selector.ordinal
                                && Some(source.appearance) == authored.selector.appearance
                        })
                })
                .ok_or("supplemental callback on the authored placement")?;
            let mut tracks: std::collections::BTreeMap<_, _> = authored
                .storage
                .iter()
                .map(|effect| (effect.track.clone(), effect.minimum))
                .collect();
            for effect in &supplemental.storage {
                tracks.insert(effect.track.clone(), effect.minimum);
            }
            assert!(tracks.get(saved_stage).is_some_and(|stage| *stage > 0));
            assert_eq!(
                unique_eligible([supplemental, authored], &tracks, None)
                    .map(|callback| &callback.key),
                Some(&authored.key),
                "{} must own the authored save",
                authored.key
            );
            if authored.key.ends_with("/authored-ape-city-gate") {
                let lever = "oteryn:quest-progress/chosen/ape-city/lever-1";
                tracks.insert(lever.into(), 0);
                assert!(
                    unique_eligible([authored, supplemental], &tracks, None).is_none(),
                    "the supplemental gate must not bypass the authored switches"
                );
            }
            tracks.insert(saved_stage.into(), 0);
            assert_eq!(
                unique_eligible([authored, supplemental], &tracks, None)
                    .map(|callback| &callback.key),
                Some(&supplemental.key),
                "{} must own the supplemental save",
                supplemental.key
            );
            tested += 1;
        }
        assert_eq!(tested, 9);
        Ok(())
    }

    #[test]
    fn nomads_advice_keeps_both_actual_ground_contracts_and_requires_unique_selection()
    -> Result<(), Box<dyn std::error::Error>> {
        use oteryn_gameplay_quests::quest::ground_stack::GroundStackEntry as ObservedEntry;
        let loaded = world_callbacks::load()?;
        let callbacks = [
            loaded
                .iter()
                .find(|c| c.key == "oteryn:quest-callback/engenc2/nomads-land-window")
                .ok_or("personal window")?,
            loaded
                .iter()
                .find(|c| c.key == "oteryn:quest-callback/m02/nomads-land/window")
                .ok_or("stateless window")?,
        ];
        for callback in callbacks {
            let native = callback.selector.native.as_ref().ok_or("native window")?;
            assert_eq!(
                native.position,
                Position {
                    x: 33216,
                    y: 32855,
                    floor: -9
                }
            );
            assert_eq!((native.ordinal, native.appearance), (1, 1744));
        }
        let tracks = std::collections::BTreeMap::new();
        assert!(
            unique_eligible(callbacks, &tracks, None).is_none(),
            "two eligible callbacks refuse without physical advice"
        );
        assert!(unique_eligible(std::iter::empty(), &tracks, None).is_none());
        let index = ItemDefinitionIndex::decode(&serde_json::to_vec(&serde_json::json!({
            "schema": "OTERYN_NATIVE_ITEM_KEYS/v1",
            "records": [
                ["oteryn:item.tibia.i2471", "definition-r1"],
                ["oteryn:item.tibia.i2904", "definition-r1"]
            ]
        }))?)?;
        let layout = |cells: &[(u16, &[u32])]| {
            let mut id = 0_u8;
            cells
                .iter()
                .map(|(x, items)| GroundStackSnapshot {
                    position: Position {
                        x: *x,
                        y: 32854,
                        floor: -9,
                    },
                    entries: items
                        .iter()
                        .map(|item| {
                            id += 1;
                            ObservedEntry {
                                instance: [id; 16],
                                item: format!("oteryn:item.tibia.i{item}"),
                                revision: "definition-r1".into(),
                                quantity: 1,
                                ordinal: u64::from(id),
                            }
                        })
                        .collect(),
                })
                .collect::<Vec<_>>()
        };
        let eligible = |snapshots: &[GroundStackSnapshot]| {
            callbacks
                .into_iter()
                .filter(|callback| {
                    advisory_requirements_match(
                        &callback.world_requirements,
                        &index,
                        &|position, count| {
                            snapshots
                                .iter()
                                .find(|snapshot| {
                                    snapshot.position == position && snapshot.entries.len() == count
                                })
                                .cloned()
                        },
                    )
                })
                .collect::<Vec<_>>()
        };
        let personal = layout(&[(33215, &[2471]), (33216, &[2471, 2904]), (33217, &[2471])]);
        let stateless = layout(&[(33215, &[2471, 2471, 2904]), (33216, &[2471, 2471, 2904])]);
        assert_eq!(
            unique_eligible(eligible(&personal), &tracks, None).map(|c| c.key.as_str()),
            Some(callbacks[0].key.as_str())
        );
        assert_eq!(
            unique_eligible(eligible(&stateless), &tracks, None).map(|c| c.key.as_str()),
            Some(callbacks[1].key.as_str())
        );
        assert!(eligible(&[]).is_empty());
        assert!(
            eligible(&personal[..2]).is_empty(),
            "missing third personal pile"
        );
        for original in [&personal, &stateless] {
            let mut wrong_order = (*original).clone();
            let last = wrong_order[1].entries.len() - 1;
            wrong_order[1].entries.swap(0, last);
            for (offset, entry) in wrong_order[1].entries.iter_mut().enumerate() {
                entry.ordinal = u64::try_from(offset)? + 10;
            }
            assert!(eligible(&wrong_order).is_empty());
            let mut wrong_revision = (*original).clone();
            wrong_revision[0].entries[0].revision = "definition-r2".into();
            assert!(eligible(&wrong_revision).is_empty());
            let mut wrong_quantity = (*original).clone();
            wrong_quantity[0].entries[0].quantity = 2;
            assert!(eligible(&wrong_quantity).is_empty());
            let mut extra = (*original).clone();
            let mut item = extra[0].entries[0].clone();
            item.instance = [99; 16];
            item.ordinal = 99;
            extra[0].entries.push(item);
            assert!(eligible(&extra).is_empty());
        }
        let mut duplicate = stateless.clone();
        duplicate[1].entries[0].instance = duplicate[0].entries[0].instance;
        assert!(
            eligible(&duplicate).is_empty(),
            "distinct tiles cannot reuse a custody root"
        );
        let mut retired = personal;
        retired[1].entries.pop();
        assert!(
            eligible(&retired).is_empty(),
            "a later observation cannot reuse the accepted layout"
        );
        Ok(())
    }

    #[test]
    fn srv7_m02_native_overlay_ground_stack_tracks_moves_and_distinct_roots()
    -> Result<(), Box<dyn std::error::Error>> {
        let (bytes, pins) = crate::map::boot::tests::bundle();
        let base = std::sync::Arc::new(crate::map::load(&bytes, &pins)?);
        let mut world_bytes = [0; 16];
        world_bytes[6] = 0x70;
        world_bytes[8] = 0x80;
        world_bytes[15] = 1;
        let mut channel_bytes = world_bytes;
        channel_bytes[15] = 2;
        let world = WorldId::decode(&world_bytes)?;
        let channel = ChannelId::decode(&channel_bytes)?;
        let mut overlay = ChannelOverlay::new(base, world, channel);
        let pos = TilePos {
            x: 2,
            y: 0,
            floor: -7,
        };
        let required = [
            GroundStackEntry {
                item: "oteryn:item.crate".into(),
                count: 1,
            },
            GroundStackEntry {
                item: "oteryn:item.amphora".into(),
                count: 1,
            },
        ];
        let ground = |id, item: &str| GroundItemInstance {
            item_instance_id: [id; 16],
            world_id: world,
            runtime_scope: overlay.runtime_scope(),
            definition: TypedDefinitionRef {
                family: "Item".into(),
                production_key: item.into(),
                revision_ref: "definition-r1".into(),
            },
            quantity: 1,
            runtime_scope_ownership_generation: 1,
            ground: GroundPlacement {
                spatial_position: [
                    2_i32.to_be_bytes().as_slice(),
                    0_i32.to_be_bytes().as_slice(),
                    (-7_i16).to_be_bytes().as_slice(),
                ]
                .concat(),
                corpse_ref: Vec::new(),
                map_revision: crate::map::overlay::map_revision(overlay.base()),
                content_revision: "fixture".into(),
                native_room_placement_context: Vec::new(),
            },
            minted_transaction_id: [id; 16],
        };
        let crate_item = ground(3, "oteryn:item.crate");
        let amphora = ground(4, "oteryn:item.amphora");
        assert!(!matches(&overlay, &Facts, pos, &required));
        overlay.add_ground(crate_item)?;
        assert!(!matches(&overlay, &Facts, pos, &required));
        let amphora_entry = overlay.add_ground(amphora.clone())?;
        assert!(matches(&overlay, &Facts, pos, &required));
        overlay.remove(pos, amphora_entry)?;
        assert!(!matches(&overlay, &Facts, pos, &required));
        let mut wrong_revision = amphora;
        wrong_revision.definition.revision_ref = "definition-r2".into();
        overlay.add_ground(wrong_revision)?;
        assert!(!matches(&overlay, &Facts, pos, &required));
        Ok(())
    }
}
