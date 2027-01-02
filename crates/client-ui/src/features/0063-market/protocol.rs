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
    request_market(panel, intent, false)
}

pub(super) fn request_market(
    panel: &mut MarketPanel,
    intent: Intent,
    automatic: bool,
) -> Option<MarketCommand> {
    if panel.pending.is_some() {
        if !automatic {
            panel.feedback.get_or_insert(tr!("Waiting for the server"));
        }
        return None;
    }
    if matches!(panel.details.pending, Some(details::Query::Book { .. }))
        || (panel.details.pending.is_some()
            && matches!(
                intent,
                Intent::CreateOffer | Intent::AcceptOffer | Intent::CancelOffer
            ))
    {
        if !automatic {
            panel.feedback.get_or_insert(tr!("Waiting for the server"));
        }
        return None;
    }
    let old_page = panel.page;
    match intent {
        Intent::Browse | Intent::Wares | Intent::OwnOffers | Intent::History => panel.page = 0,
        Intent::NextPage => panel.page = panel.page.saturating_add(1),
        Intent::PreviousPage => panel.page = panel.page.saturating_sub(1),
        // The window shows all pages of these lists, so it reads them again from the first.
        Intent::Refresh if automatic && panel.view != MarketView::Browse => panel.page = 0,
        _ => {}
    }
    let result = prepare(panel, intent);
    match result {
        Ok(command) => {
            if command.0.action <= 4 {
                // The shown page number changes only with the reply that fills it.
                panel.page = old_page;
            }
            if !automatic && matches!(command.0.action, 1..=4) {
                panel.details.feedback = None;
            }
            // An explicit request or a previous status message leaves the reply
            // free to report its outcome. Automatic reads retain prior errors.
            if !automatic
                || panel.feedback == Some(tr!("Waiting for the server"))
                || panel.feedback == Some(confirmation(false))
                || panel.feedback == Some(confirmation(true))
            {
                panel.feedback = None;
            }
            panel.pending = Some(command.clone());
            Some(command)
        }
        Err(message) => {
            panel.page = old_page;
            if !automatic || panel.feedback.is_none() {
                panel.feedback = Some(message);
            }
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
    let unavailable = tr!("Market refused: insufficient items");
    let (action, definition, offer, amount, price, anonymous) = match intent {
        Intent::Browse => (2, panel.definition, zero, 0, 0, false),
        Intent::Wares => (1, 0, zero, 0, 0, false),
        Intent::OwnOffers => (3, 0, zero, 0, 0, false),
        Intent::History => (4, 0, zero, 0, 0, false),
        Intent::CreateOffer => {
            if panel.sell
                && (panel.view != MarketView::Browse
                    || panel.sale_limit(panel.definition, panel.amount) < panel.amount)
            {
                return Err(unavailable);
            }
            (
                if panel.sell { 6 } else { 5 },
                panel.definition,
                zero,
                panel.amount,
                panel.price,
                panel.anonymous,
            )
        }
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
        Intent::AcceptOffer => {
            let row = panel
                .rows
                .iter()
                .find(|row| {
                    Some(row.offer) == panel.selected_offer
                        && row.state == 1
                        && matches!(row.side, 1 | 2)
                })
                .ok_or(tr!("Select an offer to accept"))?;
            if panel.view != MarketView::Browse || panel.amount > row.amount {
                return Err(tr!("Select an offer to accept"));
            }
            if row.side == 1 && panel.sale_limit(row.definition, panel.amount) < panel.amount {
                return Err(unavailable);
            }
            (8, 0, row.offer, panel.amount, 0, false)
        }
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
    let request = pending.0;
    let Some(reply) = &response.reply else {
        reply_feedback(
            panel,
            request.action,
            tr!("The server refused the market request"),
        );
        return false;
    };
    let sale = panel.sale_definition(request);
    if reply.action != request.action && reply.action != 0 && request.action >= 5 {
        panel.pending = Some(pending);
        panel.feedback = Some(tr!("The market response did not match the request"));
        return false;
    }
    let settlement_pending = reply.code == 15 && matches!(reply.action, 3 | 4);
    if reply.code != 1 && !settlement_pending {
        if request.action == 8 && reply.code == 6 {
            panel.selected_offer = None;
            panel.amount = 1;
            // The page is stale. Only the next book can establish the live remainder.
            panel.rows.clear();
            panel.details.accept_refresh = Some((panel.definition, panel.page));
        }
        if reply.code == 3 && sale.is_some() {
            panel.details.invalidate_depot_count();
        }
        reply_feedback(panel, request.action, refusal(reply.code));
        return false;
    }
    if reply.action != request.action {
        reply_feedback(
            panel,
            request.action,
            tr!("The market response did not match the request"),
        );
        return false;
    }
    if request.action <= 4 {
        panel.page = request.page;
    } else {
        // The confirmed trade moved gold; the shown balance is no longer true.
        panel.funds = None;
        panel.funds_feedback = None;
    }
    panel.view = match reply.action {
        1 | 2 => MarketView::Browse,
        3 => MarketView::Own,
        4 => MarketView::History,
        _ => panel.view,
    };
    if let Some(definition) = sale {
        panel.details.record_sale(definition, request.amount);
    }
    match request.action {
        1 => {
            panel.definition = 0;
            panel.details.refresh_book(0);
        }
        2 if request.definition == panel.definition => {
            panel.details.refresh_book(request.definition);
        }
        8 if sale.is_some() => {
            if let Some(index) = panel.rows.iter().position(|row| row.offer == request.offer) {
                let row = &mut panel.rows[index];
                row.amount = row.amount.saturating_sub(request.amount);
                if row.amount == 0 {
                    panel.rows.remove(index);
                }
            }
        }
        _ => {}
    }
    if matches!(reply.action, 1 | 2) {
        panel.clear_accept_refresh();
    }
    if matches!(reply.action, 1..=4) {
        panel.rows.clone_from(&reply.rows);
    }
    panel.selected_offer = None;
    reply_feedback(panel, request.action, confirmation(settlement_pending));
    true
}

fn reply_feedback(panel: &mut MarketPanel, action: u8, message: &'static str) {
    // Explicit reads clear feedback at admission. An automatic refresh can arrive while an earlier refusal is visible.
    if action >= 5
        || panel.feedback.is_none()
        || panel.feedback == Some(tr!("Waiting for the server"))
    {
        panel.feedback = Some(message);
    }
}

/// Whether this line only says that the server did what the player asked for. The Market of
/// Tibia says nothing then: the lists and the gold show it.
pub fn carried_out(feedback: &str) -> bool {
    feedback == confirmation(false)
}

fn confirmation(settlement_pending: bool) -> &'static str {
    if settlement_pending {
        tr!("Expired offers are still settling. Refresh to check again.")
    } else {
        tr!("The server confirmed the market request")
    }
}

pub(super) fn refusal(code: u8) -> &'static str {
    match code {
        2 => tr!("Market refused: insufficient funds"),
        3 => tr!("Market refused: insufficient items"),
        4 => tr!("Market refused: inbox full"),
        5 => tr!("Market refused: offer limit reached"),
        6 => tr!("Market refused: offer is no longer available"),
        7 => tr!("You cannot accept your own offer."),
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
