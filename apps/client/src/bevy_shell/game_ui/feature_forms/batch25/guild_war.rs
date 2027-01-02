//! The Guild wars window: the terms of a declaration, the war an answer names and a refusal.
use super::{super::services::picks::row, field, fill, id, press, reads, typed};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        Live,
        batch17_script::{Answer, Played, fault},
    },
};
use oteryn_protocol_oteryn::guild_war::{
    CAPABILITY_GUILD_WAR_ESCROW_V1, CAPABILITY_GUILD_WAR_STAKES_V1, CAPABILITY_GUILD_WAR_V1,
    COMMAND_TYPE_GUILD_WAR_INTENT, GuildWarIntent, GuildWarResult, GuildWarStakes,
    decode_guild_war_intent, encode_guild_war_intent, encode_guild_war_result,
};

const OPPONENT: [u8; 16] = id(9);
/// The war the player declares, and the one another guild has declared on the player's.
const DECLARED: [u8; 16] = id(10);
const RECEIVED: [u8; 16] = id(11);
const STAKES: GuildWarStakes = GuildWarStakes {
    declaring: 5000,
    opposing: 7000,
};

/// The Guild wars window over a server that refuses every second change, from the first.
fn opened(size: [u32; 2]) -> TestResult<Played> {
    let mut refuses = false;
    let mut played = Played::new(
        size,
        &[
            CAPABILITY_GUILD_WAR_V1,
            CAPABILITY_GUILD_WAR_ESCROW_V1,
            CAPABILITY_GUILD_WAR_STAKES_V1,
        ],
        &[],
        move |kind, payload| {
            if kind != COMMAND_TYPE_GUILD_WAR_INTENT {
                return Err("no guild war command".into());
            }
            refuses = !refuses;
            // `guild_war_wire` (`dispatch-social`, `guild_war.rs`): `GuildReply::Rejected` has
            // no payload; a change that was made names the war and its stakes.
            if refuses {
                return Ok(Answer::reject(Vec::new()));
            }
            let war = match decode_guild_war_intent(payload).map_err(fault)? {
                GuildWarIntent::Declare { .. }
                | GuildWarIntent::DeclareStaked { .. }
                | GuildWarIntent::DeclareWithStakes { .. } => DECLARED,
                GuildWarIntent::Accept { war }
                | GuildWarIntent::Refuse { war }
                | GuildWarIntent::Cancel { war } => war,
            };
            encode_guild_war_result(&GuildWarResult {
                code: 1,
                war,
                stakes: Some(STAKES),
            })
            .map(Answer::accept)
            .map_err(fault)
        },
    )?;
    let client = &mut played.client;
    client.wait("the guild wars of the session", |app| {
        Live::play(app).is_some_and(|play| play.link.guild_war_panel().selected)
    })?;
    client.press_chord("Ctrl+Alt+W")?;
    reads(client, "Guild wars")?;
    Ok(played)
}

/// Presses the button twice: the server refuses the first request and accepts the second.
fn refused_then_accepted(
    played: &mut Played,
    button: &str,
    intent: &GuildWarIntent,
    war: [u8; 16],
) -> TestResult {
    let expected = encode_guild_war_intent(intent).map_err(fault)?;
    press(&mut played.client, button)?;
    assert_eq!(played.sent(COMMAND_TYPE_GUILD_WAR_INTENT)?, expected);
    reads(
        &mut played.client,
        "The server refused the guild war request",
    )?;
    press(&mut played.client, button)?;
    assert_eq!(played.sent(COMMAND_TYPE_GUILD_WAR_INTENT)?, expected);
    reads(
        &mut played.client,
        &format!(
            "War UUID: {}\r\nDeclaring guild stake: 5000 gold\r\nOpposing guild stake: 7000 gold",
            typed(war)
        ),
    )?;
    reads(&mut played.client, "Guild war request accepted")
}

#[test]
fn a_declaration_carries_the_typed_limits_and_both_stakes() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut played = opened(size)?;
            fill(&mut played.client, 0, &typed(OPPONENT))?;
            for (field, text) in [(3, "5000"), (4, "7000")] {
                fill(&mut played.client, field, text)?;
            }
            // The limits of `social-rules`: 10 to 1000 frags and 7 to 180 days.
            for (frags, days, reason) in [
                ("9", "30", "Enter a valid frag limit (10–1000)"),
                ("1001", "30", "Enter a valid frag limit (10–1000)"),
                ("120", "6", "Enter a valid duration in days (7–180)"),
                ("120", "181", "Enter a valid duration in days (7–180)"),
            ] {
                fill(&mut played.client, 1, frags)?;
                fill(&mut played.client, 2, days)?;
                press(&mut played.client, "Declare")?;
                reads(&mut played.client, reason)?;
            }
            assert!(played.unread(COMMAND_TYPE_GUILD_WAR_INTENT).is_empty());
            fill(&mut played.client, 2, "30")?;
            refused_then_accepted(
                &mut played,
                "Declare",
                &GuildWarIntent::DeclareWithStakes {
                    opponent: OPPONENT,
                    frag_limit: 120,
                    duration_days: 30,
                    stakes: STAKES,
                },
                DECLARED,
            )?;
            assert!(played.unread(COMMAND_TYPE_GUILD_WAR_INTENT).is_empty());
        }
        Ok(())
    })
}

#[test]
fn an_answer_names_the_typed_war() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut played = opened(size)?;
            fill(&mut played.client, 0, &typed(RECEIVED))?;
            for (button, intent) in [
                ("Accept", GuildWarIntent::Accept { war: RECEIVED }),
                ("Refuse", GuildWarIntent::Refuse { war: RECEIVED }),
                ("Cancel", GuildWarIntent::Cancel { war: RECEIVED }),
            ] {
                refused_then_accepted(&mut played, button, &intent, RECEIVED)?;
            }
            // A row fills the field again after the player typed over what it had put there.
            let war = typed(RECEIVED);
            row(&mut played.client, 0, &war)?;
            fill(&mut played.client, 0, "typed over")?;
            row(&mut played.client, 0, &war)?;
            played.client.wait("the chosen war in its field", |app| {
                field(app, 0).is_some_and(|field| {
                    app.world()
                        .get::<bevy::text::EditableText>(field)
                        .is_some_and(|text| text.value() == war.as_str())
                })
            })?;
            assert!(played.unread(COMMAND_TYPE_GUILD_WAR_INTENT).is_empty());
        }
        Ok(())
    })
}
