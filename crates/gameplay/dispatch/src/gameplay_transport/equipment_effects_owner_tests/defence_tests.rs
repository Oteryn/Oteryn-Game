//! SHIELD-DEFENCE-1: the hands' defence read from the pinned profiles.

use super::*;
use oteryn_gameplay_combat_rules::attack::formulas::DefenceSource;

const SWORD: &str = "oteryn:item.tibia.i3264";
const SHIELD: &str = "oteryn:item.tibia.i3412";
const SPELLBOOK: &str = "oteryn:item.tibia.i21400";
const FEET: &str = "oteryn:item.tibia.i3549";

fn held(content: &NativeGameplayState, items: &[(&str, u8)]) -> EquipmentSnapshot {
    let mut equipment = snapshot(content, items[0].0, items[0].1);
    equipment.items = items
        .iter()
        .flat_map(|(key, slot)| snapshot(content, key, *slot).items)
        .collect();
    equipment
}

fn defence(source: DefenceSource, value: u32, skill_index: usize) -> Option<Option<HandDefence>> {
    Some(Some(HandDefence {
        source,
        value,
        skill_index: Some(skill_index),
    }))
}

#[test]
fn the_shield_defends_over_the_weapon_and_bare_hands_with_the_fist() -> TestResult {
    let content = native(&super::input()?)?;
    let read = |items: &[(&str, u8)]| equipped_defence(&held(&content, items), &content);
    assert_eq!(read(&[(FEET, 4)]), defence(DefenceSource::Fist, 7, 0));
    assert_eq!(read(&[(SHIELD, 6)]), defence(DefenceSource::Shield, 19, 5));
    assert_eq!(read(&[(SWORD, 5)]), defence(DefenceSource::Weapon, 12, 2));
    assert_eq!(
        read(&[(SWORD, 5), (SHIELD, 6)]),
        defence(DefenceSource::Shield, 20, 5),
        "the shield adds the weapon's extra defence"
    );
    Ok(())
}

#[test]
fn a_spellbook_defends_alone_and_with_the_attack_weapon() -> TestResult {
    use crate::content::ReferenceItemField::Known;

    let content = native(&super::input()?)?;
    let book = content
        .item_policy(SPELLBOOK, "definition-r1")
        .ok_or("spellbook")?;
    let Known(book_weapon) = &book.record().semantics.weapon else {
        return Err("spellbook weapon facts unavailable".into());
    };
    assert_eq!(
        book_weapon.weapon_type,
        Known(crate::content::ReferenceWeaponType::Spellbook)
    );
    let Known(base) = book_weapon.defense else {
        return Err("spellbook defence unavailable".into());
    };
    let book_value = u32::try_from(base.0)?;
    let sword = content.item_policy(SWORD, "definition-r1").ok_or("sword")?;
    let Known(sword_weapon) = &sword.record().semantics.weapon else {
        return Err("sword weapon facts unavailable".into());
    };
    let Known(extra) = sword_weapon.extra_defense else {
        return Err("sword extra defence unavailable".into());
    };
    let shield = content
        .item_policy(SHIELD, "definition-r1")
        .ok_or("shield")?;
    let Known(shield_weapon) = &shield.record().semantics.weapon else {
        return Err("shield weapon facts unavailable".into());
    };
    let Known(shield_base) = shield_weapon.defense else {
        return Err("shield defence unavailable".into());
    };
    assert!(shield_base.0 > base.0);
    let read = |items: &[(&str, u8)]| equipped_defence(&held(&content, items), &content);
    assert_eq!(
        read(&[(SPELLBOOK, 6)]),
        defence(DefenceSource::Shield, book_value, 5)
    );
    assert_eq!(
        read(&[(SWORD, 5), (SPELLBOOK, 6)]),
        defence(
            DefenceSource::Shield,
            book_value + u32::try_from(extra.0)?,
            5
        )
    );
    assert_eq!(
        read(&[(SPELLBOOK, 5), (SHIELD, 6)]),
        defence(DefenceSource::Shield, u32::try_from(shield_base.0)?, 5)
    );
    Ok(())
}

#[test]
fn live_player_blocks_apply_the_global_equipment_defence_bonus_once() -> TestResult {
    use crate::ability::creature_bite::CreatureBiteVitals;
    use crate::foundation::owner_timer::SemanticTimeMicros;
    use crate::gameplay_transport::actor_spell::{ChannelSpellStates, tests as fixture};
    use crate::gameplay_transport::attack::{ChannelAttackStates, player_block::PlayerBiteVitals};
    use crate::spell::Vocation;

    let content = native(&super::input()?)?;
    let (runtime, actor, session) = fixture::runtime_with_player(179);
    let now = SemanticTimeMicros::from_micros(0);

    // Global Cyclopedia defence, plus the sword's one point of extra defence,
    // then the existing rested defence curve at the starting shielding skill.
    for (vocation, item, bounds) in [
        (Vocation::Knight, "oteryn:item.tibia.i3417", (16, 33)),
        (
            Vocation::MasterSorcerer,
            "oteryn:item.tibia.i8090",
            (10, 20),
        ),
        (Vocation::Paladin, SHIELD, (7, 15)),
        (Vocation::Druid, SPELLBOOK, (5, 10)),
    ] {
        let mut states = ChannelSpellStates::default();
        states
            .initialize(
                &runtime,
                actor,
                session,
                crate::spell::cast::CharacterCastFacts {
                    vocation,
                    level: 80,
                    ..fixture::FACTS
                },
                (0, 0),
                oteryn_simulation_determinism::SemanticTimeMicros::from_micros(now.get()),
            )
            .ok_or("actor initialization")?;
        let defence = equipped_defence(&held(&content, &[(SWORD, 5), (item, 6)]), &content)
            .ok_or("equipment qualification")?;
        states
            .get_mut(&runtime, actor, session)
            .ok_or("actor state")?
            .install_equipped_defence(defence);
        let mut vitals = PlayerBiteVitals {
            quest_sessions: None,
            charm: None,
            conditions: None,
            states: &mut states,
            attack: &mut ChannelAttackStates::default(),
            formula: None,
            trained: &mut Vec::new(),
        };
        assert_eq!(
            vitals.target_defence(&runtime, actor, session, now),
            Some(bounds),
            "{item} on {vocation:?}"
        );
    }
    Ok(())
}

