//! Run the authored command transitions in both orders. The last event may be
//! a visit, an item use or a native kill.
use crate::quest::{QuestStateCatalogue, grave_danger::*, loader};
use std::collections::BTreeMap;

fn commit(
    catalogue: &QuestStateCatalogue,
    tracks: &mut BTreeMap<String, i64>,
    key: &str,
) -> Result<(), String> {
    let transition = catalogue.transition(key).ok_or_else(|| key.to_owned())?;
    for change in catalogue
        .evaluate(transition, tracks, 1)
        .map_err(|e| format!("{key} {e:?}"))?
    {
        tracks.insert(change.track, change.after);
    }
    Ok(())
}

#[test]
fn grave_danger_last_distinct_grave_promotes_once() -> Result<(), String> {
    let loaded = loader::load_embedded_quest_state("content-1").map_err(|e| format!("{e:?}"))?;
    let catalogue = loaded.catalogue();
    let mut keys = [
        "oteryn:quest-death/questpc7-grave-knight-duke_krule",
        "oteryn:quest-callback/grave-danger/sanctify/ankrahmun",
        "oteryn:quest-death/questpc7-grave-knight-sir_baeloc",
        "oteryn:quest-callback/grave-danger/visit/ice_islands",
        "oteryn:quest-callback/grave-danger/sanctify/kilmaresh",
        "oteryn:quest-death/questpc7-grave-knight-earl_osam",
        "oteryn:quest-callback/grave-danger/visit/orclands",
        "oteryn:quest-death/questpc7-grave-knight-lord_azaram",
        "oteryn:quest-callback/grave-danger/visit/vengoth",
        "oteryn:quest-death/questpc7-grave-knight-count_vlarkorth",
        "oteryn:quest-callback/grave-danger/visit/femor_hills",
        "oteryn:quest-callback/grave-danger/sanctify/dark_cathedral",
    ];
    for _ in 0..keys.len() {
        let mut tracks = BTreeMap::new();
        commit(catalogue, &mut tracks, START)?;
        commit(
            catalogue,
            &mut tracks,
            "oteryn:quest-death/questpc7-grave-gaffir",
        )?;
        for key in keys {
            assert_eq!(tracks[QUESTLINE], 1);
            assert!(commit(catalogue, &mut tracks, ACCESS).is_err());
            commit(catalogue, &mut tracks, key)?;
            assert!(commit(catalogue, &mut tracks, key).is_err());
        }
        assert_eq!(tracks[QUESTLINE], 2);
        assert_eq!(
            tracks
                .iter()
                .filter(|(k, v)| k.contains("/graves/") && **v == 2)
                .count(),
            12
        );
        assert_ne!(tracks.get(DOOR), Some(&1));
        commit(catalogue, &mut tracks, ACCESS)?;
        assert_eq!(tracks[DOOR], 1);
        keys.rotate_left(1);
    }
    Ok(())
}

#[test]
fn grave_danger_survey_cannot_advance_after_jack() -> Result<(), String> {
    let loaded = loader::load_embedded_quest_state("content-1").map_err(|e| format!("{e:?}"))?;
    let catalogue = loaded.catalogue();
    let mut tracks = BTreeMap::new();
    commit(catalogue, &mut tracks, START)?;
    assert!(
        commit(
            catalogue,
            &mut tracks,
            "oteryn:quest-callback/questpc7-grave-entry"
        )
        .is_err()
    );
    for index in 0..12 {
        let key = format!("oteryn:quest-callback/questpc7-grave-survey-{index}");
        let transition = catalogue.transition(&key).ok_or(&key)?;
        for effect in &transition.effects {
            if effect.track != QUESTLINE
                && let crate::quest::QuestComparison::Between(minimum, _) = effect.from
            {
                tracks.insert(effect.track.clone(), minimum);
            }
        }
        assert!(commit(catalogue, &mut tracks, &key).is_err(), "{key}");
    }
    Ok(())
}

#[test]
fn grave_danger_zelos_after_jacks_door() -> Result<(), String> {
    let loaded = loader::load_embedded_quest_state("content-1").map_err(|e| format!("{e:?}"))?;
    let catalogue = loaded.catalogue();
    let mut tracks = BTreeMap::from([(QUESTLINE.to_owned(), 2)]);
    let kill = "oteryn:quest-death/questpc7-grave-reported-king_zelos";
    assert!(commit(catalogue, &mut tracks, kill).is_err());
    commit(catalogue, &mut tracks, ACCESS)?;
    commit(catalogue, &mut tracks, kill)?;
    assert_eq!(tracks[QUESTLINE], 4);
    assert!(commit(catalogue, &mut tracks, kill).is_err());
    Ok(())
}
