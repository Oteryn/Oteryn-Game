//! Founding a guild: the typed name goes out, a refusal gives its reason, and only the server's
//! answer makes the player a leader.
use super::{
    fill,
    guild::{GUILD, KNIGHT},
    press, reads,
};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        Live,
        batch17_script::{Answer, Played, fault},
    },
};
use oteryn_protocol_oteryn::guild::{
    CAPABILITY_GUILD_BY_NAME_V1, CAPABILITY_GUILD_V1, COMMAND_TYPE_GUILD_INTENT,
    COMMAND_TYPE_GUILD_QUERY, GuildIntent, GuildIntentResult, GuildMember, GuildQuery,
    GuildQueryResult, GuildSummary, decode_guild_intent, decode_guild_query, encode_guild_intent,
    encode_guild_intent_result, encode_guild_query_result,
};
use std::collections::VecDeque;

/// `query_guild` (`dispatch-social`, `guild_intent.rs`) for a player who has or has not founded.
fn query(payload: &[u8], founded: Option<&str>) -> Result<Answer, String> {
    let result = match decode_guild_query(payload).map_err(fault)? {
        GuildQuery::Own => GuildQueryResult::Own(founded.map(|name| GuildSummary {
            guild: GUILD,
            name: name.into(),
            state: 1,
            revision: 1,
            own_rank: 1,
            title: String::new(),
            message: String::new(),
            ranks: vec!["Leader".into(), "Vice Leader".into(), "Member".into()],
        })),
        GuildQuery::Invitations => GuildQueryResult::Invitations(Vec::new()),
        GuildQuery::Roster { guild, after: None } if guild == GUILD => GuildQueryResult::Roster {
            guild,
            revision: 1,
            members: vec![GuildMember {
                character: KNIGHT,
                name: "Knight".into(),
                level: 1,
                title: String::new(),
                channel: None,
            }],
            next: None,
        },
        other => return Err(fault(other)),
    };
    encode_guild_query_result(&result)
        .map(Answer::accept)
        .map_err(fault)
}

#[test]
fn a_guild_is_founded_under_the_typed_name_once_the_server_agrees() -> TestResult {
    scenario(|| {
        for size in SIZES {
            // `FoundWrite::execute` (`durability/guild/found.rs`) plus one, as `reply` of
            // `guild_intent.rs` sends it: 9 name taken, 11 no Premium Time, 1 founded.
            let mut codes = VecDeque::from([9, 11, 1]);
            let mut founded: Option<String> = None;
            let mut played = Played::new(
                size,
                // Founding by name stands on the guild chat, the guild member and the texts.
                &[7, 36, CAPABILITY_GUILD_V1, 656, CAPABILITY_GUILD_BY_NAME_V1],
                &[],
                move |kind, payload| match kind {
                    COMMAND_TYPE_GUILD_QUERY => query(payload, founded.as_deref()),
                    COMMAND_TYPE_GUILD_INTENT => {
                        let GuildIntent::Found { name } =
                            decode_guild_intent(payload).map_err(fault)?
                        else {
                            return Err("not a founding".into());
                        };
                        let code = codes.pop_front().ok_or("one founding too many")?;
                        if code == 1 {
                            founded = Some(name);
                        }
                        encode_guild_intent_result(&GuildIntentResult {
                            code,
                            guild: GUILD,
                            revision: (code == 1).then_some(1),
                        })
                        .map(Answer::accept)
                        .map_err(fault)
                    }
                    _ => Err("no guild command".into()),
                },
            )?;
            let client = &mut played.client;
            client.wait("the guild of the session", |app| {
                Live::play(app).is_some_and(|play| play.link.guild_panel().selected)
            })?;
            client.press_own_key("0040-guild-open")?;
            reads(client, "No guild")?;
            for (name, answer, state) in [
                ("Red Rose", "That guild name is already taken", "No guild"),
                (
                    "Night Watch",
                    "Premium Time is required for this guild action",
                    "No guild",
                ),
                ("Night Watch", "Guild action accepted", "Rank: Leader"),
            ] {
                fill(&mut played.client, 0, name)?;
                press(&mut played.client, "Found guild")?;
                let expected = encode_guild_intent(&GuildIntent::Found { name: name.into() })
                    .map_err(fault)?;
                assert_eq!(played.sent(COMMAND_TYPE_GUILD_INTENT)?, expected, "{name}");
                reads(&mut played.client, answer)?;
                reads(&mut played.client, state)?;
            }
            reads(&mut played.client, "Night Watch")?;
            reads(&mut played.client, "Knight\nLeader")?;
            assert!(played.unread(COMMAND_TYPE_GUILD_INTENT).is_empty());
        }
        Ok(())
    })
}
