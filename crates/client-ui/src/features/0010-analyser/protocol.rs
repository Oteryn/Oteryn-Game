use super::{Panel, tracking};
pub use oteryn_client_runtime::analyser::{AnalyserFact, AnalyserImpact};
use std::time::Duration;
/// Count kills only from Kill, never from loot fragments (analyser-emission-v1.md:7-13).
pub fn apply(panel: &mut Panel, facts: &[AnalyserFact]) {
    apply_timed(panel, facts, panel.clock.elapsed());
}
/// Shared reducer with an explicit monotonic time for deterministic replay.
pub fn apply_at(panel: &mut Panel, facts: &[AnalyserFact], seconds: u64) {
    apply_timed(panel, facts, Duration::from_secs(seconds));
}

fn apply_timed(panel: &mut Panel, facts: &[AnalyserFact], now: Duration) {
    if !panel.selected {
        return;
    }
    let mut receipt = panel.loot_receipt_sequence;
    let mut tracked_entries = tracking::TrackedEntries::new();
    for fact in facts {
        if let AnalyserFact::KillLoot {
            corpse_items, race, ..
        } = fact
        {
            receipt = receipt.saturating_add(1);
            tracking::receive(
                panel,
                receipt,
                now,
                *race,
                corpse_items,
                &mut tracked_entries,
            );
        }
    }
    // Eviction can unblock an earlier receipt whose history was already recorded.
    if tracked_entries
        .first()
        .is_some_and(|&(id, _)| id <= panel.loot_receipt_sequence)
    {
        tracking::update_deadlines(panel, &tracked_entries);
    }
    // Stamp every report with the same receipt IDs before advancing the sequence.
    let mut reports = std::mem::take(&mut panel.reports);
    for report in reports.values_mut() {
        report.swap(panel);
        apply_facts(panel, facts, now, &tracked_entries);
        report.swap(panel);
    }
    panel.reports = reports;
    apply_facts(panel, facts, now, &tracked_entries);
    panel.loot_receipt_sequence = receipt;
}
/// Share a confirmed drop with the tracker without changing personal measurements.
pub fn party_loot_tracker(
    panel: &mut Panel,
    race: Option<std::num::NonZeroU32>,
    items: &[oteryn_client_runtime::analyser::AnalyserItemCount],
    dropped_tracker_fragments: u64,
) {
    if !panel.selected {
        return;
    }
    let now = panel.clock.elapsed();
    let seconds = now.as_secs();
    panel.loot_receipt_sequence = panel.loot_receipt_sequence.saturating_add(1);
    let sequence = panel.loot_receipt_sequence;
    let mut tracked = tracking::TrackedEntries::new();
    tracking::receive_drop(panel, sequence, now, race, items, &mut tracked, false);
    tracking::update_deadlines(panel, &tracked);
    let key = super::Tool::LootTracker.key();
    let mut report = panel
        .reports
        .remove(key)
        .unwrap_or_else(|| super::state::Report {
            loot: panel.loot.clone(),
            loot_drops: panel.loot_drops.clone(),
            omitted_drops: panel.omitted_drops,
            omitted_items: panel.omitted_items,
            dropped: panel.dropped,
            ..Default::default()
        });
    report.swap(panel);
    panel.dropped = panel.dropped.saturating_add(dropped_tracker_fragments);
    for item in items {
        let id = item.item_type.get();
        let count = u64::from(item.count.get());
        tracking::record(
            panel,
            id,
            count,
            now,
            race,
            sequence,
            tracked.contains(&(sequence, id)),
        );
        if super::state::items::record_item(&mut panel.loot, id, count, seconds).is_none() {
            panel.omitted_items = panel.omitted_items.saturating_add(count);
        }
    }
    report.swap(panel);
    panel.reports.insert(key, report);
}

