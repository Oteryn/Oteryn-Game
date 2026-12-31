use crate::play::{
    Outbox,
    mailbox::{
        Mailbox, lock,
        logout::unsent::Fate,
        outcome_notices::{Attempt, Receipt},
    },
};
use oteryn_client_runtime::{
    market::{CommandStatus, MarketCommand, MarketResponse, market as wire},
    raw_feature::FeatureCommand,
};
use oteryn_client_ui::market::{MarketPanel, MarketView, details as market_details};
use oteryn_session::{ResumeReceipt, SessionError};

enum TradeRefresh {
    Book(FeatureCommand),
    Market(MarketCommand),
}

fn trade_refresh(panel: &mut MarketPanel) -> Option<TradeRefresh> {
    let refused_accept = panel.accept_refresh_due();
    if refused_accept && (panel.pending.is_some() || panel.details.pending.is_some()) {
        return None;
    }
    let refresh = if panel.view == MarketView::Browse && panel.details.statistics.is_some() {
        let query = market_details::Query::Book {
            definition: panel.definition,
            page: panel.details.book_first_page(),
        };
        let book = market_details::request_automatic(panel, query)?;
        panel.details.book_has_next = false;
        TradeRefresh::Book(book)
    } else {
        TradeRefresh::Market(panel.request_automatic_refresh()?)
    };
    if refused_accept {
        panel.clear_accept_refresh();
    }
    Some(refresh)
}
fn mutation_reply_matches(request: &wire::MarketRequest, reply: &wire::MarketReply) -> bool {
    if reply.code == 1 {
        reply.action == request.action && (request.action < 7 || reply.offer == request.offer)
    } else {
        reply.action == request.action || reply.action == 0
    }
}

impl Outbox {
    pub(in crate::play) fn market_initialize(&self, selected: bool) {
        lock(&self.0).market.selected = selected;
    }
    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::play) fn market_result(&self, response: &MarketResponse) {
        apply_market_response(&mut lock(&self.0), response);
    }
}

fn apply_market_response(mailbox: &mut Mailbox, response: &MarketResponse) -> bool {
    let source_query = mailbox.market.pending.as_ref().is_some_and(|pending| {
        pending.0.action == 2
            && mailbox.discovery.inspection.catalogue_market_requested == Some(pending.0.definition)
    });
    let accepted = oteryn_client_ui::market::apply_result(&mut mailbox.market, response);
    if source_query && !accepted && mailbox.market.pending.is_none() {
        mailbox.discovery.inspection.catalogue_market_requested = None;
        mailbox.discovery.inspection.feedback = mailbox
            .market
            .feedback
            .unwrap_or("Market query refused")
            .into();
    }
    accepted
}

impl Outbox {
    pub(in crate::play) async fn market_execute<S: crate::play::Stepper>(
        &self,
        session: &mut S,
        request: &oteryn_client_runtime::market::MarketCommand,
    ) -> Result<(), SessionError> {
        if lock(&self.0).market.pending.as_ref() != Some(request) {
            return Ok(());
        }
        let response = if let Some(key) = (request.0.action >= 5
            && session.receipt_resume_available(ResumeReceipt::Market))
        .then(|| session.next_receipt_key())
        .flatten()
        {
            self.market_mutation(session, request, key).await?
        } else {
            session.market(request).await?
        };
        let changed = response
            .reply
            .as_ref()
            .is_some_and(|r| r.code == 1 && r.action >= 5);
        let (answer, refresh) = {
            let mut m = lock(&self.0);
            if m.market.pending.as_ref() != Some(request) {
                return Ok(());
            }
            let applied = apply_market_response(&mut m, &response);
            let answer = m.market.feedback;
            let refused_accept = m.market.open && m.market.accept_refresh_due();
            let refresh = if (changed && applied || refused_accept)
                && !m.logout_pending()
                && !m.market_shortcut.is_busy()
            {
                trade_refresh(&mut m.market)
            } else {
                None
            };
            (answer, refresh)
        };
        let Some(refresh) = refresh else {
            return Ok(());
        };
        let result = self.market_refresh(session, &refresh).await;
        if let Err(SessionError::LogoutInterrupted { sent }) = &result {
            self.market_refresh_dropped(&refresh, answer, *sent);
        }
        result
    }

