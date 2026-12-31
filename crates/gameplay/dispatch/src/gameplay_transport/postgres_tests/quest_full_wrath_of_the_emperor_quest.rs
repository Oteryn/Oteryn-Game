//! Phantom Army acceptance is source-only. Do not import a battlefield save to bypass it.
use super::fixture::{Harness, debug, id};
use super::grizzly_npc_fixtures::wire::talk_refused;
use super::m39_bone_journey_fixtures::carried;
use super::quest_world_callbacks_fixtures::{input_item, npc_scenario};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_gameplay_quests::quest::reward_callbacks::{self, RewardCallback};
use oteryn_gameplay_quests::quest::world_callbacks::{Offering, Position};
use oteryn_gameplay_quests::quest::{QuestRefusal, QuestStateCatalogue};
use std::time::Instant;

const NAME: &str = "wrath_zalamon_prerequisite_and_crate";
const START: &str = "oteryn:quest-reward/chosen/wrath/start";
const CRATE: &str = "oteryn:quest-reward/chosen/wrath/crate";

fn callback(key: &str) -> TestResult<&'static RewardCallback> {
    reward_callbacks::embedded_callbacks()?
        .iter()
        .find(|row| row.key == key)
        .ok_or_else(|| key.into())
}

fn position() -> TestResult<Position> {
    let placement = super::npc_placement_fixtures::published(&callback(START)?.npc)?
        .ok_or("Zalamon placement")?;
    let cell = |key: &str| placement["cell"][key].as_i64().ok_or("NPC cell");
    Ok(Position {
        x: cell("x")?.try_into()?,
        y: cell("y")?.try_into()?,
        floor: (-cell("floor")?).try_into()?,
    })
}

#[test]
fn wrath_zalamon_prerequisite_and_crate() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    assert!(!admin.is_empty());
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
            npc_scenario(position()?, |owner, admitted, h| {
                Box::pin(exercise(owner, admitted, h))
            })?;
            // Separate fresh characters at the cellar, never a continuation of Zalamon's save.
            // Exercise every chest's exact mint, cold replay and refused second claim.
            let quest = callback(START)?
                .quest
                .strip_prefix("oteryn:quest.")
                .ok_or("quest slug")?;
            super::quest_catalogue_chests_fixtures::phase_a_cohort(&[quest])
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let start = callback(START)?;
    let recipe = callback(CRATE)?;
    let at = position()?;
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[3],
        )
        .ok_or("NPC capability")?;
    let npc = super::questpc8_wrath_opening_fixtures::install(owner, admitted, &start.npc).await?;
    super::questpc8_mystery_geometry_fixtures::arrive(
        owner,
        admitted,
        crate::map::overlay::TilePos {
            x: at.x - 1,
            y: at.y,
            floor: at.floor,
        },
    )
    .await?;
    let [nails, wood] = recipe.take.as_slice() else {
        return Err("crate materials".into());
    };
    assert_eq!(
        (nails.item.as_str(), nails.count),
        ("oteryn:item.tibia.i953", 3)
    );
    assert_eq!(
        (wood.item.as_str(), wood.count),
        ("oteryn:item.tibia.i5901", 1)
    );
    let reward = recipe.give.as_ref().ok_or("marked crate")?;
    assert_eq!(
        (reward.item.as_str(), reward.count),
        ("oteryn:item.tibia.i11328", 1)
    );
    for (occurrence, material) in [(810, nails), (811, wood)] {
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|()| "quest fence")?
            .ok_or("quest fence")?;
        input_item(
            owner,
            fence.item_fence(),
            &Offering {
                position: at,
                item: material.item.clone(),
                count: material.count,
            },
            occurrence,
            true,
        )
        .await?;
    }
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    for (command, row) in [(1, start), (3, recipe), (5, recipe)] {
        let word = row.keywords.first().ok_or("NPC keyword")?;
        talk_refused(
            owner,
            admitted,
            npc,
            &[(command, "hi"), (command + 1, word)],
        )
        .await?;
        let untouched: bool = sqlx::query_scalar(
            "SELECT NOT EXISTS(SELECT FROM game_character_quest_states
                WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2)
             AND NOT EXISTS(SELECT FROM game_character_quest_tracks
                WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2)",
        )
        .bind(id(41).as_slice())
        .bind(&start.quest)
        .fetch_one(&h.pool)
        .await?;
        assert!(untouched);
        assert_eq!(carried(h, 953).await?, i64::from(nails.count));
        assert_eq!(carried(h, 5901).await?, i64::from(wood.count));
        assert_eq!(carried(h, 11328).await?, 0);
    }
    eprintln!("POSTGRES_WRATH_PREREQUISITE_AND_PREMATURE_CRATE_REFUSED");
    let catalogue = owner.quest_catalogue.as_ref().ok_or("quest catalogue")?;
    opening_rules(catalogue, start)?;
    sceptre_rules(catalogue)?;
    reward_rules(catalogue)
}

