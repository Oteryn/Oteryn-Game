//! Canonical Bosstiary identities plus the admitted generation's actual presentation policy.

use crate::gameplay_transport::host::{QuestHost, QuestOwner};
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

pub fn project(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    query: &Query,
    runtime: &crate::foundation::ChannelRuntimeV1,
) -> Option<Page> {
    let bosses =
        oteryn_gameplay_dispatch_core::gameplay_transport::charm_progression::canonical_bosses()?;
    let native = owner.active_generation?.native_gameplay()?;
    if native.policies().source_digest() != runtime.content_pin().server_artifact_digest() {
        return None;
    }
    page(bosses, query, |boss| {
        let category = match boss.category.as_str() {
            "bane" => 1,
            "archfoe" => 2,
            "nemesis" => 3,
            _ => return None,
        };
        let thresholds = crate::domain::bosstiary::kill_thresholds(&boss.category)?;
        let mut points = [0; 3];
        for (i, goal) in thresholds.into_iter().enumerate() {
            points[i] = crate::domain::bosstiary::progress(&boss.category, goal)?.points;
        }
        let policy = native
            .policies()
            .policies()
            .iter()
            .find(|p| p.definition_key == boss.key);
        let name = policy.map(|p| p.display_name.clone()).or_else(|| {
            native
                .creature_profiles()
                .records
                .iter()
                .find(|r| r.profile.target.key == boss.key)
                .and_then(|r| match &r.profile.data {
                    crate::content::ProjectV2AuthoringProfileData::Creature(c) => {
                        c.details.as_ref().map(|d| d.display_name.clone())
                    }
                    _ => None,
                })
        })?;
        Some(Entry {
            key: boss.key.clone(),
            name,
            category,
            kills: 0,
            thresholds,
            points,
            look: policy.map_or(0, |p| p.object_look_type.unwrap_or(p.outfit_look_type)),
            object: policy.is_some_and(|p| p.object_look_type.is_some()),
        })
    })
}