    async fn market_refresh<S: crate::play::Stepper>(
        &self,
        session: &mut S,
        refresh: &TradeRefresh,
    ) -> Result<(), SessionError> {
        match refresh {
            TradeRefresh::Book(book) => {
                self.market_details_result(book, &session.feature(book).await?);
            }
            TradeRefresh::Market(next) => {
                let response = session.market(next).await?;
                let mut mailbox = lock(&self.0);
                if mailbox.market.pending.as_ref() == Some(next) {
                    apply_market_response(&mut mailbox, &response);
                }
            }
        }
        Ok(())
    }

    /// The logout fence stopped the read behind an answered request. The worker settles only the
    /// request it took, so the read frees the panel here and the answer stays on it.
    fn market_refresh_dropped(
        &self,
        refresh: &TradeRefresh,
        answer: Option<&'static str>,
        sent: bool,
    ) {
        let mut mailbox = lock(&self.0);
        let market = &mut mailbox.market;
        match refresh {
            TradeRefresh::Book(_) => {
                if market.details.pending.is_some() {
                    market_details::cancel_request(market, tr!("Refresh needed"));
                }
            }
            TradeRefresh::Market(next) => {
                if market.pending.as_ref() == Some(next) {
                    market.pending = None;
                    market.feedback = if sent {
                        Some(Fate::Unknown.text())
                    } else {
                        answer
                    };
                }
            }
        }
    }

    async fn market_mutation(
        &self,
        session: &mut impl crate::play::Stepper,
        request: &MarketCommand,
        key: oteryn_session::command_receipt::ReceiptKey,
    ) -> Result<MarketResponse, SessionError> {
        let payload = wire::encode_request(request.0).map_err(|_| SessionError::SessionUnusable)?;
        let command = FeatureCommand {
            capability: wire::CAPABILITY_MARKET_V1,
            kind: wire::COMMAND_TYPE_MARKET,
            payload,
        };
        let progress = lock(&self.0).receipt_progress();
        let mut attempt = Attempt::new(&self.0, Receipt::Market, key, progress.clone());
        let response = session.feature_exchange(&command, None, &progress).await;
        let error = match response {
            Ok(reply) if reply.status == CommandStatus::Rejected => {
                attempt.settle();
                return Ok(MarketResponse {
                    status: reply.status,
                    reply: None,
                });
            }
            Ok(reply) => {
                if reply.status == CommandStatus::Accepted
                    && let Ok(result) = wire::decode_reply(&reply.payload)
                    && mutation_reply_matches(&request.0, &result)
                {
                    attempt.settle();
                    return Ok(MarketResponse {
                        status: reply.status,
                        reply: Some(result),
                    });
                }
                SessionError::SessionUnusable
            }
            Err(error) => error,
        };

        // The receipt lookup replaces this transport, which a given-up answer leaves usable.
        if !matches!(error, SessionError::LogoutInterrupted { .. })
            && progress.command_id() == Some(key.original_command_id.get())
            && let Ok(Some(result)) = session.recover_receipt(ResumeReceipt::Market, key).await
            && let Ok(reply) = wire::decode_reply(&result.payload)
            && mutation_reply_matches(&request.0, &reply)
        {
            let mut mailbox = lock(&self.0);
            let response = MarketResponse {
                status: CommandStatus::DuplicateReplay,
                reply: Some(reply),
            };
            if mailbox.market.pending.as_ref() == Some(request) {
                apply_market_response(&mut mailbox, &response);
                if let Some(feedback) = mailbox.market.feedback {
                    attempt.settle_in(&mut mailbox);
                    Receipt::report(&mut mailbox, feedback);
                }
            }
        }
        // The replacement transport is used for proof only. The failed play
        // connection still exits through its normal terminal path.
        Err(error)
    }
}

impl Outbox {
    pub(in crate::play) fn coin_market_result(
        &self,
        response: &oteryn_client_runtime::server_mechanic::ServerMechanicResponse,
    ) {
        oteryn_client_ui::market::coin_result(&mut lock(&self.0).market.coins, response);
    }
}

#[path = "protocol/details.rs"]
pub(in crate::play) mod details;

#[path = "protocol/hands.rs"]
mod hands;
