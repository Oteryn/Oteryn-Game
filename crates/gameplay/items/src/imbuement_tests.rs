use super::*;
use serde_json::Value;
use std::collections::BTreeSet;

fn scroll_catalogue() -> Result<Value, serde_json::Error> {
    serde_json::from_str(include_str!(
        "../../../../rulesets/items/imbuements/catalogue.json"
    ))
}

#[test]
fn all_filled_scroll_ids_resolve_to_one_recipe_of_the_right_tier()
-> Result<(), Box<dyn std::error::Error>> {
    let catalogue = scroll_catalogue()?;
    let scrolls = IMBUEMENT_SCROLLS
        .iter()
        .chain(&super::catalogue::BASIC_IMBUEMENT_SCROLLS)
        .collect::<Vec<_>>();
    let mut ids = BTreeSet::new();
    let mut counts = [0; 3];
    for definition in catalogue["definitions"]
        .as_array()
        .ok_or("missing definitions")?
    {
        let name = definition["candidate_key"]
            .as_str()
            .ok_or("missing recipe key")?;
        for row in definition["tiers"]
            .as_array()
            .ok_or("missing recipe tiers")?
        {
            let tier = u8::try_from(row["tier"].as_u64().ok_or("missing tier")?)?;
            let id = row["scroll_item"]["key"]
                .as_str()
                .and_then(|key| key.strip_prefix("oteryn:item.tibia.i"))
                .ok_or("missing scroll item key")?
                .parse()?;
            assert!(ids.insert(id), "duplicate catalogue scroll item {id}");
            let scroll = imbuement_scroll(id).ok_or_else(|| format!("missing scroll {id}"))?;
            assert_eq!(scroll.tier, tier, "scroll {id}");
            assert_eq!(
                scrolls.iter().filter(|row| row.item_id == id).count(),
                1,
                "scroll {id}"
            );
            let recipe = imbuement_recipe(scroll.family, scroll.tier)
                .ok_or_else(|| format!("missing recipe for scroll {id}"))?;
            assert_eq!(
                recipe.key,
                format!("oteryn:imbuement.{name}"),
                "scroll {id}"
            );
            assert_eq!(recipe.tier, tier, "scroll {id}");
            assert_eq!(
                IMBUEMENT_RECIPES
                    .iter()
                    .filter(|row| row.key == recipe.key && row.tier == tier)
                    .count(),
                1,
                "recipe for scroll {id}"
            );
            counts[usize::from(tier - 1)] += 1;
        }
    }
    assert_eq!(counts, [24, 24, 24]);
    assert_eq!(scrolls.len(), ids.len());
    Ok(())
}