fn apply_facts(
    panel: &mut Panel,
    facts: &[AnalyserFact],
    now: Duration,
    tracked_entries: &tracking::TrackedEntries,
) {
    let seconds = now.as_secs();
    let mut receipt = panel.loot_receipt_sequence;
    for fact in facts {
        match fact {
            AnalyserFact::Kill { race } => {
                panel.kill_chart.add(seconds, 1);
                panel.kills = panel.kills.saturating_add(1);
                let count = panel
                    .kills_by_race
                    .entry(race.map_or(0, |race| race.get()))
                    .or_default();
                *count = count.saturating_add(1);
            }
            AnalyserFact::Experience { raw, gained } => {
                panel.xp_chart.add(seconds, *gained);
                panel.raw_xp_chart.add(seconds, *raw);
                panel.raw_xp = panel.raw_xp.saturating_add(*raw);
                panel.gained_xp = panel.gained_xp.saturating_add(*gained);
            }
            AnalyserFact::KillLoot {
                corpse_items,
                gold,
                race,
            } => {
                receipt = receipt.saturating_add(1);
                panel.gold = panel.gold.saturating_add(*gold);
                panel.gold_chart.add(seconds, *gold);
                if *gold != 0 {
                    panel.loot_gold_window.add(seconds, *gold);
                }
                for item in corpse_items {
                    super::tracking::record(
                        panel,
                        item.item_type.get(),
                        u64::from(item.count.get()),
                        now,
                        *race,
                        receipt,
                        tracked_entries.contains(&(receipt, item.item_type.get())),
                    );
                    if let Some(row) = super::state::items::record_item(
                        &mut panel.loot,
                        item.item_type.get(),
                        u64::from(item.count.get()),
                        seconds,
                    ) {
                        row.loot_window.add(seconds, u64::from(item.count.get()));
                    } else {
                        panel
                            .omitted_loot_window
                            .add(seconds, u64::from(item.count.get()));
                        panel.omitted_items = panel
                            .omitted_items
                            .saturating_add(u64::from(item.count.get()));
                    }
                    panel.loot_items = panel.loot_items.saturating_add(u64::from(item.count.get()));
                }
            }
            AnalyserFact::SupplyUsed(item) => {
                let count = u64::from(item.count.get());
                panel.supplies = panel.supplies.saturating_add(count);
                if super::state::items::record_item(
                    &mut panel.supply,
                    item.item_type.get(),
                    count,
                    seconds,
                )
                .is_none()
                {
                    panel.omitted_supplies = panel.omitted_supplies.saturating_add(count);
                }
            }
            AnalyserFact::Impact(AnalyserImpact::Damage { value, element }) => {
                let value = u64::from(value.get());
                panel.impact_high[0] = panel.impact_high[0].max(value);
                panel.damage = panel.damage.saturating_add(value);
                panel.damage_chart.add(seconds, value);
                panel.recent[0].measure(seconds, value, 10);
                let total = panel.impact_types.entry(element.wire()).or_default();
                *total = total.saturating_add(value);
            }
            AnalyserFact::Impact(AnalyserImpact::Healing(value)) => {
                let value = u64::from(value.get());
                panel.impact_high[1] = panel.impact_high[1].max(value);
                panel.healing = panel.healing.saturating_add(value);
                panel.healing_chart.add(seconds, value);
                panel.recent[1].measure(seconds, value, 10);
            }
            AnalyserFact::DamageInput {
                value,
                element,
                source,
            } => {
                use oteryn_client_runtime::analyser::AnalyserDamageSource;
                let value = u64::from(value.get());
                panel.received = panel.received.saturating_add(value);
                panel.received_chart.add(seconds, value);
                panel.recent[2].measure(seconds, value, 3);
                let total = panel.input_types.entry(element.wire()).or_default();
                *total = total.saturating_add(value);
                let key = match source {
                    AnalyserDamageSource::Creature(race) => (1, race.map_or(0, |race| race.get())),
                    AnalyserDamageSource::Player => (2, 0),
                    AnalyserDamageSource::None => (3, 0),
                };
                let total = panel.input_sources.entry(key).or_default();
                *total = total.saturating_add(value);
                let total = panel
                    .input_source_types
                    .entry((key, element.wire()))
                    .or_default();
                *total = total.saturating_add(value);
            }
            AnalyserFact::Dropped(count) => {
                panel.dropped = panel.dropped.saturating_add(u64::from(count.get()))
            }
        }
    }
}
pub fn reset(panel: &mut Panel) {
    let remaining = panel
        .goal_xp
        .map(|goal| goal.saturating_sub(panel.gained_xp));
    panel.pending_drop_alerts.clear();
    *panel = Panel {
        tool: panel.tool,
        open_tools: panel.open_tools.clone(),
        // Party counters use server connection intervals, independent of this local reset.
        capabilities: panel.capabilities,
        party_interval: panel.party_interval,
        party: std::mem::take(&mut panel.party),
        party_adjustments: std::mem::take(&mut panel.party_adjustments),
        party_split_error: panel.party_split_error,
        party_import: panel.party_import.take(),
        party_import_newer: panel.party_import_newer,
        party_pending: panel.party_pending,
        party_feedback: panel.party_feedback,
        party_revision: panel.party_revision,
        party_pending_revision: panel.party_pending_revision,
        kill_goals: std::mem::take(&mut panel.kill_goals),
        task_progress: std::mem::take(&mut panel.task_progress),
        task_feedback: panel.task_feedback,
        loot_tracked: std::mem::take(&mut panel.loot_tracked),
        loot_only_tracked: panel.loot_only_tracked,
        auto_track_value: panel.auto_track_value,
        auto_tracked: std::mem::take(&mut panel.auto_tracked),
        display: std::mem::take(&mut panel.display),
        impact_high: panel.impact_high,
        high_revision: panel.high_revision,
        tracked_loot_receipts: panel.tracked_loot_receipts,
        pending_drop_alerts: std::mem::take(&mut panel.pending_drop_alerts),
        export_path: std::mem::take(&mut panel.export_path),
        loot_sources: std::mem::take(&mut panel.loot_sources),
        loot_market: std::mem::take(&mut panel.loot_market),
        loot_prices: std::mem::take(&mut panel.loot_prices),
        supply_prices: std::mem::take(&mut panel.supply_prices),
        item_info: std::mem::take(&mut panel.item_info),
        npc_prices: std::mem::take(&mut panel.npc_prices),
        supply_quotes: std::mem::take(&mut panel.supply_quotes),
        supply_quote_pending: panel.supply_quote_pending,
        supply_quote_retry_at: panel.supply_quote_retry_at,
        supply_quote_refusals: panel.supply_quote_refusals,
        npc_prices_pending: std::mem::take(&mut panel.npc_prices_pending),
        price_input: std::mem::take(&mut panel.price_input),
        goal_xp: remaining,
        goal_input: remaining.map_or_else(String::new, |value| value.to_string()),
        selected: panel.selected,
        open: panel.open,
        ..Panel::default()
    };
}

