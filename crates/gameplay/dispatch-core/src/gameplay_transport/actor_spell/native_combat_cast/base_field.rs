//! A field retained in the bundle has no durable ground-item instance.
//! Hold the exact placement until the caster transaction installs its receipt.
use crate::content::{ReferenceItemField, ReferenceItemType, native_gameplay::NativeGameplayState};
use crate::map::{
    boot::BundleMap,
    facts::{PreparedSceneClose, QuestCallbackProjection},
    overlay::TilePos,
    view::{EntryFacts, EntrySource, compose_tile},
};
use oteryn_gameplay_spell_rules::native_items::{NativeItemRef, WorldItemFacts};

pub struct BaseField<'a> {
    map: &'a BundleMap,
    key: u64,
    entry: EntryFacts,
    pub fact: WorldItemFacts,
}

impl<'a> BaseField<'a> {
    pub fn visible(
        map: &'a BundleMap,
        content: &NativeGameplayState,
        pos: TilePos,
    ) -> Result<Option<Self>, crate::map::view::ViewError> {
        Self::visible_above(map, content, pos, None)
    }

    /// The field that lies on top of `below`, or any field of the tile without it.
    pub fn visible_above(
        map: &'a BundleMap,
        content: &NativeGameplayState,
        pos: TilePos,
        below: Option<u8>,
    ) -> Result<Option<Self>, crate::map::view::ViewError> {
        let Some(tile) = compose_tile(&map.overlay, &map.facts.pinned(), pos)? else {
            return Ok(None);
        };
        for entry in tile.entries {
            let EntrySource::Base {
                placement_key: key, ..
            } = entry.source
            else {
                continue;
            };
            if below.is_some_and(|below| {
                crate::map::view::placement_of(key).is_none_or(|(_, ordinal)| ordinal <= below)
            }) {
                continue;
            }
            let Some(policy) =
                content.item_policy_for_source_id(u32::from(entry.facts.appearance_id))
            else {
                continue;
            };
            let record = policy.record();
            let ReferenceItemField::Known(class) = &record.semantics.classification else {
                continue;
            };
            if matches!(
                class.item_type,
                ReferenceItemField::Known(ReferenceItemType::MagicField)
            ) {
                return Ok(Some(Self {
                    map,
                    key,
                    entry: entry.facts,
                    fact: WorldItemFacts {
                        instance_key: format!("base:{key}"),
                        item: NativeItemRef {
                            key: record.authoring.item.key.clone(),
                            revision: record.authoring.item.revision.clone(),
                        },
                        movable: false,
                        script_tagged: map.facts.quest_callback_source_bound(key),
                        action_tagged: entry.facts.bound,
                    },
                }));
            }
        }
        Ok(None)
    }

    pub fn reserve(self, instance: &str) -> Option<PreparedSceneClose> {
        if self.fact.instance_key != instance || self.fact.action_tagged || self.fact.script_tagged
        {
            return None;
        }
        // Only original, unmodified placements are eligible.
        reserve(&self.map.facts, self.key, self.entry)
    }
}

fn reserve(
    map: &crate::map::facts::BundleFacts,
    key: u64,
    entry: EntryFacts,
) -> Option<PreparedSceneClose> {
    map.stage_fenced_scene(
        key,
        0,
        entry,
        Some(&QuestCallbackProjection::Scene {
            mutations: Vec::new(),
            remove_self: true,
            source_reset: None,
        }),
    )
}

#[cfg(test)]
#[test]
fn competing_field_casts_release_or_publish_one_placement() -> Result<(), &'static str> {
    use crate::map::view::{MapFacts, placement_key};
    use oteryn_protocol_oteryn::world_map::MapDefinition;
    let map = crate::map::facts::BundleFacts::default();
    let pos = TilePos {
        x: 8,
        y: 8,
        floor: -7,
    };
    let key = placement_key(pos, 1).ok_or("field")?;
    let entry = EntryFacts {
        definition: MapDefinition::Item(std::num::NonZeroU32::MIN),
        terrain_kind: None,
        appearance_id: 2123,
        blocks_projectile: false,
        pickupable: false,
        bound: false,
        count: 1,
        sub_type: 0,
    };
    let prepare = || reserve(&map, key, entry);
    let pending = prepare().ok_or("first caster")?;
    assert!(prepare().is_none());
    assert!(!map.base_hidden(key));
    drop(pending);
    assert!(!map.base_hidden(key));
    prepare().ok_or("second caster")?.publish();
    assert!(map.base_hidden(key));
    assert!(prepare().is_none());
    Ok(())
}
