//! Crystal 201189f8: dragons/dragon.lua:17, dragons/dragon_lord.lua:17 and
//! the_great_dragon_hunt_quest/creaturescripts_the_great_dragon_hunt.lua:1-27.
//! The two counters are the `great_dragon_hunt` rows of the kill-counter entry files.
use super::Counter;

pub(super) fn counters() -> &'static [Counter] {
    &super::table::get().great_dragon_hunt
}

pub(crate) fn owns(transition: &str) -> bool {
    counters()
        .iter()
        .any(|counter| counter.transition == transition)
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct DragonHunt {
    areas: Vec<(u16, u16, u16, u16, i8)>,
}

// Invalid embedded content is a build defect. Never use a partial catalogue.
#[allow(clippy::expect_used)]
static DRAGON_HUNT: std::sync::LazyLock<DragonHunt> = std::sync::LazyLock::new(|| {
    let data: DragonHunt = serde_json::from_str(include_str!(
        "../../../../../../content/quests/dragon-hunt-areas.json"
    ))
    .expect("invalid dragon-hunt-areas content");
    assert!(
        !data.areas.is_empty()
            && data
                .areas
                .iter()
                .all(|&(x, y, x1, y1, _)| x <= x1 && y <= y1)
    );
    data
});

#[test]
fn loads_dragon_hunt() {
    std::sync::LazyLock::force(&DRAGON_HUNT);
}

pub(crate) fn admits_position(position: Option<(u16, u16, i8)>) -> bool {
    position.is_some_and(|(x, y, floor)| {
        DRAGON_HUNT.areas.iter().any(|&(x0, y0, x1, y1, z)| {
            floor == z && (x0..=x1).contains(&x) && (y0..=y1).contains(&y)
        })
    })
}
