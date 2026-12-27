//! The Herald's source attack runs on the private Instance AI clock.

use crate::content::bosses::activity_template::herald::{
    HERALD_AREA, HeraldFireFieldAttack, HeraldRedFloors,
};
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::gameplay_transport::host::{QuestHost, QuestOwner};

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
