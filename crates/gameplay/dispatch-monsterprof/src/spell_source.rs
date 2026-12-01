use crate::content::native_gameplay::NativeGameplayState;
use crate::creature_auto_attack::ProfileAbilityProposal;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, MovementLocalPosition};
use crate::monster_summon::{CurrentSourceCreatureRole, current_source_creature_role};
use oteryn_gameplay_spell::creature_damage_spell::{SpellSource, composed::ComposedSource};

pub fn composed_source_for(
    runtime: &ChannelRuntimeV1,
    native: &NativeGameplayState,
    proposal: &ProfileAbilityProposal,
) -> Option<ComposedSource> {
    let creature = runtime.companion_snapshot(proposal.issuer).ok()?;
    if !matches!(
        current_source_creature_role(runtime, proposal.issuer).ok()?,
        CurrentSourceCreatureRole::Ordinary | CurrentSourceCreatureRole::IntrinsicMonsterSummon(_)
    ) {
        return None;
    }
    let record = native.creature_profiles().records.iter().find(|record| {
        record.profile.target.key == creature.state.policy.definition_key
            && record.profile.target.revision == creature.state.policy.definition_revision
    })?;
    let definitions = record.attack_definitions.as_ref()?;
    let profiles = native_source_profiles(
        native,
        record,
        matches!(
            runtime.binding().runtime_scope(),
            crate::foundation::RuntimeScopeRefV1::Instance { .. }
        ),
    )?;
    ComposedSource::from_native_parts(
        &record.profile.target,
        proposal.entry_index,
        &definitions.records,
        &profiles,
        native.source_digest(),
    )
    .ok()
}

fn native_source_profiles<'a>(
    native: &NativeGameplayState,
    record: &'a crate::content::native_gameplay::CreatureProfileRecord,
    source_overlay: bool,
) -> Option<std::borrow::Cow<'a, [crate::content::ProjectV2AuthoringProfile]>> {
    let profiles = &record.attack_definitions.as_ref()?.profiles;
    let soul_war = source_overlay
        .then(|| native.soul_war_source_attacks(&record.profile.target))
        .flatten();
    let omrafir = native.omrafir_source_attacks(&record.profile.target);
    let Some(behavior) = soul_war
        .as_ref()
        .map(|source| source.behavior())
        .or_else(|| omrafir.as_ref().map(|source| source.behavior()))
    else {
        return Some(std::borrow::Cow::Borrowed(profiles));
    };
    // Project only the sealed complete source schedule. Original Creature,
    // Ability, Effect, Formula and record bodies remain byte-for-byte native.
    // Their actual restored entry index therefore reaches their existing
    // constructor, RNG and replay owner without rewriting the proposal.
    let reference = &record.behavior.as_ref()?.target;
    let mut positions = profiles
        .iter()
        .enumerate()
        .filter(|(_, profile)| profile.target == *reference);
    let (index, profile) = positions.next()?;
    if positions.next().is_some()
        || !matches!(
            profile.data,
            crate::content::ProjectV2AuthoringProfileData::Behavior(_)
        )
    {
        return None;
    }
    let mut projected = profiles.clone();
    projected[index].data =
        crate::content::ProjectV2AuthoringProfileData::Behavior(behavior.clone());
    Some(std::borrow::Cow::Owned(projected))
}

pub fn source_for(
    runtime: &ChannelRuntimeV1,
    native: &NativeGameplayState,
    proposal: &ProfileAbilityProposal,
) -> Option<SpellSource> {
    let creature = runtime.companion_snapshot(proposal.issuer).ok()?;
    let role =
        crate::monster_summon::current_source_creature_role(runtime, proposal.issuer).ok()?;
    if !matches!(
        role,
        crate::monster_summon::CurrentSourceCreatureRole::Ordinary
            | crate::monster_summon::CurrentSourceCreatureRole::IntrinsicMonsterSummon(_)
    ) {
        return None;
    }
    let record = native.creature_profiles().records.iter().find(|record| {
        record.profile.target.key == creature.state.policy.definition_key
            && record.profile.target.revision == creature.state.policy.definition_revision
    })?;
    let definitions = record.attack_definitions.as_ref()?;
    let profiles = native_source_profiles(
        native,
        record,
        matches!(
            runtime.binding().runtime_scope(),
            crate::foundation::RuntimeScopeRefV1::Instance { .. }
        ),
    )?;
    SpellSource::from_native(
        &record.profile.target,
        proposal.entry_index,
        &definitions.records,
        &profiles,
        native.source_digest(),
    )
    .ok()
}

