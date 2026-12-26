use super::*;
use crate::quest::{QuestRefusal, QuestStateCatalogue};
use std::collections::BTreeMap;

fn binding() -> Result<super::super::Bindings, String> {
    super::super::Bindings::parse(include_bytes!("fixtures/kill.json"))
}

#[test]
fn kill_outfit_refuses_invalid_addon_and_duplicate_slots() -> Result<(), String> {
    use crate::quest::reward_callbacks::OutfitReward;
    let mut bindings = binding()?;
    let super::super::Trigger::Kill { counter } = &mut bindings.quests[0].stages[1].trigger else {
        return Err("kill".into());
    };
    counter.minimum = counter.maximum - 1;
    let input = EquippedInput {
        slot: 2,
        item: "oteryn:item.tibia.i40533".into(),
    };
    counter.outfit_reward = Some(KillOutfitReward {
        outfit: OutfitReward {
            outfit: "oteryn:outfit.ancient_aucar".into(),
            addons: 1,
            sex: None,
        },
        consume_equipped: vec![input.clone()],
    });
    bindings.validate()?;
    let super::super::Trigger::Kill { counter } = &mut bindings.quests[0].stages[1].trigger else {
        return Err("kill".into());
    };
    let reward = counter.outfit_reward.as_mut().ok_or("reward")?;
    reward.consume_equipped.push(input);
    assert!(bindings.validate().is_err());
    let super::super::Trigger::Kill { counter } = &mut bindings.quests[0].stages[1].trigger else {
        return Err("kill".into());
    };
    let reward = counter.outfit_reward.as_mut().ok_or("reward")?;
    reward.consume_equipped.pop();
    reward.outfit.addons = 0;
    assert!(bindings.validate().is_err());
    Ok(())
}

#[test]
fn threshold_uses_original_count_and_completes_only_at_goal() -> Result<(), String> {
    let bindings = binding()?;
    let base = QuestStateCatalogue::empty("kill-fixture").ok_or("revision")?;
    let catalogue = bindings.attach(&base)?;
    let counter = &bindings.quests[0].stages[1];
    let super::super::Trigger::Kill { counter } = &counter.trigger else {
        return Err("kill stage".into());
    };
    let transition = catalogue.transition(&counter.key).ok_or("transition")?;
    let mut state = BTreeMap::from([(counter.gate.clone(), 4), (counter.track.clone(), 0)]);
    for expected in 1..=3 {
        let changes = catalogue
            .evaluate(transition, &state, 0)
            .map_err(|e| format!("{e:?}"))?;
        assert_eq!(
            catalogue.completes_after(transition, &changes),
            expected == 3
        );
        for change in changes {
            state.insert(change.track, change.after);
        }
        assert_eq!(state[&counter.track], expected);
        assert_eq!(state[&counter.gate], if expected == 3 { 5 } else { 4 });
    }
    assert_eq!(
        catalogue.evaluate(transition, &state, 0),
        Err(QuestRefusal::StageMismatch)
    );
    Ok(())
}

#[test]
fn active_counter_is_owned_bounded_and_hash_binds_species() -> Result<(), String> {
    let mut bindings = binding()?;
    let base = QuestStateCatalogue::empty("kill-fixture").ok_or("revision")?;
    let catalogue = bindings.attach(&base)?;
    let super::super::Trigger::Kill { counter } = &bindings.quests[0].stages[1].trigger else {
        return Err("kill".into());
    };
    let state = BTreeMap::from([(counter.gate.clone(), 4)]);
    assert_eq!(
        crate::quest::native_kills::active_for(&catalogue, &state).as_slice(),
        std::slice::from_ref(&counter.key)
    );
    assert!(crate::quest::native_kills::active_for(&catalogue, &BTreeMap::new()).is_empty());
    let quest = bindings.quests[0].quest.clone();
    let before = catalogue.definition_hash(&quest);
    let super::super::Trigger::Kill { counter } = &mut bindings.quests[0].stages[1].trigger else {
        return Err("kill".into());
    };
    counter.creature = "oteryn:creature.dragon".into();
    assert_ne!(bindings.attach(&base)?.definition_hash(&quest), before);
    let super::super::Trigger::Kill { counter } = &mut bindings.quests[0].stages[1].trigger else {
        return Err("kill".into());
    };
    counter.track = "oteryn:quest-progress/foreign".into();
    assert!(bindings.validate().is_err());
    Ok(())
}

#[test]
fn reserved_key_and_self_referential_effect_refuse() -> Result<(), String> {
    let mut bindings = binding()?;
    let super::super::Trigger::Kill { counter } = &mut bindings.quests[0].stages[1].trigger else {
        return Err("kill".into());
    };
    counter.key = crate::quest::native_kills::COUNTERS[0].transition.into();
    assert!(bindings.validate().is_err());
    let bindings = binding()?;
    let base = QuestStateCatalogue::empty("kill-fixture").ok_or("revision")?;
    let catalogue = bindings.attach(&base)?;
    let super::super::Trigger::Kill { counter } = &bindings.quests[0].stages[1].trigger else {
        return Err("kill".into());
    };
    let mut transition = catalogue
        .transition(&counter.key)
        .ok_or("transition")?
        .clone();
    transition.effects[0].effect = QuestEffectKind::SetWhenAtLeast {
        other_effect: 0,
        minimum: 0,
        value: 5,
    };
    assert_eq!(
        catalogue.evaluate(&transition, &BTreeMap::new(), 0),
        Err(QuestRefusal::NotSupported)
    );
    Ok(())
}
#[test]
fn threshold_and_bound_set_have_distinct_definition_encoding_tags() {
    let mut threshold = Vec::new();
    QuestEffectKind::SetWhenAtLeast {
        other_effect: 0,
        minimum: 0,
        value: 0,
    }
    .encode(&mut threshold);
    let mut bound_set = Vec::new();
    QuestEffectKind::SetWithBinding {
        value: 0,
        binding: [0; 32],
    }
    .encode(&mut bound_set);
    assert_ne!(
        threshold[0], bound_set[0],
        "merged effect kinds must retain distinct encoding tags"
    );
}
