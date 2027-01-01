//! The Boss difficulty window: the typed difficulty is previewed and started for the boss the
//! server opened, and the window shows the difficulty and the bonus the server confirms.
use super::{fill, fits, id, pick, press, press_own, reads};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::{
        bosstiary::encounter_icon,
        live_client_tests::{
            Live,
            batch17_script::{Answer, Played, fault},
        },
    },
};
use oteryn_protocol_oteryn::{
    boss_difficulty::{
        CAPABILITY_BOSS_DIFFICULTY_PITY_V1, CAPABILITY_BOSS_DIFFICULTY_V1,
        COMMAND_TYPE_BOSS_DIFFICULTY, PityTracker, Refusal, Reply, Request, decode_request,
        encode_reply_with_pity, encode_request,
    },
    boss_encounter::{
        CAPABILITY_BOSS_ENCOUNTER_V1, COMMAND_TYPE_BOSS_COOLDOWNS,
        catalogue::{Entry, Page},
    },
};

const BOSS: &str = "oteryn:boss.mimar_haffar";
const CONTEXT: [u8; 16] = id(3);
/// The next difficulty after the highest one this character has won.
const UNLOCKED: u16 = 4;
/// `boss_maximum` of the boss.
const MAXIMUM: u16 = 25;

/// `act` and `open` of `durability/boss_difficulty.rs`, sent by `boss_difficulty_wire`
/// (`dispatch-quests`): a preview goes up to the boss's maximum, a start only as far as the
/// character has unlocked. Two victories without the drop give 2 x 10 % (`boss/pity.rs`).
fn answer(payload: &[u8]) -> Result<Answer, String> {
    let window = |selected_difficulty| Reply::Window {
        context: CONTEXT,
        boss_key: BOSS.into(),
        boss_creature_key: "oteryn:creature.mimar_haffar".into(),
        content_revision: "r1".into(),
        selected_difficulty,
        personal_highest: UNLOCKED - 1,
        unlocked_max: UNLOCKED,
        maximum_difficulty: MAXIMUM,
    };
    let reply = match decode_request(payload).map_err(fault)? {
        Request::OpenWithProgress { boss_key } if boss_key == BOSS => window(1),
        Request::OpenWithProgress { .. } => Reply::Refused {
            context: None,
            reason: Refusal::BossUnavailable,
        },
        Request::Preview {
            context: CONTEXT,
            difficulty,
        } => window(difficulty.min(MAXIMUM)),
        Request::Start {
            context: CONTEXT,
            difficulty,
        } if difficulty == 0 || difficulty > UNLOCKED => Reply::Refused {
            context: Some(CONTEXT),
            reason: Refusal::DifficultyLocked,
        },
        Request::Start {
            context: CONTEXT, ..
        }
        | Request::Cancel { context: CONTEXT } => Reply::Closed { context: CONTEXT },
        other => return Err(fault(other)),
    };
    let pity = matches!(reply, Reply::Window { .. }).then_some(PityTracker {
        kills_without_drop: 2,
        bonus_permille: 200,
        tracker_active: true,
    });
    encode_reply_with_pity(&reply, pity.as_ref())
        .map(Answer::accept)
        .map_err(fault)
}

/// The Bosstiary (`bosstiary_catalogue`) holds one boss that has no difficulty of its own.
fn catalogue() -> Result<Answer, String> {
    Page {
        next: None,
        points: 10,
        entries: vec![Entry {
            key: "oteryn:creature.faceless_bane".into(),
            name: "Faceless Bane".into(),
            category: 1,
            kills: 5,
            thresholds: [5, 10, 20],
            points: [10, 30, 60],
            look: 1,
            object: false,
        }],
    }
    .encode()
    .map(Answer::accept)
    .ok_or_else(|| "catalogue".into())
}

/// The window as the Bosstiary opens it: Ctrl+Y is the default key of the Prey dialog.
fn opened(size: [u32; 2]) -> TestResult<Played> {
    let capabilities = [
        CAPABILITY_BOSS_ENCOUNTER_V1,
        CAPABILITY_BOSS_DIFFICULTY_V1,
        CAPABILITY_BOSS_DIFFICULTY_PITY_V1,
    ];
    let mut played = Played::new(size, &capabilities, &[], |kind, payload| match kind {
        COMMAND_TYPE_BOSS_COOLDOWNS => catalogue(),
        COMMAND_TYPE_BOSS_DIFFICULTY => answer(payload),
        _ => Ok(Answer::reject(Vec::new())),
    })?;
    let client = &mut played.client;
    client.wait("the boss difficulty of the session", |app| {
        Live::play(app).is_some_and(|play| {
            play.link.boss_difficulty_panel().selected && play.link.boss_encounter_panel().selected
        })
    })?;
    played.open("bosstiary")?;
    played.client.click("the Encounter tab", encounter_icon)?;
    played.reads("Selected boss: Faceless Bane")?;
    played.press("Boss difficulty")?;
    reads(&mut played.client, "Choose a boss and open its difficulty")?;
    Ok(played)
}

