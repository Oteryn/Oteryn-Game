//! Confirmed party measurements and currency-conserving local split suggestions.
use super::Panel;
use oteryn_client_runtime::{
    analyser::party::{self, HuntInterval, HuntRequest, Member, Price, ValuationSource},
    raw_feature::{FeatureCommand, GatedCommandResult},
};
use std::collections::BTreeMap;
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Adjustment {
    pub extra_cost: u64,
    pub excluded: bool,
}
pub type Adjustments = BTreeMap<String, Adjustment>;
/// Advisory edits belong to the displayed session, never to server measurements.
pub fn edit(panel: &mut Panel, name: &str, cost: Option<&str>, excluded: Option<bool>) -> bool {
    if panel.party_split_error.is_some() {
        return false;
    }
    let name = name.trim();
    let (rows, adjustments) = if let Some(imported) = &mut panel.party_import {
        (&imported.rows, &mut imported.adjustments)
    } else {
        (&panel.party, &mut panel.party_adjustments)
    };
    let Some(row) = rows.iter().find(|row| row.name.eq_ignore_ascii_case(name)) else {
        panel.feedback = Some(tr!("Enter a member name from the displayed party session"));
        return false;
    };
    let extra_cost = match cost.map(|value| value.trim().parse::<u64>()) {
        Some(Ok(value)) => Some(value),
        Some(Err(_)) => {
            panel.feedback = Some(tr!("Extra costs must be whole nonnegative gold amounts"));
            return false;
        }
        None => None,
    };
    let adjustment = adjustments.entry(row.name.clone()).or_default();
    if let Some(value) = extra_cost {
        adjustment.extra_cost = value;
    }
    if let Some(value) = excluded {
        adjustment.excluded = value;
    }
    panel.price_input = [row.name.clone(), adjustment.extra_cost.to_string()];
    panel.tool = super::Tool::Party;
    panel.feedback = None;
    true
}
pub(super) fn adjustment_text(rows: &[Member], adjustments: &Adjustments) -> String {
    use std::fmt::Write;
    let mut text = String::new();
    for row in rows {
        let adjustment = adjustments.get(&row.name).copied().unwrap_or_default();
        let _ = lwrite!(
            text,
            "{} | extra cost {} | {}\r\n",
            row.name,
            adjustment.extra_cost,
            if adjustment.excluded {
                tr!("excluded")
            } else {
                tr!("included")
            }
        );
    }
    text
}
#[derive(Debug, Clone, Copy)]
pub struct Interval {
    pub number: u64,
    pub elapsed_seconds: u64,
    pub source: ValuationSource,
}

#[derive(Debug, Clone, Copy)]
pub enum Action {
    Refresh,
    Reset,
    Valuation(ValuationSource),
}

pub fn request(panel: &mut Panel) -> Option<FeatureCommand> {
    request_action(panel, Action::Refresh)
}

pub fn request_action(panel: &mut Panel, action: Action) -> Option<FeatureCommand> {
    if !panel.selected || panel.party_pending {
        return None;
    }
    let (capability, request) = match action {
        Action::Refresh if panel.capabilities.party_interval => (
            party::CAPABILITY_ANALYSER_PARTY_INTERVAL_V1,
            HuntRequest::Interval,
        ),
        Action::Refresh => (10, HuntRequest::Legacy(prices(panel))),
        Action::Reset if panel.capabilities.party_interval => (
            party::CAPABILITY_ANALYSER_PARTY_INTERVAL_V1,
            HuntRequest::Reset,
        ),
        Action::Valuation(source) if panel.capabilities.party_valuation => (
            party::CAPABILITY_ANALYSER_PARTY_VALUATION_V1,
            HuntRequest::Valuation(
                source,
                match source {
                    ValuationSource::Market => Vec::new(),
                    ValuationSource::Leader => prices(panel),
                },
            ),
        ),
        _ => return None,
    };
    let Ok((kind, payload)) = request.encode() else {
        panel.party_feedback = Some(tr!("Party accounting supports up to 2048 item prices"));
        return None;
    };
    if panel.capabilities.party_interval {
        panel.feedback = None;
    }
    panel.party_pending = true;
    panel.party_import_newer = false;
    panel.party_pending_revision = panel.party_revision;
    panel.party_feedback = Some(tr!("Reading confirmed current-party measurements"));
    Some(FeatureCommand {
        capability,
        kind,
        payload,
    })
}

