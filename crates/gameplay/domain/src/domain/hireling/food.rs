//! Cook selection and gourmet effects from the pinned Crystal source.

crate::content_profile!(include_str!("../../../../../../content/npcs/hireling-kitchen.json"),
    surprise_price: u64,
    specific_price: u64,
    gourmet_cooldown_seconds: u32,
    gourmet_buff_seconds: u32,
    shielding: (u32,u16),
    distance: (u32,u16),
    magic: (u32,u16),
    melee: (u32,u16),
    speed: (u32,u16),
    fishing: (u32,u16),
    restore_health_percent: (u32,u8),
    restore_mana_percent: (u32,u8),
    none: u32,
);

#[test]
fn loads_hireling_kitchen() -> Result<(), serde_json::Error> {
    let json: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/npcs/hireling-kitchen.json"
    ))?;
    assert_eq!(
        json,
        serde_json::json!({
            "surprise_price": PROFILE.surprise_price,
            "specific_price": PROFILE.specific_price,
            "gourmet_cooldown_seconds": PROFILE.gourmet_cooldown_seconds,
            "gourmet_buff_seconds": PROFILE.gourmet_buff_seconds,
            "shielding": PROFILE.shielding,
            "distance": PROFILE.distance,
            "magic": PROFILE.magic,
            "melee": PROFILE.melee,
            "speed": PROFILE.speed,
            "fishing": PROFILE.fishing,
            "restore_health_percent": PROFILE.restore_health_percent,
            "restore_mana_percent": PROFILE.restore_mana_percent,
            "none": PROFILE.none,
        })
    );
    Ok(())
}

/// Crystal `data-global/npc/hireling.lua:2102-2103,2231-2273`.
pub const SURPRISE_PRICE: u64 = PROFILE.surprise_price;
pub const SPECIFIC_PRICE: u64 = PROFILE.specific_price;
/// Crystal `data/scripts/actions/items/hireling_foods.lua:1-23,60`.
pub const GOURMET_COOLDOWN_SECONDS: u32 = PROFILE.gourmet_cooldown_seconds;
pub const GOURMET_BUFF_SECONDS: u32 = PROFILE.gourmet_buff_seconds;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FoodPlan {
    pub item_id: u32,
    pub gold: u64,
}

/// `roll` is a uniform zero-based server roll. The caller retains its selected plan on retry.
pub const fn surprise(roll: u8) -> Option<Option<FoodPlan>> {
    match roll {
        0..=4 => Some(Some(FoodPlan {
            item_id: PROFILE.speed.0 + roll as u32,
            gold: SURPRISE_PRICE,
        })),
        5 => Some(None),
        _ => None,
    }
}

/// The donor's plain `yes` path rolls only among the five recovery dishes.
pub const fn ordinary(roll: u8) -> Option<FoodPlan> {
    match surprise(roll) {
        Some(Some(plan)) => Some(plan),
        _ => None,
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Dishes<'a> {
    #[serde(borrow)]
    skills: Vec<(&'a str, u32)>,
    #[serde(borrow)]
    specific: Vec<(&'a str, u32)>,
}

// Invalid embedded content is a build defect. Never use a partial catalogue.
#[allow(clippy::expect_used)]
static DISHES: std::sync::LazyLock<Dishes<'static>> = std::sync::LazyLock::new(|| {
    let data: Dishes = serde_json::from_str(include_str!(
        "../../../../../../content/npcs/hireling-dishes.json"
    ))
    .expect("invalid hireling-dishes content");
    assert!(
        !data.skills.is_empty()
            && !data.specific.is_empty()
            && data
                .skills
                .iter()
                .chain(&data.specific)
                .all(|(key, id)| !key.is_empty() && gourmet_effect(*id).is_some())
    );
    data
});

#[test]
fn loads_dishes() {
    std::sync::LazyLock::force(&DISHES);
}

pub fn skill_dish(keyword: &str) -> Option<FoodPlan> {
    // PR2783 ANSWER6548035915 (Q10=B): correct the donor distance typo.
    // hireling.lua:48 says toolbox35173; the registered distance food is29409
    // (hireling_foods.lua:26-27; items.xml:65742 identifies35173 as a toolbox).
    let &(_, item_id) = DISHES.skills.iter().find(|row| row.0 == keyword)?;
    Some(FoodPlan {
        item_id,
        gold: SURPRISE_PRICE,
    })
}

pub fn specific(keyword: &str) -> Option<FoodPlan> {
    let &(_, item_id) = DISHES.specific.iter().find(|row| row.0 == keyword)?;
    Some(FoodPlan {
        item_id,
        gold: SPECIFIC_PRICE,
    })
}

/// Runtime effects, not additional item definitions. Source: hireling_foods.lua:1-35,51-55.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GourmetEffect {
    Shielding(u16),
    Distance(u16),
    Magic(u16),
    Melee(u16),
    Speed(u16),
    Fishing(u16),
    RestoreHealthPercent(u8),
    RestoreManaPercent(u8),
    None,
}

