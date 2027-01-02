//! What the player once had to type as an identifier is now picked by name, and the leader sets
//! the guild's message in the Guild window.
use super::{
    super::services::picks::row,
    field, fill,
    guild::{GUILD, Guild, REVISION},
    id, pick, press, reads, typed, window,
};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        Live,
        batch17_script::{Answer, Played, fault},
    },
};
use oteryn_protocol_oteryn::{
    character_info::{CAPABILITY_CHARACTER_INFO_V1, COMMAND_TYPE_CHARACTER_INFO},
    exiva::{CAPABILITY_EXIVA_SETTINGS_V1, COMMAND_TYPE_EXIVA_SETTINGS, PlayerList},
    guild::{
        CAPABILITY_GUILD_TEXT_V1, CAPABILITY_GUILD_V1, COMMAND_TYPE_GUILD_QUERY,
        COMMAND_TYPE_GUILD_TEXT_INTENT, GuildIntentResult, GuildInvitation, GuildQuery,
        GuildQueryResult, GuildTextEdit, GuildTextIntent, decode_guild_query,
        encode_guild_intent_result, encode_guild_query_result, encode_guild_text_intent,
    },
    guild_war::{
        CAPABILITY_GUILD_WAR_V1, COMMAND_TYPE_GUILD_WAR_INTENT, GuildWarIntent,
        decode_guild_war_intent,
    },
};

const OPPONENT: [u8; 16] = id(9);
const BERTA: [u8; 16] = id(12);

#[test]
fn a_war_is_declared_on_a_guild_picked_by_its_name() -> TestResult {
    scenario(|| {
        let mut played = Played::new(
            SIZES[1],
            &[CAPABILITY_GUILD_V1, CAPABILITY_GUILD_WAR_V1],
            &[],
            |kind, payload| {
                if kind != COMMAND_TYPE_GUILD_QUERY {
                    return Ok(Answer::reject(Vec::new()));
                }
                let result = match decode_guild_query(payload).map_err(fault)? {
                    GuildQuery::Own => GuildQueryResult::Own(None),
                    _ => GuildQueryResult::Invitations(vec![GuildInvitation {
                        guild: OPPONENT,
                        name: "Black Thorn".into(),
                        expires_at_unix_ms: 1,
                    }]),
                };
                encode_guild_query_result(&result)
                    .map(Answer::accept)
                    .map_err(fault)
            },
        )?;
        let client = &mut played.client;
        client.wait("the guilds of the session", |app| {
            Live::play(app).is_some_and(|play| play.link.guild_panel().selected)
        })?;
        client.press_own_key("0040-guild-open")?;
        reads(client, "Black Thorn")?;
        press(client, "Close")?;
        client.wait("closed", |app| window(app).is_none())?;
        client.press_chord("Ctrl+Alt+W")?;
        reads(client, "Guilds you know")?;
        press(client, "Declare")?;
        reads(client, "Choose a guild or a war from the lists first")?;
        row(client, 1, "Black Thorn")?;
        client.wait("the guild in its field", |app| {
            field(app, 0).is_some_and(|field| {
                app.world()
                    .get::<bevy::text::EditableText>(field)
                    .is_some_and(|text| text.value() == typed(OPPONENT).as_str())
            })
        })?;
        fill(client, 1, "120")?;
        fill(client, 2, "30")?;
        press(client, "Declare")?;
        let sent = played.sent(COMMAND_TYPE_GUILD_WAR_INTENT)?;
        assert_eq!(
            decode_guild_war_intent(&sent).map_err(fault)?,
            GuildWarIntent::Declare {
                opponent: OPPONENT,
                frag_limit: 120,
                duration_days: 30,
            }
        );
        Ok(())
    })
}

#[test]
fn another_player_is_looked_up_by_a_name_from_the_lists() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut played = Played::new(
                size,
                &[
                    6,
                    CAPABILITY_CHARACTER_INFO_V1,
                    CAPABILITY_EXIVA_SETTINGS_V1,
                ],
                &[],
                |kind, _| {
                    if kind != COMMAND_TYPE_EXIVA_SETTINGS {
                        return Ok(Answer::reject(Vec::new()));
                    }
                    PlayerList {
                        modes: 2,
                        players: vec![(BERTA, "Berta".into())],
                    }
                    .encode()
                    .map(Answer::accept)
                    .ok_or_else(|| "no list".into())
                },
            )?;
            let client = &mut played.client;
            client.wait("the permissions of the session", |app| {
                Live::play(app).is_some_and(|play| play.link.exiva_panel().selected)
            })?;
            client.press_chord("Ctrl+Alt+J")?;
            reads(client, "Open your guild or your Exiva list")?;
            press(client, "Visible")?;
            reads(client, "Choose a player from the list first")?;
            press(client, "Close")?;
            client.wait("closed", |app| window(app).is_none())?;
            client.press_own_key("0147-exiva-settings-open")?;
            reads(client, "Berta")?;
            press(client, "Close")?;
            client.wait("closed", |app| window(app).is_none())?;
            client.press_chord("Ctrl+Alt+J")?;
            pick(client, "Berta")?;
            press(client, "Look")?;
            loop {
                let sent = played.sent(COMMAND_TYPE_CHARACTER_INFO)?;
                if sent.ends_with(&BERTA) {
                    break;
                }
            }
        }
        Ok(())
    })
}

