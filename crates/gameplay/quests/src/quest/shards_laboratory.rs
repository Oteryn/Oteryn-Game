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

pub const QUEST: &str = "oteryn:quest.authored.shards_of_a_broken_moon_quest";
pub const MAGNOLIA_ROPE: &str = "oteryn:quest-callback/authored-shards/magnolia-rope";
pub const MAGNOLIA_SHAFT: Position = Position {
    x: 33929,
    y: 32745,
    floor: -9,
};
pub const MAGNOLIA_SHAFT_APPEARANCE: u16 = 12935;
pub const STORY: &str = "oteryn:quest-progress/authored/shards-of-a-broken-moon/story";
pub const DAY: &str = "oteryn:quest-progress/authored/shards-of-a-broken-moon/crystal-day";
pub const INPUT: &str = "oteryn:quest-progress/authored/shards-of-a-broken-moon/crystal-input";
pub const ENTERED: &str =
    "oteryn:quest-progress/authored/shards-of-a-broken-moon/laboratory-entered";
pub const TRACKS: [&str; 4] = [STORY, DAY, INPUT, ENTERED];
const SOURCE: &str = "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/world/15.30/asura_sanctuary_1530.otbm";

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
    let (x, y) = match presence.appearance {
        54572 => (33868, 32676),
        54573 => (33868, 32664),
        54574 => (33880, 32664),
        54575 => (33880, 32676),
        _ => return false,
    };
    let here = Position { x, y, floor: -9 };
    callback.quest == QUEST
        && callback.trigger == Trigger::Use
        && callback.requires_world_admission
        && !callback.reversible
        && presence.position == here
        && callback.selector.native.as_ref().is_some_and(|source| {
            source.position == here && source.appearance == 54637 && source.ordinal == 0
        })
        && callback.item_on_target.as_ref().is_some_and(|flask| {
            flask.selected_instance && flask.item == "oteryn:item.tibia.i54566"
        })
}

const NORTH_HALL: Position = Position {
    x: 33874,
    y: 32685,
    floor: -9,
};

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
        let (name, x, y, appearance) = match self {
            Self::Read => ("crystal-plinth", 33881, 32685, 54515),
            Self::Red => ("red-crystal", 33878, 32685, 54481),
            Self::Turquoise => ("turquoise-crystal", 33880, 32685, 54626),
            Self::Violet => ("violet-crystal", 33877, 32687, 54627),
            Self::Enter => ("sealed-laboratory-door", 33874, 32686, 54613),
        };
        (name, Position { x, y, floor: -9 }, appearance)
    }

    pub fn accepts(self, callback: &Callback) -> bool {
        let (name, position, appearance) = self.binding();
        let ranges = [(10, 17), (-1, i64::from(i32::MAX)), (0, 3), (0, 1)];
        callback.quest == QUEST
            && callback
                .key
                .strip_prefix("oteryn:quest-callback/authored-shards/")
                == Some(name)
            && callback.trigger == Trigger::Use
            && callback.selector.position == Some(position)
            && callback.selector.appearance == Some(appearance)
            && callback.selector.ordinal.is_none()
            && callback.selector.native.as_ref().is_some_and(|selector| {
                selector.position == position
                    && selector.appearance == appearance
                    && selector.ordinal == 1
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
        if !(10..=16).contains(&story) || !(0..=3).contains(&count) {
            return Err(QuestRefusal::StageMismatch);
        }
        match self {
            Self::Read => Ok([
                story,
                today,
                if today == read_day { count } else { 0 },
                entered,
            ]),
            Self::Enter if today == read_day && count == 3 => Ok([story, read_day, count, 1]),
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
            3 => Some("The crystals are in harmony. The laboratory door will open.".into()),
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
