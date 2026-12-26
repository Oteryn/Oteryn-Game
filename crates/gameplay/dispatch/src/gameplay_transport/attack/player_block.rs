//! SHIELD-DEFENCE-1 (`Creature::blockHit`, `Player::getDefense`): a creature hit on a player
//! spends one of the player's blocks and meets the defence of what the player's hands hold.

use super::*;

#[cfg(test)]
use crate::foundation::owner_timer::SemanticTimeMicros as OwnerTime;
#[cfg(test)]
use crate::gameplay_transport::actor_spell::ChannelSpellStates;

pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::attack::player_block::PvpBlock;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::player_block::{IncomingCharm, IncomingMeleeConditions, PlayerBiteVitals};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ability::AiAbilityAdapter;
    use crate::ability::creature_bite::{
        CreatureBiteDefinition, CreatureBiteLedger, ReentryProtection, commit_ai_bite,
    };
    use crate::durability::character_equipment::{EquipmentSnapshot, EquippedItem};
    use crate::durability::item_mint::TypedDefinitionRef;
    use crate::gameplay_transport::actor_spell::tests::{FACTS, runtime_with_player};
    use crate::gameplay_transport::equipment_move::equipment_effects_owner::equipped_offence;
    use oteryn_simulation_determinism::deterministic_decision_u64;
    use sha2::{Digest, Sha256};

    #[test]
    fn global_ruse_amplification_negates_a_bite_before_damage() -> Result<(), String> {
        bite_cases(&[
            (6, 3, 378, 410, 0),
            (6, 0, 378, 410, 10),
            (0, 3, 378, 410, 10),
        ])
    }

    #[test]
    fn global_ruse_tier_one_and_two_dodge_at_the_documented_thresholds() -> Result<(), String> {
        // Draws in the last basis point below and the first above each documented rate.
        bite_cases(&[
            (1, 0, 49, 50, 0),
            (1, 0, 50, 51, 10),
            (2, 0, 102, 103, 0),
            (2, 0, 103, 104, 10),
        ])
    }

    fn bite_cases(cases: &'static [(u8, u8, u128, u128, u32)]) -> Result<(), String> {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || bite_scenario(cases))
            .map_err(|error| error.to_string())?
            .join()
            .map_err(|_| "Ruse scenario thread panicked".to_string())?
    }

    fn bite_scenario(cases: &[(u8, u8, u128, u128, u32)]) -> Result<(), String> {
        let (mut runtime, target, session) = runtime_with_player(179);
        let position = |x| MovementLocalPosition { x, y: 10, floor: 7 };
        runtime
            .initialize_movement_test_position(target, position(10))
            .map_err(|error| format!("{error:?}"))?;
        let creature = runtime
            .admit_test_creature(position(11))
            .map_err(|error| format!("{error:?}"))?;
        let creature_id: String = creature
            .placement_identity()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let root = GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
        let (controller, _) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(
                runtime.binding().world_id(),
                None,
            );
        let native = controller
            .active()
            .and_then(|active| active.native_gameplay())
            .ok_or("native gameplay")?;
        for (index, &(armor_tier, boots_tier, low, high, expected)) in cases.iter().enumerate() {
            let sequence = (1..200_000)
                .find(|sequence| {
                    let occurrence = format!("ai-bite:{creature_id}:{sequence}");
                    let hash = Sha256::new()
                        .chain_update(target.placement_identity())
                        .chain_update(occurrence)
                        .finalize();
                    let mut id = [0; 16];
                    id.copy_from_slice(&hash[..16]);
                    deterministic_decision_u64(
                        &root,
                        DecisionOccurrenceId::from_bytes(id),
                        "forge.ruse",
                        0,
                    )
                    .is_ok_and(|draw| {
                        ((low << 64)..(high << 64)).contains(&(u128::from(draw) * 10_000))
                    })
                })
                .ok_or("bite sequence at the documented Ruse threshold")?;
            let now = SemanticTimeMicros::from_micros(index as u64 * 2_000_000);
            let mut states = ChannelSpellStates::default();
            states
                .initialize(&runtime, target, session, FACTS, (0, 0), now)
                .ok_or("initialize player")?;
            states
                .get_mut(&runtime, target, session)
                .ok_or("current player")?
                .install_equipped_offence(
                    equipped_offence(
                        &EquipmentSnapshot {
                            character: *session.as_bytes(),
                            content_digest: native.source_digest(),
                            character_revision: 1,
                            revision: 1,
                            combat_mode: None,
                            items: [(2, "i3394", armor_tier), (4, "i3246", boots_tier)]
                                .into_iter()
                                .filter(|(_, _, tier)| *tier > 0)
                                .map(|(slot, key, tier)| EquippedItem {
                                    wear: None,
                                    slot,
                                    tier,
                                    item_instance_id: [slot; 16],
                                    quantity: 1,
                                    state_revision: 1,
                                    definition: TypedDefinitionRef {
                                        family: "Item".into(),
                                        production_key: format!("oteryn:item.tibia.{key}"),
                                        revision_ref: "definition-r1".into(),
                                    },
                                })
                                .collect(),
                        },
                        native,
                    )
                    .ok_or("qualified worn gear")?,
                );
            let hit = commit_ai_bite(
                &mut CreatureBiteLedger::default(),
                &mut runtime,
                &mut PlayerBiteVitals {
                    quest_sessions: None,
                    charm: None,
                    conditions: None,
                    states: &mut states,
                    attack: &mut ChannelAttackStates::default(),
                    formula: None,
                    trained: &mut Vec::new(),
                },
                AiAbilityAdapter::bite(creature, sequence, target, session, 0, 0),
                CreatureBiteDefinition::new(2_000_000, 10).ok_or("bite definition")?,
                RevisionSet::new(
                    "ruleset:ai-v1",
                    "content:1",
                    "world:ai-v1",
                    "formula:bite-v1",
                    "simulation:v1",
                )
                .map_err(|error| format!("{error:?}"))?,
                ReentryProtection {
                    protected_until: None,
                },
                OwnerTime::from_micros(now.get()),
            )
            .map_err(|error| format!("{error:?}"))?;
            assert_eq!(
                hit.damage.applied, expected,
                "armor tier {armor_tier}, boots tier {boots_tier}"
            );
        }
        Ok(())
    }
}
