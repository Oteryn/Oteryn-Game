//! I19 use-with adapter. The craft receipt, resource save and live successor share one window.

use super::*;
use crate::durability::item_craft::ItemCraftRequest;
use crate::foundation::{ExactActorRef, GameSessionId};
use crate::spell::cast::PlayerSpellState;
use oteryn_gameplay_items::item_craft::enchanting as rules;

#[derive(Debug)]
pub struct PendingEnchanting {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    pub request: ItemCraftRequest,
    pub before: PlayerSpellState,
    pub after: PlayerSpellState,
}

impl AdmissionOwners<'_, '_, '_> {
    /// 11.40 retired melee weapon enchanting: an enchanted gem on a sword, axe or
    /// club. The pinned definitions answer before any lane, holder or receipt.
    pub async fn is_legacy_weapon_enchanting(
        &self,
        source: std::num::NonZeroU32,
        target: std::num::NonZeroU32,
    ) -> bool {
        use crate::content::{ReferenceItemField::Known, ReferenceWeaponType};
        let Some(native) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
        else {
            return false;
        };
        let runtime = self.runtime.lock().await;
        let Some(index) = pinned_index(&runtime, self.active_generation) else {
            return false;
        };
        index.definition_at(source).is_some_and(|(key, _)| {
            rules::source_id(key).is_some_and(|id| rules::ENCHANTED.contains(&id))
        }) && index
            .definition_at(target)
            .and_then(|(key, revision)| native.item_policy(key, revision))
            .is_some_and(|policy| {
                matches!(
                    &policy.record().semantics.weapon,
                    Known(weapon) if matches!(
                        weapon.weapon_type,
                        Known(
                            ReferenceWeaponType::Sword
                                | ReferenceWeaponType::Axe
                                | ReferenceWeaponType::Club
                        )
                    )
                )
            })
    }
}

impl AdmissionOwners<'_, '_, '_> {
    pub async fn is_legacy_gem_use(
        &self,
        actor: ExactActorRef,
        source: std::num::NonZeroU32,
        intent: &UseIntent,
        target: Option<ItemKey>,
    ) -> bool {
        if intent.use_with.is_some() || intent.use_with_position.is_some() {
            return false;
        }
        let runtime = self.runtime.lock().await;
        let Some(index) = pinned_index(&runtime, self.active_generation) else {
            return false;
        };
        let Some((key, _)) = index.definition_at(source) else {
            return false;
        };
        if !rules::source_id(key).is_some_and(|id| rules::GEMS.contains(&id)) {
            return false;
        }
        let Some(map_target) = &intent.use_with_map_item else {
            return true;
        };
        if runtime.read_actor_position(actor).is_err() {
            return false;
        }
        let Some(map) = self.bundle_map() else {
            return false;
        };
        let facts = map.facts.pinned();
        let map = super::super::world_map::MapViewSource {
            overlay: &map.overlay,
            facts: &facts,
            content_generation: runtime.content_pin().client_artifact_digest(),
            reset_epoch: self.reset_epoch,
        };
        legacy_shrine(&map, index, map_target, target)
    }
}

fn legacy_shrine<F: MapFacts>(
    map: &super::super::world_map::MapViewSource<'_, F>,
    index: &crate::content::item_ref::ItemDefinitionIndex,
    intent_target: &MapUseTarget,
    target: Option<ItemKey>,
) -> bool {
    base_map_target(map, intent_target, target)
        .and_then(|(pos, key)| {
            let tile = view::compose_tile(map.overlay, map.facts, pos).ok()??;
            let entry = tile
                .entries
                .iter()
                .find(|entry| entry.source.key() == key)?;
            let MapDefinition::Item(reference) = entry.facts.definition else {
                return None;
            };
            let (key, _) = index.definition_at(reference)?;
            rules::source_id(key)
        })
        .is_some_and(|id| (146..=161).contains(&id))
}

pub fn base_map_target<F: MapFacts>(
    map: &super::super::world_map::MapViewSource<'_, F>,
    intent_target: &MapUseTarget,
    target: Option<ItemKey>,
) -> Option<(crate::map::overlay::TilePos, MapEntryKey)> {
    use super::super::world_map::{MapHandleTarget, resolve_map_handle, resolve_map_target};
    match intent_target {
        MapUseTarget::Object(object) => resolve_map_target(map, object, |_| None::<()>)
            .ok()
            .map(|resolved| (resolved.pos, MapEntryKey::Base(resolved.placement_key))),
        MapUseTarget::Item(_) => target
            .and_then(|key| resolve_map_handle(map, key).ok())
            .and_then(|resolved| match resolved {
                MapHandleTarget::Base {
                    pos, placement_key, ..
                } => Some((pos, MapEntryKey::Base(placement_key))),
                _ => None,
            }),
    }
}
