//! Colours match the fixed interactive crystal displays in the lower Citadel.
use std::fmt;

const SECONDS_PER_DAY: i64 = 86_400;
const COLOURS: [Colour; 3] = [Colour::Red, Colour::Turquoise, Colour::Violet];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Colour {
    Red,
    Turquoise,
    Violet,
}

impl fmt::Display for Colour {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output.write_str(match self {
            Self::Red => "red",
            Self::Turquoise => "turquoise",
            Self::Violet => "violet",
        })
    }
}

pub fn day(now: i64) -> Option<i64> {
    (now >= 0).then_some(now / SECONDS_PER_DAY)
}

pub fn order(day: i64) -> Option<[Colour; COLOURS.len()]> {
    let mut colours = COLOURS;
    let draw = usize::try_from(day % 6).ok()?;
    if day < 0 {
        return None;
    }
    colours.rotate_left(draw / 2);
    if draw % 2 == 1 {
        colours.swap(1, 2);
    }
    Some(colours)
}

pub fn advance(now: i64, read_day: i64, progress: i64, pressed: Colour) -> Option<i64> {
    let index = usize::try_from(progress).ok()?;
    if day(now)? != read_day || index >= COLOURS.len() {
        return None;
    }
    Some(if order(read_day)?[index] == pressed {
        progress + 1
    } else {
        0
    })
}

use crate::quest::world_callbacks::{Callback, ItemPresence, Position, Trigger};
use crate::quest::{QuestRefusal, QuestTrackChange};
use serde::{Deserialize, Serialize};

super::const_facts::facts!(include_str!("../../../../../content/quests/shards-laboratory.json"),
    quest: Key,
    magnolia_rope: Key,
    story: Key,
    day: Key,
    input: Key,
    entered: Key,
    source: Key,
    shaft: Position,
    shaft_appearance: u16,
    runes: [(u16,Position); 4],
    plate: u16,
    plate_ordinal: u8,
    flask: Key,
    north_hall: Position,
    prefix: Key,
    ordinal: u8,
    ranges: [(i64,i64); 4],
    read: (Key,Position,u16),
    red: (Key,Position,u16),
    turquoise: (Key,Position,u16),
    violet: (Key,Position,u16),
    enter: (Key,Position,u16),
);

pub const QUEST: &str = DATA.quest;
pub const MAGNOLIA_ROPE: &str = DATA.magnolia_rope;
pub const MAGNOLIA_SHAFT: Position = DATA.shaft;
pub const MAGNOLIA_SHAFT_APPEARANCE: u16 = DATA.shaft_appearance;
pub const STORY: &str = DATA.story;
pub const DAY: &str = DATA.day;
pub const INPUT: &str = DATA.input;
pub const ENTERED: &str = DATA.entered;
pub const TRACKS: [&str; 4] = [STORY, DAY, INPUT, ENTERED];
const SOURCE: &str = DATA.source;

pub fn is_magnolia_escape_shaft(callback: &Callback, at: Position, appearance: u16) -> bool {
    callback.key == MAGNOLIA_ROPE
        && callback.quest == QUEST
        && callback.trigger == Trigger::Use
        && callback.requires_world_admission
        && at == MAGNOLIA_SHAFT
        && appearance == MAGNOLIA_SHAFT_APPEARANCE
        && callback.selector.position == Some(at)
        && callback.selector.appearance == Some(appearance)
        && callback
            .item_on_target
            .as_ref()
            .is_some_and(|rope| rope.selected_instance && rope.reusable)
}

/// The four fixed runes share the selected blessed flask World caller.
pub fn is_seal_rune(callback: &Callback, presence: &ItemPresence) -> bool {
    let Some((_, here)) = DATA
        .runes
        .into_iter()
        .find(|(id, _)| *id == presence.appearance)
    else {
        return false;
    };
    callback.quest == QUEST
        && callback.trigger == Trigger::Use
        && callback.requires_world_admission
        && !callback.reversible
        && presence.position == here
        && callback.selector.native.as_ref().is_some_and(|source| {
            source.position == here
                && source.appearance == DATA.plate
                && source.ordinal == DATA.plate_ordinal
        })
        && callback
            .item_on_target
            .as_ref()
            .is_some_and(|flask| flask.selected_instance && flask.item == DATA.flask)
}