fn sent(played: &mut Played, request: &Request) -> TestResult {
    let expected = encode_request(request).map_err(fault)?;
    let payload = played.sent(COMMAND_TYPE_BOSS_DIFFICULTY)?;
    assert_eq!(payload, expected, "{request:?}");
    Ok(())
}

fn open_boss(played: &mut Played, name: &str, boss: &str) -> TestResult {
    pick(&mut played.client, name)?;
    press(&mut played.client, "Open")?;
    sent(
        played,
        &Request::OpenWithProgress {
            boss_key: boss.into(),
        },
    )
}

#[test]
fn another_difficulty_is_previewed_and_started_as_far_as_it_is_unlocked() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut played = opened(size)?;
            open_boss(&mut played, "Maior Domus", "oteryn:boss.maior_domus")?;
            reads(
                &mut played.client,
                "This boss is unavailable for difficulty selection",
            )?;
            open_boss(&mut played, "Mimar Haffar", BOSS)?;
            reads(
                &mut played.client,
                "Selected difficulty: 1\nPersonal highest: 3\nUnlocked difficulty: 4 / 25",
            )?;
            reads(
                &mut played.client,
                "Bad luck bonus: +20.0%\nKills without drop: 2",
            )?;

            fits(&mut played.client, 840.)?;
            for text in [
                "Mimar Haffar",
                "Personal highest\n3",
                "Bad luck bonus\n+20.0%",
            ] {
                reads(&mut played.client, text)?;
            }

            fill(&mut played.client, 2, "4")?;
            press_own(&mut played.client, "+")?;
            press_own(&mut played.client, "+")?;
            press(&mut played.client, "Preview")?;
            sent(
                &mut played,
                &Request::Preview {
                    context: CONTEXT,
                    difficulty: 6,
                },
            )?;
            reads(&mut played.client, "Selected difficulty: 6")?;
            press(&mut played.client, "Start")?;
            sent(
                &mut played,
                &Request::Start {
                    context: CONTEXT,
                    difficulty: 6,
                },
            )?;
            reads(&mut played.client, "You have not unlocked this difficulty")?;

            fill(&mut played.client, 2, "4")?;
            press(&mut played.client, "Start")?;
            sent(
                &mut played,
                &Request::Start {
                    context: CONTEXT,
                    difficulty: 4,
                },
            )?;
            reads(&mut played.client, "Difficulty window closed by server")?;
        }
        Ok(())
    })
}

#[test]
fn another_boss_picked_in_the_list_is_opened_before_it_is_started() -> TestResult {
    scenario(|| {
        let mut played = opened(SIZES[0])?;
        open_boss(&mut played, "Mimar Haffar", BOSS)?;
        reads(&mut played.client, "Selected difficulty: 1")?;
        pick(&mut played.client, "Maior Domus")?;
        for button in ["Preview", "Start"] {
            press(&mut played.client, button)?;
            reads(
                &mut played.client,
                "Choose a boss or open its difficulty first",
            )?;
        }
        assert!(played.unread(COMMAND_TYPE_BOSS_DIFFICULTY).is_empty());
        Ok(())
    })
}

#[test]
fn cancel_closes_the_context_and_a_difficulty_above_every_boss_is_not_sent() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut played = opened(size)?;
            open_boss(&mut played, "Mimar Haffar", BOSS)?;
            reads(&mut played.client, "Selected difficulty: 1")?;
            // 28 is the highest maximum of any boss.
            fill(&mut played.client, 2, "29")?;
            press(&mut played.client, "Start")?;
            reads(&mut played.client, "Enter a difficulty from 0 to 28")?;
            press(&mut played.client, "Cancel")?;
            sent(&mut played, &Request::Cancel { context: CONTEXT })?;
            reads(&mut played.client, "Difficulty window closed by server")?;
            assert!(played.unread(COMMAND_TYPE_BOSS_DIFFICULTY).is_empty());
        }
        Ok(())
    })
}
