//! Factions ends with fortress access. The generals' missions belong to separate quests.
use super::fixture::Harness;
use super::qengine_rewards_fixtures::talk;
use super::quest_world_callbacks_fixtures::scenario::quest_npc_scenario;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use oteryn_gameplay_quests::quest::{reward_callbacks, world_callbacks::Position};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use std::time::Instant;

#[test]
fn factions_full_journey() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    let start = Instant::now();
    let name = "factions";
    // Ordinary NPC scenario staging cell (orc_king_greeting). Prepare level 30
    // and Premium for the fortress approach, with all three contacts in reach.
    let at = Position {
        x: 33294,
        y: 31677,
        floor: -15,
    };
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        name,
        256 << 20,
        move || {
            quest_npc_scenario(at, Some(30), true, 16, |owner, a, h| {
                Box::pin(play(owner, a, h, true))
            })?;
            quest_npc_scenario(at, Some(30), true, 16, |owner, a, h| {
                Box::pin(play(owner, a, h, false))
            })
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED {name} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
    marid: bool,
) -> TestResult {
    owner.quest_catalogue = Some(super::quest_container_chests_fixtures::embedded_catalogue()?);
    owner.refresh_quest_session(a.game_session_id, false).await;
    super::qd_world_fixtures::select_talk_capabilities(owner, a, &[3, 4, 6, 11, 15, 18, 25])?;
    let callbacks = reward_callbacks::load()?;
    let find = |suffix: &str| {
        callbacks
            .iter()
            .find(|c| c.key.ends_with(suffix))
            .ok_or("Factions callback")
    };
    let greeting = find("/djinn-greeting-word")?;
    let blue = find("/marid-umar-passage")?;
    let green = find("/efreet-passage")?;
    let quest = &greeting.quest;
    assert_eq!(quest, "oteryn:quest.factions");
    for passage in [blue, green] {
        assert_eq!(&passage.quest, quest);
        assert!(passage.give.is_none() && passage.take.is_empty());
    }
    let [melchior, umar, ubaid] =
        super::classic_quests_fixtures::install(owner, a, [&greeting.npc, &blue.npc, &green.npc])
            .await?;
    let tracks = [
        "/factions",
        "/faction/greeting",
        "/faction/marid_door",
        "/faction/efreet_door",
    ]
    .map(|suffix| {
        [greeting, blue, green]
            .into_iter()
            .flat_map(|c| &c.storage)
            .find(|s| s.track.ends_with(suffix))
            .map(|s| s.track.as_str())
            .ok_or("Factions track")
    });
    let [started, word, blue_door, green_door] = tracks;
    let keys = [started?, word?, blue_door?, green_door?];
    let check = async |expected: [i64; 4], completed: bool| -> TestResult {
        for (key, value) in keys.into_iter().zip(expected) {
            let actual: i64 = sqlx::query_scalar(
                "SELECT COALESCE((SELECT value FROM game_character_quest_tracks
                 WHERE track_key=$1),0)",
            )
            .bind(key)
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(actual, value, "{key}");
        }
        let counts: (i64, i64) = sqlx::query_as(
            "SELECT
            (SELECT count(*) FROM game_character_quest_states WHERE quest_key=$1
             AND completed_character_revision IS NOT NULL),
            (SELECT count(*) FROM game_character_quest_receipts WHERE quest_key=$1 AND completes)",
        )
        .bind(quest)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(counts, (i64::from(completed), i64::from(completed)));
        Ok(())
    };
    let (guard, other) = if marid { (umar, ubaid) } else { (ubaid, umar) };
    assert_eq!(
        talk(owner, a, guard, 1, "hi").await?,
        NpcIntentDisposition::NoConversation
    );
    check([0; 4], false).await?;
    assert_eq!(
        talk(owner, a, guard, 2, "passage").await?,
        NpcIntentDisposition::NoConversation
    );
    check([0; 4], false).await?;
    let mut command = 2;
    macro_rules! say {
        ($npc:expr,$text:expr) => {{
            command += 1;
            assert_eq!(
                talk(owner, a, $npc, command, $text).await?,
                NpcIntentDisposition::Ok,
                "command {command}: {}",
                $text
            );
        }};
    }
    say!(melchior, "hi");
    command += 1;
    let lesson =
        super::classic_quests_fixtures::talk(owner, a, melchior, command, "word of greeting")
            .await?;
    assert!(lesson.join(" ").to_lowercase().contains("djanni'hah"));
    check([1, 1, 0, 0], false).await?;
    say!(melchior, "bye");
    // Hear the other offer and decline before pledging to the chosen side.
    for npc in [other, guard] {
        say!(npc, "djanni'hah");
        say!(npc, "passage");
        if npc == ubaid {
            say!(npc, "no");
        }
        say!(npc, "yes");
        check([1, 1, 0, 0], false).await?;
        if npc == other {
            say!(npc, "no");
            say!(npc, "bye");
        }
    }
    command += 1;
    let welcome = super::classic_quests_fixtures::talk(owner, a, guard, command, "yes").await?;
    assert_eq!(
        welcome,
        if marid { &blue.reply } else { &green.reply }.as_slice()
    );
    let final_tracks = [1, 0, i64::from(marid), i64::from(!marid)];
    check(final_tracks, true).await?;
    // Topic zero cannot award the pledge again. The talk service accepts
    // unrecognised text during a conversation (npc_command.rs), so check
    // the actual reply and receipt as well as a fresh, out-of-focus replay.
    command += 1;
    let replay =
        super::qengine_rewards_fixtures::talk_outcome(owner, a, guard, command, "yes").await?;
    assert!(!replay.inventory_changed);
    assert!(replay.conversation.is_none());
    check(final_tracks, true).await?;
    {
        command += 1;
        let reply =
            super::classic_quests_fixtures::talk(owner, a, guard, command, "passage").await?;
        assert_eq!(
            reply,
            if marid {
                ["You already have the permission to enter Ashta'daramai."]
            } else {
                ["You already pledged loyalty to king Malor!"]
            }
        );
    }
    say!(guard, "bye");
    assert_eq!(
        talk(owner, a, guard, command + 1, "yes").await?,
        NpcIntentDisposition::NoConversation
    );
    check(final_tracks, true).await?;
    let sessions = owner
        .states
        .quest_sessions
        .lock()
        .map_err(|_| "quest sessions")?;
    let copy = sessions
        .get(&a.game_session_id)
        .and_then(|state| state.copy.as_ref())
        .ok_or("quest copy")?;
    assert_eq!(copy.meets_door_storage(40431), marid);
    assert_eq!(copy.meets_door_storage(40432), !marid);
    eprintln!("FACTIONS_POSTGRES {quest} marid={marid} completed once");
    Ok(())
}
