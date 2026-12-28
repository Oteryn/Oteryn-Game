//! The Herald's source attack runs on the private Instance AI clock.

use crate::content::bosses::activity_template::herald::{
    HERALD_AREA, HeraldFireFieldAttack, HeraldRedFloors,
};
use crate::durability::creature_source_items::HeraldFieldRefresh;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use std::sync::Arc;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub async fn drain_herald_floor_reset(&self, permit: &SpellLanePermit) -> bool {
        use crate::map::view::EntrySource;
        use crate::map::view::MapFacts;
        let reset = self
            .states
            .spell_states
            .lock()
            .await
            .herald_field_schedule
            .floor_reset
            .clone();
        let Some(reset) = reset else { return true };
        let Some(map) = self.bundle_map() else {
            return false;
        };
        if let Err(error) = self
            .root
            .commit_herald_field_clear(permit, self.character, self.holder, &reset.clear)
            .await
        {
            oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                "herald_red_floor_clear_deferred error={error:?}"
            ));
            return false;
        }
        self.states.loop_ground.invalidate();
        if self.host.refresh_herald_rune_fields().await.is_none() {
            return false;
        }
        let mut runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        if runtime.owner_fence().is_err()
            || map.overlay.runtime_scope() != runtime.binding().runtime_scope()
        {
            return false;
        }
        let [(key, floor), second, third] = reset.plates.map(|(key, mut floor)| {
            floor.appearance_id = HeraldRedFloors::UNSTEPPED;
            (key, floor)
        });
        if !map.facts.apply_quest_callback(
            key,
            map.facts.object_revision(key),
            floor,
            &[],
            &[(second.0, second.1, true), (third.0, third.1, true)],
            false,
            None,
        ) {
            return false;
        }
        for (pos, entry) in map.facts.movement_item_entries() {
            if pos.floor == -HERALD_AREA.z
                && (HERALD_AREA.x[0]..=HERALD_AREA.x[1]).contains(&pos.x)
                && (HERALD_AREA.y[0]..=HERALD_AREA.y[1]).contains(&pos.y)
                && HERALD_AREA.fires.contains(&entry.facts.appearance_id)
                && let EntrySource::Added(item) = entry.source
            {
                let _ = map
                    .facts
                    .remove_movement_item(pos, item.get(), entry.facts.appearance_id);
            }
        }
        for creature in runtime.visible_entities().creatures {
            let at = creature.position;
            if at.floor == i16::from(HERALD_AREA.z)
                && at.x.abs_diff(HERALD_AREA.center_x) <= HERALD_AREA.radius
                && at.y.abs_diff(HERALD_AREA.center_y) <= HERALD_AREA.radius
                && !runtime.matches_live_creature_identity(
                    creature.actor,
                    HeraldFireFieldAttack::CREATURE.as_bytes(),
                )
            {
                let _ = runtime.remove_encounter_actor(creature.actor);
            }
        }
        states.herald_field_schedule.floor_reset = None;
        true
    }
}

#[test]
pub fn load_herald_area_content() {
    assert!(!HERALD_AREA.fires.is_empty());
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub async fn drain_herald_fire_field_attack(
        &self,
        permit: &SpellLanePermit,
        room: &crate::content::QualifiedNativeEntryRoom,
        now_us: u64,
    ) -> bool {
        let Some(map) = self.bundle_map() else {
            return true;
        };
        let scope = map.overlay.runtime_scope();
        if !matches!(scope, crate::foundation::RuntimeScopeRefV1::Instance { .. }) {
            return true;
        }
        let Some(native) = self
            .active_generation
            .and_then(|generation| generation.native_gameplay())
        else {
            return true;
        };
        let due = {
            let runtime = self.runtime.lock().await;
            if runtime.owner_fence().is_err() || runtime.binding().runtime_scope() != scope {
                return true;
            }
            let Some(owner) = self
                .host
                .activity_runtime(scope, runtime.binding().scope_generation().get())
            else {
                return true;
            };
            let Some(key) = owner.template.as_ref() else {
                return true;
            };
            let Some(template) = self.host.activity_template(&key.key, &key.revision) else {
                return true;
            };
            let Some(source) = template.herald_fire_field_attack() else {
                return true;
            };
            let mut states = self.states.spell_states.lock().await;
            let schedule = &mut states.herald_field_schedule;
            if let Some(refresh) = &schedule.pending {
                if now_us < refresh.due_us() {
                    return true;
                }
                Arc::clone(refresh)
            } else {
                if !runtime.activity_herald_is_alive() {
                    schedule.next_cast_us = None;
                    return true;
                }
                let Ok(census) = runtime.positioned_melee_player_rows() else {
                    return true;
                };
                if !census.iter().any(|(_, _, session)| session.is_some()) {
                    schedule.next_cast_us = None;
                    return true;
                }
                let Some(next_cast_us) = schedule.next_cast_us else {
                    schedule.next_cast_us = now_us.checked_add(HeraldFireFieldAttack::INTERVAL_US);
                    return true;
                };
                if now_us < next_cast_us {
                    return true;
                }
                let Some(actor) = runtime
                    .visible_entities()
                    .creatures
                    .into_iter()
                    .find(|creature| {
                        runtime.matches_live_creature_identity(
                            creature.actor,
                            HeraldFireFieldAttack::CREATURE.as_bytes(),
                        )
                    })
                    .map(|creature| creature.actor)
                else {
                    return true;
                };
                let refresh = match HeraldFieldRefresh::from_live_cast(
                    &runtime, room, native, source, actor, now_us,
                ) {
                    Ok(refresh) => refresh,
                    Err(error) => {
                        oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(
                            &format!("herald_fire_field_prepare_deferred error={error:?}"),
                        );
                        return true;
                    }
                };
                // The Instance BundleMap owns a separate outbox from the origin Channel.
                for tile in source
                    .cells()
                    .filter_map(crate::content::bundle_spell_tiles::tile_pos)
                {
                    let _ = map
                        .facts
                        .emit_movement_effect(tile, HeraldFireFieldAttack::EFFECT);
                }
                schedule.pending = Some(Arc::new(refresh));
                schedule.next_cast_us = now_us.checked_add(HeraldFireFieldAttack::INTERVAL_US);
                return true;
            }
        };
        if let Err(error) = self
            .root
            .commit_herald_field_refresh(permit, self.character, self.holder, &due, now_us)
            .await
        {
            oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                "herald_fire_field_refresh_deferred error={error:?}"
            ));
            return false;
        }
        self.states.loop_ground.invalidate();
        // Retain the exact cast until its committed Ground state protects the next HP turn.
        if self.host.refresh_herald_rune_fields().await.is_none() {
            return false;
        }
        self.states
            .spell_states
            .lock()
            .await
            .herald_field_schedule
            .pending = None;
        true
    }
}