fn prices(panel: &Panel) -> Vec<Price> {
    let ids: std::collections::BTreeSet<_> = panel
        .loot_prices
        .keys()
        .chain(panel.supply_prices.keys())
        .copied()
        .collect();
    ids.into_iter()
        .map(|item| Price {
            item,
            loot: panel.loot_prices.get(&item).copied(),
            supply: panel.supply_prices.get(&item).copied(),
        })
        .collect()
}

pub fn result(panel: &mut Panel, reply: &GatedCommandResult) {
    apply_result(panel, reply, false);
}

pub fn interval_result(panel: &mut Panel, reply: &GatedCommandResult) {
    apply_result(panel, reply, true);
}

fn apply_result(panel: &mut Panel, reply: &GatedCommandResult, shared: bool) {
    if !panel.party_pending {
        return;
    }
    panel.party_pending = false;
    if panel.party_pending_revision != panel.party_revision {
        return;
    }
    if let Some(message) = super::protocol::refusal_feedback(reply.status, &reply.payload) {
        panel.party_feedback = Some(message);
        return;
    }
    use oteryn_client_runtime::CommandStatus;
    let accepted = reply.status == CommandStatus::Accepted
        || (shared && reply.status == CommandStatus::DuplicateReplay);
    if !accepted {
        panel.party_feedback = Some(tr!(
            "Party accounting was refused; refresh after reconnecting or changing party"
        ));
        return;
    }
    let decoded = if shared {
        HuntInterval::decode(&reply.payload).map(|reply| {
            (
                Some(Interval {
                    number: reply.number,
                    elapsed_seconds: reply.elapsed_seconds,
                    source: reply.source,
                }),
                reply.members,
            )
        })
    } else {
        party::decode_reply(&reply.payload).map(|rows| (None, rows))
    };
    match decoded {
        Ok((interval, rows)) => {
            if interval.is_some_and(|confirmed| {
                panel.party.is_empty()
                    || panel
                        .party_interval
                        .is_none_or(|old| old.number != confirmed.number)
            }) {
                panel.party_adjustments.clear();
            } else {
                panel
                    .party_adjustments
                    .retain(|name, _| rows.iter().any(|row| &row.name == name));
            }
            panel.party_interval = interval;
            if !std::mem::take(&mut panel.party_import_newer) {
                panel.party_import = None;
                panel.party_split_error = None;
            }
            panel.party = rows;
            panel.party_feedback = None;
        }
        Err(_) => {
            panel.party_feedback = Some(tr!(
                "Invalid party accounting; previous measurements retained"
            ));
        }
    }
}
#[derive(Debug, PartialEq, Eq)]
pub struct Transfer {
    pub from: u64,
    pub to: u64,
    pub gold: u128,
}
/// Every member keeps an equal integer share; remainders go in character-name order.
pub fn split(rows: &[Member]) -> Option<Vec<Transfer>> {
    split_adjusted(rows, &Adjustments::new())
}
pub fn split_adjusted(rows: &[Member], adjustments: &Adjustments) -> Option<Vec<Transfer>> {
    let mut rows: Vec<_> = rows
        .iter()
        .filter(|row| !adjustments.get(&row.name).is_some_and(|a| a.excluded))
        .collect();
    if rows.is_empty()
        || rows.iter().any(|r| {
            !r.available || r.incomplete || r.unpriced_loot != 0 || r.unpriced_supplies != 0
        })
    {
        return None;
    }
    rows.sort_by(|a, b| a.name.cmp(&b.name).then(a.handle.cmp(&b.handle)));
    let balance = |row: &Member| {
        i128::from(row.loot_value)
            - i128::from(row.supply_cost)
            - i128::from(adjustments.get(&row.name).map_or(0, |a| a.extra_cost))
    };
    let total: i128 = rows.iter().map(|r| balance(r)).sum();
    let count = rows.len() as i128;
    let base = total.div_euclid(count);
    let extra = total.rem_euclid(count) as usize;
    let mut payers = Vec::new();
    let mut receivers = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let share = base + i128::from(i < extra);
        let excess = balance(row) - share;
        if excess > 0 {
            payers.push((row.handle, excess.unsigned_abs()));
        } else if excess < 0 {
            receivers.push((row.handle, excess.unsigned_abs()));
        }
    }
    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < payers.len() && j < receivers.len() {
        let gold = payers[i].1.min(receivers[j].1);
        out.push(Transfer {
            from: payers[i].0,
            to: receivers[j].0,
            gold,
        });
        payers[i].1 -= gold;
        receivers[j].1 -= gold;
        if payers[i].1 == 0 {
            i += 1;
        }
        if receivers[j].1 == 0 {
            j += 1;
        }
    }
    Some(out)
}
pub fn hunt_log(panel: &Panel, leader: Option<&str>) -> Option<String> {
    if panel.party_split_error.is_some() {
        return None;
    }
    if let Some(summary) = &panel.party_import {
        return render_hunt_log(&summary.rows, summary.leader.as_deref(), None);
    }
    live_hunt_log(panel, leader)
}

