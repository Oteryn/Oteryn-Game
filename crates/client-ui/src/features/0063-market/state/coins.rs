//! Authoritative coin market views and explicit confirmation; no local balance changes.
use oteryn_client_runtime::{
    coin_market as wire,
    server_mechanic::{CommandStatus, ServerMechanicCommand, ServerMechanicResponse},
};
use serde_json::Value;
#[path = "coins/presentation.rs"]
mod presentation;
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CoinPanel {
    pub open: bool,
    pub pending: Option<wire::Request>,
    pub fields: [String; 3],
    pub reviewed: Option<wire::Request>,
    pub confirmed: Option<wire::Request>,
    pub view: Option<String>,
    pub quotes: Value,
    pub own_quotes: bool,
    pub book_view: bool,
    pub detail_rows: Vec<String>,
    pub cursor: String,
    pub offer_cursor: String,
    pub last_operation: String,
    pub feedback: String,
    /// Every loaded page of the coin history.
    pub history: Vec<CoinEntry>,
    /// The pending request is the confirmation's first send, not a retry.
    first_send: bool,
}
/// An offer of the loaded book or of the own offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoinOffer {
    pub offer: String,
    pub name: String,
    pub sell: bool,
    pub remaining: u64,
    pub price: u64,
    /// 0 to 2 while the offer is open, 3 once it was cancelled or ran out, 4 once it was filled.
    pub state: u64,
    /// The end of the offer in seconds.
    pub expires: Option<i64>,
}
/// A line of the coin history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoinEntry {
    pub when: String,
    pub kind: String,
    pub coins: String,
}
impl CoinPanel {
    /// The loaded offers. The number of an offer in the third field counts from one in this order.
    pub fn offers(&self) -> Vec<CoinOffer> {
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        (self.quotes["offers"].as_array().into_iter().flatten())
            .map(|row| CoinOffer {
                offer: text(&row["offer"]),
                name: text(&row["name"]),
                sell: row["side"] == "sell",
                remaining: row["remaining"].as_u64().unwrap_or(0),
                price: row["price"].as_u64().unwrap_or(0),
                state: row["state"].as_u64().unwrap_or(1),
                expires: row["expires"].as_i64(),
            })
            .collect()
    }
    /// What the player has to know about the last answer. A trade that went through and the
    /// steps in between need no words: the lists show them.
    pub fn notice(&self) -> Option<&str> {
        let feedback = self.feedback.as_str();
        if matches!(feedback, "" | WAITING | DONE | DISMISSED) || feedback.starts_with("REVIEW") {
            return self.confirmed.is_some().then_some(SETTLING);
        }
        Some(match feedback {
            UNSETTLED | UNREAD | UNRESOLVED => SETTLING,
            INCOMPLETE => "Invalid amount or price.",
            _ => feedback,
        })
    }
}
const WAITING: &str = "Waiting for the server";
const DONE: &str = "Server confirmed";
const DISMISSED: &str = "Review dismissed; unresolved operations remain retained by the server";
const UNSETTLED: &str = "Pending reconciliation; retry retains the same confirmation";
const UNREAD: &str = "Invalid coin market response; confirmation retained";
const UNRESOLVED: &str = "Inspect or retry the unresolved confirmation first";
const INCOMPLETE: &str =
    "Enter valid amount, price and an offer row; load My Offers before cancelling";
