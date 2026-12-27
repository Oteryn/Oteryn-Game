//! Canonical Bosstiary identities plus the admitted generation's actual presentation policy.
use super::*;
#[cfg(test)]
use oteryn_gameplay_dispatch_quests::gameplay_transport::boss_encounter::catalogue::page;
#[cfg(test)]
use wire::catalogue::Entry;
use wire::catalogue::{Page, Query};
pub(super) fn project(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    query: &Query,
    runtime: &crate::foundation::ChannelRuntimeV1,
) -> Option<Page> {
    oteryn_gameplay_dispatch_quests::gameplay_transport::boss_encounter::catalogue::project(
        &owner.quests(),
        query,
        runtime,
    )
}
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    #[test]
    fn boss_catalogue_filters_canonical_categories_and_advances_over_unqualified_records() {
        let bosses: Vec<_> = (0..70)
            .map(|i| crate::domain::bosstiary::BosstiaryBoss {
                key: format!("oteryn:creature.boss{i}"),
                category: "archfoe".into(),
            })
            .collect();
        let lookup = |b: &crate::domain::bosstiary::BosstiaryBoss| {
            (b.key.ends_with("64")).then(|| Entry {
                key: b.key.clone(),
                name: "Oberon".into(),
                category: 2,
                kills: 0,
                thresholds: [5, 20, 60],
                points: [10, 40, 100],
                look: 1250,
                object: false,
            })
        };
        let q = Query {
            after: 0,
            category: 2,
            search: "ober".into(),
        };
        let first = page(&bosses, &q, lookup);
        assert_eq!(first.as_ref().and_then(|p| p.next), Some(64));
        assert!(first.is_some_and(|p| p.entries.is_empty()));
        let q = Query { after: 64, ..q };
        let last = page(&bosses, &q, lookup);
        assert!(last.is_some_and(|p| p.next.is_none()
            && p.entries.len() == 1
            && p.entries[0].thresholds == [5, 20, 60]));
        let q = Query { category: 1, ..q };
        assert!(page(&bosses, &q, lookup).is_some_and(|p| p.entries.is_empty()));
    }
}
