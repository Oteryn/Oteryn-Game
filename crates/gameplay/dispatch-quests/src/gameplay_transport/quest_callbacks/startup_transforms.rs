//! World-start transforms driven by the existing Channel source owner.

use crate::map::boot::BundleMap;
use crate::map::view::MapFacts;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::startup_transforms::source;
use oteryn_gameplay_quests::quest::world_callbacks::Callback;

pub struct Schedule<'a> {
    pub callback: &'a Callback,
    pub next: u64,
}

pub struct Cycle<'a>(pub Vec<Schedule<'a>>);

impl<'a> Cycle<'a> {
    pub fn new(map: &BundleMap, callbacks: &'a [Callback]) -> Self {
        Self(
            callbacks
                .iter()
                .filter(|callback| {
                    callback.effects.startup_transform.is_some() && source(map, callback).is_some()
                })
                .map(|callback| Schedule { callback, next: 0 })
                .collect(),
        )
    }

    pub fn next_due(&self) -> Option<u64> {
        self.0.iter().map(|schedule| schedule.next).min()
    }

    /// The reset replaces the map, even on a 23 or 25 hour day. Keep its
    /// timer alive for that entire epoch, independent of process uptime.
    pub fn tick_epoch(&mut self, map: &BundleMap, world: &[u8; 16], epoch: u64) {
        for schedule in self.0.iter_mut().filter(|s| {
            s.next == 0
                && s.callback
                    .effects
                    .startup_transform
                    .is_some_and(|rule| rule.server_save)
        }) {
            let draw = oteryn_gameplay_world_change::daily::draw_for_epoch(
                world,
                epoch,
                &schedule.callback.key,
            );
            schedule.apply(map, 0, || Some(draw), Some(u64::MAX));
            schedule.next = u64::MAX;
        }
    }

    pub fn tick(&mut self, map: &BundleMap, now: u64, mut draw: impl FnMut() -> Option<u64>) {
        for schedule in self.0.iter_mut().filter(|schedule| schedule.next <= now) {
            schedule.apply(map, now, &mut draw, None);
        }
    }
}

impl Schedule<'_> {
    fn apply(
        &mut self,
        map: &BundleMap,
        now: u64,
        draw: impl FnOnce() -> Option<u64>,
        deadline: Option<u64>,
    ) {
        let Some(rule) = self.callback.effects.startup_transform else {
            return;
        };
        let interval = u64::from(rule.interval_ms) * 1_000;
        self.next = now.saturating_add(interval);
        let Some((pos, key, mut entry)) = source(map, self.callback) else {
            return;
        };
        let mut revision = map.facts.object_revision(key);
        if entry.appearance_id == rule.active && revision == 0 {
            // The source map can ship with the active appearance already packed.
            // Qualify it through the startup draw before exposing the USE target.
            let Some(dormant) = map.facts.quest_callback_replacement(key, rule.dormant) else {
                return;
            };
            let Some(passable) = map.facts.timed_tile_replacement(dormant) else {
                return;
            };
            if !map.facts.apply_quest_callback(
                key,
                revision,
                dormant,
                &[],
                &[(key, dormant, passable)],
                false,
                None,
            ) {
                return;
            }
            entry = dormant;
            revision += 1;
        }
        if map.facts.timed_base_item_active(key) {
            // An in-flight harvest can hold the expired revision until its receipt settles.
            self.next = now.saturating_add(1_000_000);
            return;
        }
        if entry.appearance_id != rule.dormant {
            return;
        }
        let Some(duration) = draw().and_then(|draw| rule.active_duration_us(draw)) else {
            return;
        };
        let Some(active) = map.facts.movement_item_facts(rule.active) else {
            return;
        };
        let due = deadline.unwrap_or_else(|| now.saturating_add(duration));
        if map
            .facts
            .start_timed_tile_transform(key, revision, entry, active, due)
        {
            self.next = due;
            map.facts.emit_movement_effect(pos, rule.effect);
        }
    }
}