const NORTH_HALL: Position = DATA.north_hall;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Interaction {
    Read,
    Red,
    Turquoise,
    Violet,
    Enter,
}

impl Interaction {
    pub const fn action_code(self) -> u8 {
        match self {
            Self::Read => 0,
            Self::Red => 1,
            Self::Turquoise => 2,
            Self::Violet => 3,
            Self::Enter => 4,
        }
    }

    const fn binding(self) -> (&'static str, Position, u16) {
        match self {
            Self::Read => DATA.read,
            Self::Red => DATA.red,
            Self::Turquoise => DATA.turquoise,
            Self::Violet => DATA.violet,
            Self::Enter => DATA.enter,
        }
    }

    pub fn accepts(self, callback: &Callback) -> bool {
        let (name, position, appearance) = self.binding();
        let ranges = DATA.ranges;
        callback.quest == QUEST
            && callback.key.strip_prefix(DATA.prefix) == Some(name)
            && callback.trigger == Trigger::Use
            && callback.selector.position == Some(position)
            && callback.selector.appearance == Some(appearance)
            && callback.selector.ordinal.is_none()
            && callback.selector.native.as_ref().is_some_and(|selector| {
                selector.position == position
                    && selector.appearance == appearance
                    && selector.ordinal == DATA.ordinal
            })
            && callback.selector.action.is_none()
            && callback.selector.unique.is_none()
            && callback.selector.target_definition.is_none()
            && callback.selector.position_aliases.is_empty()
            && callback.storage.len() == TRACKS.len()
            && TRACKS
                .into_iter()
                .zip(ranges)
                .all(|(track, (minimum, maximum))| {
                    callback.storage.iter().any(|range| {
                        range.track == track
                            && range.preserve
                            && !range.read_only
                            && range.minimum == minimum
                            && range.maximum == maximum
                    })
                })
            && callback.requires_world_admission
            && callback.sources.iter().any(|source| source == SOURCE)
            && callback.teleport == (self == Self::Enter).then_some(NORTH_HALL)
            && !callback.completes
            && !callback.opening_only
            && !callback.reversible
            && callback.passages.is_empty()
            && callback.world_requirements.is_empty()
            && callback.effects.is_empty()
            && callback.lever.is_none()
            && callback.item_on_target.is_none()
            && callback.offerings.is_empty()
    }

    pub fn apply(self, state: [i64; 4], now: i64) -> Result<[i64; 4], QuestRefusal> {
        let [story, read_day, count, entered] = state;
        let today = day(now).ok_or(QuestRefusal::OutOfRange)?;
        if !(DATA.ranges[0].0..DATA.ranges[0].1).contains(&story)
            || !(DATA.ranges[2].0..=DATA.ranges[2].1).contains(&count)
        {
            return Err(QuestRefusal::StageMismatch);
        }
        match self {
            Self::Read => Ok([
                story,
                today,
                if today == read_day { count } else { 0 },
                entered,
            ]),
            Self::Enter if today == read_day && count == DATA.ranges[2].1 => {
                Ok([story, read_day, count, DATA.ranges[3].1])
            }
            Self::Enter => Err(QuestRefusal::StageMismatch),
            press => {
                let pressed = match press {
                    Self::Red => Colour::Red,
                    Self::Turquoise => Colour::Turquoise,
                    Self::Violet => Colour::Violet,
                    Self::Read | Self::Enter => return Err(QuestRefusal::NotSupported),
                };
                let next =
                    advance(now, read_day, count, pressed).ok_or(QuestRefusal::StageMismatch)?;
                Ok([story, today, next, entered])
            }
        }
    }

