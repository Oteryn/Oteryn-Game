//! Core part of `gameplay_transport::encounter_phases::shared_deaths`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::BundleCollisionIndexExt;
use super::*;
use crate::foundation::CharacterId;
use crate::foundation::CreatureDeathOccurrenceKey;
use crate::map::overlay::TilePos;
use crate::map::view::placement_key;
use oteryn_gameplay_quests::quest::death_objectives;
use oteryn_gameplay_quests::quest::death_objectives::SharedDeathObjective;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

const MAX_DEATHS_PER_WINDOW: usize = 4096;

#[derive(Debug, Default)]
pub struct Counter {
    since_ms: u64,
    until: u64,
    total: u16,
    deaths: BTreeSet<Vec<u8>>,
    pub credited: BTreeMap<CharacterId, u16>,
}

impl Counter {
    pub fn count(
        &mut self,
        at_ms: u64,
        death: CreatureDeathOccurrenceKey,
        credited: Option<CharacterId>,
        required: u16,
    ) {
        if at_ms < self.since_ms
            || at_ms.saturating_mul(1000) >= self.until
            || self.deaths.len() >= MAX_DEATHS_PER_WINDOW
            || !self.deaths.insert(death.native_bytes())
        {
            return;
        }
        self.total = self.total.saturating_add(1).min(required);
        if let Some(character) = credited {
            let count = self.credited.entry(character).or_default();
            *count = count.saturating_add(1).min(required);
        }
    }
}

/// Whether the character killed enough of both creatures: by the stored counts, which a
/// player who comes back brings along, or in this window, whose last kills may not be stored yet.
pub fn has_share(
    counters: &[Counter; 2],
    required: u16,
    character: CharacterId,
    stored: [bool; 2],
) -> bool {
    counters
        .iter()
        .zip(stored)
        .all(|(counter, stored)| stored || counter.credited.get(&character) == Some(&required))
}

#[derive(Debug)]
pub struct Window {
    pub counters: [Counter; 2],
    projected: bool,
    cells: crate::content::NativeEntryMovementCells,
}

impl Window {
    fn ready(&self, rule: &SharedDeathObjective, now: u64) -> bool {
        self.counters
            .iter()
            .all(|counter| counter.until > now && counter.total == rule.required)
    }

    fn admits(
        &self,
        rule: &SharedDeathObjective,
        (character, stored): (CharacterId, [bool; 2]),
        now: u64,
    ) -> bool {
        self.projected
            && self.ready(rule, now)
            && has_share(&self.counters, rule.required, character, stored)
    }

    fn reconcile(&mut self, rule: &SharedDeathObjective, now: u64) {
        let ready = self.ready(rule, now);
        if ready == self.projected {
            return;
        }
        let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
            self.cells.index()
        else {
            return;
        };
        let at = TilePos {
            x: rule.portal.x,
            y: rule.portal.y,
            floor: rule.portal.floor,
        };
        if let Some(owner) = placement_key(at, 0)
            && index.map().facts.project_quest_death_portal(
                owner,
                at,
                rule.appearance,
                rule.action,
                !ready,
            )
        {
            self.projected = ready;
        }
    }
}

#[derive(Debug, Default)]
pub struct SharedDeaths(Mutex<BTreeMap<usize, Window>>);

impl SharedDeaths {
    #[allow(
        clippy::too_many_arguments,
        reason = "the mechanism CAS and counter publication share the owner turn"
    )]
    pub fn activate(
        &self,
        rule: usize,
        mechanism: usize,
        definition: &'static SharedDeathObjective,
        cells: &crate::content::NativeEntryMovementCells,
        now: u64,
        open: bool,
        project: impl FnOnce() -> bool,
    ) -> bool {
        let Ok(mut windows) = self.0.lock() else {
            return false;
        };
        let window = windows.entry(rule).or_insert_with(|| Window {
            counters: Default::default(),
            projected: false,
            cells: cells.clone(),
        });
        let counter = &mut window.counters[mechanism];
        if (open && now < counter.until) || !project() {
            return false;
        }
        if open {
            *counter = Counter {
                since_ms: now / 1000,
                until: now.saturating_add(u64::from(definition.window_ms) * 1000),
                ..Counter::default()
            };
        }
        window.reconcile(definition, now);
        true
    }

    pub fn admits(
        &self,
        rule: usize,
        definition: &SharedDeathObjective,
        character: (CharacterId, [bool; 2]),
        now: u64,
    ) -> bool {
        self.0.lock().is_ok_and(|windows| {
            windows
                .get(&rule)
                .is_some_and(|window| window.admits(definition, character, now))
        })
    }

    pub fn tick(&self, now: u64) {
        let (Ok(rules), Ok(mut windows)) = (death_objectives::shared(), self.0.lock()) else {
            return;
        };
        windows.retain(|&index, window| {
            window.reconcile(&rules[index], now);
            window.projected || window.counters.iter().any(|counter| now < counter.until)
        });
    }

    pub fn note_death(
        &self,
        runtime: &mut ChannelRuntimeV1,
        target: ExactActorRef,
        creature: &str,
        now: u64,
    ) {
        let (Ok(rules), Ok(mut windows)) = (death_objectives::shared(), self.0.lock()) else {
            return;
        };
        for (&index, window) in windows.iter_mut() {
            let rule = &rules[index];
            let Some(kind) = rule.creatures.iter().position(|key| key == creature) else {
                continue;
            };
            let (Some(spawn), Ok(position)) = (
                runtime.creature_death_spawn_cell(target),
                runtime.read_movement_actor_position(target),
            ) else {
                continue;
            };
            let at = position.position();
            if !rule.contains(spawn.x, spawn.y, spawn.floor) || !rule.contains(at.x, at.y, at.floor)
            {
                continue;
            }
            let death = runtime.borrow_combat_death();
            let Ok((occurrence, _)) = death.projected_death(target) else {
                continue;
            };
            let Ok(Some(at_ms)) = death.projected_death_at_ms(target) else {
                continue;
            };
            let credited = death
                .top_damage_contributor(target)
                .ok()
                .and_then(|principal| principal.present())
                .map(|principal| principal.character);
            window.counters[kind].count(at_ms, occurrence, credited, rule.required);
            window.reconcile(rule, now);
        }
    }
}
