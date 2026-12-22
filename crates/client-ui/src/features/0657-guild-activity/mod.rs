//! The guild panel's member activity history over capability 657: the newest page, then older ones.
use crate::guild::GuildPanel;
use oteryn_client_runtime::guild::GuildCommand;
use oteryn_client_runtime::guild::guild::activity::{
    ActivityCursor, ActivityEntry, ActivityKind, ActivityPage, ActivityQuery,
};

/// The panel keeps this many entries, ten full pages, and then offers no older one.
const MAX_ENTRIES: usize = 300;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GuildActivity {
    pub selected: bool,
    /// Newest first; `None` until the player asked for the history.
    pub entries: Option<Vec<ActivityEntry>>,
    pub next: Option<ActivityCursor>,
}

/// Ask for the newest page, or with `more` for the page after the last one shown. A request that
/// cannot be made says why.
pub fn request(panel: &mut GuildPanel, more: bool) -> Option<GuildCommand> {
    if !panel.selected || panel.pending {
        return None;
    }
    let refusal = if !panel.activity.selected {
        Some(tr!("Guild activity is unavailable in this session"))
    } else if panel.own.is_none() {
        Some(tr!("You are not in a guild"))
    } else if more && panel.activity.next.is_none() {
        Some(tr!("There is no older guild activity to show"))
    } else {
        None
    };
    if let Some(refusal) = refusal {
        panel.feedback = Some(refusal.into());
        return None;
    }
    let guild = panel.own.as_ref()?.guild;
    let before = panel.activity.next.filter(|_| more);
    panel.pending = true;
    panel.feedback = None;
    Some(GuildCommand::Activity(ActivityQuery { guild, before }))
}

/// A first page replaces the history, a following page extends exactly the page it continues.
pub fn apply_result(
    panel: &mut GuildPanel,
    before: Option<ActivityCursor>,
    page: Option<&ActivityPage>,
) {
    let Some(page) = page else {
        panel.feedback = Some(tr!("Guild request refused by the server").into());
        return;
    };
    if panel.own.as_ref().map(|own| own.guild) != Some(page.guild) {
        return;
    }
    let activity = &mut panel.activity;
    if before.is_none() {
        activity.entries = Some(page.entries.clone());
    } else if before == activity.next
        && let Some(entries) = &mut activity.entries
    {
        entries.extend_from_slice(&page.entries);
    } else {
        return;
    }
    let kept = activity.entries.as_ref().map_or(0, Vec::len);
    activity.next = page.next.filter(|_| kept < MAX_ENTRIES);
    panel.feedback = None;
}

/// The history's lines in the guild panel; none before the player asked for it.
#[must_use]
pub fn panel_lines(panel: &GuildPanel) -> Vec<String> {
    let Some(entries) = &panel.activity.entries else {
        return Vec::new();
    };
    let mut lines = vec![lfmt!("Guild activity ({}):", entries.len())];
    let ranks = panel.own.as_ref().map_or(&[][..], |own| &own.ranks);
    lines.extend(entries.iter().map(|entry| {
        let date = i64::try_from(entry.occurred_at_ms)
            .map(crate::house::format_ownership_date)
            .unwrap_or_default();
        format!("{date} — {}", entry_text(entry, ranks))
    }));
    if panel.activity.next.is_some() {
        lines.push(tr!("Older guild activity is available").into());
    }
    lines
}

fn entry_text(entry: &ActivityEntry, ranks: &[String]) -> String {
    let (actor, target) = (&entry.actor, &entry.target);
    let rank = |level: Option<u8>| {
        level
            .and_then(|level| ranks.get(usize::from(level).checked_sub(1)?))
            .map_or_else(
                || level.map_or_else(|| "?".to_owned(), |level| level.to_string()),
                Clone::clone,
            )
    };
    match entry.kind {
        ActivityKind::Invited => lfmt!("{} invited {}", actor, target),
        ActivityKind::RevokedInvitation => {
            lfmt!("{} withdrew the invitation of {}", actor, target)
        }
        ActivityKind::Joined => lfmt!("{} joined the guild", target),
        ActivityKind::Left => lfmt!("{} left the guild", target),
        ActivityKind::Excluded => lfmt!("{} excluded {}", actor, target),
        ActivityKind::Founded => lfmt!("{} founded the guild", actor),
        ActivityKind::RankChanged => lfmt!(
            "{} changed the rank of {} from {} to {}",
            actor,
            target,
            rank(entry.previous_rank),
            rank(entry.rank)
        ),
        ActivityKind::LeadershipTransferred => {
            lfmt!("{} passed the leadership to {}", actor, target)
        }
        ActivityKind::DeclinedInvitation => lfmt!("{} declined the invitation", target),
        ActivityKind::Disbanded => lfmt!("{} disbanded the guild", actor),
    }
}

#[cfg(test)]
mod tests;