/// Crystal 201189f combat.cpp:2337-2375 and tools.cpp:642-684: the area's
/// visibility origin is one tile from its center toward the actual caster.
pub fn area_sight_origin(
    caster: MovementLocalPosition,
    center: MovementLocalPosition,
) -> Option<MovementLocalPosition> {
    if caster.floor != center.floor {
        return None;
    }
    let dx = i64::from(caster.x) - i64::from(center.x);
    let dy = i64::from(caster.y) - i64::from(center.y);
    let (sx, sy) = match dx.abs().cmp(&dy.abs()) {
        std::cmp::Ordering::Greater => (dx.signum() as i32, 0),
        std::cmp::Ordering::Less => (0, dy.signum() as i32),
        std::cmp::Ordering::Equal => (dx.signum() as i32, dy.signum() as i32),
    };
    Some(MovementLocalPosition {
        x: center.x.checked_add(sx)?,
        y: center.y.checked_add(sy)?,
        floor: center.floor,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: i32, y: i32) -> MovementLocalPosition {
        MovementLocalPosition { x, y, floor: 7 }
    }

    #[test]
    fn area_sight_uses_the_center_neighbor_from_the_donor() {
        assert_eq!(area_sight_origin(at(0, 0), at(8, 2)), Some(at(7, 2)));
        assert_eq!(area_sight_origin(at(0, 0), at(2, 8)), Some(at(2, 7)));
        assert_eq!(area_sight_origin(at(0, 0), at(8, 8)), Some(at(7, 7)));
        assert_eq!(area_sight_origin(at(8, 8), at(0, 0)), Some(at(1, 1)));
        assert_eq!(area_sight_origin(at(0, 0), at(0, 0)), Some(at(0, 0)));
    }

    #[test]
    fn area_sight_refuses_another_floor_and_handles_coordinate_extremes() {
        let mut other_floor = at(0, 0);
        other_floor.floor = 8;
        assert_eq!(area_sight_origin(other_floor, at(0, 0)), None);
        assert_eq!(
            area_sight_origin(at(i32::MIN, i32::MIN), at(i32::MAX, i32::MAX)),
            Some(at(i32::MAX - 1, i32::MAX - 1)),
        );
    }
    #[test]
    fn srx3_source_overlay_preserves_original_damage_body_at_restored_index()
    -> Result<(), Box<dyn std::error::Error>> {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| -> Result<(), String> {
                let world = crate::content::native_gameplay_test_world_id()
                    .map_err(|error| format!("{error:?}"))?;
                let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../../content/spells.manifest.json");
                let native = crate::content::native_gameplay::retained_callback_native_fixture_at(
                    world, &manifest,
                );
                let mut checked = 0;
                for slug in [
                    "goshnar_s_cruelty",
                    "goshnar_s_megalomania_green",
                    "goshnar_s_megalomania_purple",
                    "goshnar_s_megalomania_blue",
                    "omrafir",
                ] {
                    let key = format!("oteryn:creature.{slug}");
                    let record = native
                        .creature_profiles()
                        .records
                        .iter()
                        .find(|record| record.profile.target.key == key)
                        .ok_or("actual source creature")?;
                    let restored_behavior = native
                        .soul_war_source_attacks(&record.profile.target)
                        .map(|source| source.behavior().clone())
                        .or_else(|| {
                            native
                                .omrafir_source_attacks(&record.profile.target)
                                .map(|source| source.behavior().clone())
                        })
                        .ok_or("actual sealed source overlay")?;
                    let definitions = record
                        .attack_definitions
                        .as_ref()
                        .ok_or("actual native closure")?;
                    let crate::content::ProjectV2AuthoringProfileData::Behavior(original) =
                        &record.behavior.as_ref().ok_or("actual behavior")?.data
                    else {
                        return Err("behavior family".into());
                    };
                    let profiles = native_source_profiles(&native, record, true)
                        .ok_or("current source constructor profiles")?;
                    let mut found = false;
                    for (before_index, entry) in original.attacks.iter().enumerate() {
                        let Some(source_index) = restored_behavior
                            .attacks
                            .iter()
                            .position(|restored| restored == entry)
                        else {
                            return Err("source slot disappeared".into());
                        };
                        // Cruelty inserts at the END: its five original slots
                        // remain in place. Green/Purple/Blue have real shifted
                        // originals and exercise the displaced-index regression.
                        if source_index == before_index && slug != "goshnar_s_cruelty" {
                            continue;
                        }
                        if let Ok(before) = SpellSource::from_native(
                            &record.profile.target,
                            before_index,
                            &definitions.records,
                            &definitions.profiles,
                            native.source_digest(),
                        ) {
                            let after = SpellSource::from_native(
                                &record.profile.target,
                                source_index,
                                &definitions.records,
                                &profiles,
                                native.source_digest(),
                            )
                            .map_err(|error| {
                                format!("displaced original {slug} {source_index}: {error:?}")
                            })?;
                            assert_eq!(
                                after.ability, before.ability,
                                "restored source index must retain original executable ability"
                            );
                            assert_eq!(
                                after.entry_index, source_index,
                                "retain actual source index for RNG, occurrence and replay"
                            );
                            assert_eq!(
                                (after.minimum, after.maximum, after.element, after.area),
                                (before.minimum, before.maximum, before.element, before.area)
                            );
                            found = true;
                            break;
                        }
                    }
                    if !found {
                        return Err(format!(
                            "no retained original damage spell after restored {slug} slot"
                        ));
                    }
                    checked += 1;
                }
                assert_eq!(checked, 5);
                Ok(())
            })?
            .join()
            .map_err(|_| "source constructor test thread panicked")??;
        Ok(())
    }
}

