use crate::combat_input::PendingNpcCommand;
use crate::play::{
    Outbox, Stepper,
    mailbox::{
        Mailbox, lock,
        outcome_notices::{Attempt, Receipt},
    },
};
use oteryn_client_runtime::npc_shop::{shop_command, shop_reply, trade_command, trade_reply};
use oteryn_client_ui::npc_shop::{LiveShop, NpcShopPanel, NpcShopResponse};
use oteryn_session::{
    CommandStatus, NpcIntentDisposition, SessionEvent, npc_service,
    npc_shop::{self as wire, CAPABILITY_NPC_SHOP_OPTIONS_V1},
};
use std::time::Duration;
#[path = "weights.rs"]
mod weights;

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
std::thread_local! {
    pub(in crate::play) static AFTER_SALE_SETTLEMENT: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}
/// The inventory with everything that the session has read so far.
type Newest<'a> = Option<&'a oteryn_session::CharacterInventory>;

impl Outbox {
    pub(in crate::play) fn npc_shop_initialize<T: Stepper>(&self, session: &T) {
        let mut mailbox = lock(&self.0);
        mailbox.npc_shop.selected = session.npc_shop_selected();
        let shop = &mut mailbox.npc_shop.live;
        shop.selected = session.feature_selected(3);
        shop.options_selected = session.feature_selected(CAPABILITY_NPC_SHOP_OPTIONS_V1);
        shop.resources_selected = session.feature_selected(272);
        shop.attribution_selected =
            session.feature_selected(npc_service::CAPABILITY_NPC_PURCHASE_ATTRIBUTION_V1);
        shop.purchase = None;
        if let Some(payload) = session.feature_snapshot(14)
            && let Ok(views) =
                oteryn_client_runtime::npc_shop::container_tree::decode_container_views_with_appearances(
                    &payload,
                    session.feature_selected(230),
                    session.feature_selected(446),
                    session.feature_selected(499),
                )
        {
            shop.containers = views;
        }
        shop.inventory = session.npc_inventory();
        if let Some(payload) = session.feature_snapshot(7)
            && let Ok(conversation) = npc_service::decode_npc_conversation(&payload)
        {
            shop.conversation = conversation.open.map(|(npc, _)| npc);
        }
        if let Some(payload) = session.feature_snapshot(8)
            && let Ok(window) = npc_service::decode_npc_trade_window_selected(
                &payload,
                session.feature_selected(501),
                session.feature_selected(npc_service::CAPABILITY_NPC_PACKED_QUOTES_V1),
            )
        {
            mailbox.npc_shop.apply_window(window);
        }
    }
    pub(in crate::play) async fn npc_shop_greet<T: Stepper>(
        &self,
        session: &mut T,
        npc: oteryn_session::EntityRef,
    ) -> Result<NpcIntentDisposition, oteryn_session::SessionError> {
        if lock(&self.0).npc_shop.live.conversation == Some(npc) {
            return Ok(NpcIntentDisposition::Ok);
        }
        session
            .npc_talk(&npc_service::NpcTalkIntent {
                npc_actor: npc,
                text: "hi".into(),
            })
            .await
    }
    pub(in crate::play) async fn npc_shop_balances<T: Stepper>(
        &self,
        session: &mut T,
    ) -> Result<(), oteryn_session::SessionError> {
        self.npc_shop_follow_up(session, None, None, true, |_, _, _| {})
            .await
    }
    async fn npc_shop_stale<T: Stepper>(
        &self,
        session: &mut T,
        (npc, revision): (oteryn_session::EntityRef, u64),
        events: &mut Vec<SessionEvent>,
    ) -> Result<Option<NpcIntentDisposition>, oteryn_session::SessionError> {
        events.extend(session.drain());
        let refreshed = session
            .npc_talk(&npc_service::NpcTalkIntent {
                npc_actor: npc,
                text: "trade".into(),
            })
            .await?;
        if refreshed != NpcIntentDisposition::Ok {
            return Ok(Some(refreshed));
        }
        // The catalogue delta can follow the talk acknowledgement on the wire.
        let until = tokio::time::Instant::now() + Duration::from_secs(3);
        let mut after_acknowledgement = false;
        loop {
            if self.logout_pending() {
                return Ok(None);
            }
            let observed = session.drain();
            let refreshed = observed.iter().rev().find_map(|event| {
                let SessionEvent::NpcTradeWindow(delta) = event else {
                    return None;
                };
                Some(delta.value.open.is_none_or(|(actor, received_revision)| {
                    actor == npc && (after_acknowledgement || received_revision != revision)
                }))
            });
            events.extend(observed);
            if refreshed == Some(true) {
                return Ok(None);
            }
            let Some(remaining) = until.checked_duration_since(tokio::time::Instant::now()) else {
                // A later catalogue still arrives as an ordinary push; the session is well.
                return Ok(None);
            };
            session
                .serve(remaining.min(Duration::from_millis(20)))
                .await?;
            after_acknowledgement = true;
        }
    }
    async fn npc_shop_follow_up<T: Stepper>(
        &self,
        session: &mut T,
        request_id: Option<u64>,
        stale_quote: Option<(oteryn_session::EntityRef, u64)>,
        query_balances: bool,
        apply: impl FnOnce(&mut NpcShopPanel, Option<NpcIntentDisposition>, Newest<'_>) + Send,
    ) -> Result<(), oteryn_session::SessionError> {
        let mut events = Vec::new();
        let current = request_id.is_none_or(|id| lock(&self.0).npc_shop.request_id == Some(id));
        let refresh = if let Some(quote) = stale_quote.filter(|_| current && !self.logout_pending())
        {
            self.npc_shop_stale(session, quote, &mut events).await
        } else {
            Ok(None)
        };
        // Preserve the balance read after each trade or Sell All reply.
        let balances = if current
            && refresh.is_ok()
            && query_balances
            && !self.logout_pending()
            && session.feature_selected(272)
        {
            session.npc_resources().await.map(Some)
        } else {
            Ok(None)
        };
        // A failed exchange can hand the session to an activity scope transition.
        // Without such a transition play goes on, also after an unanswered request.
        let publish_events = [refresh.as_ref().err(), balances.as_ref().err()]
            .into_iter()
            .flatten()
            .all(|error| {
                matches!(
                    error,
                    oteryn_session::SessionError::LogoutInterrupted { .. }
                )
            });
        if publish_events {
            events.extend(session.drain());
        }
        let mut mailbox = lock(&self.0);
        let panel = &mut mailbox.npc_shop;
        if request_id.is_none_or(|id| panel.request_id == Some(id)) {
            if let Ok(Some(balances)) = balances {
                panel.live.balances = balances;
            }
            let newest = session.npc_inventory();
            apply(
                panel,
                refresh.as_ref().ok().copied().flatten(),
                newest.as_ref(),
            );
        }
        if publish_events && !events.is_empty() {
            mailbox.push_events(events);
        }
        refresh.and(balances).map(|_| ())
    }
    pub(in crate::play) fn npc_purchases_publish<T: Stepper>(&self, session: &mut T) {
        let delivered = session.take_delivered_npc_purchases();
        if !delivered.is_empty() {
            lock(&self.0).npc_shop.live.purchases_delivered(&delivered);
        }
    }
    pub(in crate::play) async fn npc_trade_run<T: Stepper>(
        &self,
        session: &mut T,
        command: &PendingNpcCommand<npc_service::NpcTradeIntent>,
    ) -> Result<(), oteryn_session::SessionError> {
        let intent = &command.intent;
        let packed = {
            let mut mailbox = lock(&self.0);
            let panel = &mut mailbox.npc_shop;
            if panel.request_id != Some(command.request_id) {
                return Ok(());
            }
            if !panel.live.matches_offer(
                intent.npc_actor,
                intent.catalogue_revision,
                intent.offer_index,
                intent.side,
                intent.expected_unit_price,
            ) {
                panel.live.feedback =
                    tr!("The shop quote changed. Check the new price before trading").into();
                panel.finish_request();
                return Ok(());
            }
            panel.live.purchase_sent(session.next_command_id());
            panel.live.pending_pack_in_backpacks.unwrap_or(false)
        };
        let reply = async {
            if packed {
                require_shop_options(session)?;
                trade_reply(session.feature(&trade_command(intent, true)?).await?)
            } else {
                session.npc_trade(intent).await
            }
        }
        .await;
        let result = match reply {
            Ok(result) => result,
            Err(error) => {
                self.npc_shop_abort(command.request_id, &error);
                return Err(error);
            }
        };
        let stale_quote = (result == NpcIntentDisposition::Stale)
            .then_some((intent.npc_actor, intent.catalogue_revision));
        self.npc_shop_follow_up(
            session,
            Some(command.request_id),
            stale_quote,
            true,
            |panel, refusal, newest| {
                if result == NpcIntentDisposition::Ok
                    && intent.side == npc_service::NpcTradeSide::Sell
                {
                    let window = &panel.live.window;
                    let offer = window.offers.get(intent.offer_index as usize);
                    if let Some(offer) = offer.filter(|_| quoted(&panel.live, intent)) {
                        let (item, count) = (offer.item_definition_ref, offer.count);
                        let sold = count.saturating_mul(intent.quantity);
                        panel.live.settle_sale(item, sold, newest);
                    }
                }
                panel.live.result(result);
                panel.finish_request();
                if let Some(refusal) = refusal {
                    refresh_refused(&mut panel.live, refusal);
                }
            },
        )
        .await
    }
    pub(in crate::play) async fn npc_shop_run<T: Stepper>(
        &self,
        session: &mut T,
        pending: &PendingNpcCommand<oteryn_client_runtime::npc_shop::NpcShopCommand>,
    ) -> Result<(), oteryn_session::SessionError> {
        use oteryn_client_runtime::npc_shop::npc_shop::NpcShopAction;
        let command = &pending.intent;
        let intent = &command.0;
        let sell_all = intent.action == NpcShopAction::SellAll;
        let include_equipped = {
            let mut mailbox = lock(&self.0);
            let panel = &mut mailbox.npc_shop;
            if panel.request_id != Some(pending.request_id) {
                return Ok(());
            }
            if !panel.live.matches_offer(
                intent.npc_actor,
                intent.catalogue_revision,
                intent.offer_index,
                intent.side,
                intent.expected_unit_price,
            ) {
                panel.live.feedback =
                    tr!("The shop quote changed. Check the new price before trading").into();
                panel.finish_request();
                return Ok(());
            }
            sell_all && panel.live.includes_equipment()
        };
        let reply = async {
            if include_equipped {
                require_shop_options(session)?;
            }
            if let Some(key) = (sell_all
                && session.feature_selected(wire::CAPABILITY_NPC_SHOP_RECEIPT_V1))
            .then(|| session.next_receipt_key())
            .flatten()
            {
                let command = shop_command(command, include_equipped)?;
                let progress = lock(&self.0).receipt_progress();
                let mut attempt = Attempt::new(&self.0, Receipt::Sale, key, progress.clone());
                let response =
                    shop_reply(session.feature_exchange(&command, None, &progress).await?)?;
                if matches!(
                    response.status,
                    CommandStatus::Accepted
                        | CommandStatus::DuplicateReplay
                        | CommandStatus::Rejected
                ) {
                    self.settle_sale(&response, Some(&mut attempt));
                    #[cfg(all(any(test, feature = "test-support"), bevy_shell))]
                    AFTER_SALE_SETTLEMENT.with(|hook| {
                        if let Some(run) = hook.take() {
                            run();
                        }
                    });
                }
                Ok(response)
            } else if sell_all {
                // The legacy wire command still has a correlated result after Logout queues.
                let progress = lock(&self.0).receipt_progress();
                let response = session
                    .npc_shop_sell_all(command, include_equipped, &progress)
                    .await?;
                self.settle_sale(&response, None);
                Ok(response)
            } else {
                session.npc_shop(command).await
            }
        }
        .await;
        let response = match reply {
            Ok(response) => response,
            Err(error) => {
                self.npc_shop_abort(pending.request_id, &error);
                return Err(error);
            }
        };
        let stale_quote = response
            .result
            .as_ref()
            .filter(|result| result.disposition == NpcIntentDisposition::Stale)
            .map(|_| (intent.npc_actor, intent.catalogue_revision));
        self.npc_shop_follow_up(
            session,
            Some(pending.request_id),
            stale_quote,
            sell_all,
            |panel, refusal, newest| {
                if sell_all
                    && let Some(result) = response.result.as_ref()
                    && result.disposition == NpcIntentDisposition::Ok
                    && panel.live.matches_offer(
                        intent.npc_actor,
                        intent.catalogue_revision,
                        intent.offer_index,
                        intent.side,
                        intent.expected_unit_price,
                    )
                    && let Some(offer) = panel.live.window.offers.get(intent.offer_index as usize)
                {
                    let item = offer.item_definition_ref;
                    panel.live.settle_sale(item, result.sold_units, newest);
                }
                npc_shop_result(panel, &response, refusal);
            },
        )
        .await
    }

    fn settle_sale(&self, response: &NpcShopResponse, attempt: Option<&mut Attempt>) {
        let mut mailbox = lock(&self.0);
        if mailbox.terminal_claimed() {
            return;
        }
        if let Some(attempt) = attempt {
            attempt.settle_in(&mut mailbox);
        }
        if let Some(result) = response
            .result
            .as_ref()
            .filter(|result| result.disposition == NpcIntentDisposition::Ok)
        {
            Receipt::report(
                &mut mailbox,
                lfmt!(
                    "Sold {} units for {} gold",
                    result.sold_units,
                    result.total_gold_units,
                ),
            );
        }
    }

    pub(in crate::play) async fn recover_npc_sale(
        &self,
        session: &mut impl Stepper,
    ) -> Result<(), oteryn_session::SessionError> {
        if !session.feature_selected(wire::CAPABILITY_NPC_SHOP_RECEIPT_V1) {
            return Ok(());
        }
        let keys = Receipt::Sale.pending(&mut lock(&self.0));
        for key in keys {
            let progress = lock(&self.0).receipt_progress();
            let reply = session
                .feature_exchange(
                    &oteryn_client_runtime::raw_feature::FeatureCommand {
                        capability: wire::CAPABILITY_NPC_SHOP_V1,
                        kind: wire::COMMAND_TYPE_NPC_SHOP,
                        payload: wire::encode_receipt_query(key).to_vec(),
                    },
                    None,
                    &progress,
                )
                .await;
            // The advice stands; the other receipts are still asked for.
            if reply
                .as_ref()
                .err()
                .is_some_and(|error| self.receipt_unanswered(error))
            {
                continue;
            }
            let reply = reply?;
            if reply.status != CommandStatus::Accepted {
                continue;
            }
            let receipt = wire::ReceiptReply::decode(&reply.payload)
                .ok_or(oteryn_session::FoundationProtocolError::MalformedEnvelope)?;
            let mut mailbox = lock(&self.0);
            if Receipt::Sale.resolve(&mut mailbox, key) {
                let message = match receipt {
                    wire::ReceiptReply::Sold { units, gold } => {
                        mailbox.npc_shop.result = Some(wire::NpcShopResult {
                            disposition: NpcIntentDisposition::Ok,
                            look_text: String::new(),
                            sold_units: units,
                            total_gold_units: gold,
                        });
                        lfmt!("Sold {} units for {} gold", units, gold)
                    }
                    wire::ReceiptReply::NotFound => {
                        let message = tr!("The sale did not complete.");
                        mailbox.npc_shop.feedback = Some(message);
                        message.to_owned()
                    }
                };
                Receipt::report(&mut mailbox, message);
            }
        }
        Ok(())
    }

    fn npc_shop_abort(&self, request_id: u64, error: &oteryn_session::SessionError) {
        if matches!(
            error,
            oteryn_session::SessionError::LogoutInterrupted { .. }
        ) {
            // The session worker tells the player what became of this request.
            return;
        }
        let mut mailbox = lock(&self.0);
        if mailbox.npc_shop.request_id == Some(request_id) {
            mailbox.npc_shop.finish_request();
        }
    }
}

/// The offer is still the one that the player sold to.
fn quoted(shop: &LiveShop, intent: &npc_service::NpcTradeIntent) -> bool {
    shop.matches_offer(
        intent.npc_actor,
        intent.catalogue_revision,
        intent.offer_index,
        intent.side,
        intent.expected_unit_price,
    )
}

fn npc_shop_result(
    panel: &mut NpcShopPanel,
    result: &NpcShopResponse,
    refresh_refusal: Option<NpcIntentDisposition>,
) {
    oteryn_client_ui::npc_shop::apply_result(panel, result);
    if result
        .result
        .as_ref()
        .is_none_or(|result| result.disposition == NpcIntentDisposition::Stale)
    {
        panel.live.feedback.clear();
    }
    if let Some(refusal) = refresh_refusal {
        refresh_refused(&mut panel.live, refusal);
    }
}

fn refresh_refused(shop: &mut LiveShop, refusal: NpcIntentDisposition) {
    if !shop.feedback.is_empty() {
        shop.feedback.push('\n');
    }
    shop.feedback
        .push_str(oteryn_client_ui::npc_dialogue::intent_feedback(refusal));
}

fn require_shop_options(session: &impl Stepper) -> Result<(), oteryn_session::SessionError> {
    if session.feature_selected(CAPABILITY_NPC_SHOP_OPTIONS_V1) {
        Ok(())
    } else {
        Err(oteryn_session::SessionError::CapabilityNotSelected {
            capability: CAPABILITY_NPC_SHOP_OPTIONS_V1,
        })
    }
}

impl Mailbox {
    pub(in crate::play) fn refresh_loot_quote(
        &mut self,
        id: u32,
        price: Option<u64>,
        source: oteryn_client_ui::analyser::PriceSource,
    ) {
        if self.analyser.loot_sources.get(&id) != Some(&source)
            || self.analyser.loot_prices.get(&id).copied() == price
        {
            return;
        }
        if let Some(price) = price {
            std::sync::Arc::make_mut(&mut self.analyser.loot_prices).insert(id, price);
        } else {
            std::sync::Arc::make_mut(&mut self.analyser.loot_prices).remove(&id);
        }
        // The server values a shared hunt itself; its rows and split edits stay valid.
        if !self.analyser.capabilities.party_interval {
            self.analyser.party.clear();
            self.analyser.party_revision = self.analyser.party_revision.saturating_add(1);
            self.analyser.party_feedback = Some("Prices changed; refresh party accounting");
        }
    }

