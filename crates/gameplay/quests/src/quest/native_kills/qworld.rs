//! Authored personal death stages reuse the native counter and world predicate owners.
use super::Counter;
use crate::quest::QuestTrack;
use std::sync::OnceLock;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields, bound(deserialize = "'de: 'static"))]
struct Document {
    schema: u32,
    objectives: Vec<Counter>,
    sources: Vec<String>,
}

pub(super) fn counters() -> Result<&'static [Counter], String> {
    static DOCUMENT: OnceLock<Result<Vec<Counter>, String>> = OnceLock::new();
    DOCUMENT
        .get_or_init(|| {
            let mut counters = Vec::new();
            for source in [
                include_str!("../../../../../../content/quests/native-death-objectives.json"),
                include_str!("../../../../../../content/quests/iceberg-raid-death-objectives.json"),
            ] {
                let document: Document =
                    serde_json::from_str(source).map_err(|error| error.to_string())?;
                if document.schema != 1
                    || document.objectives.len() > 32
                    || document.sources.is_empty()
                    || document.objectives.iter().any(|counter| {
                        counter.maximum <= 0
                            || counter.maximum > 10_000
                            || [
                                counter.transition,
                                counter.creature,
                                counter.quest,
                                counter.track,
                                counter.gate,
                            ]
                            .iter()
                            .any(|key| !crate::quest::valid_quest_key(key))
                            || !counter.world_change.is_some_and(|change| {
                                matches!(change, "fury_gates" | "grimvale")
                                    || (change.starts_with("raid:")
                                        && super::super::world_requirement_key::valid(change))
                            })
                    })
                {
                    return Err("invalid authored world-death objectives".into());
                }
                counters.extend(document.objectives);
            }
            Ok(counters)
        })
        .as_ref()
        .map(Vec::as_slice)
        .map_err(Clone::clone)
}

pub(super) fn extend_tracks(tracks: &mut Vec<QuestTrack>) -> Result<(), String> {
    for counter in counters()? {
        for (key, max) in [(counter.gate, 1), (counter.track, counter.maximum)] {
            let expected = QuestTrack {
                key: key.into(),
                quest: counter.quest.into(),
                initial: 0,
                min: 0,
                max,
            };
            if let Some(track) = tracks.iter().find(|track| track.key == key) {
                if track != &expected {
                    return Err(format!("native world-death track conflict: {key}"));
                }
            } else {
                tracks.push(expected);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn iceberg_raid_journey_uses_the_existing_quest_reducer() -> Result<(), String> {
    const PREFIX: &str = "oteryn:quest-callback/m01b/chakoya-iceberg-mini-world-change/";
    const RAID: &str = "raid:porthope.chakoya_iceberg";
    let state = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = state.catalogue();
    let callback = |suffix: &str| {
        let prefix = if matches!(suffix, "s1/entry" | "s3/entry") {
            PREFIX
        } else {
            "oteryn:quest-callback/q115/chakoya-iceberg/"
        };
        catalogue
            .transition(&format!("{prefix}{suffix}"))
            .ok_or_else(|| format!("missing iceberg stage {suffix}"))
    };
    let survey = callback("s1/entry")?;
    let crossing = callback("s2/crossing")?;
    let chamber = callback("s3/entry")?;
    let finish = callback("s4/record-patrol")?;
    assert_eq!(crossing.world_change.as_deref(), Some(RAID));
    assert!(finish.completes);
    assert_eq!(finish.experience, Some(500));
    let mut tracks = std::collections::BTreeMap::new();
    assert!(catalogue.evaluate(crossing, &tracks, 0).is_err());
    assert!(catalogue.evaluate(finish, &tracks, 0).is_err());
    let deaths: Vec<_> = counters()?
        .iter()
        .filter(|counter| counter.world_change == Some(RAID))
        .map(|counter| {
            catalogue
                .transition(counter.transition)
                .ok_or(counter.transition)
        })
        .collect::<Result<_, _>>()?;
    assert_eq!(deaths.len(), 3);
    for death in &deaths {
        assert!(catalogue.evaluate(death, &tracks, 0).is_err());
    }
    for transition in [survey, crossing].into_iter().chain(deaths.iter().copied()) {
        assert!(catalogue.evaluate(chamber, &tracks, 0).is_err());
        let changes = catalogue
            .evaluate(transition, &tracks, 0)
            .map_err(|error| format!("{error:?}"))?;
        tracks.extend(
            changes
                .into_iter()
                .map(|change| (change.track, change.after)),
        );
    }
    assert!(catalogue.evaluate(deaths[0], &tracks, 0).is_err());
    for transition in [chamber, finish] {
        let changes = catalogue
            .evaluate(transition, &tracks, 0)
            .map_err(|error| format!("{error:?}"))?;
        tracks.extend(
            changes
                .into_iter()
                .map(|change| (change.track, change.after)),
        );
    }
    assert!(catalogue.evaluate(finish, &tracks, 0).is_err());
    Ok(())
}
