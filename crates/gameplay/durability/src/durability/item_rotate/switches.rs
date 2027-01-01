//! Directed USE transitions, shared by fixed map objects and House decorations.
use std::sync::LazyLock;

#[derive(Default, serde::Deserialize)]
struct Catalogue {
    source: String,
    blob: String,
    pairs: Vec<(u32, u32)>,
}

static CATALOGUE: LazyLock<Catalogue> = LazyLock::new(|| {
    let rules: Catalogue = serde_json::from_str(include_str!(
        "../../../../../../content/items/furniture-switches.json"
    ))
    .unwrap_or_default();
    assert!(rules.pairs.windows(2).all(|p| p[0].0 < p[1].0));
    assert!(rules.pairs.iter().all(|&(a, b)| a != b && a > 0 && b > 0));
    rules
});

pub fn pairs() -> &'static [(u32, u32)] {
    &CATALOGUE.pairs
}

pub fn provenance() -> String {
    format!("{}@{}", CATALOGUE.source, CATALOGUE.blob)
}

pub fn successor(source: u32) -> Option<u32> {
    let rules = pairs();
    rules
        .binary_search_by_key(&source, |pair| pair.0)
        .ok()
        .map(|i| rules[i].1)
}

/// The Channel overlay replaces only the definition and the appearance.
/// Special locations and carried or House instances use their own custody owners.
pub fn compatible(
    native: &crate::content::native_gameplay::NativeGameplayState,
    from: u32,
    to: u32,
) -> bool {
    if successor(from) != Some(to) {
        return false;
    }
    // A fixed map item can have a pinned definition but no inventory profile.
    // Use the same Crystal collision fallback as native_item_definition at boot.
    let facts = |id| {
        let key = format!("oteryn:item.tibia.i{id}");
        let index = native.item_index()?;
        let revision = index.revision(&key)?;
        index.definition_ref("Item", &key, revision)?;
        let collision = oteryn_world_bundle::crystal_item_collision::for_key(&key)?;
        if collision.door {
            return None;
        }
        let attrs = native
            .item_policy(&key, revision)
            .map(|p| &p.record().attributes);
        Some((
            revision,
            attrs
                .and_then(|a| a.blocks_movement)
                .unwrap_or(collision.solid),
            attrs
                .and_then(|a| a.blocks_projectile)
                .unwrap_or(collision.blocks_projectile),
            attrs.and_then(|a| a.has_height),
        ))
    };
    matches!((facts(from),facts(to)),(Some(before),Some(after)) if before == after)
}

#[test]
fn switch_catalogue_matches_house_admission() {
    let sql =
        include_str!("../../../../../../apps/game-server/migrations/5361_furniture_switches.sql");
    assert_eq!(pairs().len(), 480);
    assert_eq!(
        sql.lines().filter(|line| line.starts_with("    (")).count(),
        pairs().len()
    );
    for &(source, target) in pairs() {
        assert_eq!(successor(source), Some(target));
        assert!(sql.contains(&format!("({source},{target})")));
    }
    for source in [2108, 2535, 2772, 2907, 2911, 2928] {
        assert_eq!(successor(source), Some(source + 1));
        assert_eq!(successor(source + 1), Some(source));
    }
    assert_eq!(successor(2358), None);
}