#[test]
fn filled_scroll_effect_magnitudes_match_typed_catalogue() -> Result<(), Box<dyn std::error::Error>>
{
    // These captured Crystal effect attributes agree with the 201189f8 XML.
    let crystal: Value = serde_json::from_str(include_str!(
        "../../../../tools/content-schema/imbuement-authoring/samples/crystal-imbuements-evidence.json"
    ))?;
    let mut effects = std::collections::BTreeMap::new();
    for record in crystal["xml"]["records"]
        .as_array()
        .ok_or("missing Crystal records")?
    {
        let name = record["name"].as_str().ok_or("missing Crystal name")?;
        let tier = record["tier"].as_u64().ok_or("missing Crystal tier")?;
        assert!(
            effects.insert((name, tier), &record["effect"]).is_none(),
            "duplicate Crystal effect for {name}, tier {tier}"
        );
    }

    let catalogue = scroll_catalogue()?;
    for definition in catalogue["definitions"]
        .as_array()
        .ok_or("missing definitions")?
    {
        let name = definition["name"].as_str().ok_or("missing recipe name")?;
        for row in definition["tiers"]
            .as_array()
            .ok_or("missing recipe tiers")?
        {
            let tier = row["tier"].as_u64().ok_or("missing tier")?;
            let crystal_effect = effects
                .remove(&(name, tier))
                .ok_or_else(|| format!("missing Crystal effect for {name}, tier {tier}"))?;
            let effect = &row["effect"];
            // Crystal stores some percentages as whole numbers and some in basis points.
            let fields = match effect["kind"].as_str() {
                Some("critical") => &[
                    ("bonus", "extra_damage_bps", 1),
                    ("chance", "chance_bps", 1),
                ][..],
                Some("leech") => &[("bonus", "share_bps", 1), ("chance", "chance_bps", 100)],
                Some("elemental_conversion") => &[("value", "share_bps", 100)],
                Some("protection") => &[("value", "absorb_bps", 100)],
                Some("capacity_bonus") => &[("value", "increase_bps", 100)],
                Some("paralysis_recovery") => &[("chance", "remove_chance_bps", 100)],
                Some("skill_bonus") => &[("bonus", "amount", 1)],
                Some("speed_bonus") => &[("value", "amount", 1)],
                _ => return Err(format!("unknown effect for {name}, tier {tier}: {effect}").into()),
            };
            for &(source_key, catalogue_key, scale) in fields {
                let actual = crystal_effect[source_key]
                    .as_str()
                    .ok_or_else(|| format!("{name}, tier {tier} missing Crystal {source_key}"))?
                    .parse::<u64>()?;
                let expected = effect[catalogue_key]
                    .as_u64()
                    .ok_or_else(|| format!("{name}, tier {tier} missing {catalogue_key}"))?;
                assert_eq!(
                    actual * scale,
                    expected,
                    "{name}, tier {tier}, {catalogue_key}"
                );
            }
        }
    }
    assert!(effects.is_empty(), "unmatched Crystal effects: {effects:?}");
    Ok(())
}

#[test]
fn utility_categories_run_online_and_combat_categories_pause() {
    assert!(consumes_elapsed(8, false));
    assert!(consumes_elapsed(9, false));
    assert!(consumes_elapsed(12, false));
    assert!(consumes_elapsed(0, true));
    assert!(!consumes_elapsed(0, false));
    assert!(!consumes_elapsed(19, false));
    assert!(consumes_elapsed(25, false));
    for category in 0..20 {
        assert_eq!(
            consumes_elapsed(category, false),
            matches!(category, 8 | 9 | 12)
        );
        assert!(consumes_elapsed(category, true));
    }
}

#[test]
fn imbuement_reference_parity() {
    // One row per task-card parity row; sources live beside the constants.
    enum Rule {
        Tier(ImbuementTier, u64, bool, u8),
        Duration(u64),
        Slots(u8),
        Clear(u64),
        Checkpoint(u64),
    }
    let rows = [
        Rule::Tier(ImbuementTier::Basic, 7_500, false, 100),
        Rule::Tier(ImbuementTier::Intricate, 60_000, true, 100),
        Rule::Tier(ImbuementTier::Powerful, 250_000, true, 100),
        Rule::Duration(20 * 60 * 60 * 1_000),
        Rule::Slots(3),
        Rule::Clear(15_000),
        Rule::Checkpoint(60 * 1_000),
    ];
    for row in rows {
        match row {
            Rule::Tier(tier, apply_gold, requires_premium, success_percent) => {
                assert_eq!(
                    IMBUEMENT_TIER_RULES.iter().find(|rules| rules.tier == tier),
                    Some(&ImbuementTierRules {
                        tier,
                        apply_gold,
                        requires_premium,
                        success_percent,
                    }),
                );
            }
            Rule::Duration(value) => assert_eq!(IMBUEMENT_DURATION_MS, value),
            Rule::Slots(value) => assert_eq!(IMBUEMENT_SLOTS_MAX, value),
            Rule::Clear(value) => assert_eq!(IMBUEMENT_CLEAR_GOLD, value),
            Rule::Checkpoint(value) => assert_eq!(IMBUEMENT_CHECKPOINT_INTERVAL_MS, value),
        }
    }
}