    pub fn message(self, changes: &[QuestTrackChange]) -> Option<String> {
        let change = |track| changes.iter().find(|change| change.track == track);
        if self == Self::Read {
            let [first, second, third] = order(change(DAY)?.after)?;
            return Some(format!(
                "The plinth reveals the crystal order: {first}, {second}, {third}."
            ));
        }
        if self == Self::Enter {
            return Some("The crystal seal releases the door.".into());
        }
        let count = change(INPUT)?.after;
        match count {
            0 => Some("The crystal order was wrong. Try again from the first crystal.".into()),
            n if n == DATA.ranges[2].1 => {
                Some("The crystals are in harmony. The laboratory door will open.".into())
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quest::{loader, world_callbacks};
    use std::collections::BTreeMap;

    #[test]
    fn the_plinth_requires_the_active_complete_order_and_resets_on_wrong_input()
    -> Result<(), &'static str> {
        let offset = 14_000;
        let now = offset * SECONDS_PER_DAY;
        let colours = order(offset).ok_or("plinth crystal order")?;
        assert_eq!(advance(now, offset, 0, colours[0]), Some(1));
        assert_eq!(advance(now, offset, 1, colours[2]), Some(0));
        assert_eq!(advance(now, offset, 1, colours[1]), Some(2));
        assert_eq!(advance(now, offset, 2, colours[2]), Some(3));
        assert_eq!(advance(now, offset, 3, colours[2]), None);
        assert_eq!(advance(now + SECONDS_PER_DAY, offset, 0, colours[0]), None);
        for day in offset..offset + 6 {
            assert_ne!(order(day), order(day + 1));
        }
        Ok(())
    }

    #[test]
    fn the_native_lab_door_stays_locked_until_the_player_repeats_the_plinth_order()
    -> Result<(), String> {
        let lowered =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let catalogue = lowered.catalogue();
        let callbacks = world_callbacks::load_for(catalogue)?;
        let now = 21_000 * SECONDS_PER_DAY;
        let mut saved = BTreeMap::from([
            (STORY.into(), 10),
            (DAY.into(), -1),
            (INPUT.into(), 0),
            (ENTERED.into(), 0),
        ]);
        for (interaction, accepted) in [
            (Interaction::Enter, false),
            (Interaction::Read, true),
            (Interaction::Red, true),
            (Interaction::Violet, true),
            (Interaction::Enter, false),
            (Interaction::Red, true),
            (Interaction::Turquoise, true),
            (Interaction::Violet, true),
            (Interaction::Enter, true),
        ] {
            let (name, _, _) = interaction.binding();
            let key = format!("oteryn:quest-callback/authored-shards/{name}");
            assert!(callbacks.iter().any(|row| interaction.accepts(row)));
            let transition = catalogue.transition(&key).ok_or(key)?;
            crate::quest::admission_binding::validate_for_catalogue(catalogue, transition, true)?;
            assert!(
                crate::quest::admission_binding::validate_for_catalogue(
                    catalogue, transition, false
                )
                .is_err()
            );
            let outcome = catalogue.evaluate(transition, &saved, now);
            if accepted {
                for change in outcome.map_err(|error| format!("{name}: {error:?}"))? {
                    saved.insert(change.track, change.after);
                }
            } else {
                assert_eq!(outcome, Err(QuestRefusal::StageMismatch), "{name}");
                assert_eq!(saved.get(ENTERED), Some(&0));
            }
        }
        assert_eq!(saved.get(ENTERED), Some(&1));
        Ok(())
    }

    #[test]
    fn only_the_four_native_plates_project_runes_with_the_selected_blessed_flask()
    -> Result<(), String> {
        let state =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let callbacks = world_callbacks::load_for(state.catalogue())?;
        let runes: Vec<_> = callbacks
            .iter()
            .filter(|callback| callback.quest == QUEST)
            .filter_map(|callback| {
                let presence = callback.effects.item_presence.as_ref()?;
                Some((callback, presence))
            })
            .collect();
        assert_eq!(
            runes.len(),
            8,
            "one ordinary and one final use for each plate"
        );
        for (callback, native) in runes {
            assert!(is_seal_rune(callback, native));
            let mut different_plate = native.clone();
            different_plate.position.x += 1;
            assert!(!is_seal_rune(callback, &different_plate));
            let mut carried = callback.clone();
            carried
                .item_on_target
                .as_mut()
                .ok_or("blessed flask")?
                .selected_instance = false;
            assert!(!is_seal_rune(&carried, native));
        }
        Ok(())
    }
}
