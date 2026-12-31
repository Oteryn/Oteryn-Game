//! Charge ownership follows the child, independently of taints and fight order.
use super::{RottenBloodBoss, area_icons};
use std::sync::LazyLock;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ChargeRules {
    station_gain: u8,
    passive_gain: u8,
    gate: String,
    putrefactory: [i32; 6],
    darklight_sources: Vec<String>,
    stations: Vec<(String, String)>,
    sources: Vec<String>,
}

#[allow(
    clippy::expect_used,
    reason = "invalid embedded rules cannot serve a partial area"
)]
static RULES: LazyLock<ChargeRules> = LazyLock::new(|| {
    let rules: ChargeRules = serde_json::from_str(include_str!(
        "../../../../../../content/quests/native-facts/rotten-charges.json"
    ))
    .expect("invalid charge rules");
    assert!(!rules.sources.is_empty() && rules.passive_gain > 0 && rules.station_gain > 0);
    assert!(RottenBloodBoss::CHILDREN.iter().all(|boss| {
        rules
            .stations
            .iter()
            .filter(|(_, key)| key == boss.creature_key())
            .count()
            == 1
    }));
    rules
});

pub fn station(key: &str) -> Option<RottenBloodBoss> {
    RULES.stations.iter().find_map(|(prefix, creature)| {
        key.strip_prefix(prefix)
            .and_then(|_| RottenBloodBoss::from_creature_key(creature))
    })
}

pub fn is_gate(key: &str) -> bool {
    key == RULES.gate
}
pub fn gain(passive: bool) -> u8 {
    if passive {
        RULES.passive_gain
    } else {
        RULES.station_gain
    }
}
pub fn can_credit(balance: i64) -> bool {
    (0..i64::from(area_icons::AREA_MAX_COUNT)).contains(&balance)
}

/// The caller has qualified the exact source monster and reserved spectators.
/// Crystal provides three rectangles. For Darklight Core use only the four
/// species on the Global hunting ground list, within the same native think.
pub fn area([x, y, z]: [i32; 3], monster: &str) -> Option<RottenBloodBoss> {
    let floor = i16::try_from(z).ok()?;
    let [west, north, east, south, low, high] = RULES.putrefactory;
    if area_icons::in_upper_left_source_cell(x, y, floor) {
        Some(RottenBloodBoss::Murcion)
    } else if area_icons::in_lower_left_source_cell(x, y, floor) {
        Some(RottenBloodBoss::Chagorz)
    } else if !(low..=high).contains(&z) {
        None
    } else if (west..=east).contains(&x) && (north..=south).contains(&y) {
        Some(RottenBloodBoss::Ichgahal)
    } else if RULES.darklight_sources.iter().any(|key| key == monster) {
        Some(RottenBloodBoss::Vemiath)
    } else {
        None
    }
}

#[test]
fn charge_area_uses_the_reserved_source_and_excludes_the_vestibule() {
    use RottenBloodBoss::*;
    assert_eq!(area([33850, 31685, 14], ""), Some(Murcion));
    assert_eq!(area([33828, 31843, 14], ""), Some(Chagorz));
    assert_eq!(area([34065, 31716, 15], ""), Some(Ichgahal));
    assert_eq!(
        area([34070, 31858, 14], "oteryn:creature.darklight_source"),
        Some(Vemiath)
    );
    assert_eq!(area([34070, 31975, 14], ""), None);
    assert_eq!(
        area([34070, 31858, 13], "oteryn:creature.darklight_source"),
        None
    );
    assert_eq!((gain(true), gain(false)), (1, 15));
    assert!(can_credit(99));
    assert!(!can_credit(100));
}
