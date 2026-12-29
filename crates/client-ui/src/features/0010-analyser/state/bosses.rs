//! Analyser projection over existing boss owners; no invented kills or reward grants.
use super::Panel;
use crate::{
    boss_encounter::{BossEncounterPanel, boss_label},
    boss_rewards::BossRewardsPanel,
};
use oteryn_client_runtime::boss_rewards::{
    BossRewardsReply, BossRewardsResponse, CommandStatus, boss_rewards,
};
use std::{fmt::Write, time::Instant};
pub const MAX_DROPS: usize = 256;
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drop {
    pub death: [u8; 16],
    pub ordinal: u16,
    pub definition: u32,
    pub quantity: u32,
    pub boss: Option<String>,
}
pub fn observe(panel: &mut Panel, bosses: &BossEncounterPanel, response: &BossRewardsResponse) {
    if !panel.selected
        || !matches!(
            response.status,
            CommandStatus::Accepted | CommandStatus::DuplicateReplay
        )
    {
        return;
    }
    let Some(BossRewardsReply::Browse(reply)) = &response.reply else {
        return;
    };
    if reply.status != boss_rewards::BossRewardStatus::Ok {
        return;
    }
    let boss = bosses
        .rewards
        .as_ref()
        .and_then(|chest| {
            chest
                .entries
                .iter()
                .find(|entry| entry.death == reply.death)
        })
        .map(|entry| entry.boss_key.clone());
    for row in &reply.rows {
        if let Some(previous) = panel
            .boss_drops
            .iter_mut()
            .find(|entry| entry.death == reply.death && entry.ordinal == row.ordinal)
        {
            if previous.definition == row.definition_reference {
                previous.quantity = previous.quantity.max(row.quantity);
                if boss.is_some() {
                    previous.boss.clone_from(&boss);
                }
            }
            continue;
        }
        if panel.boss_drops.len() == MAX_DROPS {
            panel.boss_drops.pop_front();
            panel.boss_drops_truncated = true;
        }
        panel.boss_drops.push_back(Drop {
            death: reply.death,
            ordinal: row.ordinal,
            definition: row.definition_reference,
            quantity: row.quantity,
            boss: boss.clone(),
        });
    }
}
pub fn rows<'a>(panel: &Panel, bosses: &'a BossEncounterPanel) -> Vec<&'a (String, u64)> {
    rows_at(panel, bosses, Instant::now())
}
/// The running cooldowns first, the shortest on top; what is ready stands below them.
fn rows_at<'a>(
    panel: &Panel,
    bosses: &'a BossEncounterPanel,
    now: Instant,
) -> Vec<&'a (String, u64)> {
    let Some(snapshot) = &bosses.snapshot else {
        return Vec::new();
    };
    let query = panel.display.boss_search.trim().to_lowercase();
    let mut rows = snapshot
        .cooldowns
        .iter()
        .filter(|(key, _)| {
            key.to_lowercase().contains(&query)
                || boss_label(bosses, key).to_lowercase().contains(&query)
        })
        .collect::<Vec<_>>();
    if panel.display.boss_name_order {
        rows.sort_by_key(|(key, _)| boss_label(bosses, key).to_lowercase());
    } else {
        rows.sort_by(|a, b| {
            let ready = |deadline| remaining_at(bosses, deadline, now) == 0;
            ready(a.1)
                .cmp(&ready(b.1))
                .then_with(|| a.1.cmp(&b.1))
                .then_with(|| a.0.cmp(&b.0))
        });
    }
    rows
}
/// Milliseconds until the deadline of the last server reply.
fn remaining_at(bosses: &BossEncounterPanel, deadline: u64, now: Instant) -> u64 {
    let elapsed = bosses.cooldown_received_at.map_or(0, |at| {
        u64::try_from(now.saturating_duration_since(at).as_millis()).unwrap_or(u64::MAX)
    });
    let server = bosses.snapshot.as_ref().map_or(0, |snapshot| snapshot.now);
    deadline.saturating_sub(server).saturating_sub(elapsed)
}
/// The cooldown as its row shows it: seconds in the last minute, else days, hours and minutes.
#[must_use]
pub fn cooldown(bosses: &BossEncounterPanel, deadline: u64) -> String {
    let seconds = remaining_at(bosses, deadline, Instant::now()).div_ceil(1000);
    let (days, hours, minutes) = (seconds / 86400, seconds / 3600 % 24, seconds / 60 % 60);
    match seconds {
        0 => analyser_local!("No Cooldown", "Gotowy").into(),
        1..=60 => format!("{seconds}s"),
        _ if days > 0 => format!("{days}d {hours:02}h {minutes:02}min"),
        _ => format!("{hours:02}h {minutes:02}min"),
    }
}
pub fn text(panel: &Panel, bosses: &BossEncounterPanel, rewards: &BossRewardsPanel) -> String {
    text_at(panel, bosses, rewards, Instant::now())
}
/// The report below the boss rows of the window, which show the cooldowns themselves.
pub fn window_text(
    panel: &Panel,
    bosses: &BossEncounterPanel,
    rewards: &BossRewardsPanel,
) -> String {
    report(panel, bosses, rewards, Instant::now(), false)
}
pub fn text_at(
    panel: &Panel,
    bosses: &BossEncounterPanel,
    rewards: &BossRewardsPanel,
    now: Instant,
) -> String {
    report(panel, bosses, rewards, now, true)
}
fn report(
    panel: &Panel,
    bosses: &BossEncounterPanel,
    rewards: &BossRewardsPanel,
    now: Instant,
    list: bool,
) -> String {
    let elapsed = bosses.cooldown_received_at.map_or(0, |at| {
        u64::try_from(now.saturating_duration_since(at).as_millis()).unwrap_or(u64::MAX)
    });
    let cooldowns = if let Some(snapshot) = bosses.snapshot.as_ref().filter(|_| bosses.selected) {
        let mut text = String::from(tr!("Boss cooldown tracker — Ctrl+Alt+Shift+J\r\n"));
        let rows = rows_at(panel, bosses, now);
        if snapshot.cooldowns.is_empty() {
            text.push_str(tr!("No cooldown records on this page\r\n"));
        } else if rows.is_empty() {
            text.push_str(analyser_local!(
                "No matching cooldown records on this page\r\n",
                "Brak pasujących wyników na stronie\r\n"
            ));
        }
        for (key, deadline) in rows.into_iter().filter(|_| list) {
            let key = boss_label(bosses, key);
            let remaining = remaining_at(bosses, *deadline, now);
            if remaining == 0 {
                let _ = lwrite!(text, "{key}: Ready — refresh to confirm\r\n", key = key);
            } else {
                let _ = lwrite!(
                    text,
                    "{key}: {remaining} ms remaining\r\n",
                    key = key,
                    remaining = remaining
                );
            }
        }
        if snapshot.cooldown_next.is_some() || snapshot.progress_next.is_some() {
            text.push_str(tr!("More records available: Next page\r\n"));
        }
        if bosses.pending {
            text.push_str(tr!("Waiting for the server\r\n"));
        }
        if let Some(feedback) = bosses.feedback {
            text.push_str(feedback);
        }
        text
    } else {
        crate::boss_encounter::cooldown_text(bosses, elapsed)
    };
    let mut text = lfmt!(
        "Boss Tracker\r\n{}\r\nPersonal drop chests (refresh confirms live contents)\r\n",
        cooldowns
    );
    if let Some(feedback) = panel.feedback {
        let _ = write!(text, "{feedback}\r\n");
    }
    if let Some(chest) = &bosses.rewards {
        for entry in &chest.entries {
            let death: String = entry
                .death
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            let _ = lwrite!(
                text,
                "{} | {} items | death {} | expires {}\r\n",
                boss_label(bosses, &entry.boss_key),
                entry.item_count,
                death,
                entry.expires_at_unix_ms
            );
        }
        if chest.entries.len() == oteryn_client_runtime::boss_encounter::REWARD_CHEST_PAGE_SIZE {
            text.push_str(tr!("This page is full; check the next drop page\r\n"));
        }
    } else {
        text.push_str(tr!("Refresh drop chests to load server records\r\n"));
    }
    if rewards.pending {
        text.push_str(tr!("Reading selected drop contents\r\n"));
    } else if rewards
        .browse
        .as_ref()
        .is_some_and(|page| page.status == boss_rewards::BossRewardStatus::Ok)
        && rewards.feedback.is_none()
    {
        text.push_str(&crate::boss_rewards::panel_text(rewards));
    } else if let Some(feedback) = rewards.feedback {
        let _ = write!(text, "{feedback}\r\n");
    }
    text.push_str(tr!(
        "\r\nObserved reward history · largest quantity seen, may already be collected\r\n"
    ));
    for entry in &panel.boss_drops {
        let _ = lwrite!(
            text,
            "{} | item {} × {} | reward #{}\r\n",
            entry.boss.as_deref().unwrap_or(tr!("Boss key not loaded")),
            entry.definition,
            entry.quantity,
            entry.ordinal
        );
    }
    if panel.boss_drops_truncated {
        text.push_str(tr!(
            "Older observations were discarded at the 256-row limit\r\n"
        ));
    }
    text
}
