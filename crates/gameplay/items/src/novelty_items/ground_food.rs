//! A dropped meal uses the same item facts and words as a carried meal.
use super::{
    GroundEffect, NativeGameplayState, NoveltyEffects, NoveltyKind, NoveltyPlan, PersonalChange,
    PersonalUse, TypedDefinitionRef,
};
use crate::food_words::{FOODS, food_words};
use oteryn_gameplay_content::content::{ReferenceItemConsumption, ReferenceItemField};

pub fn ground_food(
    native: &NativeGameplayState,
    used: &TypedDefinitionRef,
) -> Option<(u16, &'static str)> {
    let policy = native.item_policy(&used.production_key, &used.revision_ref)?;
    let record = policy.record();
    if used.family != "Item"
        || used.revision_ref != "definition-r1"
        || !record.admission.materializable
        || record.production_definition.family != used.family
    {
        return None;
    }
    if let Some(units) = FOODS.units.get(&used.production_key) {
        return Some((
            units.checked_mul(12)?,
            if *units == 0 {
                &FOODS.empty_speech
            } else {
                &FOODS.speech
            },
        ));
    }
    let ReferenceItemField::Known(ReferenceItemConsumption::Food(food)) =
        &record.semantics.consumption
    else {
        return None;
    };
    // Only the ordinary foods.lua list. Gourmet recipes have their own owner.
    let words = food_words(&used.production_key)?;
    (food.regeneration_seconds > 0).then_some((food.regeneration_seconds, words))
}

pub(super) fn plan(
    id: u32,
    (seconds, words): (u16, &str),
    ground: GroundEffect,
) -> Option<NoveltyPlan> {
    let effects = NoveltyEffects {
        kind: NoveltyKind::ConsumeEffect,
        source_item_id: id,
        donor: "data/scripts/actions/items/foods.lua".into(),
        ground: Some(ground),
        cues: Vec::new(),
        speech: Some(words.to_owned()),
        private_speech: false,
        require_head: false,
        require_player_target: false,
        dice_value: None,
        costume: None,
        damage: None,
        achievement: None,
        achievement_progress: Vec::new(),
        timed_output: None,
        blessing: None,
        personal: Some(PersonalUse {
            change: Some(PersonalChange::Food(seconds)),
            ..Default::default()
        }),
    };
    Some(NoveltyPlan {
        recipe: format!("oteryn:novelty-ground.i{id}.v1"),
        outputs: Vec::new(),
        consume_source: true,
        effects: serde_json::to_value(effects).ok()?,
    })
}

#[test]
fn carrot_spends_one_piece_without_an_output() -> Result<(), Box<dyn std::error::Error>> {
    let tile = GroundEffect {
        x: 8,
        y: 9,
        floor: 7,
    };
    let words = food_words("oteryn:item.tibia.i3595").ok_or("carrot words")?;
    let plan = plan(3595, (96, words), tile.clone()).ok_or("carrot plan")?;
    assert!(plan.consume_source && plan.outputs.is_empty());
    let effect: NoveltyEffects = serde_json::from_value(plan.effects)?;
    assert_eq!(effect.ground, Some(tile));
    assert_eq!(effect.speech.as_deref(), Some(words));
    assert_eq!(
        effect.personal.and_then(|personal| personal.change),
        Some(PersonalChange::Food(96))
    );
    Ok(())
}
