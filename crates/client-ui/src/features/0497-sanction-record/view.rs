use super::SanctionsPanel;
use oteryn_client_runtime::sanction_record::{SanctionEntry, SanctionKind};

fn kind_text(kind: SanctionKind) -> &'static str {
    match kind {
        SanctionKind::Mute => tr!("Mute"),
        SanctionKind::Jail => tr!("Jail"),
        SanctionKind::CharacterBan => tr!("Character ban"),
        SanctionKind::AccountBan => tr!("Account ban"),
        SanctionKind::Namelock => tr!("Namelock"),
        SanctionKind::Notation => tr!("Notation"),
    }
}

/// A sanction is active until it is revoked or its end passed.
fn is_active(entry: &SanctionEntry, now_ms: i64) -> bool {
    !entry.revoked && entry.ends_at_ms.is_none_or(|end| end > now_ms)
}

fn status_text(entry: &SanctionEntry, now_ms: i64) -> &'static str {
    if entry.revoked {
        tr!("Revoked")
    } else if is_active(entry, now_ms) {
        tr!("Active")
    } else {
        tr!("Expired")
    }
}

/// One recorded decision in the player's words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SanctionRow {
    pub kind: &'static str,
    pub scope: &'static str,
    pub status: &'static str,
    pub active: bool,
    pub reason: String,
    pub start: String,
    pub end: Option<String>,
}

fn row(entry: &SanctionEntry, now_ms: i64) -> SanctionRow {
    // A ban without an end is permanent; a namelock and a notation have no end at all.
    let end = match (entry.kind, entry.ends_at_ms) {
        (_, Some(end)) => Some(crate::house::format_ownership_date(end)),
        (SanctionKind::CharacterBan | SanctionKind::AccountBan, None) => {
            Some(tr!("Permanent").to_owned())
        }
        _ => None,
    };
    SanctionRow {
        kind: kind_text(entry.kind),
        scope: if entry.character_scope {
            tr!("This character")
        } else {
            tr!("Account")
        },
        status: status_text(entry, now_ms),
        active: is_active(entry, now_ms),
        reason: entry.reason.clone(),
        start: crate::house::format_ownership_date(entry.starts_at_ms),
        end,
    }
}

/// The recorded decisions; `now_ms` is the current Unix time in milliseconds.
#[must_use]
pub fn rows(panel: &SanctionsPanel, now_ms: i64) -> Vec<SanctionRow> {
    let entries = panel.record.iter().flat_map(|record| &record.entries);
    entries.map(|entry| row(entry, now_ms)).collect()
}

/// What the window says besides the decisions.
#[must_use]
pub fn notes(panel: &SanctionsPanel) -> Vec<&'static str> {
    let mut notes = Vec::new();
    match &panel.record {
        Some(record) if record.entries.is_empty() => notes.push(tr!("No sanctions on record")),
        Some(record) if record.more => notes.push(tr!("Older records are not shown")),
        None if !panel.selected => {
            notes.push(tr!("The sanction record is unavailable in this session"));
        }
        _ => {}
    }
    if panel.pending {
        notes.push(tr!("Waiting for the server"));
    }
    notes.extend(panel.feedback);
    notes
}

/// The window text; `now_ms` is the current Unix time in milliseconds.
#[must_use]
pub fn panel_text(panel: &SanctionsPanel, now_ms: i64) -> String {
    let mut lines = vec![tr!("Sanction record").to_owned(), String::new()];
    for row in rows(panel, now_ms) {
        lines.push(lfmt!(
            "{kind} — {scope} — {status}",
            kind = row.kind,
            scope = row.scope,
            status = row.status
        ));
        lines.push(lfmt!("Reason: {reason}", reason = row.reason));
        lines.push(lfmt!("Start: {start}", start = row.start));
        if let Some(end) = row.end {
            lines.push(lfmt!("End: {end}", end = end));
        }
        lines.push(String::new());
    }
    lines.extend(notes(panel).into_iter().map(str::to_owned));
    lines.join("\r\n")
}
