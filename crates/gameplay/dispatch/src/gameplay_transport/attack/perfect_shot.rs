use super::ranged::RangedLoadout;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef};

/// Resolve the equipped bonus for the direct target of a ranged auto-attack.
pub(super) fn damage(
    runtime: &ChannelRuntimeV1,
    (attacker, target): (ExactActorRef, ExactActorRef),
    ranged: Option<&RangedLoadout>,
    extension: bool,
    at_range: impl FnOnce(u32, u32) -> i64,
) -> Option<i64> {
    if extension || ranged.is_none() {
        return Some(0);
    }
    let from = runtime.read_actor_position(attacker).ok()?.position();
    let to = runtime.read_actor_position(target).ok()?.position();
    Some(at_range(from.x.abs_diff(to.x), from.y.abs_diff(to.y)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::native_gameplay::{NativeGameplayInput, compile_native_gameplay, decode};
    use crate::durability::{
        character_equipment::EquipmentSnapshot, item_mint::TypedDefinitionRef,
    };
    use crate::foundation::MovementLocalPosition;
    use crate::gameplay_transport::actor_spell::tests::runtime_with_capacity;
    use crate::gameplay_transport::attack::{EquippedItem, ranged};
    use crate::gameplay_transport::equipment_move::equipment_effects_owner::equipped_offence;

    #[test]
    fn ranged_eldritch_wands_apply_perfect_shot_at_the_captured_range()
    -> Result<(), Box<dyn std::error::Error>> {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| -> Result<(), String> {
                let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../../content/spells.manifest.json");
                let mut input = NativeGameplayInput::from_manifest(&manifest)
                    .map_err(|error| format!("{error:?}"))?;
                input.source_world = None;
                let world = crate::content::native_gameplay_test_world_id()
                    .map_err(|error| format!("{error:?}"))?;
                let room = crate::content::qualify_native_entry_room(world)
                    .map_err(|error| format!("{error:?}"))?;
                let artifact = compile_native_gameplay(room.compiled(), &input)
                    .map_err(|error| format!("{error:?}"))?;
                let native = decode(&artifact.server_artifact)
                    .map_err(|error| format!("{error:?}"))?
                    .state;

                // Global Cyclopedia capture, items.jsonl rows 4297–4298.
                let (range, bonus) = (4, 65);
                // Retained TibiaWiki item captures for both wands.
                let mana = 22;
                let (mut runtime, actor, _) = runtime_with_capacity(64, 3);
                let at = |x| MovementLocalPosition { x, y: 10, floor: 7 };
                runtime
                    .initialize_movement_test_position(actor, at(10))
                    .map_err(|error| format!("{error:?}"))?;
                let matched = runtime
                    .admit_test_creature(at(10 + range))
                    .map_err(|error| format!("{error:?}"))?;
                let closer = runtime
                    .admit_test_creature(at(10 + range - 1))
                    .map_err(|error| format!("{error:?}"))?;

                for (key, max_range) in [
                    ("oteryn:item.tibia.i36668", 4),
                    ("oteryn:item.tibia.i36669", 4),
                ] {
                    let equipment = EquipmentSnapshot {
                        character: [1; 16],
                        content_digest: native.source_digest(),
                        character_revision: 1,
                        revision: 1,
                        combat_mode: None,
                        items: vec![EquippedItem {
                            wear: None,
                            tier: 0,
                            slot: 5,
                            item_instance_id: [5; 16],
                            definition: TypedDefinitionRef {
                                family: "Item".into(),
                                production_key: key.into(),
                                revision_ref: "definition-r1".into(),
                            },
                            quantity: 1,
                            state_revision: 1,
                        }],
                    };
                    let shot = ranged::loadout(&native, &equipment, &[], 200)
                        .flatten()
                        .ok_or("eldritch loadout")?;
                    let offence =
                        equipped_offence(&equipment, &native).ok_or("eldritch offence")?;
                    let damage = |target, extension| {
                        damage(
                            &runtime,
                            (actor, target),
                            Some(&shot),
                            extension,
                            |dx, dy| offence.perfect_damage(dx, dy),
                        )
                    };
                    assert_eq!(
                        (damage(matched, false), shot.range),
                        (Some(bonus), max_range),
                        "{key}"
                    );
                    assert_eq!(shot.ready(range as u32, true, mana), Ok(()));
                    assert_eq!(
                        shot.ready(range as u32, true, mana - 1),
                        Err(ranged::ShotRefusal::NotEnoughMana)
                    );
                    assert_eq!(damage(closer, false), Some(0));
                    assert_eq!(damage(matched, true), Some(0));
                }
                Ok(())
            })?
            .join()
            .map_err(|_| "Perfect Shot test thread panicked")?
            .map_err(Into::into)
    }
}