    pub(in crate::play) fn npc_shop_events(&mut self, events: &[SessionEvent]) {
        for event in events {
            match event {
                SessionEvent::NpcTradeWindow(delta) => {
                    // Keep a closed/refused shop visible with empty offers and inline feedback.
                    self.npc_shop.open |= delta.value.open.is_some();
                    self.npc_shop.apply_window(delta.value.clone());
                    let mut prices = std::collections::BTreeMap::<u32, u64>::new();
                    for quote in self.npc_shop.live.quotes() {
                        if quote.side == oteryn_client_ui::npc_shop::NpcTradeSide::Sell
                            && quote.count == 1
                        {
                            let price = prices.entry(quote.item).or_default();
                            *price = (*price).max(u64::from(quote.price));
                        }
                    }
                    for (id, price) in prices {
                        self.refresh_loot_quote(
                            id,
                            Some(price),
                            oteryn_client_ui::analyser::PriceSource::Merchant,
                        );
                    }
                }
                SessionEvent::NpcConversation(delta) => {
                    self.npc_shop.live.conversation = delta.value.open.map(|(npc, _)| npc);
                    if self.npc_shop.live.conversation.is_none()
                        || self
                            .npc_shop
                            .live
                            .window
                            .open
                            .is_some_and(|(npc, _)| Some(npc) != self.npc_shop.live.conversation)
                    {
                        self.npc_shop.apply_window(Default::default());
                    }
                }
                SessionEvent::ContainerViews(delta) => {
                    self.npc_shop.live.containers = delta.value.clone();
                }
                SessionEvent::Inventory(delta) => {
                    self.npc_shop.live.inventory = Some(delta.value.clone())
                }
                _ => {}
            }
        }
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl Outbox {
    pub fn bevy_npc_sale_accepted(&self) {
        self.bevy_npc_units_sold(3);
    }
    /// The answer to a Sell All that took this many pieces at 7 gold.
    pub fn bevy_npc_units_sold(&self, sold_units: u32) {
        use oteryn_client_runtime::npc_shop::npc_shop::NpcShopResult;
        npc_shop_result(
            &mut lock(&self.0).npc_shop,
            &NpcShopResponse {
                status: CommandStatus::Accepted,
                result: Some(NpcShopResult {
                    disposition: NpcIntentDisposition::Ok,
                    look_text: String::new(),
                    sold_units,
                    total_gold_units: u64::from(sold_units) * 7,
                }),
            },
            None,
        );
    }
    /// The answer to an ordinary purchase or sale.
    pub fn bevy_npc_trade_accepted(&self) {
        lock(&self.0).npc_shop.live.result(NpcIntentDisposition::Ok);
    }
    pub fn bevy_npc_sale_rejected(&self) {
        use oteryn_client_runtime::npc_shop::npc_shop::NpcShopResult;
        npc_shop_result(
            &mut lock(&self.0).npc_shop,
            &NpcShopResponse {
                status: CommandStatus::Accepted,
                result: Some(NpcShopResult {
                    disposition: NpcIntentDisposition::Rejected,
                    look_text: String::new(),
                    sold_units: 0,
                    total_gold_units: 0,
                }),
            },
            None,
        );
    }
    pub fn bevy_npc_shop_supported(&self) {
        let mut mailbox = lock(&self.0);
        mailbox.npc_shop.selected = true;
        mailbox.npc_shop.live.selected = true;
    }
    pub fn bevy_npc_gold(&self, carried_gold: u64) {
        lock(&self.0).npc_shop.live.balances = Some(
            oteryn_client_runtime::npc_shop::resources::ResourceBalances {
                carried_gold,
                ..Default::default()
            },
        );
    }
}