/// A replaced server snapshot cannot establish that old item references still name the same definitions.
pub fn recover(panel: &mut Panel) {
    panel.pending_drop_alerts.clear();
    let preferences = panel.take_preferences();
    *panel = Panel {
        tool: panel.tool,
        open_tools: panel.open_tools.clone(),
        capabilities: panel.capabilities,
        selected: panel.selected,
        open: panel.open,
        impact_high: panel.impact_high,
        high_revision: panel.high_revision,
        tracked_loot_receipts: panel.tracked_loot_receipts,
        pending_drop_alerts: std::mem::take(&mut panel.pending_drop_alerts),
        feedback: Some(tr!(
            "Server state replaced; a fresh measurement interval was started"
        )),
        ..preferences
    };
}

fn unquoted_supplies(panel: &Panel) -> impl Iterator<Item = u32> + '_ {
    let ready = panel.open
        && panel.capabilities.npc_prices
        && panel.npc_prices_pending.is_empty()
        && panel
            .supply_quote_retry_at
            .is_none_or(|deadline| std::time::Instant::now() >= deadline);
    panel
        .supply
        .keys()
        .chain(
            panel
                .reports
                .values()
                .flat_map(|report| report.supply.keys()),
        )
        .copied()
        .filter(move |id| {
            ready
                && panel
                    .item_info
                    .get(id)
                    .is_some_and(|info| info.coin_worth == 0)
                && !panel.supply_quotes.contains_key(id)
                && !panel.supply_prices.contains_key(id)
        })
}

