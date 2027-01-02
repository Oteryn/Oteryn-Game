//! Crystal201189f soul_war_mechanics.lua579-643: actual Burning onThink owner.
use super::*;
use oteryn_gameplay_encounters::bosses::goshnars_hatred::BurningForm;

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use crate::gameplay_transport::host::soul_war::hatred::HatredCallbacks;
use oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::hatred::BURNING_RULES;

/// Same native-owner pass and original think batch as the real attack dispatcher.
pub(super) fn drive(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    native: &NativeGameplayState,
    occurrences: &[ThinkOccurrence],
) -> Result<(), ()> {
    let mut owner = states.soul_war_callbacks.hatred.take().ok_or(())?;
    let result = (|| {
        if !owner.entered {
            return Ok(());
        }
        if !qualifies_source(runtime, native)
            || owner.content != runtime.content_pin().server_artifact_digest()
        {
            return Err(());
        }
        let boss_present = runtime.companion_snapshot(owner.boss).is_ok_and(|boss| {
            boss.health > 0 && boss.state.policy.definition_key == BURNING_RULES.hatred
        });
        if !boss_present && !owner.removed {
            owner.remove_source_forms(runtime, states, native)?;
            return Ok(());
        }
        if owner.removed {
            return Ok(());
        }
        let captured_name = native
            .policies()
            .policies()
            .iter()
            .find(|policy| policy.definition_key == BurningForm::Ashes.key())
            .and_then(|policy| {
                oteryn_protocol_oteryn::entity_names::EntityDisplayName::new(&policy.display_name)
                    .ok()
            });
        let burning = owner.burning;
        for occurrence in occurrences
            .iter()
            .copied()
            .filter(|occurrence| occurrence.actor == burning)
        {
            owner.think(runtime, native, occurrence, |speaker, at, text| {
                let Some(map) = crate::gameplay_transport::host::soul_war_scene::source_map(room)
                else {
                    return false;
                };
                let Some(position) =
                    crate::gameplay_transport::host::soul_war_scene::wire_position(at)
                else {
                    return false;
                };
                map.facts
                    .emit_movement_speech(crate::map::facts::MovementSpeech {
                        speaker,
                        position,
                        talk_type: 36,
                        text: text.into(),
                        captured_name,
                    })
            })?;
        }
        Ok(())
    })();
    states.soul_war_callbacks.hatred = Some(owner);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::native_gameplay::test_support::activated_with_loot_tables;
    use crate::foundation::{NodeId, RuntimeScopeRefV1, WorldId};
    fn id(tag: u8) -> [u8; 16] {
        let mut id = [tag; 16];
        id[6] = 0x70;
        id[8] = 0x80;
        id
    }
    #[test]
    fn srx3_hatred_real_native_think_transforms_and_empowers_once()
    -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let world = WorldId::decode(&id(70)).map_err(|e| format!("{e:?}"))?;
        let (controller, pin) = activated_with_loot_tables(world, None);
        let native = controller
            .active()
            .and_then(|a| a.native_gameplay())
            .ok_or("actual native generation")?;
        let scope = RuntimeScopeRefV1::instance(world, id(71)).map_err(|e| format!("{e:?}"))?;
        let mut runtime = ChannelRuntimeV1::from_committed_scope_assignment(
            scope,
            NodeId::decode(&id(72)).map_err(|e| format!("{e:?}"))?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            8,
            pin.into_channel_pin(),
        )?;
        runtime.install_companion_policies(native.policies().clone())?;
        let boss = runtime
            .spawn_arena_opponent(
                BURNING_RULES.hatred,
                MovementLocalPosition {
                    x: 33743,
                    y: 31596,
                    floor: 14,
                },
                |_, _| Some(true),
            )
            .map_err(|e| format!("boss {e:?}"))?;
        let burning = runtime
            .spawn_arena_opponent(
                BurningForm::Ashes.key(),
                MovementLocalPosition {
                    x: 33743,
                    y: 31599,
                    floor: 14,
                },
                |_, _| Some(true),
            )
            .map_err(|e| format!("burning {e:?}"))?;
        assert!(qualifies_source(&runtime, native));
        let mut owner = HatredCallbacks::current_actors(&runtime, native, boss, burning)
            .map_err(|_| "actual native Hatred context")?;
        owner.committed_entry();
        let mut speeches = Vec::new();
        for sequence in 1..=46 {
            owner
                .think(
                    &mut runtime,
                    native,
                    ThinkOccurrence {
                        actor: burning,
                        sequence,
                    },
                    |actor, at, text| {
                        speeches.push((actor, at, text.to_owned()));
                        true
                    },
                )
                .map_err(|_| "actual Burning think")?;
        }
        assert_eq!(
            runtime
                .companion_snapshot(burning)?
                .state
                .policy
                .definition_key,
            BurningForm::Spark.key(),
            "old remaining135 selects source Spark on the46th actual think"
        );
        for sequence in 47..=182 {
            owner
                .think(
                    &mut runtime,
                    native,
                    ThinkOccurrence {
                        actor: burning,
                        sequence,
                    },
                    |actor, at, text| {
                        speeches.push((actor, at, text.to_owned()));
                        true
                    },
                )
                .map_err(|_| "actual Burning cycle")?;
        }
        assert_eq!(
            runtime
                .companion_snapshot(burning)?
                .state
                .policy
                .definition_key,
            BurningForm::Ashes.key()
        );
        assert_eq!(runtime.companion_snapshot(burning)?.health, 15000);
        assert_eq!(runtime.soul_war_hatred_percent(boss)?, 10);
        assert_eq!(speeches.len(), 1);
        assert_eq!(speeches[0].0, burning);
        assert_eq!(
            speeches[0].2,
            "The fire of hatred fuels and empowers Goshnar's Hate!"
        );
        let snapshot = runtime.companion_snapshot(burning)?;
        let mut replayed_speech = false;
        owner
            .think(
                &mut runtime,
                native,
                ThinkOccurrence {
                    actor: burning,
                    sequence: 182,
                },
                |_, _, _| {
                    replayed_speech = true;
                    false
                },
            )
            .map_err(|_| "exact think replay")?;
        assert!(!replayed_speech, "replayed think speech");
        assert_eq!(runtime.companion_snapshot(burning)?, snapshot);
        assert_eq!(runtime.soul_war_hatred_percent(boss)?, 10);
        let mut forms = vec![burning];
        for (offset, form) in [BurningForm::Spark, BurningForm::Flame, BurningForm::Blaze]
            .into_iter()
            .enumerate()
        {
            forms.push(
                runtime
                    .spawn_arena_opponent(
                        form.key(),
                        MovementLocalPosition {
                            x: 33745 + offset as i32,
                            y: 31599,
                            floor: 14,
                        },
                        |_, _| Some(true),
                    )
                    .map_err(|e| format!("actual cleanup source form: {e:?}"))?,
            );
        }
        let mut states = ChannelSpellStates::default();
        let duplicate = runtime
            .spawn_arena_opponent(
                BurningForm::Spark.key(),
                MovementLocalPosition {
                    x: 33749,
                    y: 31599,
                    floor: 14,
                },
                |_, _| Some(true),
            )
            .map_err(|e| format!("duplicate current source name: {e:?}"))?;
        runtime.remove_encounter_actor(boss)?;
        assert!(
            owner
                .remove_source_forms(&mut runtime, &mut states, native)
                .is_err(),
            "ambiguous names cannot authorize an arbitrary actor or a bulk removal"
        );
        assert!(
            forms
                .iter()
                .all(|&actor| runtime.contains_live_creature(actor))
        );
        assert!(runtime.contains_live_creature(duplicate));
        runtime.remove_encounter_actor(duplicate)?;
        owner
            .remove_source_forms(&mut runtime, &mut states, native)
            .map_err(|_| "actual onDisappear cleanup")?;
        assert!(
            forms
                .iter()
                .all(|&actor| !runtime.contains_live_creature(actor)),
            "source onDisappear removes the four current named Burning forms through the physical owner"
        );
        let replacement = runtime
            .spawn_arena_opponent(
                BurningForm::Ashes.key(),
                MovementLocalPosition {
                    x: 33743,
                    y: 31599,
                    floor: 14,
                },
                |_, _| Some(true),
            )
            .map_err(|e| format!("later source form incarnation: {e:?}"))?;
        let previous = forms
            .iter()
            .find(|actor| actor.actor_local_id() == replacement.actor_local_id())
            .ok_or("replacement reuses a removed physical slot")?;
        assert_ne!(
            previous.actor_local_generation(),
            replacement.actor_local_generation()
        );
        owner
            .remove_source_forms(&mut runtime, &mut states, native)
            .map_err(|_| "completed cleanup replay")?;
        assert!(runtime.contains_live_creature(replacement));
        Ok(())
    }
}
