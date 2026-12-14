#![allow(clippy::expect_used, reason = "combat fixture setup must succeed")]

use super::*;
use crate::foundation::{CharacterId, CharacterLease, MovementLocalPosition};
use crate::gameplay_transport::actor_spell::tests::{FACTS, runtime_with_player};
use crate::gameplay_transport::attack::{
    ChannelAttackStates, charm_combat::source_vitals::CharmSourceVitals,
};
use crate::player_lethal::{PlayerHitKind, PlayerLethalVitals, SourceHitEquipment};
use oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence;
use oteryn_gameplay_content::content::charm_source::CanonicalCharmCatalogue;
use oteryn_gameplay_content::content::creature_policy::{
    CompiledCreaturePolicies, CompiledCreaturePolicy, CreatureFlags,
};
use oteryn_gameplay_progression::prey::{BonusType, HUNTING_SECONDS, PreyBonus, PreyDefenseMode};
use oteryn_protocol_oteryn::prey::{Reply, Slot};
use oteryn_simulation_determinism::GameplayDecisionRoot;

const RACE: &str = "fixture:reflection-source";
const MAXIMUM_HEALTH: i64 = 800;

fn reflected_health_loss(composed: bool, selected: &str, hunting_seconds: u32) -> i64 {
    let (mut runtime, player, session) = runtime_with_player(46);
    let character =
        CharacterId::decode(&[1, 0x90, 0, 0, 0, 46, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 46])
            .expect("character");
    runtime
        .bind_attacker_lease(
            player,
            session,
            CharacterLease::new(character, 1).expect("lease"),
        )
        .expect("bound lease");
    let at = MovementLocalPosition {
        x: 10,
        y: 10,
        floor: 7,
    };
    runtime
        .initialize_pinned_test_position(player, at)
        .expect("player position");
    let source = runtime
        .admit_pinned_monster_lab_creature(
            MovementLocalPosition { x: at.x + 1, ..at },
            RACE,
            MAXIMUM_HEALTH,
        )
        .expect("attacking creature");
    let pin = runtime.content_pin().server_artifact_digest();
    let policy = CompiledCreaturePolicy {
        definition_key: RACE.into(),
        definition_revision: "fixture:1".into(),
        display_name: "Reflection source".into(),
        maximum_health: MAXIMUM_HEALTH,
        forge_difficulty: None,
        base_speed: 100,
        outfit_look_type: 1,
        object_look_type: None,
        summonable: false,
        convinceable: false,
        mana_cost: None,
        is_familiar: false,
        preferred_distance: Some(1),
        reward_boss: Some(false),
        blocked_by_nearby_players: false,
        condition_immunities: vec![],
        defense: None,
        armor: None,
        mitigation: None,
        resistances: vec![],
        damage_immunities: vec![],
        healing_from_damage: vec![],
        flags: CreatureFlags {
            attackable: true,
            illusionable: false,
            health_hidden: false,
        },
    };
    runtime
        .install_companion_policies(
            CompiledCreaturePolicies::from_active_artifact(pin, vec![policy]).expect("policy"),
        )
        .expect("policy table");
    runtime
        .install_creature_policy(source, RACE)
        .expect("exact source policy");

    let mut states = ChannelSpellStates::default();
    states
        .initialize(
            &runtime,
            player,
            session,
            FACTS,
            (0, 0),
            oteryn_simulation_determinism::SemanticTimeMicros::from_micros(0),
        )
        .expect("player state");
    states
        .get_mut(&runtime, player, session)
        .expect("current player")
        .install_equipped_offence(EquippedOffence {
            reflect_flat: 20,
            ..Default::default()
        });
    let bonus = PreyBonus::try_from((BonusType::Damage, 10)).expect("top Damage Prey grade");
    states.load_prey(
        &runtime,
        player,
        session,
        Reply {
            status: 0,
            wildcard_balance: 0,
            slots: vec![Slot {
                slot: 1,
                state: 2,
                creatures: vec![selected.into()],
                selected: selected.into(),
                bonus: 1,
                grade: bonus.grade,
                percent: bonus.percent,
                hunting_seconds,
                option: 0,
                free_reroll_at: 0,
                chosen_tier: 1,
                allowed_tier: 1,
                selection_epoch: 1,
            }],
            list_size: 9,
            expansion_owned: false,
            offered_today: vec![],
            offered_next: String::new(),
        },
        [false; 3],
        PreyDefenseMode::ReceivedDamage,
    );

    let now = SemanticTimeMicros::from_micros(1_000_000);
    let event = "fixture:reflection-prey";
    if composed {
        let mut attack = ChannelAttackStates::default();
        let catalogue = CanonicalCharmCatalogue::embedded().expect("charm catalogue");
        CharmSourceVitals {
            states: &mut states,
            attack: &mut attack,
            catalogue: &catalogue,
            root: GameplayDecisionRoot::from_bytes(pin),
        }
        .apply_source_incoming_hit(
            &mut runtime,
            source,
            player,
            session,
            30,
            30,
            None,
            PlayerHitKind::Physical,
            event,
            now,
            None,
            Some(SourceHitEquipment {
                native_bite: false,
                magnitude: 30,
                element: Some("physical"),
                stream: event.as_bytes(),
            }),
        )
        .expect("composed incoming hit committed");
    } else {
        assert!(states.reflect_equipment_damage_at_occurrence(
            &mut runtime,
            source,
            player,
            session,
            Some("physical"),
            30,
            event.as_bytes(),
            1,
            now,
        ));
    }
    MAXIMUM_HEALTH
        - runtime
            .companion_snapshot(source)
            .expect("live source")
            .health
}

#[test]
fn equipment_reflection_damage_prey_applies_after_the_cap() {
    let paths = [false, true];
    assert_eq!(
        paths.map(|composed| reflected_health_loss(
            composed,
            "fixture:other-race",
            HUNTING_SECONDS
        )),
        [8, 8]
    );
    assert_eq!(
        paths.map(|composed| reflected_health_loss(composed, RACE, 0)),
        [8, 8]
    );
    assert_eq!(
        paths.map(|composed| reflected_health_loss(composed, RACE, HUNTING_SECONDS)),
        [10, 10]
    );
}