pub fn handoff(panel: &mut Panel, leader: Option<String>) -> Option<String> {
    let text = live_hunt_log(panel, leader.as_deref())?;
    panel.party_import = Some(super::party_import::Summary {
        rows: panel.party.clone(),
        adjustments: panel.party_adjustments.clone(),
        leader,
    });
    panel.party_split_error = None;
    panel.feedback = None;
    Some(text)
}

fn live_hunt_log(panel: &Panel, leader: Option<&str>) -> Option<String> {
    if panel.party_pending || panel.party_feedback.is_some() || split(&panel.party).is_none() {
        return None;
    }
    render_hunt_log(&panel.party, leader, panel.party_interval)
}

fn render_hunt_log(
    rows: &[Member],
    leader: Option<&str>,
    interval: Option<Interval>,
) -> Option<String> {
    use std::fmt::Write;
    let mut text = if let Some(interval) = interval {
        format!(
            "Session data: Party Hunt\nSession: Party interval {} | {} s\nLoot Type: {}\n",
            interval.number,
            interval.elapsed_seconds,
            valuation_label(interval.source)
        )
    } else {
        String::from("Session data: Party Hunt (current member intervals)\n")
    };
    let loot: u128 = rows
        .iter()
        .map(|member| u128::from(member.loot_value))
        .sum();
    let cost: u128 = rows
        .iter()
        .map(|member| u128::from(member.supply_cost))
        .sum();
    writeln!(
        text,
        "Loot: {loot}\nSupplies: {cost}\nBalance: {}",
        loot as i128 - cost as i128
    )
    .ok()?;
    for member in rows {
        let marker = if leader.is_some_and(|name| member.name.eq_ignore_ascii_case(name)) {
            " (Leader)"
        } else {
            ""
        };
        writeln!(
            text,
            "{}{marker}\n\tLoot: {}\n\tSupplies: {}\n\tBalance: {}\n\tDamage: {}\n\tHealing: {}",
            member.name,
            member.loot_value,
            member.supply_cost,
            i128::from(member.loot_value) - i128::from(member.supply_cost),
            member.damage,
            member.healing
        )
        .ok()?;
    }
    Some(text)
}

