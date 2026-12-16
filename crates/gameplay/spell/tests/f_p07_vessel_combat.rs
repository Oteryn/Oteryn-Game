use oteryn_gameplay_combat::player_lethal::PlayerHitKind;
use oteryn_gameplay_progression::atelier::{AtelierState, FragmentKind, Gem, GemQuality, vessels};
use oteryn_gameplay_progression::wheel::{WheelAllocation, WheelSlots};
use oteryn_gameplay_progression::wheel_effects::derive_runtime_effects;
use oteryn_gameplay_progression::wheel_gem_data::WheelGemData;
use oteryn_gameplay_spell::spell::{
    Vocation,
    cast::{CharacterCastFacts, PlayerSpellState},
};

#[test]
fn a_greater_vessel_applies_independent_grades_before_combat_for_each_vocation()
-> Result<(), Box<dyn std::error::Error>> {
    // Crystal 201189f8 player_wheel.cpp:2735–2752 uses each position's own grade.
    // wheel_gems.cpp:167–168,657–668 gives 300/200/100 base HP by vocation;
    // wheel_gems.cpp:48–65,260–262 gives 2% fire and 150 Gift of Life points.
    // Winter Update 2026 (official test server thread 559, post 60906) replaces
    // affinity resonance with quality slots and +1 damage/healing per opened vessel.
    let data = WheelGemData::embedded()?;
    let mut points = [0; 36];
    points[14] = 50;
    points[21] = 50;
    points[26] = 75;
    let allocation = WheelAllocation {
        wheel_ruleset_revision: Some(data.revision().to_owned()),
        wheel_revision: 1,
        slots: WheelSlots::new(points).map_err(|_| "valid Wheel points")?,
        current: true,
    };
    for (name, vocation, health_bonus) in [
        ("knight", Vocation::Knight, 330),
        ("paladin", Vocation::Paladin, 220),
        ("monk", Vocation::Monk, 220),
        ("sorcerer", Vocation::Sorcerer, 110),
        ("druid", Vocation::Druid, 110),
    ] {
        let mut board = AtelierState {
            vocation: name.to_owned(),
            grade_ruleset_revision: Some(data.revision().to_owned()),
            ..Default::default()
        };
        board.gems.insert(
            1,
            Gem {
                id: 1,
                quality: GemQuality::Greater,
                mods: vec![31, 3, 5],
                locked: false,
                vessel: false,
                slot: None,
                ruleset_revision: data.revision().to_owned(),
            },
        );
        board.grades.extend([
            ((FragmentKind::Basic, 31), 1),
            ((FragmentKind::Basic, 3), 2),
            ((FragmentKind::Supreme, 5), 3),
        ]);

        let mut actor = PlayerSpellState::new(
            CharacterCastFacts {
                vocation,
                level: 500,
                max_health: 1_000,
                max_mana: 500,
                magic_level: 20,
                max_soul: 100,
            },
            0,
            0,
        )
        .ok_or("valid combat actor")?;
        actor
            .apply_owner_promotion_transition(true, true, Some(100))
            .map_err(|error| format!("{error:?}"))?;

        let mut effects = derive_runtime_effects(data.wheel(), &allocation, name, 500, true, true)
            .ok_or("Wheel effects")?;
        assert_eq!(effects.sockets.gem_vessel_nodes, 3);
        let base_health = effects.max_health;
        actor.install_wheel_effects(effects.clone());
        assert_eq!(
            actor.after_wheel_resistance(1_000, PlayerHitKind::Fire, 99),
            1_000
        );
        assert_eq!(
            actor.finish_wheel_attack_components(100, 50, 1_000, 1_000, 99, false),
            Some((103, 53))
        );

        let mut sockets = vessels::NO_GEM_VESSELS;
        sockets[2] = Some(1_u128.to_be_bytes());
        vessels::project(&mut board, &sockets);
        effects
            .contribute_gems(&board, &data, &allocation)
            .ok_or("gem effects")?;
        assert_eq!(&effects.sockets.effective_grades[&1], &[1, 2, 3]);
        // The Winter Update Workshop adds 5 health per completed upgrade: grades 1 + 2 + 3.
        let workshop_health = (1 + 2 + 3) * 5;
        assert_eq!(
            effects.max_health,
            base_health + health_bonus + workshop_health
        );
        // 50 allocated green points + 1 Grade IV point + 225 from the third
        // modifier unlocks stage I and adds four damage to both components.
        assert_eq!(effects.revelation_stages.get("gift_of_life"), Some(&1));
        actor.install_wheel_effects(effects);
        assert_eq!(
            actor.after_wheel_resistance(1_000, PlayerHitKind::Fire, 99),
            976
        );
        assert_eq!(
            actor.finish_wheel_attack_components(100, 50, 1_000, 1_000, 99, false),
            Some((107, 57))
        );
        assert_eq!(
            actor.finish_wheel_attack_components(100, 0, 1_000, 1_000, 99, false),
            Some((107, 0))
        );
    }
    Ok(())
}
