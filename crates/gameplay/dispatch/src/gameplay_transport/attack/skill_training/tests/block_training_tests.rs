//! A defended bite trains shielding through the owner that resolves it.
use super::*;
use crate::ability::creature_bite::CreatureBiteVitals;
use crate::durability::character_build::{BuildOccurrence, DurableBuildState};
use crate::foundation::owner_timer::SemanticTimeMicros;
use crate::gameplay_transport::attack::{ChannelAttackStates, player_block::PlayerBiteVitals};
use oteryn_gameplay_combat_rules::attack::formulas::DefenceSource;
use oteryn_gameplay_combat_rules::resolution::player_defence::HandDefence;

#[test]
fn a_blocked_bite_trains_shielding_with_a_shield_and_nothing_with_a_weapon() {
    let fresh = DurableBuildState::default().skills()[SkillFamily::Shielding.index()];
    for (source, skill, trains) in [
        (DefenceSource::Shield, SkillFamily::Shielding, true),
        (DefenceSource::Weapon, SkillFamily::Sword, false),
    ] {
        let (runtime, actor, session, mut states, formula) = player_with_training();
        states
            .get_mut(&runtime, actor, session)
            .expect("live player")
            .install_equipped_defence(Some(HandDefence {
                source,
                value: 20,
                skill_index: Some(skill.index()),
            }));
        let mut due = TrainingDue::new();
        // An unblocked hit of the player opens the streak in which its blocks train.
        train_hit(
            &mut states,
            &runtime,
            Some(&formula),
            actor,
            session,
            SkillFamily::Sword,
            2,
            |hits| hits.melee_hit(HitBlock::Unblocked),
            &mut due,
        );
        let blocked = PlayerBiteVitals {
            quest_sessions: None,
            charm: None,
            conditions: None,
            states: &mut states,
            attack: &mut ChannelAttackStates::default(),
            formula: Some(&formula),
            trained: &mut due,
        }
        .target_defence(&runtime, actor, session, SemanticTimeMicros::from_micros(3));
        assert!(blocked.is_some(), "{source:?} did not block");

        let occurrence =
            BuildOccurrence::from_bytes([0, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1])
                .expect("training occurrence");
        let checkpoint = states
            .get_mut(&runtime, actor, session)
            .expect("live player")
            .prepare_training_checkpoint(3, &formula, occurrence, true)
            .expect("valid checkpoint")
            .expect("banked training");
        let after = checkpoint.request.after.skills()[SkillFamily::Shielding.index()];
        assert_eq!(after != fresh, trains, "{source:?}: {fresh:?} -> {after:?}");
    }
}