/// A trade whose coins or gold are still on their way.
const SETTLING: &str = "This trade is still being settled.";
fn uuid(v: &[u8; 16]) -> String {
    let h = v.iter().map(|b| format!("{b:02x}")).collect::<String>();
    format!(
        "{}-{}-{}-{}-{}",
        &h[..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..]
    )
}
fn parse_uuid(v: &str) -> Option<[u8; 16]> {
    if v.len() != 36 || ![8, 13, 18, 23].iter().all(|i| v.as_bytes()[*i] == b'-') {
        return None;
    }
    let h = v.replace('-', "");
    let mut id = [0; 16];
    for (i, n) in id.iter_mut().enumerate() {
        *n = u8::from_str_radix(h.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    (id[6] >> 4 == 7 && id[8] >> 6 == 2 && uuid(&id) == v).then_some(id)
}
fn draft(p: &CoinPanel, action: usize) -> Option<wire::Request> {
    let mut r = wire::Request {
        action: match action {
            2 => 3,
            3 => 4,
            4 => 5,
            5 => 6,
            _ => return None,
        },
        ..Default::default()
    };
    if r.action <= 5 {
        r.amount = p.fields[0].trim().parse().ok()?;
    }
    if r.action <= 4 {
        r.price = p.fields[1].trim().parse().ok()?;
    }
    if matches!(r.action, 5 | 6) {
        if !p.book_view {
            return None;
        }
        let index = p.fields[2].trim().parse::<usize>().ok()?.checked_sub(1)?;
        let quote = p.quotes["offers"].as_array()?.get(index)?;
        r.offer = parse_uuid(quote["offer"].as_str()?)?;
        if r.action == 5 && r.amount > quote["remaining"].as_u64()? {
            return None;
        }
        if r.action == 6 && !p.own_quotes {
            return None;
        }
    }
    let mut id = [0; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    r.operation = id;
    wire::encode(&r).ok()?;
    Some(r)
}

fn review_text(panel: &CoinPanel, request: &wire::Request) -> Option<String> {
    let row = &panel.fields[2];
    if request.action == 6 {
        let index = row.trim().parse::<usize>().ok()?.checked_sub(1)?;
        let quote = panel.quotes["offers"].as_array()?.get(index)?;
        return Some(format!(
            "REVIEW cancel remaining offer row {row}: {}. The opening fee is not refunded. Confirm cancellation.",
            presentation::terms(quote)
        ));
    }
    let (verb, price) = match request.action {
        3 => ("Sell", request.price),
        4 => ("Buy", request.price),
        5 => {
            let index = row.trim().parse::<usize>().ok()?.checked_sub(1)?;
            let quote = panel.quotes["offers"].as_array()?.get(index)?;
            let verb = match quote["side"].as_str()? {
                "sell" => "Buy from sell offer",
                "buy" => "Sell into buy offer",
                _ => return None,
            };
            (verb, quote["price"].as_u64()?)
        }
        _ => return None,
    };
    let total = request.amount.checked_mul(price)?;
    let fee = if matches!(request.action, 3 | 4) {
        (total.saturating_mul(25) / 1_000).clamp(20, 2_500_000)
    } else {
        0
    };
    Some(format!(
        "REVIEW {verb}: {} coins, {price} gold each, total {total} gold, fee {fee} gold; offer row {row}. Confirm these exact terms.",
        request.amount
    ))
}

pub fn coin_control(
    p: &mut CoinPanel,
    selected: bool,
    action: usize,
    fields: [String; 3],
    operation: [u8; 16],
) -> Option<ServerMechanicCommand> {
    if !selected || p.pending.is_some() {
        return None;
    }
    p.fields = fields;
    if matches!(action, 2..=5) {
        if p.confirmed.is_some() {
            p.feedback = UNRESOLVED.into();
            return None;
        }
        let review = draft(p, action)
            .and_then(|request| review_text(p, &request).map(|feedback| (request, feedback)));
        if let Some((request, feedback)) = review {
            p.reviewed = Some(request);
            p.feedback = feedback;
        } else {
            p.reviewed = None;
            p.feedback = INCOMPLETE.into();
        }
        return None;
    }
    let r = match action {
        0 => wire::Request::default(),
        1 => wire::Request {
            action: 2,
            ..Default::default()
        },
        6 => {
            if p.confirmed.is_some() {
                p.feedback = "Retry the existing confirmation".into();
                return None;
            }
            let Some(reviewed) = p.reviewed.clone() else {
                p.feedback = "Review an offer, a purchase or a cancellation first".into();
                return None;
            };
            let input_action = match reviewed.action {
                3 => 2,
                4 => 3,
                5 => 4,
                6 => 5,
                _ => return None,
            };
            if draft(p, input_action).as_ref() != Some(&reviewed) {
                p.reviewed = None;
                p.feedback = "Terms changed: review again".into();
                return None;
            }
            let mut confirmed = reviewed;
            confirmed.operation = operation;
            wire::encode(&confirmed).ok()?;
            p.confirmed = Some(confirmed.clone());
            p.last_operation = uuid(&confirmed.operation);
            confirmed
        }
        7 => {
            let Some(confirmed) = p.confirmed.clone() else {
                p.feedback = "There is no unanswered confirmation to retry".into();
                return None;
            };
            confirmed
        }
        8 => wire::Request {
            action: 7,
            ..Default::default()
        },
        9 => {
            if p.cursor.is_empty() {
                p.feedback = "No older history page".into();
                return None;
            }
            wire::Request {
                action: 7,
                cursor: p.cursor.clone(),
                ..Default::default()
            }
        }
        14 => {
            if p.offer_cursor.is_empty() {
                p.feedback = "No further offer page".into();
                return None;
            }
            wire::Request {
                action: if p.own_quotes { 2 } else { 1 },
                cursor: p.offer_cursor.clone(),
                ..Default::default()
            }
        }
        10 => {
            let row = p.fields[2].trim().parse::<usize>().ok();
            let offer = row
                .and_then(|row| p.detail_rows.get(row.checked_sub(1)?))
                .and_then(|id| parse_uuid(id));
            let Some(offer) = offer else {
                p.feedback = "Enter the number of a listed row".into();
                return None;
            };
            wire::Request {
                action: 8,
                offer,
                ..Default::default()
            }
        }
        11 => wire::Request {
            action: 9,
            ..Default::default()
        },
        12 => {
            let Some(offer) = parse_uuid(&p.last_operation) else {
                p.feedback = "There is no operation to refresh yet".into();
                return None;
            };
            wire::Request {
                action: 8,
                offer,
                ..Default::default()
            }
        }
        13 => {
            p.reviewed = None;
            p.feedback = DISMISSED.into();
            return None;
        }
        _ => return None,
    };
    let payload = wire::encode(&r).ok()?;
    p.first_send = action == 6;
    p.pending = Some(r);
    p.feedback = WAITING.into();
    Some(ServerMechanicCommand {
        capability: wire::CAPABILITY,
        command_type: wire::COMMAND,
        payload,
    })
}
pub fn coin_result(p: &mut CoinPanel, r: &ServerMechanicResponse) {
    let pending = p.pending.take();
    // The answer takes the place of the reviewed terms on screen.
    p.reviewed = None;
    let refused = match r.status {
        CommandStatus::Accepted | CommandStatus::DuplicateReplay => None,
        CommandStatus::Rejected => Some("The server refused the Coin Market request."),
        CommandStatus::DuplicateOutcomeExpired => Some(
            "The Coin Market result has expired. Check recent operations before placing another trade.",
        ),
    };
    if let Some(message) = refused {
        p.feedback = message.into();
        return;
    }
    let Some(value) = wire::decode_reply(&r.payload)
        .ok()
        .and_then(|v| serde_json::from_str::<Value>(&v).ok())
    else {
        p.feedback = UNREAD.into();
        return;
    };
    p.book_view = value["offers"].is_array();
    let next_page = pending.as_ref().is_some_and(|r| !r.cursor.is_empty());
    if let Some(rows) = value["history"].as_array() {
        if !next_page {
            p.history.clear();
        }
        p.history.extend(rows.iter().map(presentation::entry));
    }
    p.detail_rows = presentation::targets(&value);
    if let Some(rows) = value["offers"].as_array() {
        // A further page goes below the offers that are already listed.
        if next_page && let Some(listed) = p.quotes.get_mut("offers").and_then(Value::as_array_mut)
        {
            for row in rows {
                if !listed.iter().any(|old| old["offer"] == row["offer"]) {
                    listed.push(row.clone());
                }
            }
            p.detail_rows = presentation::targets(&p.quotes);
        } else {
            p.quotes = value.clone();
        }
        p.offer_cursor = value["next_offer_cursor"].as_str().unwrap_or("").into();
        p.own_quotes = pending.as_ref().is_some_and(|r| r.action == 2);
    }
    if let Some(cursor) = value["next_cursor"].as_str() {
        p.cursor = cursor.into();
    } else if value.get("history").is_some() {
        p.cursor.clear();
    }
    if let Some(confirmed) = &p.confirmed {
        let completed = value["operation"].as_str() == Some(uuid(&confirmed.operation).as_str())
            && value["pending"] == false;
        let refused = pending.as_ref() == Some(confirmed)
            && matches!(
                value["result"].as_str(),
                Some(
                    "insufficient_gold"
                        | "offer_limit"
                        | "invalid_amount"
                        | "rejected"
                        | "offer_busy_or_closed"
                        | "not_found"
                        | "junior"
                        | "depot_required"
                        | "idempotency_conflict"
                )
            );
        // "unavailable" precedes recording, so only a first send proves nothing is retained.
        let unsent =
            p.first_send && pending.as_ref() == Some(confirmed) && value["result"] == "unavailable";
        let unknown = pending
            .as_ref()
            .is_some_and(|r| r.action == 8 && r.offer == confirmed.operation)
            && value["result"] == "not_found";
        if completed || refused || unsent || unknown {
            p.confirmed = None;
        }
    }
    p.feedback = if value["pending"] == true {
        UNSETTLED.into()
    } else if value["result"] == "ok" {
        DONE.into()
    } else {
        presentation::refusal(value["result"].as_str().unwrap_or_default()).into()
    };
    p.view = Some(presentation::render(&value));
}
pub fn coin_text(p: &CoinPanel) -> String {
    format!(
        "Coin market — Oteryn Coins. Coins belong to your account; gold stays in this World. Pending trades retain their reserved coins or gold.\r\n{}\r\n{}\r\n{}",
        p.feedback,
        if p.confirmed.is_some() {
            "An unresolved confirmation is retained for retry."
        } else {
            ""
        },
        p.view
            .as_deref()
            .unwrap_or("Load the book, My Offers, history or balances")
    )
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coin_operation_detail_shows_reconciliation_error() -> Result<(), String> {
        let mut panel = CoinPanel::default();
        let payload = wire::encode_reply(
            &serde_json::json!({
                "result": "ok",
                "operation": "01900000-0000-7000-8000-000000000001",
                "kind": "settle",
                "amount": 25,
                "price": 100,
                "pending": true,
                "error": "unavailable"
            })
            .to_string(),
        )
        .map_err(|error| format!("{error:?}"))?;
        coin_result(
            &mut panel,
            &ServerMechanicResponse {
                command_id: 1,
                server_sequence: 1,
                status: CommandStatus::Accepted,
                payload,
            },
        );
        let text = coin_text(&panel);
        assert!(text.contains("pending reconciliation"));
        assert!(text.contains("The Coin Market is currently unavailable. Try again later."));
        Ok(())
    }

    fn answer(panel: &mut CoinPanel, value: serde_json::Value) -> Result<(), &'static str> {
        let payload = wire::encode_reply(&value.to_string()).map_err(|_| "encode")?;
        coin_result(
            panel,
            &ServerMechanicResponse {
                command_id: 1,
                server_sequence: 1,
                status: CommandStatus::Accepted,
                payload,
            },
        );
        Ok(())
    }

    fn confirm(panel: &mut CoinPanel, id: [u8; 16]) -> Result<(), &'static str> {
        let fields: [String; 3] = ["25".into(), "100".into(), String::new()];
        assert!(coin_control(panel, true, 2, fields.clone(), [0; 16]).is_none());
        coin_control(panel, true, 6, fields, id).ok_or("confirmation")?;
        Ok(())
    }

    fn operation() -> [u8; 16] {
        let mut id = [1; 16];
        id[6] = 0x70;
        id[8] = 0x80;
        id
    }

    #[test]
    fn an_unavailable_first_confirmation_allows_a_new_review() -> Result<(), &'static str> {
        let mut p = CoinPanel::default();
        confirm(&mut p, operation())?;
        answer(&mut p, serde_json::json!({"result": "unavailable"}))?;
        assert!(p.confirmed.is_none());
        confirm(&mut p, operation())
    }

    #[test]
    fn an_unavailable_retry_keeps_the_confirmation_until_inspect_finds_nothing()
    -> Result<(), &'static str> {
        let mut p = CoinPanel::default();
        confirm(&mut p, operation())?;
        p.pending = None;
        let fields: [String; 3] = Default::default();
        coin_control(&mut p, true, 7, fields.clone(), [0; 16]).ok_or("retry")?;
        answer(&mut p, serde_json::json!({"result": "unavailable"}))?;
        assert!(
            p.confirmed.is_some(),
            "the first send may have been recorded"
        );
        coin_control(&mut p, true, 12, fields, [0; 16]).ok_or("inspect")?;
        answer(&mut p, serde_json::json!({"result": "not_found"}))?;
        assert!(p.confirmed.is_none());
        Ok(())
    }

    #[test]
    fn a_control_without_its_choice_says_what_is_missing() {
        let mut p = CoinPanel::default();
        for (action, text) in [
            (6, "Review an offer"),
            (7, "no unanswered confirmation"),
            (10, "number of a listed row"),
            (12, "no operation"),
        ] {
            assert!(coin_control(&mut p, true, action, Default::default(), [0; 16]).is_none());
            assert!(p.feedback.contains(text), "{action}: {}", p.feedback);
        }
    }

    #[test]
    fn market_review_shows_2026_10_placement_fee() {
        for (action, price, fee) in [(2, 25, 25), (3, 2_500_001, 2_500_000)] {
            let mut p = CoinPanel::default();
            let fields = ["40".into(), price.to_string(), String::new()];
            assert!(coin_control(&mut p, true, action, fields, [0; 16]).is_none());
            assert!(p.feedback.contains(&format!("fee {fee} gold")));
        }
    }

    #[test]
    fn market_confirmation_keeps_one_key_after_ambiguous_result_and_never_changes_balances()
    -> Result<(), &'static str> {
        let mut p = CoinPanel::default();
        let fields = ["25".into(), "100".into(), String::new()];
        assert!(coin_control(&mut p, true, 2, fields.clone(), [0; 16]).is_none());
        assert!(p.feedback.contains("2500 gold"));
        let mut id = [1; 16];
        id[6] = 0x70;
        id[8] = 0x80;
        let first = coin_control(&mut p, true, 6, fields.clone(), id).ok_or("confirmation")?;
        assert!(p.view.is_none());
        p.pending = None;
        let retry = coin_control(&mut p, true, 7, fields, [0; 16]).ok_or("retry")?;
        assert_eq!(first, retry);
        assert!(p.view.is_none());
        Ok(())
    }

    #[test]
    fn the_last_history_page_has_no_older_one() -> Result<(), &'static str> {
        let older = "01900000-0000-7000-8000-000000000001";
        let fields: [String; 3] = Default::default();
        let mut p = CoinPanel::default();
        coin_control(&mut p, true, 8, fields.clone(), [0; 16]).ok_or("recent history")?;
        answer(
            &mut p,
            serde_json::json!({"result": "ok", "history": [], "next_cursor": older}),
        )?;
        coin_control(&mut p, true, 9, fields.clone(), [0; 16]).ok_or("the older page")?;
        assert_eq!(p.pending.as_ref().ok_or("a request")?.cursor, older);
        // The last page names no further cursor.
        answer(&mut p, serde_json::json!({"result": "ok", "history": []}))?;
        assert!(!coin_text(&p).contains("No older history page"));
        assert!(coin_control(&mut p, true, 9, fields, [0; 16]).is_none());
        assert!(p.pending.is_none(), "nothing is sent");
        assert!(coin_text(&p).contains("No older history page"));
        Ok(())
    }

    #[test]
    fn a_further_page_of_offers_goes_below_the_listed_ones() -> Result<(), &'static str> {
        let id = |last: u8| format!("01900000-0000-7000-8000-00000000000{last}");
        let offer = |last: u8| {
            serde_json::json!({
                "offer": id(last), "name": "Alice", "side": "sell", "remaining": 50,
                "price": 100 + u64::from(last), "state": 1,
            })
        };
        let fields: [String; 3] = Default::default();
        let mut p = CoinPanel::default();
        coin_control(&mut p, true, 0, fields.clone(), [0; 16]).ok_or("the book")?;
        answer(
            &mut p,
            serde_json::json!({"result": "ok", "offers": [offer(1)], "next_offer_cursor": "1"}),
        )?;
        coin_control(&mut p, true, 14, fields, [0; 16]).ok_or("the next page")?;
        answer(
            &mut p,
            serde_json::json!({"result": "ok", "offers": [offer(1), offer(2)]}),
        )?;
        let prices: Vec<u64> = p.offers().iter().map(|offer| offer.price).collect();
        assert_eq!(prices, [101, 102]);
        assert!(p.notice().is_none() && p.offer_cursor.is_empty());
        // The second row of the joined list can be taken.
        let fields: [String; 3] = ["25".into(), String::new(), "2".into()];
        assert!(coin_control(&mut p, true, 4, fields, [0; 16]).is_none());
        assert!(p.feedback.contains("102 gold each"), "{}", p.feedback);
        Ok(())
    }

    fn own_offers(p: &mut CoinPanel) -> Result<(), &'static str> {
        coin_control(p, true, 1, Default::default(), [0; 16]).ok_or("My Offers")?;
        answer(
            p,
            serde_json::json!({"result": "ok", "recent_operations": [], "offers": [
                {"offer": "01900000-0000-7000-8000-000000000001", "name": "Alice",
                 "side": "sell", "amount": 50, "remaining": 20, "price": 40, "state": 1,
                 "expires": 1_800_000_000},
                {"offer": "01900000-0000-7000-8000-000000000002", "name": "Alice",
                 "side": "buy", "amount": 30, "remaining": 30, "price": 35, "state": 1,
                 "expires": 1_800_000_000},
            ]}),
        )
    }

    #[test]
    fn an_own_offer_says_how_much_is_left_of_it_and_until_when() -> Result<(), &'static str> {
        let mut p = CoinPanel::default();
        own_offers(&mut p)?;
        let text = coin_text(&p);
        assert!(
            text.contains(
                "1. sell 20 of 50 coins at 40 gold each — Alice — open — ends 2027-01-15 08:00:00 UTC"
            ),
            "{text}"
        );
        assert!(text.contains("2. buy 30 coins at 35 gold each"), "{text}");
        let fields: [String; 3] = [String::new(), String::new(), "1".into()];
        assert!(coin_control(&mut p, true, 5, fields, [0; 16]).is_none());
        assert!(
            p.feedback
                .contains("offer row 1: sell 20 of 50 coins at 40 gold each."),
            "{}",
            p.feedback
        );
        Ok(())
    }

    /// Terms that are no longer on screen cannot be confirmed.
    #[test]
    fn an_answer_in_place_of_the_review_ends_it() -> Result<(), &'static str> {
        let mut p = CoinPanel::default();
        let fields: [String; 3] = ["25".into(), "100".into(), String::new()];
        assert!(coin_control(&mut p, true, 2, fields.clone(), [0; 16]).is_none());
        assert!(p.feedback.contains("REVIEW"));
        coin_control(&mut p, true, 8, fields.clone(), [0; 16]).ok_or("history")?;
        answer(&mut p, serde_json::json!({"result": "ok", "history": []}))?;
        assert!(!coin_text(&p).contains("REVIEW"));
        assert!(coin_control(&mut p, true, 6, fields, operation()).is_none());
        assert!(
            p.confirmed.is_none() && p.pending.is_none(),
            "nothing is sent"
        );
        Ok(())
    }
}
