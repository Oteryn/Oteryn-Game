//! Core part of `gameplay_transport::item_ref_admission`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::content::ActiveGeneration;
use crate::content::item_ref::ItemDefinitionIndex;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_transfer::{ItemStackClass, ItemWeightLookup, ItemWeightRefused};
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::capabilities::{
    ITEM_VIEW_OFFERED_CAPABILITIES, OfferedCapability, PRODUCTION_OFFERED_CAPABILITIES,
};
pub use oteryn_gameplay_items::item_ref_admission::definition_ref;
use oteryn_gameplay_items::item_ref_admission::{
    generation_inbox_item_facts, generation_item_facts,
};

/// The non-empty Item definition index of the active generation, if it pins one.
pub fn item_index(generation: Option<&ActiveGeneration>) -> Option<&ItemDefinitionIndex> {
    generation?
        .native_gameplay()?
        .item_index()
        .map(|index| &**index)
        .filter(|index| !index.is_empty())
}

/// The Item definition index of `admission`'s generation while the Channel content pin is that
/// same generation; `None` otherwise, and then no item is named at all.
pub fn pinned_index<'g>(
    runtime: &ChannelRuntimeV1,
    generation: Option<&'g ActiveGeneration>,
) -> Option<&'g ItemDefinitionIndex> {
    let generation = generation?;
    let index = item_index(Some(generation))?;
    (runtime.content_pin().server_artifact_digest()
        == generation.identity().server_artifact_digest())
    .then_some(index)
}

pub fn native_item_appearance(
    native: &crate::content::native_gameplay::NativeGameplayState,
    key: &str,
    revision: &str,
) -> Option<std::num::NonZeroU16> {
    let policy = native.item_policy(key, revision)?;
    if policy.source_digest() != native.source_digest() {
        return None;
    }
    // Native policy qualification proves the source binding, including aliases.
    // A generation-local ordinal is never interpreted as an appearance number.
    let id = policy
        .record()
        .production_binding
        .external_id
        .parse::<u16>()
        .ok()?;
    std::num::NonZeroU16::new(id)
}

/// D1211: resolve every locked carried definition from this exact admitted native generation.
pub struct NativeItemWeights<'a>(pub &'a NativeGameplayState);

mod wheel_capacity;
pub use wheel_capacity::WheelItemWeights;

/// The live state that the weight lookups read; the dispatch's authority implements it.
pub trait LiveWeightOwner<'a> {
    fn live_premium(&self)
    -> Option<&'a super::spell_premium_coordinator::SpellPremiumCoordinator>;
    fn live_imbuements(
        &self,
        session: Option<crate::foundation::GameSessionId>,
    ) -> super::imbuement_clock::ImbuementAvailability;
}

impl ItemWeightLookup for NativeItemWeights<'_> {
    fn generation_digest(&self) -> [u8; 32] {
        self.0.source_digest()
    }

    fn weight_of(&self, definition: &TypedDefinitionRef) -> Result<u32, ItemWeightRefused> {
        let facts = generation_item_facts(self.0, definition)
            .map_err(|_| ItemWeightRefused::DefinitionMismatch)?;
        if facts.stack == ItemStackClass::Unknown {
            return Err(ItemWeightRefused::DefinitionMismatch);
        }
        facts.weight.ok_or(ItemWeightRefused::Unknown)
    }
}

/// Inbox custody admits the pinned immovable Hireling lamp without widening
/// ordinary carried-item admission. Existing carried definitions keep their facts.
pub struct NativeInboxItemWeights<'a> {
    native: &'a NativeGameplayState,
    premium: Option<&'a super::spell_premium_coordinator::SpellPremiumCoordinator>,
    imbuements: super::imbuement_clock::ImbuementAvailability,
}

impl<'a> NativeInboxItemWeights<'a> {
    pub fn new(native: &'a NativeGameplayState, owner: &impl LiveWeightOwner<'a>) -> Self {
        Self {
            native,
            premium: owner.live_premium(),
            imbuements: owner.live_imbuements(None),
        }
    }
}

impl ItemWeightLookup for NativeInboxItemWeights<'_> {
    fn generation_digest(&self) -> [u8; 32] {
        self.native.source_digest()
    }

    fn weight_of(&self, definition: &TypedDefinitionRef) -> Result<u32, ItemWeightRefused> {
        let facts = generation_inbox_item_facts(self.native, definition)
            .map_err(|_| ItemWeightRefused::DefinitionMismatch)?;
        if facts.stack == ItemStackClass::Unknown {
            return Err(ItemWeightRefused::DefinitionMismatch);
        }
        facts.weight.ok_or(ItemWeightRefused::Unknown)
    }

    fn imbuement_suspended(&self, occurrence: &str) -> bool {
        self.imbuements.is_suspended(occurrence)
    }

    fn wheel_premium_current(&self, account: [u8; 16]) -> bool {
        self.premium
            .is_some_and(|owner| owner.view(account).premium_gate().premium_current())
    }
}

/// MAP-ITEM-REF-1 Part B: set atomically with the composed corpse observation
/// ([`visible_corpses_near`]), [`observe_item_target`] and [`take_corpse_entry`] (CP ruling on Codex
/// 4201178872).
pub const ITEM_VIEW_OFFERED: bool = true;

pub fn offered_capabilities(
    active_generation: Option<&ActiveGeneration>,
) -> &'static [OfferedCapability] {
    offered_capabilities_when(ITEM_VIEW_OFFERED, active_generation)
}

pub fn offered_capabilities_when(
    item_view_offered: bool,
    active_generation: Option<&ActiveGeneration>,
) -> &'static [OfferedCapability] {
    if item_view_offered && item_index(active_generation).is_some() {
        ITEM_VIEW_OFFERED_CAPABILITIES
    } else {
        PRODUCTION_OFFERED_CAPABILITIES
    }
}
