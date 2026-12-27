//! World-start transforms driven by the existing Channel source owner.
use super::{BundleMap, Callback, TilePos, tile};
use crate::map::view::{EntryFacts, MapFacts, placement_key};

pub(super) fn matches_active(map: &BundleMap, callback: &Callback, key: u64) -> bool {
    let Some(rule) = callback.effects.startup_transform else {
        return false;
    };
    source(map, callback).is_some_and(|(_, source, entry)| {
        source == key && entry.appearance_id == rule.active && map.facts.timed_base_item_active(key)
    })
}

fn source(map: &BundleMap, callback: &Callback) -> Option<(TilePos, u64, EntryFacts)> {
    let binding = callback.selector.native.as_ref()?;
    let pos = tile(binding.position);
    let key = placement_key(pos, binding.ordinal)?;
    let stack = map.overlay.base().tile(pos.x, pos.y, pos.floor)?;
    let (&id, _) = stack
        .ids()
        .iter()
        .zip(stack.depths())
        .filter(|(_, depth)| **depth == 0)
        .nth(usize::from(binding.ordinal))?;
    if !map
        .facts
        .quest_callback_native_object(key, id, binding.appearance)
    {
        return None;
    }
    Some((pos, key, map.facts.base_entry(pos, binding.ordinal, id)?))
}

struct Schedule<'a> {
    callback: &'a Callback,
    next: u64,
}

pub(in crate::gameplay_transport) struct Cycle<'a>(Vec<Schedule<'a>>);

impl<'a> Cycle<'a> {
    pub(in crate::gameplay_transport) fn new(map: &BundleMap, callbacks: &'a [Callback]) -> Self {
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

    pub(in crate::gameplay_transport) fn next_due(&self) -> Option<u64> {
        self.0.iter().map(|schedule| schedule.next).min()
    }

    pub(in crate::gameplay_transport) fn tick(
        &mut self,
        map: &BundleMap,
        now: u64,
        mut draw: impl FnMut() -> Option<u64>,
    ) {
        for schedule in self.0.iter_mut().filter(|schedule| schedule.next <= now) {
            schedule.tick(map, now, &mut draw);
        }
    }
}

impl Schedule<'_> {
    fn tick(&mut self, map: &BundleMap, now: u64, draw: impl FnOnce() -> Option<u64>) {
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
        let due = now.saturating_add(duration);
        if map
            .facts
            .start_timed_tile_transform(key, revision, entry, active, due)
        {
            self.next = due;
            map.facts.emit_movement_effect(pos, rule.effect);
        }
    }
}
