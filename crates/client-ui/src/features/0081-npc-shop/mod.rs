//! NPC shop look and sell-all panel state and protocol mapping.
pub use oteryn_client_runtime::npc_shop::{
    CommandStatus, EntityRef, NpcIntentDisposition, NpcShopCommand, NpcShopResponse, NpcTradeSide,
    npc_shop,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    Look(npc_shop::NpcShopIntent),
    SellAll(npc_shop::NpcShopIntent),
}

/// Owns pending Look and Sell All actions directly and Buy and Sell through [`LiveShop`].
///
/// | Event | Next state |
/// | --- | --- |
/// | Submit Buy, Sell, Look or Sell All | Set the action's pending flag and reserve its request ID |
/// | Another submit while pending or against a retired quote | Keep the current owner and send nothing |
/// | Presentation dismissal or an unrelated open catalogue update | Keep the current owner |
/// | OK without a balance follow-up | Released when the reply is applied |
/// | OK with a balance follow-up | Pending until inventory and balances are published |
/// | Stale | Pending until the refreshed catalogue or refresh refusal is applied |
/// | Any other refusal | Released with feedback |
/// | Queue send fails | Clear the request and show session-ended feedback |
/// | Exchange fails | Clear the request if it still owns the action |
/// | Server closes the shop, changes NPC, or resets the session or activity | Retire the request and clear the pending flags and packed option |
/// | A retired command or reply arrives | Keep the current owner |
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NpcShopPanel {
    pub live: LiveShop,
    pub sale_exclusions: std::collections::BTreeSet<u32>,
    pub selected: bool,
    pub open: bool,
    pub pending: bool,
    pub request_id: Option<u64>,
    pub result: Option<npc_shop::NpcShopResult>,
    pub feedback: Option<&'static str>,
}

impl NpcShopPanel {
    pub fn is_pending(&self) -> bool {
        self.pending || self.live.is_pending()
    }

    pub fn apply_window(&mut self, window: npc_service::NpcTradeWindow) {
        if window.open.is_none()
            || self
                .live
                .window
                .open
                .zip(window.open)
                .is_some_and(|((previous, _), (next, _))| previous != next)
        {
            self.finish_request();
        }
        crate::trade_details::apply_window(&mut self.live, window);
    }

    /// Identifies a queued action across catalogue changes and mailbox resets.
    pub fn reserve_request(&mut self) -> u64 {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT_REQUEST: AtomicU64 = AtomicU64::new(0);
        let request_id = NEXT_REQUEST.fetch_add(1, Ordering::Relaxed);
        self.request_id = Some(request_id);
        request_id
    }

    pub fn finish_request(&mut self) {
        self.request_id = None;
        self.pending = false;
        self.live.finish_trade();
        if self.live.feedback == tr!("Trade pending") {
            self.live.feedback.clear();
        }
    }
}

pub fn request(panel: &mut NpcShopPanel, intent: Intent) -> Option<NpcShopCommand> {
    if !panel.selected || panel.is_pending() {
        return None;
    }
    let mut value = match intent {
        Intent::Look(value) | Intent::SellAll(value) => value,
    };
    if matches!(intent, Intent::SellAll(_))
        && panel.live.window.open == Some((value.npc_actor, value.catalogue_revision))
        && panel
            .live
            .window
            .offers
            .get(value.offer_index as usize)
            .is_some_and(|offer| panel.sale_exclusions.contains(&offer.item_definition_ref))
    {
        panel.feedback = Some("Excluded from quick selling");
        return None;
    }
    value.action = match intent {
        Intent::Look(_) => npc_shop::NpcShopAction::Look,
        Intent::SellAll(_) => npc_shop::NpcShopAction::SellAll,
    };
    npc_shop::encode_npc_shop_intent(&value).ok()?;
    panel.pending = true;
    panel.result = None;
    panel.feedback = None;
    // The next reply belongs to this action, not to the purchase before it.
    panel.live.purchase = None;
    Some(NpcShopCommand(value))
}

