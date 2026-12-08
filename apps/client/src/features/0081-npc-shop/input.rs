use crate::combat_input::PlayCommand;
use crate::play::{PlayLink, mailbox::lock};
use oteryn_client_ui::npc_shop::Intent;
impl PlayLink {
    pub fn npc_shop_request(&self, intent: Intent) {
        let mut mailbox = lock(&self.mailbox);
        if let Some(command) = oteryn_client_ui::npc_shop::request(&mut mailbox.npc_shop, intent)
            && self.commands.send(PlayCommand::NpcShop(command)).is_err()
        {
            mailbox.npc_shop.pending = false;
            mailbox.npc_shop.feedback = Some(tr!("Session ended"));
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
    // Headless callers can submit without opening the weight inspector.
    mailbox.npc_shop.live.inspection_selected = mailbox.npc_shop.live.weight_pending.is_some();
    mailbox.npc_shop.live.free_capacity = mailbox.inventory.capacity.map(|c| c.free);
    if mailbox.npc_shop.pending {
        return;
    }
    let Some(intent) =
        oteryn_client_ui::npc_dialogue::trade_request(&mut mailbox.npc_shop.live, quote, amount)
    else {
        return;
    };
    mailbox.npc_shop.result = None;
    mailbox.npc_shop.feedback = None;
    if commands.send(PlayCommand::NpcTrade(intent)).is_err() {
        mailbox.npc_shop.live.pending = false;
        mailbox.npc_shop.live.pending_pack_in_backpacks = None;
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
    if mailbox.npc_shop.live.pending || mailbox.npc_shop.live.pending_pack_in_backpacks.is_some() {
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
    let Some(command) = oteryn_client_ui::npc_shop::request(
        &mut mailbox.npc_shop,
        if sell_all {
            Intent::SellAll(look)
        } else {
            Intent::Look(look)
        },
    ) else {
        return false;
    };
    if commands.send(PlayCommand::NpcShop(command)).is_err() {
        mailbox.npc_shop.pending = false;
        mailbox.npc_shop.feedback = Some(tr!("Session ended"));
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
        !mailbox.npc_shop.pending && mailbox.npc_shop.live.set_options(options)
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
