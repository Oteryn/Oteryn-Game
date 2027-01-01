use serde_json::Value;
pub(super) fn refusal(code: &str) -> &'static str {
    match code {
        "depot_required" => "Open the Coin Market while standing at a depot.",
        "junior" => "Junior characters cannot trade coins. Use a character that has graduated.",
        "insufficient_gold" => "You do not have enough gold for this trade and its fee.",
        "insufficient_transferable" => "You do not have enough transferable coins for this trade.",
        "offer_limit" => {
            "You have reached your open offer limit. Cancel an open offer or wait for one to close."
        }
        "invalid_amount" => "That coin amount is unavailable for this offer.",
        "offer_busy_or_closed" => "This offer is busy or closed.",
        "not_found" => "The offer or transaction could not be found.",
        "idempotency_conflict" => "This confirmation is already linked to different trade details.",
        "account_inactive" => "An account involved in the trade is inactive.",
        "unknown_account" => "An account involved in the trade could not be found.",
        "transfer_blocked" => "Coin transfers are blocked for an account involved in the trade.",
        "unavailable" => "The Coin Market is currently unavailable. Try again later.",
        "invalid" => "The Coin Market request was invalid. Check the amount and the price.",
        "rejected" => "The server refused the Coin Market request.",
        _ => "The server could not confirm the Coin Market request.",
    }
}

fn last_error(value: &Value) -> Option<&'static str> {
    value["error"]
        .as_str()
        .filter(|code| !code.is_empty())
        .map(refusal)
}

