use super::*;
use crate::quest::authored_bindings::{RuntimeBindings, Stage, Track, Trigger};
use crate::quest::{QuestStateCatalogue, koshei_amulet, loader};
use std::sync::Arc;

#[path = "disjoint_rewards_tests.rs"]
mod disjoint_rewards;

const START: &str = "oteryn:quest-reward/authored-kills-start";
const TWIN: &str = "oteryn:quest-reward/authored-kills-twin";
const PAIR: &str =
    "reward oteryn:quest-reward/authored-kills-start oteryn:quest-reward/authored-kills-twin\n";

fn fixture() -> Result<Bindings, String> {
    Bindings::parse(include_bytes!("fixtures/talk.json"))
}

/// Another dialogue on the word and topic of the fixture's first stage.
fn talk(bindings: &mut Bindings, key: &str, phase: i64) -> Result<(), String> {
    let mut stage = bindings.quests[0].stages[0].clone();
    stage.key = key.into();
    let Trigger::NpcDialogue { callback, .. } = &mut stage.trigger else {
        return Err("fixture dialogue".into());
    };
    callback.key = key.into();
    callback.storage[0].minimum = phase;
    callback.storage[0].maximum = phase;
    bindings.quests[0].stages.push(stage);
    Ok(())
}

fn compose(bindings: &Bindings) -> Result<Arc<RuntimeBindings>, String> {
    let base = QuestStateCatalogue::empty("content-1").ok_or("revision")?;
    bindings
        .attach(&base)?
        .authored_bindings
        .clone()
        .ok_or_else(|| "nothing was composed".to_owned())
}

fn check(rows: &RuntimeBindings, accepted: &str) -> Result<(), String> {
    refuse_shared_events(&rows.source, &rows.world, &rows.rewards, accepted, &[])
}

#[test]
fn stages_of_one_record_share_a_word_only_on_disjoint_gates() -> Result<(), String> {
    let mut bindings = fixture()?;
    talk(&mut bindings, TWIN, 0)?;
    let rows = compose(&bindings)?;
    let error = check(&rows, "")
        .err()
        .ok_or("one gate for two answers was accepted")?;
    assert!(error.contains(START) && error.contains(TWIN), "{error}");

    let mut bindings = fixture()?;
    talk(&mut bindings, TWIN, 1)?;
    let rows = compose(&bindings)?;
    check(&rows, "")
}

#[test]
fn an_accepted_pair_covers_exactly_its_two_keys() -> Result<(), String> {
    let mut bindings = fixture()?;
    talk(&mut bindings, TWIN, 0)?;
    let mut rows = Arc::unwrap_or_clone(compose(&bindings)?);
    assert_eq!(
        shared_event_lines(&rows.source, &rows.world, &rows.rewards),
        PAIR
    );
    check(&rows, PAIR)?;
    rows.rewards.reverse();
    check(&rows, PAIR)?;

    let third = "oteryn:quest-reward/authored-kills-third";
    talk(&mut bindings, third, 0)?;
    let rows = compose(&bindings)?;
    let error = check(&rows, PAIR).err().ok_or("a third row was accepted")?;
    assert!(error.contains(third), "{error}");

    let other = "oteryn:quest-reward/authored-kills-other";
    let mut swapped = fixture()?;
    talk(&mut swapped, other, 0)?;
    let rows = compose(&swapped)?;
    let error = check(&rows, PAIR)
        .err()
        .ok_or("a swapped key was accepted")?;
    assert!(error.contains(other), "{error}");
    Ok(())
}

#[test]
fn an_accepted_pair_cannot_share_a_mount() -> Result<(), String> {
    let mount = world_callbacks::load()?
        .into_iter()
        .find(|row| row.effects.mount_reward.is_some())
        .ok_or("shared mount row")?;
    let mut bound = mount.clone();
    bound.key = "oteryn:quest-callback/shared-mount-test".into();
    let mut source = fixture()?;
    source.quests[0].stages[0].trigger = Trigger::MapUse {
        callback: Box::new(bound.clone()),
    };
    let mut world = [mount, bound];
    let accepted = shared_event_lines(&source, &world, &[]);
    assert_eq!(accepted.lines().count(), 1, "{accepted}");
    let error = refuse_shared_events(&source, &world, &[], &accepted, &[])
        .err()
        .ok_or("a shared mount was accepted")?;
    assert!(error.contains("mount"), "{error}");
    world[1].effects.mount_reward = None;
    refuse_shared_events(&source, &world, &[], &accepted, &[])
}

#[test]
fn one_target_definition_takes_a_tool_from_one_row() -> Result<(), String> {
    let with_tool = |item: &str, alternatives: &[&str]| -> Result<Arc<RuntimeBindings>, String> {
        let mut callback = koshei_amulet::callback()?;
        callback.key = "oteryn:quest-callback/koshei-coffin-test".into();
        let tool = callback.item_on_target.as_mut().ok_or("Koshei tool")?;
        tool.item = item.into();
        tool.alternatives = alternatives.iter().map(|item| (*item).into()).collect();
        let mut bindings = fixture()?;
        let quest = &mut bindings.quests[0];
        callback.quest = quest.quest.clone();
        quest.tracks.push(Track {
            key: koshei_amulet::TRACK.into(),
            initial: -1,
            minimum: -1,
            maximum: 1,
        });
        quest.stages.push(Stage {
            key: "coffin".into(),
            completes: false,
            trigger: Trigger::MapUse {
                callback: Box::new(callback),
            },
        });
        compose(&bindings)
    };
    let amulet = "oteryn:item.tibia.i7532";
    let other = "oteryn:item.tibia.i7533";
    for rows in [with_tool(amulet, &[])?, with_tool(other, &[amulet])?] {
        let error = check(&rows, "")
            .err()
            .ok_or("a second amulet row was accepted")?;
        assert!(
            error.contains("definition-target callback tool")
                && error.contains("koshei-coffin-test"),
            "{error}"
        );
    }
    let rows = with_tool(other, &[])?;
    check(&rows, "")
}

/// With `OTERYN_QUEST_CAPTURE` set to a directory the test writes `shared_event_pairs.txt` there;
/// otherwise the committed list must hold exactly these pairs.
#[test]
fn shipped_documents_share_events_only_in_listed_pairs() -> Result<(), String> {
    let bindings = super::super::load()?.ok_or("no shipped bindings")?;
    let state = loader::load_embedded_quest_state_with_bindings("content-1", &bindings)
        .map_err(|error| format!("{error:?}"))?;
    let rows = state
        .catalogue()
        .authored_bindings
        .as_ref()
        .ok_or("nothing was composed")?;
    let started = std::time::Instant::now();
    let lines = shared_event_lines(&rows.source, &rows.world, &rows.rewards);
    eprintln!(
        "{} shared event pairs in {:?}",
        lines.lines().count(),
        started.elapsed()
    );
    if let Some(directory) = std::env::var_os("OTERYN_QUEST_CAPTURE") {
        std::fs::write(
            std::path::Path::new(&directory).join("shared_event_pairs.txt"),
            &lines,
        )
        .map_err(|error| error.to_string())?;
    } else {
        assert_eq!(lines, ACCEPTED_PAIRS);
    }
    refuse_shared_events(
        &rows.source,
        &rows.world,
        &rows.rewards,
        &lines,
        &shipped_documents(),
    )
}
