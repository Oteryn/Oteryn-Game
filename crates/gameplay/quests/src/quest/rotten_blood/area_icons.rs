//! Crystal201189f monster_onthink_area_icons.lua120-174 persistent player KV.
use crate::quest::QuestStateCatalogue;
use crate::quest::mechanic_tables::{self, List};
use crate::quest::native_facts::facts;

// Rotten Blood Quest/Spoiler, curid 102953, oldid 1107075, Rotten Charges.
facts! {
    "../../../../../../content/quests/native-facts/area-icons.json",
    pub QUEST: text,
    pub PREFIX: text,
    pub AREA_STEP_SECONDS: u64,
    pub SPECTATOR_RANGE_TILES: u16,
    pub PARTY_CACHE_SECONDS: u64,
    pub AREA_MAX_COUNT: u8,
    pub CROSS_TRIGGER_COUNT: u8,
    pub CROSS_DAMAGE_MIN: u32,
    pub CROSS_DAMAGE_MAX: u32,
    HAZARD: text,
    UPPER_LEFT: text,
    LOWER_LEFT: text,
    HAZARD_SECONDS: i64,
    LOWER_SECONDS: i64,
    MIN_FLOOR: i16,
    MAX_FLOOR: i16,
    WEST: i32,
    UPPER_EAST: i32,
    UPPER_NORTH: i32,
    UPPER_SOUTH: i32,
    LOWER_EAST: i32,
    LOWER_NORTH: i32,
    LOWER_SOUTH: i32,
}

pub const TRACKS: [&str; 3] = [HAZARD, UPPER_LEFT, LOWER_LEFT];
const _: () = assert!(HAZARD_SECONDS >= 0 && LOWER_SECONDS >= 0);
pub const HAZARD_REFRESH_SECONDS: u64 = HAZARD_SECONDS as u64;
pub const CROSS_STEP_SECONDS: u64 = LOWER_SECONDS as u64;
pub const SECONDS: [i64; 3] = [HAZARD_SECONDS, AREA_STEP_SECONDS as i64, LOWER_SECONDS];

pub fn minions() -> &'static [&'static str] {
    mechanic_tables::get().list(List::RottenAreaMinions)
}

pub fn in_upper_left_source_cell(x: i32, y: i32, floor: i16) -> bool {
    (MIN_FLOOR..=MAX_FLOOR).contains(&floor)
        && (WEST..=UPPER_EAST).contains(&x)
        && (UPPER_NORTH..=UPPER_SOUTH).contains(&y)
}
pub fn in_lower_left_source_cell(x: i32, y: i32, floor: i16) -> bool {
    (MIN_FLOOR..=MAX_FLOOR).contains(&floor)
        && (WEST..=LOWER_EAST).contains(&x)
        && (LOWER_NORTH..=LOWER_SOUTH).contains(&y)
}

pub fn transition(mask: u8) -> Option<String> {
    (1..=7).contains(&mask).then(|| format!("{PREFIX}{mask}"))
}
pub(crate) fn extend(catalogue: QuestStateCatalogue) -> Result<QuestStateCatalogue, String> {
    use crate::quest::{
        QuestComparison, QuestEffect, QuestEffectKind, QuestTrack, QuestTransition,
    };
    let mut tracks = catalogue.tracks.into_values().collect::<Vec<_>>();
    let mut transitions = catalogue.transitions.into_values().collect::<Vec<_>>();
    for key in TRACKS {
        if tracks.iter().any(|track| track.key == key) {
            return Err(format!("duplicate Rotten area clock {key}"));
        }
        tracks.push(QuestTrack {
            key: key.into(),
            quest: QUEST.into(),
            initial: 0,
            min: 0,
            max: i64::MAX,
        });
    }
    for mask in 1..=7_u8 {
        let key = transition(mask).ok_or("closed source clock mask")?;
        if transitions.iter().any(|transition| transition.key == key) {
            return Err(format!("duplicate Rotten area source transition {key}"));
        }
        transitions.push(QuestTransition {
            world_change: None,
            key,
            quest: QUEST.into(),
            effects: TRACKS
                .iter()
                .enumerate()
                .filter(|(index, _)| mask & (1 << index) != 0)
                .map(|(index, track)| QuestEffect {
                    track: (*track).into(),
                    from: QuestComparison::ElapsedAtLeast(SECONDS[index]),
                    effect: QuestEffectKind::SetNow,
                })
                .collect(),
            completes: false,
            experience: None,
        });
    }
    QuestStateCatalogue::new(catalogue.content_revision, tracks, transitions)
        .map_err(|error| format!("{error:?}"))
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::quest::{QuestComparison, QuestEffectKind};
    #[test]
    fn srx3_rotten_area_three_persistent_kv_clocks_use_exact_database_time_thresholds()
    -> Result<(), String> {
        assert_eq!(SECONDS, [8, 20, 1]);
        assert_eq!((HAZARD_REFRESH_SECONDS, CROSS_STEP_SECONDS), (8, 1));
        let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
            .map_err(|e| format!("{e:?}"))?;
        let catalogue = loaded.catalogue();
        for track in TRACKS {
            let actual = catalogue
                .track(track)
                .ok_or_else(|| format!("missing persistent donor KV {track}"))?;
            assert_eq!(actual.quest, QUEST);
        }
        for mask in 1..=7 {
            let key = transition(mask).ok_or("closed due mask")?;
            let actual = catalogue
                .transition(&key)
                .ok_or_else(|| format!("missing exact source due mask {mask}"))?;
            assert_eq!(actual.quest, QUEST);
            assert_eq!(actual.effects.len(), mask.count_ones() as usize);
            for (index, track) in TRACKS.into_iter().enumerate() {
                let actual = actual.effects.iter().find(|effect| effect.track == track);
                if mask & (1 << index) == 0 {
                    assert!(actual.is_none());
                    continue;
                }
                let actual = actual.ok_or("missing due timestamp")?;
                assert_eq!(actual.from, QuestComparison::ElapsedAtLeast(SECONDS[index]));
                assert_eq!(actual.effect, QuestEffectKind::SetNow);
            }
        }
        assert!(transition(0).is_none());
        assert!(transition(8).is_none());
        Ok(())
    }
}