/// Fetch bounded identity pages for observed items and explicit tracker selections.
pub fn catalogue_request(
    panel: &mut Panel,
) -> Option<oteryn_client_runtime::raw_feature::FeatureCommand> {
    use oteryn_client_runtime::analyser::{
        COMMAND_TYPE_ANALYSER_ITEM_QUERY, MAX_ITEMS, encode_request,
    };
    if !panel.selected || !panel.catalogue_pending.is_empty() {
        return None;
    }
    let remaining = super::state::items::MAX_ITEM_DETAILS.saturating_sub(panel.item_info.len());
    let mut ids = Vec::new();
    if remaining == 0 {
        let mut seen = std::collections::BTreeSet::new();
        ids.extend(
            panel
                .pending_drop_groups
                .missing_head_items(panel)
                .filter(|&id| seen.insert(id))
                .take(MAX_ITEMS),
        );
    } else {
        for id in catalogue_candidates(panel) {
            if !ids.contains(&id) {
                ids.push(id);
            }
            if ids.len() == MAX_ITEMS.min(remaining) {
                break;
            }
        }
    }
    if ids.is_empty() {
        use oteryn_client_runtime::analyser::{
            CAPABILITY_ANALYSER_NPC_PRICES_V1, COMMAND_TYPE_ANALYSER_NPC_PRICES,
            encode_npc_sell_price_request,
        };
        let mut seen = std::collections::BTreeSet::new();
        let supplies: Vec<_> = unquoted_supplies(panel)
            .filter(|&id| seen.insert(id))
            .take(MAX_ITEMS)
            .collect();
        if !supplies.is_empty() {
            let payload = encode_npc_sell_price_request(&supplies).ok()?;
            panel.npc_prices_pending = supplies;
            panel.supply_quote_pending = true;
            return Some(oteryn_client_runtime::raw_feature::FeatureCommand {
                capability: CAPABILITY_ANALYSER_NPC_PRICES_V1,
                kind: COMMAND_TYPE_ANALYSER_NPC_PRICES,
                payload,
            });
        }
        panel.feedback = if remaining == 0 {
            Some(tr!(
                "Item identity cache is full; unresolved values remain excluded"
            ))
        } else {
            Some(tr!("Item identities are current"))
        };
        return None;
    }
    ids.sort_unstable();
    let payload = encode_request(&ids).ok()?;
    panel.catalogue_pending = ids;
    Some(oteryn_client_runtime::raw_feature::FeatureCommand {
        capability: 10,
        kind: COMMAND_TYPE_ANALYSER_ITEM_QUERY,
        payload,
    })
}

fn observed_items(panel: &Panel) -> impl Iterator<Item = u32> + '_ {
    panel
        .loot
        .keys()
        .chain(panel.supply.keys())
        .chain(panel.loot_tracked.iter())
        .chain(
            panel
                .reports
                .values()
                .flat_map(|report| report.loot.keys().chain(report.supply.keys())),
        )
        .copied()
        .filter(|item| !panel.item_info.contains_key(item))
}

fn catalogue_candidates(panel: &Panel) -> impl Iterator<Item = u32> + '_ {
    panel
        .pending_drop_groups
        .missing_head_items(panel)
        .chain(observed_items(panel))
}

/// Cheap progress marker for the automatic resolver. A closed panel only needs its FIFO head.
pub fn catalogue_progress(panel: &Panel) -> Option<(usize, u32)> {
    if !panel.selected {
        return None;
    }
    let next = if panel.open && panel.item_info.len() < super::state::items::MAX_ITEM_DETAILS {
        catalogue_candidates(panel).next()
    } else {
        panel.pending_drop_groups.missing_head_items(panel).next()
    }
    .or_else(|| unquoted_supplies(panel).next())?;
    Some((panel.item_info.len(), next))
}

pub fn catalogue_result(
    panel: &mut Panel,
    result: &oteryn_client_runtime::raw_feature::GatedCommandResult,
) -> bool {
    use oteryn_client_runtime::{CommandStatus, analyser::decode_reply};
    let requested = std::mem::take(&mut panel.catalogue_pending);
    if requested.is_empty() {
        return false;
    }
    if matches!(
        result.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    ) && let Ok(rows) = decode_reply(&result.payload)
        && rows
            .iter()
            .map(|row| row.item_type)
            .eq(requested.iter().copied())
    {
        let remaining = super::state::items::MAX_ITEM_DETAILS.saturating_sub(panel.item_info.len());
        for row in rows {
            panel.item_info.insert(row.item_type, row);
        }
        // A full cache can still resolve the FIFO head with confirmed metadata from this page.
        tracking::resolve_pending(panel);
        for id in requested.into_iter().skip(remaining) {
            panel.item_info.remove(&id);
        }
        panel.feedback = Some(tr!(
            "Item identities received; resolve again if more items remain"
        ));
        return true;
    }
    panel.feedback = Some(
        refusal_feedback(result.status, &result.payload).unwrap_or_else(|| {
            tr!("Item identities unavailable; unresolved values remain excluded")
        }),
    );
    false
}

