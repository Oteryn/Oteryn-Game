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
