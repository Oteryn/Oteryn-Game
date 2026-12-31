//! Snapshot-bound frontend requests. The immutable READY pair remains server-owned.
use crate::{
    combat_input::PlayCommand,
    play::{PlayLink, mailbox::lock},
};
use oteryn_client_ui::player_trade::{Intent, PlayerTradePanel, picker, request};
use oteryn_session::ItemHandle;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TradePhase {
    Inactive,
    Offered,
    Ready,
    Transferring,
    Unknown,
}
impl TradePhase {
    #[must_use]
    pub fn active(self) -> bool {
        matches!(self, Self::Offered | Self::Ready | Self::Transferring)
    }
}
#[must_use]
pub fn trade_phase(panel: &PlayerTradePanel) -> TradePhase {
    match panel.state.as_ref().map(|state| state.phase) {
        None | Some(4) => TradePhase::Inactive,
        Some(1) => TradePhase::Offered,
        Some(2) => TradePhase::Ready,
        Some(3) => TradePhase::Transferring,
        Some(_) => TradePhase::Unknown,
    }
}
#[must_use]
pub fn trade_picker_available(panel: &PlayerTradePanel) -> bool {
    let available = match trade_phase(panel) {
        TradePhase::Inactive => true,
        TradePhase::Offered => panel
            .state
            .as_ref()
            .is_some_and(|state| state.own.is_none()),
        _ => false,
    };
    available && picker::active_partner(panel).or(panel.partner).is_some()
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TradeAction {
    Request(Intent),
    Select(ItemHandle),
    Offer,
    Open(ItemHandle),
    Inspect { counter: bool, index: u8 },
    Close,
}
#[must_use]
pub fn same_presentation(a: &PlayerTradePanel, b: &PlayerTradePanel) -> bool {
    a.selected == b.selected
        && a.open == b.open
        && a.show_requested == b.show_requested
        && a.pending == b.pending
        && a.state == b.state
        && a.feedback == b.feedback
        && a.offer == b.offer
        && a.partner == b.partner
        && a.items == b.items
}
#[must_use]
pub fn trade_action_enabled(panel: &PlayerTradePanel, action: TradeAction) -> bool {
    let phase = trade_phase(panel);
    if !panel.selected || phase == TradePhase::Unknown {
        return false;
    }
    if action == TradeAction::Close {
        return phase == TradePhase::Inactive;
    }
    if panel.pending || panel.items.pending {
        return false;
    }
    let picker = trade_picker_available(panel);
    match action {
        TradeAction::Request(Intent::Accept) => {
            phase == TradePhase::Ready
                && panel.state.as_ref().is_some_and(|state| {
                    state.trade_id.is_some()
                        && state.own.is_some()
                        && state.counter.is_some()
                        && !state.accepted[0]
                })
        }
        TradeAction::Request(Intent::Cancel) => {
            matches!(phase, TradePhase::Offered | TradePhase::Ready)
        }
        TradeAction::Request(Intent::LookOwn | Intent::LookCounter) => {
            phase == TradePhase::Ready
                && panel.state.as_ref().is_some_and(|state| {
                    state.trade_id.is_some()
                        && if action == TradeAction::Request(Intent::LookOwn) {
                            state.own.is_some()
                        } else {
                            state.counter.is_some()
                        }
                })
        }
        TradeAction::Inspect { counter, index } => {
            matches!(phase, TradePhase::Offered | TradePhase::Ready)
                && panel.state.as_ref().is_some_and(|state| {
                    state.contents[usize::from(counter)]
                        .get(usize::from(index))
                        .is_some()
                })
        }
        TradeAction::Request(Intent::Offer { .. }) => false,
        TradeAction::Select(handle) => {
            picker
                && picker::rows(&panel.items)
                    .iter()
                    .any(|(_, item)| item.handle == handle)
        }
        TradeAction::Offer => picker && panel.offer.is_some(),
        TradeAction::Open(handle) => {
            picker
                && panel.items.can_open
                && picker::rows(&panel.items)
                    .iter()
                    .any(|(_, item)| item.handle == handle)
        }
        TradeAction::Close => false,
    }
}
impl crate::play::PlayView {
    /// The creature, when it is a player on this floor.
    pub(crate) fn player_trade_visible(
        &self,
        target: oteryn_session::EntityRef,
    ) -> Option<oteryn_session::EntityRef> {
        self.entities
            .iter()
            .find(|row| {
                row.entity == target
                    && row.kind == oteryn_session::EntityKind::Player
                    && row.position.floor == self.floor
            })
            .map(|row| row.entity)
    }
}
/// Asks for the item of the trade that the player looks at.
fn send_trade_look(
    mailbox: &mut crate::play::mailbox::Mailbox,
    commands: &tokio::sync::mpsc::UnboundedSender<PlayCommand>,
) {
    let inspection = &mut mailbox.discovery.inspection;
    let Some(request) = inspection.wished_trade_look.take() else {
        return;
    };
    if let Some(command) = oteryn_client_ui::inspection::request(inspection, request)
        && commands.send(PlayCommand::ServerMechanic(command)).is_err()
    {
        inspection.pending = false;
        inspection.feedback = tr!("The session has ended").into();
    }
}
impl PlayLink {
    /// "Trade with ..." of an item: the next clicked player is the partner.
    pub fn player_trade_pick_partner(&self, item: ItemHandle) {
        let _ = self.hireling_pick_cancel();
        lock(&self.mailbox).world_context.begin_trading(item);
    }
    /// Consumes the click of an armed trade and sends the picker's own offer to a player.
    pub(crate) fn trade_with_target(
        &self,
        partner: impl FnOnce() -> Option<oteryn_session::EntityRef>,
    ) -> bool {
        let Some(item) = lock(&self.mailbox).world_context.trading.take() else {
            return false;
        };
        let Some(partner) = partner() else {
            return true;
        };
        // One lock from the choice to the offer: another player's incoming offer
        // must not take the clicked player's place in between.
        let mut mailbox = lock(&self.mailbox);
        let shared_frontend = mailbox.shared_frontend;
        let panel = &mut mailbox.player_trade;
        if !picker::select_partner(panel, partner) {
            return true;
        }
        panel.open |= shared_frontend;
        if trade_action_enabled(panel, TradeAction::Select(item))
            && let Some(row) = picker::rows(&panel.items)
                .iter()
                .position(|(_, entry)| entry.handle == item)
            && picker::select_item(panel, row)
            && let Some(command) = picker::offer_selected(panel)
            && self
                .commands
                .send(PlayCommand::PlayerTrade(command))
                .is_err()
        {
            panel.pending = false;
            panel.feedback = Some(tr!("The session has ended"));
        }
        true
    }
    /// Compare and dispatch under one mailbox lock. This fences stale frontend controls;
    /// the existing wire pair identity and server custody checks fence the exchange.
    pub fn player_trade_dispatch_bound(
        &self,
        expected: &PlayerTradePanel,
        action: TradeAction,
    ) -> bool {
        let mut mailbox = lock(&self.mailbox);
        let inspects = mailbox.discovery.inspection.selected;
        let panel = &mut mailbox.player_trade;
        if !same_presentation(panel, expected) || !trade_action_enabled(panel, action) {
            return false;
        }
        if let TradeAction::Inspect { counter, index } = action {
            if !inspects {
                panel.feedback = Some(tr!("Unavailable in this session"));
                return false;
            }
            mailbox.discovery.inspection.wished_trade_look =
                Some(oteryn_client_ui::inspection::Request::Trade { counter, index });
            mailbox.request_panel_read(
                crate::play::activity_scope::PanelRead::TradeLook,
                &self.commands,
                send_trade_look,
            );
            drop(mailbox);
            self.inspection_set_open(true);
            return true;
        }
        let command = match action {
            TradeAction::Inspect { .. } => return false,
            TradeAction::Close => {
                panel.open = false;
                panel.show_requested = false;
                return true;
            }
            TradeAction::Select(handle) | TradeAction::Open(handle) => {
                let Some(row) = picker::rows(&panel.items)
                    .iter()
                    .position(|(_, item)| item.handle == handle)
                else {
                    return false;
                };
                if matches!(action, TradeAction::Select(_)) {
                    return picker::select_item(panel, row);
                }
                super::super::input::open_container(panel, row, &self.commands);
                return panel.items.pending;
            }
            TradeAction::Request(intent) => request(panel, intent),
            TradeAction::Offer => picker::offer_selected(panel),
        };
        let Some(command) = command else {
            return false;
        };
        if self
            .commands
            .send(PlayCommand::PlayerTrade(command))
            .is_err()
        {
            panel.pending = false;
            panel.feedback = Some(tr!("The session has ended"));
            return false;
        }
        true
    }
}