/// Read the next page of NPC buy quotes for resolved non-currency loot.
pub fn npc_prices_request(
    panel: &mut Panel,
) -> Option<oteryn_client_runtime::raw_feature::FeatureCommand> {
    use oteryn_client_runtime::analyser::{
        CAPABILITY_ANALYSER_NPC_PRICES_V1, COMMAND_TYPE_ANALYSER_NPC_PRICES, MAX_ITEMS,
        encode_request,
    };
    if !panel.selected || !panel.capabilities.npc_prices || !panel.npc_prices_pending.is_empty() {
        return None;
    }
    let loot = panel
        .reports
        .get(super::Tool::Loot.key())
        .map_or(&panel.loot, |report| &report.loot);
    let ids: Vec<_> = loot
        .keys()
        .filter(|item| {
            panel
                .item_info
                .get(item)
                .is_some_and(|info| info.coin_worth == 0)
                && !panel.npc_prices.contains_key(item)
        })
        .copied()
        .take(MAX_ITEMS)
        .collect();
    if ids.is_empty() {
        panel.feedback = Some(tr!("No resolved loot items need NPC prices"));
        return None;
    }
    let payload = encode_request(&ids).ok()?;
    panel.supply_quote_pending = false;
    panel.npc_prices_pending = ids;
    panel.feedback = Some(tr!("Reading NPC mean buy prices"));
    Some(oteryn_client_runtime::raw_feature::FeatureCommand {
        capability: CAPABILITY_ANALYSER_NPC_PRICES_V1,
        kind: COMMAND_TYPE_ANALYSER_NPC_PRICES,
        payload,
    })
}

pub fn npc_prices_result(
    panel: &mut Panel,
    result: &oteryn_client_runtime::raw_feature::GatedCommandResult,
) -> bool {
    use oteryn_client_runtime::{CommandStatus, analyser::decode_npc_prices};
    let supply = std::mem::take(&mut panel.supply_quote_pending);
    let requested = std::mem::take(&mut panel.npc_prices_pending);
    if requested.is_empty() {
        return false;
    }
    if matches!(
        result.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    ) && let Ok(rows) = decode_npc_prices(&result.payload)
        && rows.iter().map(|row| row.0).eq(requested)
    {
        if supply {
            panel.supply_quotes.extend(rows);
            panel.supply_quote_refusals = 0;
            panel.supply_quote_retry_at = None;
            return true;
        }
        std::sync::Arc::make_mut(&mut panel.npc_prices).extend(rows);
        panel.feedback = Some(tr!(
            "NPC prices received. Request again if more items remain"
        ));
        return true;
    }
    if supply {
        panel.supply_quote_refusals += 1;
        let delay = if panel.supply_quote_refusals >= 2 {
            panel.supply_quote_refusals = 0;
            std::time::Duration::from_secs(5)
        } else {
            std::time::Duration::from_secs(1)
        };
        panel.supply_quote_retry_at = Some(std::time::Instant::now() + delay);
    }
    panel.feedback = Some(
        refusal_feedback(result.status, &result.payload)
            .unwrap_or_else(|| tr!("NPC prices unavailable. Previous quotes retained")),
    );
    false
}

/// Reads the detail-only refusal shared by live Party Hunt replies and retired replays.
pub fn refusal_feedback(
    status: oteryn_client_runtime::CommandStatus,
    payload: &[u8],
) -> Option<&'static str> {
    use oteryn_client_runtime::{
        CommandStatus,
        cui3::refusal_detail::{MAX_REFUSAL_DETAIL_BYTES, split_command_refusal_detail},
    };
    if payload.len() != MAX_REFUSAL_DETAIL_BYTES
        || !matches!(
            status,
            CommandStatus::Rejected | CommandStatus::DuplicateReplay
        )
    {
        return None;
    }
    match split_command_refusal_detail(payload).ok()? {
        ([], Some(detail)) => Some(analyser_refusal(detail)),
        _ => None,
    }
}

/// Build the bounded confirmed-party query.
pub fn party_request(
    panel: &mut Panel,
) -> Option<oteryn_client_runtime::raw_feature::FeatureCommand> {
    super::party::request(panel)
}

