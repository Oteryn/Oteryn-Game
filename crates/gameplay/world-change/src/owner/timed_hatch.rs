//! Seasonal hatch policy shared by the reset, native quest and raid callers.
use super::{CATALOGUE_JSON, SeasonalWindow};
use serde::Deserialize;
use std::{collections::BTreeSet, sync::OnceLock};

pub type Position = (u16, u16, i8);

#[derive(Debug, Deserialize)]
pub struct Nest {
    pub position: Position,
    pub raid: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hatch {
    pub start: (u8, u8),
    pub end: (u8, u8),
    pub delay_ms: u32,
    pub lifetime_ms: u32,
    pub appearance: u16,
    pub creature: String,
    #[serde(default)]
    pub experience_bonus_percent: u8,
    pub npc: String,
    pub npc_at: Position,
    pub reward_item: String,
    pub nests: Vec<Nest>,
}

#[derive(Debug)]
pub struct Event {
    pub key: String,
    pub quest: String,
    pub hatch: Hatch,
}

impl Event {
    pub fn active(&self, (month, day): (u8, u8)) -> bool {
        SeasonalWindow {
            start: self.hatch.start,
            end: self.hatch.end,
        }
        .contains(month, day)
    }

    /// A winter season that crosses January keeps its start year.
    pub fn season(&self, year: i32, date: (u8, u8)) -> Option<i32> {
        self.active(date).then_some(())?;
        if date < self.hatch.start {
            year.checked_sub(1)
        } else {
            Some(year)
        }
    }

    pub fn ready_at(&self, armed_at: i64) -> Option<i64> {
        (armed_at >= 0)
            .then(|| armed_at.checked_add(i64::from(self.hatch.delay_ms)))
            .flatten()
    }

    pub fn start_callback(&self, index: usize) -> String {
        format!(
            "oteryn:quest-callback/worldchg-m31/{}/nest-{}",
            self.key,
            index + 1
        )
    }

    pub fn reward_callback(&self) -> String {
        format!("oteryn:quest-reward/worldchg-m31/{}/hatch-reward", self.key)
    }
}

fn parse(raw: &str) -> Option<Vec<Event>> {
    #[derive(Deserialize)]
    struct Catalogue {
        entries: Vec<Entry>,
    }
    #[derive(Deserialize)]
    struct Entry {
        key: String,
        quest: Option<String>,
        status: String,
        binding: Option<Binding>,
    }
    #[derive(Deserialize)]
    struct Binding {
        timed_hatch: Option<Hatch>,
    }

    let catalogue: Catalogue = serde_json::from_str(raw).ok()?;
    let mut keys = BTreeSet::new();
    let mut raids = BTreeSet::new();
    let mut positions = BTreeSet::new();
    let mut events = Vec::new();
    for entry in catalogue.entries {
        let Some(hatch) = entry
            .binding
            .and_then(|binding| binding.timed_hatch)
            .filter(|_| entry.status == "QUALIFIED")
        else {
            continue;
        };
        let event = Event {
            key: entry.key,
            quest: entry.quest?,
            hatch,
        };
        let hatch = &event.hatch;
        if events.len() >= 16
            || !keys.insert(event.key.clone())
            || !event.active(hatch.start)
            || hatch.delay_ms == 0
            || hatch.lifetime_ms == 0
            || hatch.appearance == 0
            || !(0..=15).contains(&hatch.npc_at.2)
            || !(1..=16).contains(&hatch.nests.len())
            || hatch.nests.iter().any(|nest| {
                !(0..=15).contains(&nest.position.2)
                    || !positions.insert(nest.position)
                    || !managed_raid(&nest.raid)
                    || !raids.insert(nest.raid.clone())
            })
        {
            return None;
        }
        events.push(event);
    }
    Some(events)
}

fn embedded() -> Option<&'static [Event]> {
    static EVENTS: OnceLock<Option<Vec<Event>>> = OnceLock::new();
    EVENTS.get_or_init(|| parse(CATALOGUE_JSON)).as_deref()
}

/// The boot check: an invalid catalogue would leave every timed hatch out.
pub fn check() -> Result<(), &'static str> {
    embedded()
        .map(|_| ())
        .ok_or("world-change catalogue: invalid timed hatch")
}

pub fn events() -> &'static [Event] {
    embedded().unwrap_or_default()
}

pub fn start(callback: &str, quest: &str) -> Option<(&'static Event, &'static Nest)> {
    events()
        .iter()
        .filter(|event| event.quest == quest)
        .find_map(|event| {
            event
                .hatch
                .nests
                .iter()
                .enumerate()
                .find_map(|(index, nest)| {
                    (event.start_callback(index) == callback).then_some((event, nest))
                })
        })
}

pub fn reward(callback: &str, quest: &str) -> Option<&'static Event> {
    events()
        .iter()
        .find(|event| event.quest == quest && event.reward_callback() == callback)
}

/// Reserve this source namespace even when its authored event is held or malformed.
pub fn managed_raid(key: &str) -> bool {
    key.starts_with("oteryn:raid.timed_hatch.")
}

pub fn raid(key: &str) -> Option<&'static Event> {
    events()
        .iter()
        .find(|event| event.hatch.nests.iter().any(|nest| nest.raid == key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_invalid_catalogue_is_refused() {
        assert_eq!(check(), Ok(()));
        assert!(parse("{").is_none());
        let unready = CATALOGUE_JSON.replace("\"delay_ms\": ", "\"delay_ms\": -");
        assert_ne!(unready, CATALOGUE_JSON);
        assert!(parse(&unready).is_none());
    }

    #[test]
    fn seasonal_hatch_admits_only_its_window_and_native_bindings() -> Result<(), &'static str> {
        let event = events()
            .iter()
            .find(|event| event.key == "spring_into_life")
            .ok_or("Spring hatch")?;
        let (month, first) = event.hatch.start;
        assert_eq!(event.season(2027, (month, first - 1)), None);
        assert_eq!(event.season(2027, (month, first)), Some(2027));
        assert_eq!(event.season(2027, event.hatch.end), None);
        for (index, nest) in event.hatch.nests.iter().enumerate() {
            assert_eq!(
                start(&event.start_callback(index), &event.quest).map(|(_, n)| n.position),
                Some(nest.position)
            );
            assert!(raid(&nest.raid).is_some());
        }
        assert!(start(&event.start_callback(0), "another quest").is_none());
        assert!(reward(&event.reward_callback(), &event.quest).is_some());
        Ok(())
    }

    #[test]
    fn seasonal_hatch_deadline_is_checked_and_stable() -> Result<(), &'static str> {
        let event = events().first().ok_or("hatch policy")?;
        let delay = i64::from(event.hatch.delay_ms);
        assert_eq!(event.ready_at(100), Some(100 + delay));
        assert_eq!(event.ready_at(-1), None);
        assert_eq!(event.ready_at(i64::MAX), None);
        Ok(())
    }
}
