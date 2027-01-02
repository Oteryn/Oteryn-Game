//! The Guildhall window: who becomes the leader, and that nothing goes out before the roster of
//! the current guild revision is known.
use super::{
    super::services::picks::{row, row_of},
    guild::{BERENIKE, GUILD, Guild, REVISION},
    press, reads,
};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        Live,
        batch17_script::{Answer, Played, fault},
    },
};
use oteryn_protocol_oteryn::{
    guild::{
        CAPABILITY_GUILD_V1, COMMAND_TYPE_GUILD_QUERY, GuildIntentResult, GuildQuery,
        decode_guild_query, encode_guild_intent_result,
    },
    house::{
        CAPABILITY_GUILDHALL_V1, CAPABILITY_HOUSE_V1, COMMAND_TYPE_GUILDHALL_LEADERSHIP,
        GuildhallLeadershipIntent, decode_guildhall_leadership, encode_guildhall_leadership,
    },
};

/// The Guildhall window of a leader with two vice leaders. The server refuses the first roster
/// and the first transfer.
fn opened(size: [u32; 2]) -> TestResult<Played> {
    let mut guild = Guild::new(2, 2);
    let (mut rosters, mut transfers) = (0, 0);
    let mut played = Played::new(
        size,
        &[
            CAPABILITY_GUILD_V1,
            CAPABILITY_HOUSE_V1,
            CAPABILITY_GUILDHALL_V1,
        ],
        &[],
        move |kind, payload| match kind {
            COMMAND_TYPE_GUILD_QUERY => {
                if matches!(
                    decode_guild_query(payload).map_err(fault)?,
                    GuildQuery::Roster { .. }
                ) {
                    rosters += 1;
                    if rosters == 1 {
                        return Ok(Answer::reject(Vec::new()));
                    }
                }
                guild.query(payload)
            }
            // `leadership_result` (`dispatch-house`, `guildhall_intent.rs`): the result code
            // plus one, with the guild revision.
            COMMAND_TYPE_GUILDHALL_LEADERSHIP => {
                let intent = decode_guildhall_leadership(payload).map_err(fault)?;
                transfers += 1;
                // 12: the successor is a junior character.
                let code = if transfers == 1 { 12 } else { 1 };
                if code == 1 {
                    guild.hand_over(intent.successor);
                }
                encode_guild_intent_result(&GuildIntentResult {
                    code,
                    guild: GUILD,
                    revision: Some(if code == 1 { REVISION + 1 } else { REVISION }),
                })
                .map(Answer::accept)
                .map_err(fault)
            }
            _ => Err("no guildhall command".into()),
        },
    )?;
    let client = &mut played.client;
    client.wait("the guildhall of the session", |app| {
        Live::play(app).is_some_and(|play| play.link.guildhall_panel().selected)
    })?;
    client.link()?.guildhall_open();
    Ok(played)
}

/// Chooses the second of the two vice leaders and presses Transfer.
fn transfer_to_the_second(played: &mut Played) -> TestResult {
    let client = &mut played.client;
    reads(client, "Aurelia\nVice\nBerenike\nVice")?;
    reads(client, "Successor: Choose a vice leader")?;
    press(client, "Next successor")?;
    reads(client, "Successor: Aurelia")?;
    press(client, "Next successor")?;
    reads(client, "Successor: Berenike")?;
    // The first press takes the next one after the last; a row is chosen at once.
    press(client, "Next successor")?;
    reads(client, "Successor: Aurelia")?;
    row(client, 0, "Berenike")?;
    reads(client, "Successor: Berenike")?;
    assert!(row_of(&mut client.app, 0, "Knight").is_none());
    assert!(
        played.unread(COMMAND_TYPE_GUILDHALL_LEADERSHIP).is_empty(),
        "choosing is not a transfer"
    );
    press(&mut played.client, "Transfer")?;
    let payload = played.sent(COMMAND_TYPE_GUILDHALL_LEADERSHIP)?;
    let expected = encode_guildhall_leadership(GuildhallLeadershipIntent {
        guild: GUILD,
        successor: BERENIKE,
        expected_revision: REVISION,
    })
    .map_err(fault)?;
    assert_eq!(payload, expected);
    Ok(())
}

#[test]
fn the_transfer_names_the_chosen_vice_leader_of_the_confirmed_roster() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut played = opened(size)?;
            reads(
                &mut played.client,
                "Refresh the guild to load the successor roster",
            )?;
            press(&mut played.client, "Transfer")?;
            reads(
                &mut played.client,
                "Choose a vice leader from the confirmed roster",
            )?;
            assert!(played.unread(COMMAND_TYPE_GUILDHALL_LEADERSHIP).is_empty());
            press(&mut played.client, "Refresh guild")?;
            transfer_to_the_second(&mut played)?;
            reads(
                &mut played.client,
                "The server refused the transfer: successor is junior",
            )?;
            // The refused transfer dropped the choice; the same row takes it again.
            reads(&mut played.client, "Successor: Choose a vice leader")?;
            row(&mut played.client, 0, "Berenike")?;
            reads(&mut played.client, "Successor: Berenike")?;
            played.client.wait("the refreshed roster", |app| {
                Live::play(app).is_some_and(|play| !play.link.guild_panel().pending)
            })?;
            press(&mut played.client, "Refresh guild")?;
            transfer_to_the_second(&mut played)?;
            let revision = REVISION + 1;
            reads(
                &mut played.client,
                &format!("Leadership transferred; guild revision {revision}"),
            )?;
            reads(
                &mut played.client,
                "Only the guild leader can transfer leadership",
            )?;
            assert!(played.unread(COMMAND_TYPE_GUILDHALL_LEADERSHIP).is_empty());
        }
        Ok(())
    })
}