/// The line that `lootsplitter.lua` writes above the transfers.
pub(super) fn profit_text(rows: &[Member], adjustments: &Adjustments) -> String {
    let (mut total, mut members) = (0i128, 0i128);
    for row in rows {
        let adjustment = adjustments.get(&row.name).copied().unwrap_or_default();
        if !adjustment.excluded {
            total += i128::from(row.loot_value)
                - i128::from(row.supply_cost)
                - i128::from(adjustment.extra_cost);
            members += 1;
        }
    }
    lfmt!(
        "Total profit: {} gp ({} gp each)\r\n",
        grouped(total),
        grouped(total.div_euclid(members.max(1)))
    )
}
fn grouped(value: i128) -> String {
    let digits = value.unsigned_abs().to_string();
    let mut text = String::from(if value < 0 { "-" } else { "" });
    for (index, digit) in digits.chars().enumerate() {
        if index != 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

pub fn instructions(panel: &Panel) -> Option<String> {
    if panel.party_split_error.is_some() {
        return None;
    }
    use std::fmt::Write;
    let (rows, adjustments) = if let Some(imported) = &panel.party_import {
        (&imported.rows, &imported.adjustments)
    } else {
        if panel.party_pending || panel.party_feedback.is_some() {
            return None;
        }
        (&panel.party, &panel.party_adjustments)
    };
    let transfers = split_adjusted(rows, adjustments)?;
    let mut text = profit_text(rows, adjustments);
    if transfers.is_empty() {
        text.push_str(tr!("Already balanced\r\n"));
    }
    for transfer in transfers {
        let name = |handle| {
            rows.iter()
                .find(|row| row.handle == handle)
                .map(|row| row.name.as_str())
        };
        writeln!(
            text,
            "{} pays {}: {} gold",
            name(transfer.from)?,
            name(transfer.to)?,
            transfer.gold
        )
        .ok()?;
    }
    Some(text)
}
fn valuation_label(source: ValuationSource) -> &'static str {
    match source {
        ValuationSource::Market => tr!("Market prices"),
        ValuationSource::Leader => tr!("Leader prices"),
    }
}

pub fn text(panel: &Panel) -> String {
    if let Some(error) = panel.party_split_error {
        return error.to_owned();
    }
    use std::fmt::Write;
    if let Some(imported) = &panel.party_import {
        let mut text = imported.text();
        if let Some(feedback) = panel.feedback {
            let _ = write!(text, "\r\n{feedback}");
        }
        return text;
    }
    let mut text = String::from(analyser_local!("Party Hunt\r\n", "Polowanie drużynowe\r\n"));
    if let Some(interval) = panel.party_interval.filter(|_| !panel.party.is_empty()) {
        let source = valuation_label(interval.source);
        let _ = lwriteln!(
            text,
            "Party interval {} | {} s | {source}\r",
            interval.number,
            interval.elapsed_seconds,
            source = source
        );
    } else if !panel.capabilities.party_interval {
        text.push_str(analyser_local!(
            "Confirmed current-party members · each current connection interval\r\n",
            "Potwierdzeni członkowie drużyny i czas połączenia\r\n"
        ));
    }
    text.push_str(analyser_local!("Name | seconds | kills | XP | loot items/value | supplies/cost | balance | damage/healing\r\n", "Imię | sekundy | zabicia | PD | łupy/wartość | zapasy/koszt | bilans | obrażenia/leczenie\r\n"));
    for row in &panel.party {
        if !row.available {
            let _ = lwriteln!(text, "{} | measurements unavailable", row.name);
            continue;
        }
        let _ = write!(
            text,
            "{} | {} | {} | {} | {}/{} | {}/{} | {} | {}/{}\r\n",
            row.name,
            row.elapsed_seconds,
            row.kills,
            row.xp,
            row.loot_items,
            row.loot_value,
            row.supplies,
            row.supply_cost,
            i128::from(row.loot_value) - i128::from(row.supply_cost),
            row.damage,
            row.healing
        );
        if row.incomplete || row.unpriced_loot != 0 || row.unpriced_supplies != 0 {
            let _ = lwrite!(
                text,
                "  Incomplete: {} | unpriced loot {} / supplies {}\r\n",
                row.incomplete,
                row.unpriced_loot,
                row.unpriced_supplies
            );
        }
        for needed in &row.needed_prices {
            let _ = lwrite!(
                text,
                "  Price needed for item #{}: {}{}\r\n",
                needed.item,
                if needed.loot {
                    analyser_local!("loot ", "łupy ")
                } else {
                    ""
                },
                if needed.supply {
                    analyser_local!("supply", "zapasy")
                } else {
                    ""
                }
            );
        }
    }
    if panel.party.is_empty() {
        text.push_str(tr!(
            "No party accounting received. Refresh to read the server.\r\n"
        ));
    }
    text.push_str(&adjustment_text(&panel.party, &panel.party_adjustments));
    let transfers = if panel.party_pending || panel.party_feedback.is_some() {
        None
    } else {
        split_adjusted(&panel.party, &panel.party_adjustments)
    };
    if let Some(transfers) = transfers {
        text.push_str(tr!(
            "Equal balance split · suggestions only; no currency is moved\r\n"
        ));
        text.push_str(&profit_text(&panel.party, &panel.party_adjustments));
        if transfers.is_empty() {
            text.push_str(tr!("Already balanced\r\n"));
        }
        for transfer in transfers {
            let name = |handle| {
                panel
                    .party
                    .iter()
                    .find(|r| r.handle == handle)
                    .map_or("?", |r| r.name.as_str())
            };
            let _ = lwrite!(
                text,
                "{} pays {}: {} gold\r\n",
                name(transfer.from),
                name(transfer.to),
                transfer.gold
            );
        }
    } else {
        text.push_str(tr!(
            "Split unavailable until every member has complete, priced measurements.\r\n"
        ));
    }
    if panel.capabilities.party_valuation {
        text.push_str(tr!(
            "Set loot and supply prices, then select Use leader prices to apply the list.\r\n"
        ));
    } else if !panel.capabilities.party_interval {
        text.push_str(tr!("Apply item price sets loot value; Party supply price sets consumption cost. Refresh after pricing.\r\n"));
    }
    if let Some(feedback) = panel.party_feedback {
        text.push_str(feedback);
    }
    if let Some(feedback) = panel.feedback {
        text.push_str("\r\n");
        text.push_str(feedback);
    }
    text
}
