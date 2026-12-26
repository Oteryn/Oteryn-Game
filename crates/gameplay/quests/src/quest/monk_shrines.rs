//! The mainland pilgrimage reads its ten authoritative flags, never the donor counter.

use std::collections::BTreeMap;

crate::quest::native_facts::objects::facts!("monk-shrines.json",
    quest: &'static str => text,
    start_track: &'static str => text,
    pilgrimage_track: &'static str => text,
    final_track: &'static str => text,
    invite: &'static str => text,
    start: &'static str => text,
    finish: &'static str => text,
    count_track: &'static str => text,
    flag_prefix: &'static str => text,
    names: [&'static str; 10] => texts,
    offensive_start: usize => usize,
    offensive_end: usize => usize,
    final_shrine: &'static str => text,
    invitation: [i64; 3] => stages,
    acceptance: [i64; 3] => stages,
    pilgrimage: [i64; 3] => stages,
    completion: [i64; 3] => stages,
    required_flag: [i64; 3] => stages,
    report: [i64; 3] => stages,
);

const _: () =
    assert!(FACTS.offensive_start <= FACTS.offensive_end && FACTS.offensive_end <= NAMES.len());

pub const QUEST: &str = FACTS.quest;
pub const START_TRACK: &str = FACTS.start_track;
pub const PILGRIMAGE_TRACK: &str = FACTS.pilgrimage_track;
pub const FINAL_TRACK: &str = FACTS.final_track;
pub const INVITE: &str = FACTS.invite;
pub const START: &str = FACTS.start;
pub const FINISH: &str = FACTS.finish;

fn parse_final_points(text: &str) -> Option<u32> {
    #[derive(serde::Deserialize)]
    struct Rewards {
        final_promotion_points: u32,
    }
    let data: Rewards = serde_json::from_str(text).ok()?;
    Some(data.final_promotion_points)
}

/// The final reward is derived by the Wheel owner from the once-only report flag.
pub fn final_points() -> Option<u32> {
    static POINTS: std::sync::OnceLock<Option<u32>> = std::sync::OnceLock::new();
    *POINTS.get_or_init(|| {
        parse_final_points(include_str!(
            "../../../../../content/quests/monk-pilgrimage.json"
        ))
    })
}

pub(super) fn extend(
    catalogue: super::QuestStateCatalogue,
) -> Result<super::QuestStateCatalogue, String> {
    use super::{QuestComparison, QuestEffect, QuestEffectKind, QuestTrack, QuestTransition};
    let mut tracks: Vec<_> = catalogue.tracks.values().cloned().collect();
    tracks.push(QuestTrack {
        key: FINAL_TRACK.into(),
        quest: QUEST.into(),
        initial: FACTS.report[0],
        min: FACTS.report[0],
        max: FACTS.report[2],
    });
    let mut transitions: Vec<_> = catalogue.transitions.values().cloned().collect();
    let effect = |key: &str, [low, high, set]: [i64; 3]| QuestEffect {
        track: key.into(),
        from: QuestComparison::Between(low, high),
        effect: QuestEffectKind::Set(set),
    };
    for (key, effects, completes) in [
        (INVITE, vec![effect(START_TRACK, FACTS.invitation)], false),
        (
            START,
            vec![
                effect(START_TRACK, FACTS.acceptance),
                effect(PILGRIMAGE_TRACK, FACTS.pilgrimage),
            ],
            false,
        ),
        (
            FINISH,
            vec![
                effect(PILGRIMAGE_TRACK, FACTS.completion),
                effect(FINAL_TRACK, FACTS.report),
                effect(
                    &format!("{FLAG_PREFIX}{}", FACTS.final_shrine),
                    FACTS.required_flag,
                ),
            ],
            true,
        ),
    ] {
        transitions.push(QuestTransition {
            world_change: None,
            key: key.into(),
            quest: QUEST.into(),
            effects,
            completes,
            experience: None,
        });
    }
    super::QuestStateCatalogue::new(catalogue.content_revision, tracks, transitions)
        .map_err(|e| format!("{e:?}"))
}

pub const COUNT_TRACK: &str = FACTS.count_track;
pub const FLAG_PREFIX: &str = FACTS.flag_prefix;
pub const NAMES: [&str; 10] = FACTS.names;

/// Only exact completed flags count. The legacy counter is never evidence of completion.
#[must_use]
pub fn completed_count(tracks: &BTreeMap<String, i64>) -> i64 {
    NAMES
        .iter()
        .map(|name| {
            i64::from(tracks.get(&format!("{FLAG_PREFIX}{name}")) == Some(&FACTS.required_flag[0]))
        })
        .sum()
}

/// Only Respect through Power grant the offensive bonus.
#[must_use]
pub fn offensive_count(tracks: &BTreeMap<String, i64>) -> u8 {
    NAMES[FACTS.offensive_start..FACTS.offensive_end]
        .iter()
        .fold(0, |count, name| {
            count
                + u8::from(
                    tracks.get(&format!("{FLAG_PREFIX}{name}")) == Some(&FACTS.required_flag[0]),
                )
        })
}

/// Overlay the compatibility counter on a coherent owner read or committed session copy.
pub fn derive_count(tracks: &mut BTreeMap<String, i64>) {
    if tracks.contains_key(COUNT_TRACK) || tracks.keys().any(|key| key.starts_with(FLAG_PREFIX)) {
        tracks.insert(COUNT_TRACK.into(), completed_count(tracks));
    }
}

#[cfg(test)]
#[path = "monk_shrines_tests.rs"]
mod tests;