pub const fn gourmet_effect(item_id: u32) -> Option<GourmetEffect> {
    Some(match item_id {
        id if id == PROFILE.shielding.0 => GourmetEffect::Shielding(PROFILE.shielding.1),
        id if id == PROFILE.distance.0 => GourmetEffect::Distance(PROFILE.distance.1),
        id if id == PROFILE.magic.0 => GourmetEffect::Magic(PROFILE.magic.1),
        id if id == PROFILE.melee.0 => GourmetEffect::Melee(PROFILE.melee.1),
        id if id == PROFILE.speed.0 => GourmetEffect::Speed(PROFILE.speed.1),
        id if id == PROFILE.fishing.0 => GourmetEffect::Fishing(PROFILE.fishing.1),
        id if id == PROFILE.restore_health_percent.0 => {
            GourmetEffect::RestoreHealthPercent(PROFILE.restore_health_percent.1)
        }
        id if id == PROFILE.restore_mana_percent.0 => {
            GourmetEffect::RestoreManaPercent(PROFILE.restore_mana_percent.1)
        }
        id if id == PROFILE.none => GourmetEffect::None,
        _ => return None,
    })
}

/// A persistent default condition snapshot: remaining online ticks, not an
/// absolute wall-clock expiry. Crystal condition.cpp:175,356-369.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GourmetBuff {
    pub item_id: u32,
    pub remaining_ms: u32,
}
impl GourmetBuff {
    pub const fn valid(self) -> bool {
        self.remaining_ms > 0
            && self.remaining_ms <= GOURMET_BUFF_SECONDS * 1000
            && self.item_id >= PROFILE.shielding.0
            && self.item_id <= PROFILE.fishing.0
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GourmetConditions {
    pub attributes: Option<GourmetBuff>,
    pub haste: Option<GourmetBuff>,
}
impl GourmetConditions {
    pub fn valid(self) -> bool {
        self.attributes
            .is_none_or(|b| b.valid() && b.item_id != PROFILE.speed.0)
            && self
                .haste
                .is_none_or(|b| b.valid() && b.item_id == PROFILE.speed.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surprise_has_five_dishes_and_one_skill_choice_without_invalid_roll_aliases() {
        let meals: Vec<_> = (0..6).filter_map(surprise).collect();
        assert_eq!(
            meals
                .iter()
                .flatten()
                .map(|p| p.item_id)
                .collect::<Vec<_>>(),
            vec![29412, 29413, 29414, 29415, 29416]
        );
        assert_eq!(meals.iter().filter(|p| p.is_none()).count(), 1);
        assert!(meals.iter().flatten().all(|p| p.gold == 15000));
        assert_eq!(surprise(6), None);
        assert_eq!(ordinary(5), None);
    }

    #[test]
    fn specific_prices_and_approved_distance_source_correction_are_preserved() {
        for name in [
            "chilli con carniphila",
            "svargrond salmon filet",
            "carrion casserole",
            "consecrated beef",
            "roasted wyvern wings",
            "carrot pie",
            "tropical marinated tiger",
            "delicatessen salad",
        ] {
            assert_eq!(specific(name).map(|p| p.gold), Some(90000));
        }
        assert_eq!(
            skill_dish("distance"),
            Some(FoodPlan {
                item_id: 29409,
                gold: 15000
            })
        );
        assert_eq!(specific("carrot pie").map(|p| p.item_id), Some(29409));
        assert_eq!(specific("burnt dish"), None);
        assert_eq!(skill_dish("fishing"), None);
    }

    #[test]
    fn gourmet_rules_cover_only_the_registered_donor_items() {
        assert!((29408..=29416).all(|id| gourmet_effect(id).is_some()));
        assert_eq!(gourmet_effect(35173), None);
        assert_eq!(
            gourmet_effect(29414),
            Some(GourmetEffect::RestoreHealthPercent(30))
        );
        assert_eq!(gourmet_effect(29416), Some(GourmetEffect::None));
        assert_eq!(GOURMET_COOLDOWN_SECONDS, 600);
        assert_eq!(GOURMET_BUFF_SECONDS, 3600);
    }
}
