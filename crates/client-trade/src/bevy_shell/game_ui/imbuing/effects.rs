//! What an imbuement does, in the player's language, from the rules that the server uses.
use super::*;

/// An empty text for an imbuement that the rules do not know.
pub fn description(family: u8, tier: u8) -> String {
    let Some(effect) = effect(family_name(family), tier) else {
        return String::new();
    };
    words(effect).unwrap_or_default()
}
fn effect(name: &str, tier: u8) -> Option<&'static serde_json::Value> {
    let definition = widgets::reference_definitions().find(|entry| entry["name"] == name)?;
    let tiers = definition["tiers"].as_array()?;
    let found = tiers.iter().find(|entry| entry["tier"] == tier)?;
    Some(&found["effect"])
}
fn words(effect: &'static serde_json::Value) -> Option<String> {
    let number = |field: &str| effect[field].as_u64();
    let percent = |field: &str| number(field).map(|share| share / 100);
    Some(match effect["kind"].as_str()? {
        "critical" => shrine_format!(
            "+{}% critical extra damage, +{}% critical hit chance",
            "+{}% dodatkowych obrażeń krytycznych, +{}% szansy na trafienie krytyczne",
            percent("extra_damage_bps")?,
            percent("chance_bps")?,
        ),
        "protection" => shrine_format!(
            "Reduces {} damage by {}%.",
            "Zmniejsza obrażenia od {} o {}%.",
            element(effect["element"].as_str()?),
            percent("absorb_bps")?,
        ),
        "elemental_conversion" => shrine_format!(
            "Converts {1}% of physical damage to {0} damage.",
            "Zamienia {1}% obrażeń fizycznych na obrażenia od {0}.",
            element(effect["element"].as_str()?),
            percent("share_bps")?,
        ),
        "capacity_bonus" => {
            shrine_format!("+{}% capacity", "+{}% udźwigu", percent("increase_bps")?)
        }
        "speed_bonus" => shrine_format!(
            "Raises walking speed by {}.",
            "Zwiększa szybkość chodzenia o {}.",
            number("amount")?
        ),
        "leech" => {
            let share = percent("share_bps")?;
            if effect["resource"] == "mana" {
                shrine_format!(
                    "Converts {share}% of damage to mana.",
                    "Zamienia {share}% obrażeń na manę."
                )
            } else {
                shrine_format!(
                    "Converts {share}% of damage to hit points.",
                    "Zamienia {share}% obrażeń na punkty życia."
                )
            }
        }
        "paralysis_recovery" => shrine_format!(
            "Removes paralysis with a chance of {}%.",
            "Usuwa paraliż z szansą {}%.",
            percent("remove_chance_bps")?
        ),
        "skill_bonus" => shrine_format!(
            "Raises {} by {}.",
            "Zwiększa: {} o {}.",
            skill(effect["skill"].as_str()?),
            number("amount")?
        ),
        _ => return None,
    })
}
/// In Polish the word follows "obrażenia od".
fn element(key: &'static str) -> &'static str {
    let polish = match key {
        "death" => "śmierci",
        "earth" => "ziemi",
        "energy" => "energii",
        "fire" => "ognia",
        "holy" => "świętości",
        "ice" => "lodu",
        _ => key,
    };
    localized(key, polish)
}
fn skill(key: &'static str) -> &'static str {
    match key {
        "axe" => localized("axe fighting", "walka toporem"),
        "club" => localized("club fighting", "walka obuchem"),
        "distance" => localized("distance fighting", "walka dystansowa"),
        "fist" => localized("fist fighting", "walka wręcz"),
        "magic_level" => localized("magic level", "poziom magii"),
        "shielding" => localized("shielding", "obrona tarczą"),
        "sword" => localized("sword fighting", "walka mieczem"),
        _ => key,
    }
}
#[test]
fn every_imbuement_of_the_rules_says_what_it_does() {
    let mut told = 0;
    for family in 1..=25 {
        for tier in 1..=3 {
            if family != 2 {
                let text = description(family, tier);
                assert!(!text.is_empty(), "{family} {tier}");
                told += 1;
            }
        }
    }
    assert_eq!(told, 72);
    assert_eq!(description(6, 2), "Reduces fire damage by 8%.");
    assert_eq!(description(15, 3), "Raises club fighting by 4.");
}