pub fn source_top_creature(runtime: &ChannelRuntimeV1, target: ExactActorRef) -> Option<bool> {
    runtime.is_current_top_actor(target).ok()
}

#[cfg(test)]
mod source_top_tests {
    use super::*;
    use crate::foundation::GameSessionId;
    #[test]
    fn srx3_composed_source_callback_reads_actual_top_of_stacked_actors()
    -> Result<(), Box<dyn std::error::Error>> {
        let id = |tag: u8| {
            let mut value = [tag; 16];
            value[6] = 0x70;
            value[8] = 0x80;
            value
        };
        let world = crate::foundation::WorldId::decode(&id(0x81))?;
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world,
            crate::foundation::ChannelId::decode(&id(0x82))?,
            crate::foundation::NodeId::decode(&id(0x83))?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            8,
            crate::foundation::ChannelContentPin::from_activation(
                world,
                1,
                [1; 32],
                [2; 32],
                [3; 32],
                [4; 32],
                (10, 10, 7),
            ),
        )?;
        let mut actors = Vec::new();
        for tag in [0x84, 0x85] {
            let reservation = runtime.reserve_fresh_session(GameSessionId::decode(&id(tag))?)?;
            let actor = runtime.commit_fresh_session(reservation)?;
            runtime.initialize_pinned_test_position(
                actor,
                MovementLocalPosition {
                    x: 10,
                    y: 10,
                    floor: 7,
                },
            )?;
            actors.push(actor);
        }
        assert_eq!(
            source_top_creature(&runtime, actors[1]),
            Some(true),
            "source callback must see latest canonical tile entry even with another actor below it"
        );
        assert_eq!(
            source_top_creature(&runtime, actors[0]),
            Some(false),
            "lower actor is known not-top, not missing combat facts"
        );
        Ok(())
    }
}