#[test]
fn imbuement_catalogue_matches_tier_rules_and_covers_every_single_family() {
    let mut expected = Vec::new();
    for family in (1..=26).filter(|family| !matches!(*family, 2 | 13)) {
        for tier in 1..=3 {
            expected.push((family, tier));
        }
    }
    assert_eq!(
        IMBUEMENT_RECIPES
            .iter()
            .map(|recipe| (recipe.family, recipe.tier))
            .collect::<Vec<_>>(),
        expected
    );
    for recipe in &IMBUEMENT_RECIPES {
        let rules = &IMBUEMENT_TIER_RULES[usize::from(recipe.tier) - 1];
        assert_eq!(rules.tier as u8, recipe.tier);
        assert_eq!(rules.apply_gold, recipe.apply_gold);
        assert_eq!(rules.requires_premium, recipe.requires_premium);
        assert_eq!(
            recipe.materials.len(),
            usize::from(recipe.tier),
            "{recipe:?}"
        );
        assert!(recipe.key.starts_with("oteryn:imbuement."));
        assert!(recipe.materials.iter().all(|(key, count)| {
            key.starts_with("oteryn:item.tibia.i") && (1..=100).contains(count)
        }));
        assert_eq!(imbuement_recipe(recipe.family, recipe.tier), Some(recipe));
    }
    assert_eq!(imbuement_recipe(2, 1), None);
    assert_eq!(IMBUEMENT_CATALOGUE_REVISION.len(), 64);
}

#[test]
fn basic_scroll_ids_cover_every_basic_recipe_for_use() -> Result<(), &'static str> {
    let mut families = std::collections::BTreeSet::new();
    for item_id in 53_751..=53_774 {
        let scroll = imbuement_scroll(item_id).ok_or("missing Basic scroll ID")?;
        assert_eq!(scroll.tier, 1);
        assert!(
            families.insert(scroll.family),
            "duplicate Basic scroll family"
        );
        assert!(imbuement_recipe(scroll.family, scroll.tier).is_some());
        assert!(scroll_for_imbuement(scroll.family, scroll.tier).is_none());
    }
    Ok(())
}

#[test]
fn filled_scroll_ids_round_trip_only_intricate_and_powerful_recipes() {
    let mut ids = std::collections::BTreeSet::new();
    for &scroll in IMBUEMENT_SCROLLS.iter() {
        assert!(ids.insert(scroll.item_id), "duplicate scroll id");
        assert!(matches!(scroll.tier, 2 | 3));
        assert!(imbuement_recipe(scroll.family, scroll.tier).is_some());
        assert_eq!(imbuement_scroll(scroll.item_id), Some(scroll));
        assert_eq!(
            scroll_for_imbuement(scroll.family, scroll.tier),
            Some(scroll)
        );
    }
    assert_eq!(ids.len(), 48);
    assert_eq!(imbuement_scroll(IMBUEMENT_ETCHER_ITEM_ID), None);
    assert_eq!(imbuement_scroll(51_443), None);
    assert_eq!(scroll_for_imbuement(1, 1), None);
    assert_eq!(scroll_for_imbuement(13, 2), None);
    assert_eq!(BLANK_IMBUEMENT_SCROLL_GOLD, 25_000);
    assert_eq!(BLANK_IMBUEMENT_SCROLL_TOMES, 5);
    assert_eq!(BLANK_IMBUEMENT_SCROLL_ITEM_ID, 51_442);
    assert!(can_buy_blank_imbuement_scroll(true, 5));
    assert!(!can_buy_blank_imbuement_scroll(false, 5));
    assert!(!can_buy_blank_imbuement_scroll(true, 4));
    assert_eq!(
        qualify_scroll_inscription(1, 3, true, true)
            .map(|(scroll, recipe)| (scroll.item_id, recipe.key)),
        Some((51_462, "oteryn:imbuement.strike"))
    );
    assert!(qualify_scroll_inscription(1, 1, true, true).is_none());
    assert!(qualify_scroll_inscription(1, 3, false, true).is_none());
    assert!(qualify_scroll_inscription(1, 3, true, false).is_none());
}