/// Begin one personal interval across the hunting tools, retaining tracker selections and prices.
pub fn start_hunt(panel: &mut Panel) {
    let gained = panel
        .reports
        .get(super::Tool::Xp.key())
        .map_or(panel.gained_xp, |report| report.gained_xp);
    panel.goal_xp = panel.goal_xp.map(|goal| goal.saturating_sub(gained));
    panel.pending_drop_values.clear();
    tracking::clear_selection(panel, true);
    panel.reports.clear();
    super::state::Report::default().swap(panel);
    panel.reset_at.fill(panel.clock.seconds());
    panel.feedback = None;
}

/// Reset the selected report while retaining measurements belonging to other tools.
pub fn reset_tool(panel: &mut Panel) {
    use super::Tool;
    let now = panel.clock.seconds();
    let index = Tool::ALL
        .iter()
        .position(|tool| *tool == panel.tool)
        .unwrap_or(0);
    panel.reset_at[index] = now;
    match panel.tool {
        Tool::Overview | Tool::Hunting | Tool::Session => {
            // These three views share the session, while every analyser owns its interval.
            for tool in Tool::ALL {
                if matches!(
                    tool,
                    Tool::Overview | Tool::Hunting | Tool::Session | Tool::Party | Tool::Bosses
                ) || panel.reports.contains_key(tool.key())
                {
                    continue;
                }
                let mut report = super::state::Report::default();
                report.swap(panel);
                let snapshot = report.clone();
                report.swap(panel);
                panel.reports.insert(tool.key(), snapshot);
            }
            super::state::Report::default().swap(panel);
            for tool in [Tool::Overview, Tool::Hunting, Tool::Session] {
                if let Some(index) = Tool::ALL.iter().position(|t| *t == tool) {
                    panel.reset_at[index] = now;
                }
            }
        }
        Tool::Bosses => {
            panel.boss_drops.clear();
            panel.boss_drops_truncated = false;
        }
        Tool::Party => {
            panel.party_split_error = None;
            panel.party_import = None;
            panel.party_feedback =
                Some("Party measurements are server-owned; refresh to read the current interval");
        }
        tool => {
            if tool == Tool::Experience {
                let gained = panel
                    .reports
                    .get(tool.key())
                    .map_or(panel.gained_xp, |r| r.gained_xp);
                panel.goal_xp = panel.goal_xp.map(|goal| goal.saturating_sub(gained));
            }
            panel
                .reports
                .insert(tool.key(), super::state::Report::default());
        }
    }
}

fn analyser_refusal(
    detail: oteryn_client_runtime::cui3::refusal_detail::RefusalDetail,
) -> &'static str {
    use oteryn_client_runtime::cui3::refusal_detail::RefusalDetail as Reason;
    if crate::localization::current() == crate::localization::Language::Pl {
        match detail {
            Reason::NotInParty => return "Nie należysz do drużyny.",
            Reason::NotPartyLeader => return "Tylko lider drużyny może to zrobić.",
            Reason::InvalidValuationItem => {
                return "Tego przedmiotu nie można uwzględnić w wycenie drużyny.";
            }
            Reason::ValuationUnavailable => return "Wycena drużyny jest chwilowo niedostępna.",
            Reason::Busy => return "Serwer jest zajęty. Spróbuj ponownie za chwilę.",
            Reason::Unavailable => return "Ta czynność jest chwilowo niedostępna.",
            Reason::RateLimited => return "Zbyt wiele żądań. Spróbuj ponownie za chwilę.",
            Reason::InvalidRequest => return "Nieprawidłowe żądanie.",
            Reason::UnknownItem => return "Nieznany przedmiot.",
            Reason::CatalogueUnavailable => return "Katalog jest chwilowo niedostępny.",
            Reason::InvalidCursor => return "Ta strona wygasła. Wróć do pierwszej strony.",
            Reason::PendingAction => return "Poczekaj na zakończenie poprzedniej czynności.",
            Reason::ContentUnavailable => return "Wymagana zawartość jest niedostępna.",
            Reason::PremiumRequired => return "Ta czynność wymaga konta Premium.",
            Reason::StaleRevision | Reason::ContentChanged => {
                return "Dane się zmieniły. Odśwież i spróbuj ponownie.";
            }
            _ => {}
        }
    }
    crate::localization::tr(detail.reference_message())
}

#[test]
fn party_membership_feedback_is_polish() {
    use crate::localization::{Language, with_language};
    with_language(Language::Pl, || {
        assert_eq!(
            analyser_refusal(
                oteryn_client_runtime::cui3::refusal_detail::RefusalDetail::NotInParty
            ),
            "Nie należysz do drużyny."
        );
    });
}
