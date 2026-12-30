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
        self.map.facts.stage_fenced_scene(
            self.key,
            0,
            self.entry,
            Some(&QuestCallbackProjection::Scene {
                mutations: Vec::new(),
                remove_self: true,
                source_reset: None,
            }),
        )
    }
}
