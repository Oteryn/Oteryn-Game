//! Canonical Bosstiary identities plus the admitted generation's actual presentation policy.

use oteryn_protocol_oteryn::boss_encounter::catalogue::{Entry, PER_PAGE, Page, Query, SCAN_LIMIT};

pub fn page(
    bosses: &[crate::domain::bosstiary::BosstiaryBoss],
    q: &Query,
    mut lookup: impl FnMut(&crate::domain::bosstiary::BosstiaryBoss) -> Option<Entry>,
) -> Option<Page> {
    let start = usize::try_from(q.after).ok()?;
    if start > bosses.len() {
        return None;
    }
    let mut cursor = start;
    let mut entries = Vec::new();
    let search = q.search.trim().to_lowercase();
    for boss in bosses.iter().skip(start).take(SCAN_LIMIT) {
        cursor += 1;
        if let Some(entry) = lookup(boss)
            && (q.category == 0 || entry.category == q.category)
            && entry.name.to_lowercase().contains(&search)
        {
            entries.push(entry);
            if entries.len() == PER_PAGE {
                break;
            }
        }
    }
    Some(Page {
        next: (cursor < bosses.len()).then_some(u32::try_from(cursor).ok()?),
        points: 0,
        entries,
    })
}
