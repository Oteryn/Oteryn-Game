//! Core part of `gameplay_transport::paced_movement::special_movement::effects`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::Digest;
use super::MapFacts;
use super::*;

impl ChannelSpellStates {
    #[allow(
        clippy::too_many_arguments,
        reason = "one movement owner turn binds both positions and actor authority"
    )]
    pub fn stage_special_movement_step(
        &mut self,
        runtime: &ChannelRuntimeV1,
        map: &BundleMap,
        actor: ExactActorRef,
        session: GameSessionId,
        now: u64,
        origin: Option<MovementLocalPosition>,
        destination: MovementLocalPosition,
        optional_pvp: Option<bool>,
    ) -> bool {
        if map.overlay.runtime_scope() != runtime.binding().runtime_scope() {
            return false;
        }
        let origin_entries = origin.and_then(|at| tile_entries(map, at));
        let from_swimming = origin_entries
            .as_ref()
            .is_some_and(|tile| has_swimming_ground(&tile.entries));
        let Some(TileEntries {
            protection_zone,
            entries: ids,
        }) = tile_entries(map, destination)
        else {
            return false;
        };
        let Some(current) = self.get(runtime, actor, session).cloned() else {
            return false;
        };
        let mut changed = false;
        for (_, entry) in &ids {
            // This path has proved a current player. The current actor model admits no
            // ghost mode; invisibility is deliberately not treated as ghost mode.
            if let Some((text, talk_type, effect)) = pillow_speech(entry.appearance_id, true, false)
                && let Some(position) = tile_position(destination)
            {
                changed |= map
                    .facts
                    .emit_movement_speech(crate::map::facts::MovementSpeech {
                        speaker: actor,
                        position,
                        talk_type,
                        text: text.to_owned(),
                        captured_name: None,
                    });
                changed |= map.facts.emit_movement_effect(position, effect);
            }
        }
        // Crystal special_tiles.lua:1-2,6-16 and decay_to.lua:3-15. These map
        // mutations run on the committed player StepIn route.
        for (key, entry) in &ids {
            let transformed = if SPECIAL_TILES.decay.contains(&entry.appearance_id) {
                entry.appearance_id.checked_add(1)
            } else {
                SPECIAL_TILES
                    .pressure
                    .iter()
                    .find_map(|&(open, pressed)| (entry.appearance_id == open).then_some(pressed))
            };
            if let Some(transformed) = transformed {
                changed |= transform(map, *key, transformed);
            }
        }
        let to_swimming = has_swimming_ground(&ids);
        let mut next = current.clone();
        next.conditions.set_swimming(to_swimming);
        if super::super::monster_profile_cycle::physical_spell::cures_phosphorus(&ids) {
            next.conditions.remove_definition(SPECIAL_TILES.curse);
        }
        // Crystal movements_crate.lua's final source cell removes CONDITION_OUTFIT
        // unconditionally, revealing the selected base without changing other families.
        if let Some(rules) = oteryn_gameplay_quests::quest::item_disguises::rules()
            && let Some(rule) = rules.iter().find(|rule| {
                rule.restore.is_some_and(|restore| {
                    i32::from(restore.x) == destination.x
                        && i32::from(restore.y) == destination.y
                        && -i16::from(restore.floor) == destination.floor
                })
            })
            && next.conditions.remove_type(ConditionType::Outfit)
            && let Some(position) = tile_position(destination)
        {
            changed |= map
                .facts
                .emit_movement_speech(crate::map::facts::MovementSpeech {
                    speaker: actor,
                    position,
                    talk_type: rule.speech_type,
                    text: rule.restore_text.to_owned(),
                    captured_name: None,
                });
        }
        let from_bath = origin_entries.as_ref().is_some_and(|tile| {
            tile.entries
                .iter()
                .any(|(_, entry)| entry.appearance_id == SPECIAL_TILES.filled_bath)
        });
        if from_swimming || from_bath {
            next.conditions.remove_type(ConditionType::Outfit);
        }
        if to_swimming {
            // Crystal data/scripts/movements/swimming.lua:24 emits CONST_ME_WATERSPLASH (53).
            if let Some(position) = tile_position(destination) {
                changed |= map
                    .facts
                    .emit_movement_effect(position, SPECIAL_TILES.bath_exit);
            }
            // Crystal removes harmful conditions before installing the swimming outfit.
            for condition in [
                ConditionType::DamageOverTime(DotElement::Poison),
                ConditionType::DamageOverTime(DotElement::Fire),
                ConditionType::DamageOverTime(DotElement::Energy),
                ConditionType::DamageOverTime(DotElement::Bleeding),
                ConditionType::DamageOverTime(DotElement::Drown),
                ConditionType::DamageOverTime(DotElement::Freezing),
                ConditionType::DamageOverTime(DotElement::Dazzled),
                ConditionType::DamageOverTime(DotElement::Cursed),
                ConditionType::Paralysis,
                ConditionType::Status(StatusKind::Drunk),
                ConditionType::Outfit,
            ] {
                next.conditions.remove_type(condition);
            }
            if let Some(definition) = swimming_definition() {
                let root = GameplayDecisionRoot::from_bytes(
                    runtime.content_pin().server_artifact_digest(),
                );
                let facts = ApplicationFacts {
                    now,
                    base_speed: 1,
                    mana_shield_capacity: 0,
                    target_reentry_protected: false,
                    source_reentry_protected: false,
                    target_is_player: true,
                    decision_root: &root,
                    occurrence: DecisionOccurrenceId::from_bytes([0x53; 16]),
                };
                let _ = next.conditions.apply(
                    &definition,
                    Some("environment:swimming".to_owned()),
                    ConditionSourceKind::Field,
                    &[],
                    &facts,
                );
            }
        }
        let mut enter_bath = false;
        if ids
            .iter()
            .any(|(_, entry)| entry.appearance_id == SPECIAL_TILES.empty_bath)
            && map
                .facts
                .movement_item_facts(SPECIAL_TILES.filled_bath)
                .is_some()
            && let Some(definition) = bath_definition(runtime, map)
        {
            next.conditions.remove_type(ConditionType::Outfit);
            let root =
                GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
            let facts = ApplicationFacts {
                now,
                base_speed: 1,
                mana_shield_capacity: 0,
                target_reentry_protected: false,
                source_reentry_protected: false,
                target_is_player: true,
                decision_root: &root,
                occurrence: DecisionOccurrenceId::from_bytes([0x42; 16]),
            };
            enter_bath = next
                .conditions
                .apply(
                    &definition,
                    Some("environment:bath".to_owned()),
                    ConditionSourceKind::Field,
                    &[],
                    &facts,
                )
                .is_ok();
        }
        changed |= next != current;
        if next != current {
            let Some(revision) = current.revision().checked_add(1) else {
                return false;
            };
            next.source_set_batch_revision(revision);
            if !self.commit(runtime, actor, session, next) {
                return false;
            }
        }
        changed |= quest_sewer_step(map, origin_entries.as_ref(), &ids);
        // Crystal bath_tub.lua:25-33 StepOut precedes StepIn, including adjacent tubs.
        if let Some(tile) = &origin_entries {
            for (key, entry) in &tile.entries {
                // Crystal snow.lua:3-23. No current actor can enter ghost mode; the
                // rule keeps that distinct from ordinary invisible player conditions.
                if origin != Some(destination)
                    && let Some(appearance) = snow_transform(entry.appearance_id, true, false)
                    && map.facts.start_movement_decay(
                        *key,
                        *entry,
                        appearance,
                        now,
                        SPECIAL_TILES.snow_decay_us,
                    )
                {
                    changed = true;
                    self.owner_wake.notify_one();
                }
                if entry.appearance_id == SPECIAL_TILES.filled_bath {
                    changed |= map
                        .facts
                        .transform_movement_item(*key, SPECIAL_TILES.empty_bath);
                }
            }
        }
        if enter_bath {
            for (key, entry) in &ids {
                if entry.appearance_id == SPECIAL_TILES.empty_bath {
                    changed |= map
                        .facts
                        .transform_movement_item(*key, SPECIAL_TILES.filled_bath);
                }
            }
            if let Some(pos) = tile_position(destination) {
                map.facts
                    .emit_movement_effect(pos, SPECIAL_TILES.bath_entry);
            }
        }
        // trap.lua:59-69 reopens these four closed spike types on every step-out.
        if let Some(TileEntries {
            protection_zone: origin_protection_zone,
            entries,
        }) = origin.and_then(|at| tile_entries(map, at))
        {
            for (key, entry) in entries {
                let pressure = SPECIAL_TILES
                    .pressure
                    .iter()
                    .find_map(|&(open, pressed)| (entry.appearance_id == pressed).then_some(open));
                if let Some(open) = pressure {
                    changed |= transform(map, key, open);
                }
                if !origin_protection_zone && SPECIAL_TILES.reopen.contains(&entry.appearance_id) {
                    changed |= transform_trap(
                        map,
                        key,
                        entry,
                        entry.appearance_id - 1,
                        now,
                        &self.owner_wake,
                    );
                }
            }
        }
        if let Some(at) = tile_position(destination)
            && let Some(&(key, _)) = ids.iter().find(|(key, entry)| {
                *key >> 62 == 2
                    && entry.appearance_id == SPECIAL_TILES.rift
                    && entry.bound
                    && !entry.pickupable
            })
            && super::super::quest_callbacks::phosphorus::permits_hazard(
                self,
                runtime,
                actor,
                session,
                destination,
                now,
            )
        {
            changed |=
                map.facts
                    .consume_timed_movement_item(at, key, SPECIAL_TILES.rift, now, || {
                        self.apply_phosphorus_rift_health_loss(runtime, actor, session)
                    });
        }
        changed |= super::super::quest_callbacks::phosphorus::root_contact(
            self,
            runtime,
            (actor, session),
            destination,
            now,
        );
        let enabled = !protection_zone
            && ids
                .iter()
                .filter(|(_, e)| e.appearance_id == crate::movement::monster_map::JAW_TRAP)
                .count()
                <= 1;
        if enabled {
            for (key, entry) in &ids {
                let Some(rule) = trap(entry.appearance_id) else {
                    continue;
                };
                if rule.player_immune {
                    continue;
                }
                // An unavailable policy read cannot grant permission to harm with a jaw trap.
                if rule.optional_pvp_player_immune && optional_pvp != Some(false) {
                    continue;
                }
                // trap.lua:35 transforms before combat (:44), including a blocked hit.
                if !transform_trap(map, *key, *entry, rule.closed, now, &self.owner_wake) {
                    continue;
                }
                changed = true;
                // Crystal data/scripts/movements/trap.lua:36 emits CONST_ME_HITAREA (11).
                if let Some(position) = tile_position(destination) {
                    changed |= map
                        .facts
                        .emit_movement_effect(position, SPECIAL_TILES.trap_hit);
                }
                let occurrence = Sha256::new()
                    .chain_update(actor.placement_identity())
                    .chain_update(session.as_bytes())
                    .chain_update(now.to_be_bytes())
                    .chain_update(key.to_be_bytes())
                    .chain_update(map.facts.object_revision(*key).to_be_bytes())
                    .finalize();
                let mut bytes = [0; 16];
                bytes.copy_from_slice(&occurrence[..16]);
                let root = GameplayDecisionRoot::from_bytes(
                    runtime.content_pin().server_artifact_digest(),
                );
                let Ok(draw) = deterministic_decision_u64(
                    &root,
                    DecisionOccurrenceId::from_bytes(bytes),
                    "movement.trap.damage",
                    0,
                ) else {
                    continue;
                };
                let damage = crate::spell::uniform_draw(
                    draw,
                    i64::from(rule.minimum_damage),
                    i64::from(rule.maximum_damage),
                );
                let damage = self
                    .get(runtime, actor, session)
                    .and_then(|state| state.equipped_element_protection(rule.element))
                    .and_then(|protection| {
                        oteryn_gameplay_items::equipment_effects::apply_protection(
                            damage, protection,
                        )
                    })
                    .unwrap_or(damage);
                let Ok(damage) = u32::try_from(damage) else {
                    continue;
                };
                let _ = self.apply_creature_damage_native(
                    runtime,
                    actor,
                    session,
                    damage,
                    crate::foundation::owner_timer::SemanticTimeMicros::from_micros(now),
                );
            }
        }
        if let Some(at) = tile_position(destination) {
            let shown = ids
                .iter()
                .map(|(_, entry)| entry.appearance_id)
                .collect::<Vec<_>>();
            changed |= super::super::quest_callbacks::vitals::step_on_hazard(
                self,
                map,
                runtime,
                (actor, session),
                (at, &shown),
                now,
            );
        }
        changed
    }
}
