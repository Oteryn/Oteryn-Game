use crate::combat_input::{PendingNpcCommand, PlayCommand};
use crate::play::{PlayLink, mailbox::lock};
use oteryn_client_ui::npc_shop::Intent;
impl PlayLink {
    pub fn npc_shop_request(&self, intent: Intent) {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mut mailbox.npc_shop;
        let value = match intent {
            Intent::Look(value) | Intent::SellAll(value) => value,
        };
        if matches!(intent, Intent::SellAll(_))
            && (value.side != oteryn_client_ui::npc_shop::NpcTradeSide::Sell
                || panel
                    .live
                    .window
                    .offers
                    .get(value.offer_index as usize)
                    .is_none_or(|offer| offer.count != 1))
        {
            return;
        }
        if panel.live.matches_offer(
            value.npc_actor,
            value.catalogue_revision,
            value.offer_index,
            value.side,
            value.expected_unit_price,
        ) {
            send_offer(panel, &self.commands, intent);
        }
    }
}
impl PlayLink {
    pub fn npc_trade_request(&self, quote: oteryn_client_ui::npc_shop::Quote, amount: u32) {
        trade_request(&self.mailbox, &self.commands, quote, amount);
    }
}
pub(in crate::play) fn trade_request(
    shared: &crate::play::mailbox::SharedMailbox,
    commands: &tokio::sync::mpsc::UnboundedSender<PlayCommand>,
    quote: oteryn_client_ui::npc_shop::Quote,
    amount: u32,
) {
    let mut mailbox = lock(shared);
    if mailbox.npc_shop.is_pending() {
        return;
    }
    // Headless callers can submit without opening the weight inspector.
    mailbox.npc_shop.live.inspection_selected = mailbox.npc_shop.live.weight_pending.is_some();
    mailbox.npc_shop.live.free_capacity = mailbox.inventory.capacity.map(|c| c.free);
    let Some(intent) =
        oteryn_client_ui::npc_dialogue::trade_request(&mut mailbox.npc_shop.live, quote, amount)
    else {
        return;
    };
    mailbox.npc_shop.result = None;
    mailbox.npc_shop.feedback = None;
    let request_id = mailbox.npc_shop.reserve_request();
    let command = PlayCommand::NpcTrade(PendingNpcCommand { request_id, intent });
    if commands.send(command).is_err() {
        mailbox.npc_shop.finish_request();
        mailbox.npc_shop.live.feedback = tr!("Session ended").into();
    }
}

pub(in crate::play) fn offer_request(
    shared: &crate::play::mailbox::SharedMailbox,
    commands: &tokio::sync::mpsc::UnboundedSender<PlayCommand>,
    quote: oteryn_client_ui::npc_shop::Quote,
    sell_all: bool,
) -> bool {
    let mut mailbox = lock(shared);
    if mailbox.npc_shop.is_pending() {
        return false;
    }
    if sell_all
        && (quote.side != oteryn_client_ui::npc_shop::NpcTradeSide::Sell || quote.count != 1)
    {
        return false;
    }
    let Some(look) = mailbox.npc_shop.live.look(quote) else {
        return false;
    };
    send_offer(
        &mut mailbox.npc_shop,
        commands,
        if sell_all {
            Intent::SellAll(look)
        } else {
            Intent::Look(look)
        },
    )
}

fn send_offer(
    panel: &mut oteryn_client_ui::npc_shop::NpcShopPanel,
    commands: &tokio::sync::mpsc::UnboundedSender<PlayCommand>,
    intent: Intent,
) -> bool {
    let Some(intent) = oteryn_client_ui::npc_shop::request(panel, intent) else {
        return false;
    };
    let request_id = panel.reserve_request();
    let command = PlayCommand::NpcShop(PendingNpcCommand { request_id, intent });
    if commands.send(command).is_err() {
        panel.finish_request();
        panel.feedback = Some(tr!("Session ended"));
        return false;
    }
    true
}

impl PlayLink {
    pub fn npc_sell_all_request(&self, quote: oteryn_client_ui::npc_shop::Quote) -> bool {
        offer_request(&self.mailbox, &self.commands, quote, true)
    }
}

impl PlayLink {
    pub fn npc_shop_options(&self, options: oteryn_client_ui::npc_shop::ShopOptions) -> bool {
        let mut mailbox = lock(&self.mailbox);
        !mailbox.npc_shop.is_pending() && mailbox.npc_shop.live.set_options(options)
    }
    pub fn npc_shop_open_backpack(&self) -> bool {
        let handle = lock(&self.mailbox)
            .npc_shop
            .live
            .inventory
            .as_ref()
            .and_then(|inventory| inventory.main_backpack)
            .map(|item| item.handle);
        handle.is_some_and(|handle| self.container_open(handle))
    }
}
