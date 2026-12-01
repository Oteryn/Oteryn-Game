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
use crate::gameplay_transport::timed_item::TimedRuntime;

pub(in crate::gameplay_transport) struct WheelItemWeights<'a> {
    content: NativeItemWeights<'a>,
    premium: Option<&'a SpellPremiumCoordinator>,
    suspended_imbuements: ImbuementSuspensions<'a>,
}

enum ImbuementSuspensions<'a> {
    Snapshot(Vec<String>),
    Live(&'a TimedRuntime),
}

impl<'a> NativeItemWeights<'a> {
    pub(in crate::gameplay_transport) fn with_wheel(
        self,
        premium: Option<&'a SpellPremiumCoordinator>,
    ) -> WheelItemWeights<'a> {
        WheelItemWeights {
            content: self,
            premium,
            suspended_imbuements: ImbuementSuspensions::Snapshot(Vec::new()),
        }
    }
}

impl WheelItemWeights<'_> {
    pub(in crate::gameplay_transport) fn with_pending_imbuements(
        mut self,
        pending: Option<&ImbuementCheckpoint>,
    ) -> Self {
        self.suspended_imbuements = ImbuementSuspensions::Snapshot(
            pending
                .into_iter()
                .flat_map(|checkpoint| &checkpoint.changes)
                .map(|change| change.occurrence.clone())
                .collect(),
        );
        self
    }
}

impl<'a> NativeItemWeights<'a> {
    /// Pickup only needs the recipient's checkpoint. The spell lane keeps it current.
    pub(in crate::gameplay_transport) fn for_pickup(
        self,
        owner: &ComposedFreshAdmission<'a, '_, '_>,
        session: GameSessionId,
    ) -> WheelItemWeights<'a> {
        let clocks = owner.states.timed_items.imbuement_clocks();
        self.with_wheel(owner.premium_coordinator)
            .with_pending_imbuements(
                clocks
                    .get(&session)
                    .and_then(|clock| clock.pending.as_ref()),
            )
    }

    /// Consult pending occurrences at the durable capacity decision. A trade
    /// uses the same lookup for both participants.
    pub(in crate::gameplay_transport) fn for_admission<'w>(
        self,
        owner: &'w ComposedFreshAdmission<'_, '_, '_>,
    ) -> WheelItemWeights<'w>
    where
        'a: 'w,
    {
        let content: NativeItemWeights<'w> = self;
        content.with_suspended_imbuements(owner, owner.premium_coordinator)
    }

    pub(in crate::gameplay_transport) fn with_suspended_imbuements<'w>(
        self,
        owner: &'w ComposedFreshAdmission<'_, '_, '_>,
        premium: Option<&'w SpellPremiumCoordinator>,
    ) -> WheelItemWeights<'w>
    where
        'a: 'w,
    {
        WheelItemWeights {
            content: self,
            premium,
            suspended_imbuements: ImbuementSuspensions::Live(&owner.states.timed_items),
        }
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
        match &self.suspended_imbuements {
            ImbuementSuspensions::Snapshot(occurrences) => {
                occurrences.iter().any(|id| id == occurrence)
            }
            ImbuementSuspensions::Live(timed) => timed.imbuement_suspended(occurrence),
        }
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
