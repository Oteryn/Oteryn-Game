//! The Cyclopedia tracker window: what the character follows, and a creature picked by its name.
use super::{fits, pick, press, press_own, shows};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::{
        feature_forms::shown_lines,
        live_client_tests::batch17_script::{Answer, Played, fault},
        species::species_names,
    },
};
use crate::play::FeatureForm;
use oteryn_client_runtime::cyclopedia_tracker::{
    CAPABILITY_CYCLOPEDIA_TRACKER_V1, COMMAND_TYPE_BESTIARY_TRACKER,
    COMMAND_TYPE_BOSSTIARY_TRACKER, TrackerAction, TrackerEntry, TrackerRequest, TrackerSnapshot,
    decode_request, encode_request, encode_snapshot,
};

const RAT: &str = "oteryn:creature.rat";

#[test]
fn a_creature_is_followed_and_left_by_its_name() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut followed = vec![RAT.to_owned()];
            let mut played = Played::new(
                size,
                &[6, CAPABILITY_CYCLOPEDIA_TRACKER_V1],
                &[],
                move |kind, payload| {
                    let boss = kind == COMMAND_TYPE_BOSSTIARY_TRACKER;
                    if !boss && kind != COMMAND_TYPE_BESTIARY_TRACKER {
                        return Ok(Answer::reject(Vec::new()));
                    }
                    if let TrackerRequest::Change {
                        action,
                        creature_key,
                    } = decode_request(payload).ok_or("the request")?
                    {
                        followed.retain(|key| *key != creature_key);
                        if action == TrackerAction::Add {
                            followed.push(creature_key);
                        }
                    }
                    let entry = |key: &String| TrackerEntry {
                        creature_key: key.clone(),
                        kill_count: 4,
                        thresholds: [10, 100, 250],
                        completed: false,
                    };
                    let entries = followed.iter().filter(|_| !boss).map(entry).collect();
                    encode_snapshot(&TrackerSnapshot { boss, entries })
                        .map(Answer::accept)
                        .ok_or_else(|| fault("no snapshot"))
                },
            )?;
            let kind = COMMAND_TYPE_BESTIARY_TRACKER;
            // The window has no key until the player gives it one.
            let link = played.client.link()?;
            let form = FeatureForm::all()
                .iter()
                .find(|form| form.title(link) == "Cyclopedia tracker")
                .ok_or("no tracker form")?;
            link.bevy_feature_form_open(*form);
            shows(&mut played.client, &["Refresh to load what you follow"])?;
            fits(&mut played.client, 380.)?;
            press(&mut played.client, "Refresh")?;
            assert!(played.sent(kind)?.is_empty());
            shows(&mut played.client, &["Rat | 4 / 250"])?;

            // The first creature below the followed ones.
            let lines = shown_lines(played.client.app.world());
            let name = lines
                .iter()
                .find_map(|line| line.strip_suffix(" | "))
                .ok_or("no other creature")?
                .to_owned();
            let key = species_names()
                .find_map(|(key, known)| (known == name).then_some(key))
                .ok_or("an unknown creature")?;
            let change = |action| {
                encode_request(&TrackerRequest::Change {
                    action,
                    creature_key: key.to_owned(),
                })
            };
            pick(&mut played.client, &name)?;
            press(&mut played.client, "Add")?;
            assert_eq!(Some(played.sent(kind)?), change(TrackerAction::Add));
            shows(&mut played.client, &[&format!("{name} | 4 / 250")])?;
            // The creature stays picked in its new place.
            press(&mut played.client, "Remove")?;
            assert_eq!(Some(played.sent(kind)?), change(TrackerAction::Remove));
            shows(
                &mut played.client,
                &["Rat | 4 / 250", &format!("{name} | ")],
            )?;

            press_own(&mut played.client, "Bosstiary")?;
            press(&mut played.client, "Refresh")?;
            assert!(played.sent(COMMAND_TYPE_BOSSTIARY_TRACKER)?.is_empty());
        }
        Ok(())
    })
}
