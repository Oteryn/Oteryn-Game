//! Continue the user's bulk sale only after a successful acknowledgement.
use super::*;

pub(super) fn eligible(
    panel: &oteryn_client_ui::npc_shop::NpcShopPanel,
) -> impl Iterator<Item = Quote> + '_ {
    panel.live.quotes().into_iter().filter(|q| {
        q.side == NpcTradeSide::Sell
            && q.count == 1
            && panel.live.quote_sale_owned(*q) > 0
            && !panel.sale_exclusions.contains(&q.item)
    })
}

pub(super) fn advance(
    state: &mut State,
    owner: &HostOwner,
    link: &crate::play::PlayLink,
    panel: &oteryn_client_ui::npc_shop::NpcShopPanel,
) {
    if state.sales.is_empty() {
        return;
    }
    if owner.modal_active() || !link.npc_shop_is_open() || state.side != Some(NpcTradeSide::Sell) {
        state.sales.clear();
        return;
    }
    if panel.pending {
        return;
    }
    let rejected = oteryn_session::NpcIntentDisposition::Rejected;
    let Some(result) = panel
        .result
        .as_ref()
        .filter(|r| panel.feedback.is_none() || r.disposition == rejected)
    else {
        state.sales.clear();
        return;
    };
    match result.disposition {
        oteryn_session::NpcIntentDisposition::Ok if result.sold_units > 0 => {
            if state
                .sale_inventory
                .is_some_and(|(quote, before)| panel.live.quote_sale_owned(quote) >= before)
            {
                return;
            }
        }
        // The server refuses one type it will not take (an equipped tiered or imbued item,
        // shop_options.rs), which the inventory view cannot tell apart; sell the other types.
        oteryn_session::NpcIntentDisposition::Rejected => {}
        _ => {
            state.sales.clear();
            return;
        }
    }
    while let Some(quote) = state.sales.pop_front() {
        if panel.sale_exclusions.contains(&quote.item) {
            continue;
        }
        if panel.live.look(quote).is_none() {
            state.sales.clear();
            return;
        }
        if panel.live.quote_sale_owned(quote) > 0 {
            state.sale_inventory = Some((quote, panel.live.quote_sale_owned(quote)));
            if !link.npc_sell_all_request(quote) {
                state.sales.clear();
            }
            return;
        }
    }
}