/// Applies the terminal reply after any follow-up has completed.
pub fn apply_result(panel: &mut NpcShopPanel, response: &NpcShopResponse) {
    panel.finish_request();
    let Some(result) = response.result.clone() else {
        panel.feedback = Some(tr!("NPC shop request refused by the command gate"));
        return;
    };
    panel.feedback = match result.disposition {
        NpcIntentDisposition::Ok => None,
        NpcIntentDisposition::NotInRange => Some(tr!("NPC shop refused: not in range")),
        NpcIntentDisposition::NoConversation => Some(tr!("NPC shop refused: no open conversation")),
        NpcIntentDisposition::RateLimited => Some(tr!("NPC shop refused: rate limited")),
        NpcIntentDisposition::Stale => Some(tr!("NPC shop refused: stale catalogue or price")),
        NpcIntentDisposition::InsufficientFunds => Some(tr!("Insufficient funds")),
        NpcIntentDisposition::InsufficientCapacity => Some(tr!("Capacity")),
        NpcIntentDisposition::Rejected => Some(tr!("NPC shop request rejected")),
    };
    panel.result = Some(result);
}

pub fn panel_text(panel: &NpcShopPanel) -> String {
    if !panel.selected {
        return tr!("NPC shop is unavailable in this session").into();
    }
    if panel.pending {
        return tr!("NPC shop request pending").into();
    }
    if let Some(feedback) = panel.feedback {
        return feedback.into();
    }
    match panel.result.as_ref() {
        Some(result) if !result.look_text.is_empty() => result.look_text.clone(),
        Some(result) if result.sold_units != 0 => lfmt!(
            "Sold {} units for {} gold",
            result.sold_units,
            result.total_gold_units
        ),
        Some(_) => tr!("NPC shop ready").into(),
        None => tr!("Select a live NPC trade offer").into(),
    }
}

#[cfg(test)]
#[path = "tests/e2e_e01.rs"]
mod e2e_e01;

#[cfg(test)]
#[path = "tests/e2e_w05c.rs"]
mod e2e_w05c;

#[cfg(test)]
#[path = "tests/state.rs"]
mod tests;

/// Production NPC prerequisite reducer. Closed windows retain no stale offers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NpcServicePanel {
    pub conversation: Option<npc_service::NpcConversation>,
    pub window: Option<npc_service::NpcTradeWindow>,
}

pub use oteryn_client_runtime::npc_shop::npc_service;

pub fn apply_conversation(panel: &mut NpcServicePanel, payload: &[u8]) -> bool {
    let Ok(conversation) = npc_service::decode_npc_conversation(payload) else {
        return false;
    };
    if conversation.open.is_none() {
        panel.window = None;
    }
    panel.conversation = Some(conversation);
    true
}

pub fn apply_window(panel: &mut NpcServicePanel, payload: &[u8]) -> bool {
    apply_window_selected(panel, payload, &[])
}

pub fn apply_window_selected(
    panel: &mut NpcServicePanel,
    payload: &[u8],
    selected: &[u32],
) -> bool {
    use npc_service::{CAPABILITY_NPC_PACKED_QUOTES_V1, CAPABILITY_TRADE_DETAILS_V1};
    let Ok(window) = npc_service::decode_npc_trade_window_selected(
        payload,
        selected.contains(&CAPABILITY_TRADE_DETAILS_V1),
        selected.contains(&CAPABILITY_NPC_PACKED_QUOTES_V1),
    ) else {
        return false;
    };
    panel.window = Some(window);
    true
}

pub fn buy_request(
    panel: &NpcServicePanel,
    offer_index: usize,
) -> Option<npc_service::NpcTradeIntent> {
    let window = panel.window.as_ref()?;
    let (npc_actor, catalogue_revision) = window.open?;
    let offer = window.offers.get(offer_index)?;
    (offer.side == NpcTradeSide::Buy).then_some(npc_service::NpcTradeIntent {
        npc_actor,
        catalogue_revision,
        offer_index: u32::try_from(offer_index).ok()?,
        side: offer.side,
        quantity: 1,
        expected_unit_price: offer.unit_price,
    })
}

#[cfg(test)]
#[path = "tests/live.rs"]
mod live_tests;

mod state;
pub use state::{LiveShop, Quote, ShopOptions};

mod input;
pub use input::parse_amount;