// Evaluate the post-prerequisite rules only. No player state or receipts are created here.
fn opening_rules(catalogue: &QuestStateCatalogue, start: &RewardCallback) -> TestResult {
    let [children] = start.requires.as_slice() else {
        return Err("Children requirement".into());
    };
    assert!(
        children
            .track
            .ends_with("/children_of_the_revolution/questline")
    );
    assert_eq!((children.minimum, children.maximum), (21, 21));
    let mut tracks = std::collections::BTreeMap::from([(children.track.clone(), children.minimum)]);
    let build = catalogue.transition(CRATE).ok_or("build")?;
    assert_eq!(
        catalogue.evaluate(build, &tracks, 0),
        Err(QuestRefusal::StageMismatch)
    );
    for (transition, stage) in [(catalogue.transition(START).ok_or("start")?, 1), (build, 2)] {
        for change in catalogue.evaluate(transition, &tracks, 0).map_err(debug)? {
            tracks.insert(change.track, change.after);
        }
        for suffix in ["questline", "mission01"] {
            assert_eq!(
                tracks.get(&format!(
                    "oteryn:quest-progress/quest/u8_6/wrath_of_the_emperor/{suffix}"
                )),
                Some(&stage)
            );
        }
        assert_eq!(
            tracks.get("oteryn:quest-progress/chosen/wrath/stage"),
            Some(&(stage - 1))
        );
    }
    assert_eq!(
        catalogue.evaluate(build, &tracks, 0),
        Err(QuestRefusal::StageMismatch)
    );
    Ok(())
}

// Exercise the catalogue guards independently of the missing Keeper corpse route.
fn sceptre_rules(catalogue: &QuestStateCatalogue) -> TestResult {
    let line = "oteryn:quest-progress/quest/u8_6/wrath_of_the_emperor/questline";
    let mut tracks = std::collections::BTreeMap::from([(line.to_owned(), 9)]);
    let mut advance = |key: &str, stage: i64| -> TestResult {
        let transition = catalogue
            .transition(key)
            .ok_or_else(|| format!("missing {key}"))?;
        for change in catalogue.evaluate(transition, &tracks, 0).map_err(debug)? {
            tracks.insert(change.track, change.after);
        }
        assert_eq!(tracks.get(line), Some(&stage));
        assert_eq!(
            catalogue.evaluate(transition, &tracks, 0),
            Err(QuestRefusal::StageMismatch)
        );
        Ok(())
    };
    advance("oteryn:quest-reward/wrath-city/sceptre-briefing", 10)?;
    for (priest, part) in [(1, 11368), (2, 11369), (3, 11370)] {
        let row = callback(&format!(
            "oteryn:quest-reward/wrath-city/priest-{priest}-purchase"
        ))?;
        let fee = row.fee.as_ref().ok_or("priest donation")?;
        assert_eq!((fee.gold, fee.include_bank), (5000, true));
        let reward = row.give.as_ref().ok_or("sceptre part")?;
        assert_eq!(reward.item, format!("oteryn:item.tibia.i{part}"));
        assert_eq!(reward.count, 1);
        advance(&row.key, 10)?;
    }
    advance("oteryn:quest-callback/wrath-sceptre-altar", 11)?;
    advance("oteryn:quest-reward/wrath-city/sceptre-report", 12)
}

// Isolate the final dialogue guards from the unplayable middle of the quest.
fn reward_rules(catalogue: &QuestStateCatalogue) -> TestResult {
    let line = "oteryn:quest-progress/quest/u8_6/wrath_of_the_emperor/questline";
    let mission = "oteryn:quest-progress/quest/u8_6/wrath_of_the_emperor/mission12";
    let mut tracks = std::collections::BTreeMap::from([
        (line.to_owned(), 31),
        (
            "oteryn:quest-progress/quest/u8_6/wrath_of_the_emperor/mission11".into(),
            2,
        ),
    ]);
    let report = "oteryn:quest-reward/chosen/wrath/payback-report";
    let offer = "oteryn:quest-reward/wrath-city/izsh-offer";
    let confirm = "oteryn:quest-reward/wrath-city/izsh-confirm";
    let transition = |key: &str| {
        catalogue
            .transition(key)
            .ok_or_else(|| format!("missing {key}"))
    };
    assert_eq!(
        catalogue.evaluate(transition(report)?, &tracks, 0),
        Err(QuestRefusal::StageMismatch),
        "a kill without the sceptre deathblow cannot unlock Izsh"
    );
    let offered = reward_callbacks::offered_rows(catalogue)?;
    for key in [report, offer, confirm] {
        assert!(offered.iter().any(|row| row.key == key), "{key}");
    }
    assert_eq!(callback(offer)?.next_topic, callback(confirm)?.topic);
    assert_ne!(callback(confirm)?.topic, 0);
    for (key, stage) in [
        ("oteryn:quest-reward/wrath-city/deathblow", 32),
        (report, 33),
        (offer, 33),
        (confirm, 34),
    ] {
        for change in catalogue
            .evaluate(transition(key)?, &tracks, 0)
            .map_err(debug)?
        {
            tracks.insert(change.track, change.after);
        }
        assert_eq!(tracks.get(line), Some(&stage));
    }
    assert_eq!(tracks.get(mission), Some(&0));
    let wardrobe = transition("oteryn:quest-callback/l1-wayfarer-wardrobe")?;
    for change in catalogue.evaluate(wardrobe, &tracks, 0).map_err(debug)? {
        tracks.insert(change.track, change.after);
    }
    assert_eq!(tracks.get(mission), Some(&1));
    for key in [confirm, wardrobe.key.as_str()] {
        assert_eq!(
            catalogue.evaluate(transition(key)?, &tracks, 0),
            Err(QuestRefusal::StageMismatch)
        );
    }
    Ok(())
}
