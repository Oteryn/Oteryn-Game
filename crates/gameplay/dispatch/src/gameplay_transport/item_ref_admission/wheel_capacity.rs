//! Add the existing live Premium view to item capacity decisions.
use super::NativeItemWeights;
use crate::durability::imbuement::ImbuementCheckpoint;
use crate::durability::item_loop_move::ItemLoopContent;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_transfer::{ItemDefinitionFacts, ItemWeightLookup, ItemWeightRefused};
use crate::durability::player_trade::PlayerTradeContent;
use crate::foundation::GameSessionId;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator;

pub(in crate::gameplay_transport) struct WheelItemWeights<'a> {
    content: NativeItemWeights<'a>,
    premium: Option<&'a SpellPremiumCoordinator>,
    suspended_imbuements: Vec<String>,
    cyclopedia_membership: Option<Vec<(u32, u32)>>,
}

impl<'a> NativeItemWeights<'a> {
    pub(in crate::gameplay_transport) fn with_wheel(
        self,
        premium: Option<&'a SpellPremiumCoordinator>,
    ) -> WheelItemWeights<'a> {
        WheelItemWeights {
            content: self,
            premium,
            suspended_imbuements: Vec::new(),
            cyclopedia_membership: None,
        }
    }
}

impl WheelItemWeights<'_> {
    pub(in crate::gameplay_transport) fn with_cyclopedia(
        mut self,
        membership: Option<Vec<(u32, u32)>>,
    ) -> Self {
        self.cyclopedia_membership = membership;
        self
    }

    pub(in crate::gameplay_transport) fn with_pending_imbuements(
        mut self,
        pending: Option<&ImbuementCheckpoint>,
    ) -> Self {
        self.suspended_imbuements = pending
            .into_iter()
            .flat_map(|checkpoint| &checkpoint.changes)
            .map(|change| change.occurrence.clone())
            .collect();
        self
    }
}

impl<'a> NativeItemWeights<'a> {
    /// The move's spell lane keeps this checkpoint snapshot current through commit.
    pub(in crate::gameplay_transport) async fn for_pickup(
        self,
        owner: &ComposedFreshAdmission<'a, '_, '_>,
        session: GameSessionId,
    ) -> WheelItemWeights<'a> {
        let clocks = owner.states.timed_items.imbuements.lock().await;
        self.with_wheel(owner.premium_coordinator)
            .with_pending_imbuements(
                clocks
                    .get(&session)
                    .and_then(|clock| clock.pending.as_ref()),
            )
    }
}

impl ItemWeightLookup for WheelItemWeights<'_> {
    fn generation_digest(&self) -> [u8; 32] {
        self.content.generation_digest()
    }
    fn weight_of(&self, definition: &TypedDefinitionRef) -> Result<u32, ItemWeightRefused> {
        self.content.weight_of(definition)
    }
    fn imbuement_suspended(&self, occurrence: &str) -> bool {
        self.suspended_imbuements.iter().any(|id| id == occurrence)
    }

    fn wheel_premium_current(&self, account: [u8; 16]) -> bool {
        // Delivery is settled by session admission/refresh. Missing delivery, stale authority
        // and clock loss remain closed; durable Premium evidence cannot reopen this view.
        self.premium
            .is_some_and(|owner| owner.view(account).premium_gate().premium_current())
    }
}

impl ItemLoopContent for WheelItemWeights<'_> {
    fn npc_outfit_content(&self) -> Option<&crate::content::native_gameplay::NativeGameplayState> {
        self.content.npc_outfit_content()
    }
    fn npc_cyclopedia_membership(&self) -> Option<&[(u32, u32)]> {
        self.cyclopedia_membership.as_deref()
    }
    fn loop_content_digest(&self) -> [u8; 32] {
        self.content.loop_content_digest()
    }
    fn loop_facts(&self, definition: &TypedDefinitionRef) -> Option<ItemDefinitionFacts> {
        self.content.loop_facts(definition)
    }
    fn loop_native_corpse_facts(
        &self,
        definition: &TypedDefinitionRef,
    ) -> Option<ItemDefinitionFacts> {
        self.content.loop_native_corpse_facts(definition)
    }
    fn loop_ground_facts(&self, definition: &TypedDefinitionRef) -> Option<ItemDefinitionFacts> {
        self.content.loop_ground_facts(definition)
    }
    fn loop_definition(&self, reference: u32) -> Option<TypedDefinitionRef> {
        self.content.loop_definition(reference)
    }
    fn is_quiver(&self, definition: &TypedDefinitionRef) -> bool {
        self.content.is_quiver(definition)
    }
    fn is_ammunition(&self, definition: &TypedDefinitionRef) -> bool {
        self.content.is_ammunition(definition)
    }
    fn managed_item_category(
        &self,
        definition: &TypedDefinitionRef,
    ) -> Option<oteryn_gameplay_items::quick_loot::LootCategory> {
        self.content.managed_item_category(definition)
    }

    fn loot_category(
        &self,
        definition: &TypedDefinitionRef,
    ) -> oteryn_gameplay_items::quick_loot::LootCategory {
        self.content.loot_category(definition)
    }
}

impl PlayerTradeContent for WheelItemWeights<'_> {
    fn player_trade_flags(
        &self,
        definition: &TypedDefinitionRef,
    ) -> Option<(oteryn_gameplay_economy::player_trade::TradeFlag, bool)> {
        self.content.player_trade_flags(definition)
    }
}
