use crate::play::{
    Outbox,
    mailbox::{Mailbox, lock},
};
use oteryn_client_runtime::{
    market::{MarketCommand, MarketResponse},
    raw_feature::FeatureCommand,
};
use oteryn_client_ui::market::{MarketPanel, MarketView, details as market_details};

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
            page: panel.page,
        };
        let book = market_details::request_automatic(panel, query)?;
        panel.details.book_has_next = false;
        TradeRefresh::Book(book)
    } else {
        let feedback = panel.feedback;
        let command = panel.request_automatic_refresh()?;
        if refused_accept {
            panel.feedback = feedback;
        }
        TradeRefresh::Market(command)
    };
    if refused_accept {
        panel.clear_accept_refresh();
    }
    Some(refresh)
}
impl Outbox {
    pub(in crate::play) fn market_initialize(&self, selected: bool) {
        lock(&self.0).market.selected = selected;
    }
    #[cfg(test)]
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
    ) -> Result<(), oteryn_session::SessionError> {
        if lock(&self.0).market.pending.as_ref() != Some(request) {
            return Ok(());
        }
        let response = session.market(request).await?;
        let changed = response
            .reply
            .as_ref()
            .is_some_and(|r| r.code == 1 && r.action >= 5);
        let refresh = {
            let mut m = lock(&self.0);
            if m.market.pending.as_ref() != Some(request) {
                return Ok(());
            }
            let applied = apply_market_response(&mut m, &response);
            let refused_accept = m.market.open && m.market.accept_refresh_due();
            if (changed && applied || refused_accept)
                && !m.logout_pending()
                && !m.market_shortcut.is_busy()
            {
                trade_refresh(&mut m.market)
            } else {
                None
            }
        };
        match refresh {
            Some(TradeRefresh::Book(book)) => {
                self.market_details_result(&book, &session.feature(&book).await?);
            }
            Some(TradeRefresh::Market(next)) => {
                let response = session.market(&next).await?;
                let mut mailbox = lock(&self.0);
                if mailbox.market.pending.as_ref() == Some(&next) {
                    apply_market_response(&mut mailbox, &response);
                }
            }
            None => {}
        }
        Ok(())
    }
}

impl Outbox {
 pub(in crate::play) fn coin_market_result(&self,response:&oteryn_client_runtime::server_mechanic::ServerMechanicResponse){
  oteryn_client_ui::market::coin_result(&mut lock(&self.0).market.coins,response);
 }
}

#[path = "protocol/details.rs"]
pub(in crate::play) mod details;

#[path = "protocol/hands.rs"]
mod hands;
