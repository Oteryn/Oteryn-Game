//! The Guild window on a real session: whom an action names, and what the window then shows.
use super::{
    super::services::picks::{choose, row},
    fill, id, press, reads,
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

pub(super) const GUILD: [u8; 16] = id(5);
pub(super) const KNIGHT: [u8; 16] = id(6);
pub(super) const AURELIA: [u8; 16] = id(7);
pub(super) const BERENIKE: [u8; 16] = id(8);
pub(super) const REVISION: u64 = 23;

/// The guild of the player's Knight as the server keeps it.
pub(super) struct Guild {
    own: Option<GuildSummary>,
    members: Vec<([u8; 16], &'static str, u8)>,
}

impl Guild {
    /// Knight leads; Aurelia and Berenike have these levels.
    pub fn new(aurelia: u8, berenike: u8) -> Self {
        Self {
            own: Some(GuildSummary {
                guild: GUILD,
                name: "Red Rose".into(),
                state: 1,
                revision: REVISION,
                own_rank: 1,
                title: String::new(),
                message: String::new(),
                ranks: vec!["Leader".into(), "Vice".into(), "Member".into()],
            }),
            members: vec![
                (KNIGHT, "Knight", 1),
                (AURELIA, "Aurelia", aurelia),
                (BERENIKE, "Berenike", berenike),
            ],
        }
    }

    pub fn set_level(&mut self, character: [u8; 16], level: u8) {
        for member in &mut self.members {
            if member.0 == character {
                member.2 = level;
            }
        }
        if let Some(own) = &mut self.own {
            own.revision += 1;
            if character == KNIGHT {
                own.own_rank = level;
            }
        }
    }

    /// Knight and this vice leader change places in one change of the guild.
    pub fn hand_over(&mut self, successor: [u8; 16]) {
        self.set_level(successor, 1);
        self.set_level(KNIGHT, 2);
        if let Some(own) = &mut self.own {
            own.revision -= 1;
        }
    }

    /// `query_guild` (`dispatch-social`, `guild_intent.rs`); its roster goes by level and id.
    pub fn query(&self, payload: &[u8]) -> Result<Answer, String> {
        let result = match decode_guild_query(payload).map_err(fault)? {
            GuildQuery::Own => GuildQueryResult::Own(self.own.clone()),
            GuildQuery::Invitations => GuildQueryResult::Invitations(Vec::new()),
            GuildQuery::Roster { guild, after: None } if guild == GUILD => {
                let mut members: Vec<_> = self
                    .members
                    .iter()
                    .map(|&(character, name, level)| GuildMember {
                        character,
                        name: name.into(),
                        level,
                        title: String::new(),
                        channel: None,
                    })
                    .collect();
                members.sort_by_key(|member| (member.level, member.character));
                GuildQueryResult::Roster {
                    guild: GUILD,
                    revision: self.own.as_ref().map_or(1, |own| own.revision),
                    members,
                    next: None,
                }
            }
            other => return Err(fault(other)),
        };
        encode_guild_query_result(&result)
            .map(Answer::accept)
            .map_err(fault)
    }

    /// `reply` of `guild_intent.rs`: the result code plus one, 1 for a change that was made.
    fn intent(&mut self, payload: &[u8], code: u8) -> Result<Answer, String> {
        let intent = decode_guild_intent(payload).map_err(fault)?;
        if code == 1 {
            match intent {
                GuildIntent::SetRank {
                    character, level, ..
                } => self.set_level(character, level),
                GuildIntent::Leave { .. } => self.own = None,
                _ => {}
            }
        }
        encode_guild_intent_result(&GuildIntentResult {
            code,
            guild: GUILD,
            revision: self.own.as_ref().map(|own| own.revision),
        })
        .map(Answer::accept)
        .map_err(fault)
    }
}

/// The Guild window over a server that answers the changes with these codes, then with 1.
fn opened(size: [u32; 2], codes: &[u8]) -> TestResult<Played> {
    let mut guild = Guild::new(2, 3);
    let mut codes = VecDeque::from(codes.to_vec());
    let mut played = Played::new(
        size,
        // The names stand on the guild chat (36, over 7) and the guild texts (656).
        &[7, 36, CAPABILITY_GUILD_V1, 656, CAPABILITY_GUILD_BY_NAME_V1],
        &[],
        move |kind, payload| match kind {
            COMMAND_TYPE_GUILD_QUERY => guild.query(payload),
            COMMAND_TYPE_GUILD_INTENT => guild.intent(payload, codes.pop_front().unwrap_or(1)),
            _ => Err("no guild command".into()),
        },
    )?;
    let client = &mut played.client;
    client.wait("the guild of the session", |app| {
        Live::play(app).is_some_and(|play| play.link.guild_panel().selected)
    })?;
    client.press_own_key("0040-guild-open")?;
    reads(client, "Aurelia\nVice\nBerenike\nMember")?;
    Ok(played)
}

/// The window sent exactly this change, and nothing after it.
fn sent(played: &mut Played, intent: &GuildIntent) -> TestResult {
    let payload = played.sent(COMMAND_TYPE_GUILD_INTENT)?;
    let expected = encode_guild_intent(intent).map_err(fault)?;
    assert_eq!(payload, expected, "{intent:?}");
    Ok(())
}

#[test]
fn a_rank_goes_to_the_second_member_and_the_new_roster_shows() -> TestResult {
    scenario(|| {
        for size in SIZES {
            // 13: the guild has changed since the roster was read.
            let mut played = opened(size, &[13])?;
            let change = GuildIntent::SetRank {
                guild: GUILD,
                character: AURELIA,
                level: 3,
                expected_revision: REVISION,
            };
            choose(&mut played.client, 2, "Member")?;
            row(&mut played.client, 0, "Aurelia")?;
            press(&mut played.client, "Set rank")?;
            sent(&mut played, &change)?;
            reads(
                &mut played.client,
                "The guild has changed. Refresh and try again",
            )?;
            reads(&mut played.client, "Aurelia\nVice")?;
            press(&mut played.client, "Set rank")?;
            sent(&mut played, &change)?;
            reads(&mut played.client, "Aurelia\nMember")?;
            reads(&mut played.client, "Guild action accepted")?;
            assert!(played.unread(COMMAND_TYPE_GUILD_INTENT).is_empty());
        }
        Ok(())
    })
}

#[test]
fn an_invitation_is_sent_and_taken_back_by_name() -> TestResult {
    scenario(|| {
        for size in SIZES {
            // 6: too many open invitations; 5: no invitation to take back.
            let mut played = opened(size, &[6, 1, 1, 5])?;
            let invite = GuildIntent::Invite {
                guild: GUILD,
                name: "Bryn".into(),
            };
            let revoke = GuildIntent::RevokeInviteByName {
                guild: GUILD,
                name: "Bryn".into(),
            };
            fill(&mut played.client, 0, "Bryn")?;
            for (button, intent, answer) in [
                (
                    "Invite",
                    &invite,
                    "The guild has reached its invitation limit",
                ),
                ("Invite", &invite, "Guild action accepted"),
                ("Revoke invitation", &revoke, "Guild action accepted"),
                (
                    "Revoke invitation",
                    &revoke,
                    "That character has no open invitation to your guild",
                ),
            ] {
                press(&mut played.client, button)?;
                sent(&mut played, intent)?;
                reads(&mut played.client, answer)?;
            }
            assert!(played.unread(COMMAND_TYPE_GUILD_INTENT).is_empty());
        }
        Ok(())
    })
}

#[test]
fn leaving_names_the_own_guild_and_the_window_shows_the_answer() -> TestResult {
    scenario(|| {
        for size in SIZES {
            // 2: a leader may not leave.
            let mut played = opened(size, &[2])?;
            press(&mut played.client, "Leave guild")?;
            sent(&mut played, &GuildIntent::Leave { guild: GUILD })?;
            reads(&mut played.client, "You cannot perform this guild action")?;
            reads(&mut played.client, "Aurelia\nVice\nBerenike\nMember")?;
            press(&mut played.client, "Leave guild")?;
            sent(&mut played, &GuildIntent::Leave { guild: GUILD })?;
            reads(&mut played.client, "No guild")?;
            reads(&mut played.client, "Roster (0):")?;
        }
        Ok(())
    })
}

/// The codec refuses these values, and its error would end the session.
#[test]
fn values_no_guild_request_can_carry_leave_the_session_running() -> TestResult {
    scenario(|| {
        let mut played = opened(SIZES[0], &[])?;
        fill(&mut played.client, 0, "Abcdefghij Abcdefghij Abcdefghij")?;
        row(&mut played.client, 0, "Aurelia")?;
        for (button, reason) in [
            ("Found guild", "Enter a valid guild name"),
            ("Invite", "Enter a valid character name"),
            ("Set rank", "Choose a member and a rank"),
        ] {
            press(&mut played.client, button)?;
            reads(&mut played.client, reason)?;
        }
        assert!(played.unread(COMMAND_TYPE_GUILD_INTENT).is_empty());
        while !played.unread(COMMAND_TYPE_GUILD_QUERY).is_empty() {
            played.sent(COMMAND_TYPE_GUILD_QUERY)?;
        }
        press(&mut played.client, "Refresh")?;
        played.sent(COMMAND_TYPE_GUILD_QUERY)?;
        Ok(())
    })
}