#[test]
fn twin_hooks_with_unauthored_extra_defence_contribute_to_wheel_mitigation() -> TestResult {
    use crate::durability::character_build::DurableBuildState;
    use crate::spell::Vocation;
    use crate::spell::cast::{CharacterCastFacts, PlayerSpellState};

    let content = native(&super::input()?)?;
    let equipment = held(&content, &[("oteryn:item.tibia.i10392", 5)]);
    let hands = equipped_wheel_hands(&equipment, &content);
    assert!(
        hands.and_then(|hands| hands.weapon_hand).is_some(),
        "Twin Hooks must resolve to a Wheel weapon hand"
    );

    let mut state = PlayerSpellState::new(
        CharacterCastFacts {
            vocation: Vocation::Knight,
            level: 20,
            magic_level: 0,
            max_health: 100,
            max_mana: 100,
            max_soul: 100,
        },
        0,
        0,
    )
    .ok_or("Knight spell state")?;
    let build = DurableBuildState::new("knight", (0, 0), [(10, 0); 7])?;
    state
        .load_owned_build(&build)
        .map_err(|error| format!("{error:?}"))?;
    state.install_wheel_equipment(hands);
    assert!(
        state
            .player_mitigation_percent(0)
            .is_some_and(|rate| rate > 0.0)
    );
    Ok(())
}

#[test]
fn unknown_weapon_facts_defend_with_nothing_and_another_digest_refuses() -> TestResult {
    let content = native(&super::input()?)?;
    assert_eq!(
        equipped_defence(&held(&content, &[(FEET, 5)]), &content),
        Some(None)
    );
    let mut equipment = held(&content, &[(SHIELD, 6)]);
    equipment.content_digest = [9; 32];
    assert_eq!(equipped_defence(&equipment, &content), None);
    Ok(())
}

/// Crystal player.cpp:655,667: the selected defence perks of the held weapon count when it
/// blocks, and only its shield perk when a shield does. The other cases add none.
#[test]
fn proficiency_defence_perks_reach_the_block_of_a_bite() -> TestResult {
    use crate::ability::creature_bite::CreatureBiteVitals;
    use crate::foundation::owner_timer::SemanticTimeMicros;
    use crate::gameplay_transport::actor_spell::{ChannelSpellStates, tests as fixture};
    use crate::gameplay_transport::attack::{ChannelAttackStates, player_block::PlayerBiteVitals};

    const DEFENCE_PERK: i32 = 40;
    const SHIELD_PERK: i32 = 20;
    let content = native(&super::input()?)?;
    let (runtime, actor, session) = fixture::runtime_with_player(180);
    let now = SemanticTimeMicros::from_micros(0);
    let bounds = |items: &[(&str, u8)], perks: (i32, i32), more: u32| {
        let equipment = held(&content, items);
        let mut states = ChannelSpellStates::default();
        states
            .initialize(
                &runtime,
                actor,
                session,
                fixture::FACTS,
                (0, 0),
                oteryn_simulation_determinism::SemanticTimeMicros::from_micros(now.get()),
            )
            .ok_or("actor initialization")?;
        let mut hand = equipped_defence(&equipment, &content)
            .flatten()
            .ok_or("equipment qualification")?;
        hand.value += more;
        let state = states
            .get_mut(&runtime, actor, session)
            .ok_or("actor state")?;
        state.install_equipped_defence(Some(hand));
        state.install_wheel_equipment(equipped_wheel_hands(&equipment, &content));
        state.install_wheel_proficiency(Some(SWORD), perks.0, perks.1);
        let mut vitals = PlayerBiteVitals {
            quest_sessions: None,
            charm: None,
            conditions: None,
            states: &mut states,
            attack: &mut ChannelAttackStates::default(),
            formula: None,
            trained: &mut Vec::new(),
        };
        vitals
            .target_defence(&runtime, actor, session, now)
            .ok_or("a block")
    };
    let perks = (DEFENCE_PERK, SHIELD_PERK);
    for (items, more) in [
        (vec![(SWORD, 5)], DEFENCE_PERK + SHIELD_PERK),
        (vec![(SWORD, 5), (SHIELD, 6)], SHIELD_PERK),
    ] {
        let more = u32::try_from(more)?;
        assert_eq!(bounds(&items, perks, 0)?, bounds(&items, (0, 0), more)?);
        assert_ne!(bounds(&items, perks, 0)?, bounds(&items, (0, 0), 0)?);
    }
    Ok(())
}