fn kind(v: &str) -> &str {
    match v {
        "reserve" => "Coin reservation",
        "reserve_take" => "Sell into buy offer",
        "settle" | "settlement" => "Trade settlement",
        "release" => "Reservation returned",
        "buy" => "Buy offer",
        "cancel_buy" => "Buy offer cancelled",
        "transfer" => "Coin gift",
        _ => v,
    }
}
fn number(v: &Value) -> String {
    v.as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| v.to_string())
}
fn balance(transferable: &Value, non_transferable: &Value) -> u64 {
    let coins = |v: &Value| {
        v.as_str()
            .and_then(|s| s.parse::<u64>().ok())
            .or_else(|| v.as_u64())
            .unwrap_or(0)
    };
    coins(transferable).saturating_add(coins(non_transferable))
}
/// A line of the history: when, what happened and how the coins changed.
pub(super) fn entry(row: &Value) -> super::CoinEntry {
    let when = row["occurred_at"].as_str().unwrap_or_default();
    super::CoinEntry {
        when: when.trim_end_matches('Z').replace('T', " "),
        kind: kind(row["kind"].as_str().unwrap_or_default()).to_owned(),
        coins: number(&row["available_delta"]),
    }
}
pub(super) fn targets(value: &Value) -> Vec<String> {
    let mut rows = Vec::new();
    for (array, key) in [
        ("offers", "offer"),
        ("recent_operations", "operation"),
        ("history", "operation"),
    ] {
        for row in value[array].as_array().into_iter().flatten() {
            if let Some(v) = row[key].as_str() {
                rows.push(v.into());
            }
        }
    }
    rows
}
/// Side, coins left (of how many in a partly filled offer) and price of an offer.
pub(super) fn terms(offer: &Value) -> String {
    let remaining = number(&offer["remaining"]);
    let coins = match &offer["amount"] {
        amount if amount.is_null() || number(amount) == remaining => remaining,
        amount => format!("{remaining} of {}", number(amount)),
    };
    format!(
        "{} {coins} coins at {} gold each",
        offer["side"].as_str().unwrap_or(""),
        number(&offer["price"])
    )
}
pub(super) fn render(v: &Value) -> String {
    let mut text = String::new();
    let mut index = 0;
    if let Some(rows) = v["offers"].as_array() {
        text.push_str("Offers (enter a row number to accept or cancel):\r\n");
        for row in rows {
            index += 1;
            let state = match row["state"].as_i64() {
                Some(0) => "pending reservation",
                Some(1) => "open",
                Some(2) => "closing",
                Some(3) => "cancelled / expired",
                Some(4) => "filled",
                _ => "unknown",
            };
            text.push_str(&format!(
                "{index}. {} — {} — {state}{}\r\n",
                terms(row),
                row["name"].as_str().unwrap_or(""),
                row["expires"].as_i64().map_or_else(String::new, |seconds| {
                    let date = crate::house::format_ownership_date(seconds.saturating_mul(1_000));
                    format!(" — ends {date}")
                })
            ));
        }
        if rows.is_empty() {
            text.push_str("No offers on this page.\r\n");
        }
    }
    if let Some(rows) = v["recent_operations"].as_array() {
        if !rows.is_empty() {
            text.push_str("Recent operations (select a row for details):\r\n");
        }
        for row in rows {
            index += 1;
            text.push_str(&format!(
                "{index}. {} — {} coins — {} {}\r\n",
                kind(row["kind"].as_str().unwrap_or("")),
                number(&row["amount"]),
                if row["pending"] == true {
                    "pending"
                } else {
                    "complete"
                },
                last_error(row).unwrap_or("")
            ));
        }
    }
    if let Some(rows) = v["history"].as_array() {
        text.push_str("Coin transactions (select a row for details):\r\n");
        for row in rows {
            index += 1;
            text.push_str(&format!(
                "{index}. {} — {} — {} — available {} / reserved {}\r\n",
                row["occurred_at"].as_str().unwrap_or(""),
                kind(row["kind"].as_str().unwrap_or("")),
                row["coin_class"].as_str().unwrap_or(""),
                number(&row["available_delta"]),
                number(&row["reserved_delta"])
            ));
        }
        if rows.is_empty() {
            text.push_str("No older transactions.\r\n");
        }
    }
    if v.get("transferable").is_some() {
        text.push_str(&format!(
            "Balance: {}\r\nReserved: {}\r\n",
            balance(&v["transferable"], &v["non_transferable"]),
            number(&v["reserved"])
        ));
    }
    if v.get("operation").is_some() {
        text.push_str(&format!(
            "{} — {} coins, {} gold each\r\nStatus: {}\r\n",
            kind(v["kind"].as_str().unwrap_or("operation")),
            number(&v["amount"]),
            number(&v["price"]),
            if v["pending"] == true {
                "pending reconciliation"
            } else {
                "complete"
            }
        ));
        if let Some(error) = last_error(v) {
            text.push_str(&format!("Last error: {error}\r\n"));
        }
    }
    let receipt = if v["receipt"]["receipt"].is_object() {
        &v["receipt"]["receipt"]
    } else {
        &v["receipt"]
    };
    if receipt.is_object() {
        text.push_str(&format!(
            "Receipt: {}\r\n{} — {} coins — {}\r\n",
            receipt["operation_id"].as_str().unwrap_or(""),
            kind(receipt["kind"].as_str().unwrap_or("")),
            number(&receipt["amount"]),
            receipt["occurred_at"].as_str().unwrap_or("")
        ));
        if receipt.get("transferable_after").is_some() {
            text.push_str(&format!(
                "Balance after: {}\r\nReserved after: {}\r\n",
                balance(
                    &receipt["transferable_after"],
                    &receipt["non_transferable_after"]
                ),
                number(&receipt["reserved_after"])
            ));
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coin1_market_shows_one_balance_and_receipt_for_current_and_legacy_wire() {
        for (transferable, non_transferable, total) in [
            ("95", "0", "95"),
            ("90", "5", "95"),
            ("18446744073709551615", "1", "18446744073709551615"),
        ] {
            let text = render(&serde_json::json!({
                "transferable": transferable, "non_transferable": non_transferable,
                "reserved": "10", "receipt": {
                    "transferable_after": transferable, "non_transferable_after": non_transferable,
                    "reserved_after": "10"
                }
            }));
            assert!(
                text.contains(&format!("Balance: {total}\r\nReserved: 10\r\n")),
                "{text}"
            );
            assert!(
                text.contains(&format!("Balance after: {total}\r\nReserved after: 10\r\n")),
                "{text}"
            );
            assert!(!text.to_lowercase().contains("transferable"), "{text}");
        }
    }
}
