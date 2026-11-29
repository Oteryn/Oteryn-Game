use super::*;
use crate::ability::AiAbilityAdapter;
use crate::ability::creature_bite::{
    CreatureBiteDefinition, CreatureBiteLedger, ReentryProtection, commit_ai_bite,
};
use crate::foundation::{MovementLocalPosition, owner_timer::SemanticTimeMicros as OwnerTime};
use crate::gameplay_transport::actor_spell::{ChannelSpellStates, tests as fixture};
use crate::gameplay_transport::attack::{
    ChannelAttackStates,
    player_block::{IncomingCharm, PlayerBiteVitals},
};
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, SemanticTimeMicros, deterministic_decision_u64,
};

#[test]
fn armor_tier_ruse_negates_a_live_bite_at_the_published_thresholds() -> TestResult {
    let content = native(&input()?)?;
    let (mut runtime, target, session) = fixture::runtime_with_player(179);
    let position = |x| MovementLocalPosition { x, y: 10, floor: 7 };
    runtime
        .initialize_movement_test_position(target, position(10))
        .map_err(debug)?;
    let source = runtime.admit_test_creature(position(11)).map_err(debug)?;
    let catalogue =
        crate::content::charm_source::CanonicalCharmCatalogue::embedded().map_err(debug)?;
    let root = GameplayDecisionRoot::from_bytes(content.source_digest());
    const DAMAGE: u32 = 100;
    for (tier, amplified, threshold, dodged) in [
        (0, true, 49, false),
        (1, false, 49, true),
        (1, false, 50, false),
        (2, false, 102, true),
        (2, false, 103, false),
        (1, true, 50, true),
        (1, true, 51, false),
    ] {
        let mut worn = snapshot(&content, "oteryn:item.tibia.i3360", 2);
        worn.items[0].tier = tier;
        if amplified {
            let mut boots = snapshot(&content, "oteryn:item.tibia.i3246", 4)
                .items
                .remove(0);
            boots.tier = 1;
            boots.item_instance_id = id(3);
            worn.items.push(boots);
        }
        let mut states = ChannelSpellStates::default();
        let now = SemanticTimeMicros::from_micros(0);
        states
            .initialize(&runtime, target, session, fixture::FACTS, (0, 0), now)
            .ok_or("player state")?;
        states
            .get_mut(&runtime, target, session)
            .ok_or("player state")?
            .install_equipped_offence(equipped_offence(&worn, &content).ok_or("worn armor")?);
        let occurrence = (0_u128..100_000)
            .map(|n| DecisionOccurrenceId::from_bytes(n.to_be_bytes()))
            .find(|id| {
                deterministic_decision_u64(&root, *id, "tier_ruse", 0)
                    .is_ok_and(|draw| draw % 10_000 == threshold)
            })
            .ok_or("deterministic Ruse roll")?;
        let mut vitals = PlayerBiteVitals {
            quest_sessions: None,
            charm: Some(IncomingCharm {
                source,
                catalogue: &catalogue,
                root: root.clone(),
                occurrence,
                sequence: 1,
                race: "oteryn:creature.rat",
                base_damage: 0,
            }),
            conditions: None,
            states: &mut states,
            attack: &mut ChannelAttackStates::default(),
            formula: None,
            trained: &mut Vec::new(),
        };
        let hit = commit_ai_bite(
            &mut CreatureBiteLedger::default(),
            &mut runtime,
            &mut vitals,
            AiAbilityAdapter::bite(source, 1, target, session, 0, 0),
            CreatureBiteDefinition::new(2_000_000, DAMAGE).ok_or("bite")?,
            crate::ability::RevisionSet::new(
                "ruleset:ai-v1",
                "content:1",
                "world:ai-v1",
                "formula:bite-v1",
                "simulation:v1",
            )
            .map_err(debug)?,
            ReentryProtection {
                protected_until: None,
            },
            OwnerTime::from_micros(now.get()),
        )
        .map_err(debug)?;
        assert_eq!(
            hit.damage.applied,
            if dodged { 0 } else { DAMAGE },
            "tier {tier}, amplified {amplified}, roll {threshold}"
        );
    }
    Ok(())
}
