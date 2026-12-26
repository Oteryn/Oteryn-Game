//! Mirror Image source rules. Crystal201189f mirror_image.lua:113–143;
//! accepted authoring baseline §13.2 Q5b retains a 1HP non-player floor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Apparition {
    Druid,
    Knight,
    Paladin,
    Sorcerer,
    Monk,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Mirror<'a> {
    druid: &'a str,
    knight: &'a str,
    paladin: &'a str,
    sorcerer: &'a str,
    monk: &'a str,
    draw: u16,
    own: u16,
}

// Invalid embedded content is a build defect. Never use a partial catalogue.
#[allow(clippy::expect_used)]
static MIRROR: std::sync::LazyLock<Mirror<'static>> = std::sync::LazyLock::new(|| {
    let data: Mirror = serde_json::from_str(include_str!(
        "../../../../../content/encounters/soul-war-mirror.json"
    ))
    .expect("invalid soul-war-mirror content");
    assert!(
        data.draw > data.own
            && (data.draw - data.own).is_multiple_of(4)
            && (data.draw - data.own).is_multiple_of(5)
    );
    data
});

#[test]
fn loads_mirror() {
    std::sync::LazyLock::force(&MIRROR);
}

impl Apparition {
    pub const ALL: [Self; 5] = [
        Self::Druid,
        Self::Knight,
        Self::Paladin,
        Self::Sorcerer,
        Self::Monk,
    ];
    pub fn creature_key(self) -> &'static str {
        match self {
            Self::Druid => MIRROR.druid,
            Self::Knight => MIRROR.knight,
            Self::Paladin => MIRROR.paladin,
            Self::Sorcerer => MIRROR.sorcerer,
            Self::Monk => MIRROR.monk,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirectPlayerReaction {
    ReplaceAtFullHealth(Apparition),
    Disappear,
}
/// One uniform draw in 0..200 exactly represents 70% / four times 7.5%.
/// A vocationless player's 70% empty create removes the source image.
pub fn direct_player_reaction(
    vocation: Option<Apparition>,
    draw: u16,
) -> Option<DirectPlayerReaction> {
    if draw >= MIRROR.draw {
        return None;
    }
    if draw < MIRROR.own {
        return Some(match vocation {
            Some(own) => DirectPlayerReaction::ReplaceAtFullHealth(own),
            None => DirectPlayerReaction::Disappear,
        });
    }
    let (choices, excluded) = match vocation {
        Some(own) => (4, Some(own)),
        None => (5, None),
    };
    let width = (MIRROR.draw - MIRROR.own) / choices;
    Apparition::ALL
        .into_iter()
        .filter(|target| Some(*target) != excluded)
        .nth(usize::from((draw - MIRROR.own) / width))
        .map(DirectPlayerReaction::ReplaceAtFullHealth)
}
/// Only the player's own damage transforms it; summons/familiars cannot kill it.
pub fn non_player_damage(health: u32, requested: u32) -> u32 {
    requested.min(health.saturating_sub(1))
}
