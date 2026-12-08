use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    Browse,
    Wares,
    OwnOffers,
    History,
    CreateOffer,
    CancelOffer,
    AcceptOffer,
    Refresh,
    NextPage,
    PreviousPage,
}

pub fn request(panel: &mut MarketPanel, intent: Intent) -> Option<MarketCommand> {
    if panel.pending.is_some() {
        panel.feedback = Some(tr!("Waiting for the server"));
        return None;
    }
    let old_page = panel.page;
    match intent {
        Intent::Browse | Intent::Wares | Intent::OwnOffers | Intent::History => panel.page = 0,
        Intent::NextPage => panel.page = panel.page.saturating_add(1),
        Intent::PreviousPage => panel.page = panel.page.saturating_sub(1),
        _ => {}
    }
    let result = prepare(panel, intent);
    match result {
        Ok(command) => {
            if intent == Intent::Browse {
                panel
                    .details
                    .open_book(panel.definition, details::DepotCount::Unknown);
            }
            panel.pending = Some(command.clone());
            panel.feedback = None;
            Some(command)
        }
        Err(message) => {
            panel.page = old_page;
            panel.feedback = Some(message);
            None
        }
    }
}

fn prepare(panel: &MarketPanel, intent: Intent) -> Result<MarketCommand, &'static str> {
    if !panel.selected {
        return Err(tr!("Market is unavailable in this session"));
    }
    if panel.pending.is_some() {
        return Err(tr!("Waiting for the server"));
    }
    let zero = [0; 16];
    let (action, definition, offer, amount, price, anonymous) = match intent {
        Intent::Browse => (2, panel.definition, zero, 0, 0, false),
        Intent::Wares => (1, 0, zero, 0, 0, false),
        Intent::OwnOffers => (3, 0, zero, 0, 0, false),
        Intent::History => (4, 0, zero, 0, 0, false),
        Intent::CreateOffer => (
            if panel.sell { 6 } else { 5 },
            panel.definition,
            zero,
            panel.amount,
            panel.price,
            panel.anonymous,
        ),
        Intent::CancelOffer => (
            7,
            0,
            panel
                .selected_offer
                .ok_or(tr!("Select an offer to cancel"))?,
            0,
            0,
            false,
        ),
        Intent::AcceptOffer => (
            8,
            0,
            panel
                .selected_offer
                .ok_or(tr!("Select an offer to accept"))?,
            panel.amount,
            0,
            false,
        ),
        Intent::Refresh | Intent::NextPage | Intent::PreviousPage => match panel.view {
            MarketView::Browse if panel.definition == 0 => (1, 0, zero, 0, 0, false),
            MarketView::Browse => (2, panel.definition, zero, 0, 0, false),
            MarketView::Own => (3, 0, zero, 0, 0, false),
            MarketView::History => (4, 0, zero, 0, 0, false),
        },
    };
    let request = market::MarketRequest {
        action,
        definition,
        offer,
        amount,
        price,
        anonymous,
        page: if action <= 4 { panel.page } else { 0 },
    };
    market::encode_request(request).map_err(|_| tr!("Enter valid market offer details"))?;
    Ok(MarketCommand(request))
}

pub fn apply_result(panel: &mut MarketPanel, response: &MarketResponse) -> bool {
    let Some(pending) = panel.pending.take() else {
        return false;
    };
    let Some(reply) = &response.reply else {
        panel.feedback = Some(tr!("The server refused the market request"));
        return false;
    };
    let settlement_pending = reply.code == 15 && matches!(reply.action, 3 | 4);
    if reply.code != 1 && !settlement_pending {
        panel.feedback = Some(refusal(reply.code));
        return false;
    }
    let request = pending.0;
    if reply.action != request.action {
        panel.feedback = Some(tr!("The market response did not match the request"));
        return false;
    }
    if matches!(reply.action, 3 | 4) {
        // A personal page supersedes feedback from earlier details queries.
        panel.details.feedback = None;
    }
    panel.view = match reply.action {
        1 | 2 => MarketView::Browse,
        3 => MarketView::Own,
        4 => MarketView::History,
        _ => panel.view,
    };
    match request.action {
        1 => {
            panel.definition = 0;
            panel.details.open_book(0, details::DepotCount::Unknown);
        }
        2 if request.definition == panel.definition => {
            panel.details.refresh_book(request.definition);
        }
        6 => panel
            .details
            .record_sale(request.definition, request.amount),
        8 => {
            if let Some(order) = panel
                .rows
                .iter()
                .find(|row| row.offer == request.offer && row.side == 1)
            {
                panel.details.record_sale(order.definition, request.amount);
            }
        }
        _ => {}
    }
    if matches!(reply.action, 1..=4) {
        panel.rows.clone_from(&reply.rows);
    }
    panel.selected_offer = None;
    panel.feedback = Some(if settlement_pending {
        tr!("Expired offers are still settling. Refresh to check again.")
    } else {
        tr!("The server confirmed the market request")
    });
    true
}

pub(super) fn refusal(code: u8) -> &'static str {
    match code {
        2 => tr!("Market refused: insufficient funds"),
        3 => tr!("Market refused: insufficient items"),
        4 => tr!("Market refused: inbox full"),
        5 => tr!("Market refused: offer limit reached"),
        6 => tr!("Market refused: offer is no longer available"),
        7 => tr!("Market refused: this is your offer"),
        8 => tr!("Market refused: touched-item limit reached"),
        9 => "Market unavailable right now. If you are trading, close the trade and try again.",
        10 => tr!("Market refused: balance limit reached"),
        11 => tr!("Market refused: no depot locker"),
        12 => tr!("Market refused: Premium required"),
        13 => tr!("Market refused: junior account"),
        14 => tr!("Market refused: item is not marketable"),
        15 => tr!("Market refused: order book busy"),
        _ => tr!("Market request refused by the server"),
    }
}