#[test]
fn a_player_who_left_the_lists_is_not_looked_up_any_more() -> TestResult {
    scenario(|| {
        let mut players = vec![(BERTA, "Berta".to_owned())];
        let mut played = Played::new(
            SIZES[0],
            &[
                6,
                CAPABILITY_CHARACTER_INFO_V1,
                CAPABILITY_EXIVA_SETTINGS_V1,
            ],
            &[],
            move |kind, payload| {
                if kind != COMMAND_TYPE_EXIVA_SETTINGS {
                    return Ok(Answer::reject(Vec::new()));
                }
                if payload.first() == Some(&2) {
                    players.clear();
                    return Ok(Answer::accept(vec![1]));
                }
                let players = players.clone();
                PlayerList { modes: 2, players }
                    .encode()
                    .map(Answer::accept)
                    .ok_or_else(|| "no list".into())
            },
        )?;
        let client = &mut played.client;
        client.wait("the permissions of the session", |app| {
            Live::play(app).is_some_and(|play| play.link.exiva_panel().selected)
        })?;
        client.press_own_key("0147-exiva-settings-open")?;
        reads(client, "(1/200)")?;
        press(client, "Close")?;
        client.wait("closed", |app| window(app).is_none())?;
        client.press_chord("Ctrl+Alt+J")?;
        pick(client, "Berta")?;
        press(client, "Look")?;
        while !played.sent(COMMAND_TYPE_CHARACTER_INFO)?.ends_with(&BERTA) {}
        let client = &mut played.client;
        client.wait("the answer", |app| {
            Live::play(app).is_some_and(|play| !play.link.character_info_panel().pending)
        })?;
        press(client, "Close")?;
        client.wait("closed", |app| window(app).is_none())?;
        client.press_own_key("0147-exiva-settings-open")?;
        reads(client, "(1/200)")?;
        pick(client, "Berta")?;
        press(client, "Remove selected")?;
        reads(client, "(0/200)")?;
        press(client, "Close")?;
        client.wait("closed", |app| window(app).is_none())?;
        client.press_chord("Ctrl+Alt+J")?;
        reads(client, "Open your guild or your Exiva list")?;
        press(client, "Look")?;
        reads(client, "Choose a player from the list first")?;
        let asked = played.unread(COMMAND_TYPE_CHARACTER_INFO);
        assert!(!asked.iter().any(|payload| payload.ends_with(&BERTA)));
        Ok(())
    })
}

/// The Guild window of Knight, who holds this rank; every new message is taken.
fn guild_window(rank: u8) -> TestResult<Played> {
    let mut guild = Guild::new(2, 3);
    if rank != 1 {
        guild.set_level(super::guild::KNIGHT, rank);
    }
    let mut played = Played::new(
        SIZES[1],
        &[CAPABILITY_GUILD_V1, CAPABILITY_GUILD_TEXT_V1],
        &[],
        move |kind, payload| match kind {
            COMMAND_TYPE_GUILD_QUERY => guild.query(payload),
            COMMAND_TYPE_GUILD_TEXT_INTENT => encode_guild_intent_result(&GuildIntentResult {
                code: 1,
                guild: GUILD,
                revision: Some(REVISION + 1),
            })
            .map(Answer::accept)
            .map_err(fault),
            _ => Err("no guild command".into()),
        },
    )?;
    let client = &mut played.client;
    client.wait("the guild of the session", |app| {
        Live::play(app).is_some_and(|play| play.link.guild_panel().selected)
    })?;
    client.press_own_key("0040-guild-open")?;
    reads(client, "Berenike\nMember")?;
    Ok(played)
}

#[test]
fn the_leader_sets_the_message_in_the_guild_window() -> TestResult {
    scenario(|| {
        let mut played = guild_window(1)?;
        fill(&mut played.client, 3, "Hunt at 8")?;
        press(&mut played.client, "Set guild message")?;
        let expected = GuildTextIntent {
            guild: GUILD,
            expected_revision: REVISION,
            edit: GuildTextEdit::Message("Hunt at 8".into()),
        };
        assert_eq!(
            played.sent(COMMAND_TYPE_GUILD_TEXT_INTENT)?,
            encode_guild_text_intent(&expected).map_err(fault)?
        );
        reads(&mut played.client, "Guild action accepted")
    })
}

#[test]
fn a_member_is_told_that_only_the_leader_sets_the_message() -> TestResult {
    scenario(|| {
        let mut played = guild_window(3)?;
        fill(&mut played.client, 3, "Hunt at 8")?;
        press(&mut played.client, "Set guild message")?;
        reads(
            &mut played.client,
            "Only the guild leader can set the guild message",
        )?;
        assert!(played.unread(COMMAND_TYPE_GUILD_TEXT_INTENT).is_empty());
        Ok(())
    })
}
