mod input;
pub use input::open_key;
use oteryn_client_runtime::guild::ChatDisposition;
pub use oteryn_client_runtime::guild::{GuildCommand, GuildReply, guild};

/// The longest character name the by-name requests can carry.
const MAX_CHARACTER_NAME_BYTES: usize = 29;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Intent {
    RefreshOwn,
    RefreshInvitations,
    RefreshRoster,
    MoreRoster,
    Found(String),
    Invite(String),
    Join([u8; 16]),
    Leave,
    Kick([u8; 16]),
    SetRank {
        character: [u8; 16],
        level: u8,
    },
    /// Take back the open invitation of this character (capability 801).
    RevokeInvite(String),
    /// Let this character into the guild chat as a guest (capability 801).
    InviteGuest(String),
    ExcludeGuest(String),
    /// The newest member activity (capability 657).
    Activity,
    /// The activity older than the last entry shown.
    MoreActivity,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GuildPanel {
    pub selected: bool,
    pub open: bool,
    pub pending: bool,
    pub feedback: Option<String>,
    pub own: Option<guild::GuildSummary>,
    pub invitations: Vec<guild::GuildInvitation>,
    pub roster: Vec<guild::GuildMember>,
    pub roster_revision: Option<u64>,
    pub next: Option<guild::GuildRosterCursor>,
    /// chsw (capability 513): names of the World's Channels for the roster's Channel column.
    pub channel_names: crate::social_channel::ChannelNames,
    pub activity: crate::guild_activity::GuildActivity,
    /// Capability 801: invitations and chat guests can be addressed by character name.
    pub by_name: bool,
    /// The request in flight takes back an invitation, so its refusal reads differently.
    pub revoking: bool,
}

/// The character an action by name is for. An action that cannot be sent says why.
fn named_character(panel: &mut GuildPanel, name: &str) -> Option<String> {
    let name = name.trim();
    let refusal = if !panel.by_name {
        tr!("This guild action is unavailable in this session")
    } else if panel.own.is_none() {
        tr!("You are not in a guild")
    } else if name.is_empty()
        || name.len() > MAX_CHARACTER_NAME_BYTES
        || name.chars().any(char::is_control)
    {
        tr!("Enter a valid character name")
    } else {
        return Some(name.to_owned());
    };
    panel.feedback = Some(refusal.into());
    None
}

pub fn request(panel: &mut GuildPanel, intent: Intent) -> Option<GuildCommand> {
    if !panel.selected || panel.pending {
        return None;
    }
    let command = match intent {
        Intent::Activity => return crate::guild_activity::request(panel, false),
        Intent::MoreActivity => return crate::guild_activity::request(panel, true),
        Intent::RefreshOwn => GuildCommand::Query(guild::GuildQuery::Own),
        Intent::RefreshInvitations => GuildCommand::Query(guild::GuildQuery::Invitations),
        Intent::RefreshRoster => GuildCommand::Query(guild::GuildQuery::Roster {
            guild: panel.own.as_ref()?.guild,
            after: None,
        }),
        Intent::MoreRoster => GuildCommand::Query(guild::GuildQuery::Roster {
            guild: panel.own.as_ref()?.guild,
            after: Some(panel.next?),
        }),
        Intent::Found(name) => GuildCommand::Intent(guild::GuildIntent::Found { name }),
        Intent::Invite(name) => GuildCommand::Intent(guild::GuildIntent::Invite {
            guild: panel.own.as_ref()?.guild,
            name,
        }),
        Intent::Join(guild) => GuildCommand::Intent(guild::GuildIntent::Join { guild }),
        Intent::Leave => GuildCommand::Intent(guild::GuildIntent::Leave {
            guild: panel.own.as_ref()?.guild,
        }),
        Intent::Kick(character) => GuildCommand::Intent(guild::GuildIntent::Kick {
            guild: panel.own.as_ref()?.guild,
            character,
        }),
        Intent::SetRank { character, level } => {
            let own = panel.own.as_ref()?;
            GuildCommand::Intent(guild::GuildIntent::SetRank {
                guild: own.guild,
                character,
                level,
                expected_revision: own.revision,
            })
        }
        Intent::RevokeInvite(name) => {
            let name = named_character(panel, &name)?;
            GuildCommand::Intent(guild::GuildIntent::RevokeInviteByName {
                guild: panel.own.as_ref()?.guild,
                name,
            })
        }
        Intent::InviteGuest(name) => GuildCommand::GuestEdit {
            name: named_character(panel, &name)?,
            invite: true,
        },
        Intent::ExcludeGuest(name) => GuildCommand::GuestEdit {
            name: named_character(panel, &name)?,
            invite: false,
        },
    };
    panel.revoking = matches!(
        command,
        GuildCommand::Intent(guild::GuildIntent::RevokeInviteByName { .. })
    );
    panel.pending = true;
    panel.feedback = None;
    Some(command)
}

fn guild_intent_feedback(code: u8) -> &'static str {
    // The server sends the durable GuildResult code plus one, with 14 for an invalid name.
    match code {
        1 => tr!("Guild action accepted"),
        2 => "You cannot perform this guild action",
        3 => "You are already in a guild",
        4 => "The guild is full",
        5 => "You have not been invited to this guild",
        6 => "The guild has reached its invitation limit",
        7 => "The guild is disbanding",
        8 => "The guild deadline has passed",
        9 => "That guild name is already taken",
        10 => "This account already holds a guild position",
        11 => "Premium Time is required for this guild action",
        12 => "Characters on the starter island cannot hold this guild position",
        13 => "The guild has changed. Refresh and try again",
        14 => "Enter a valid guild name",
        _ => "Invalid guild reply",
    }
}

fn guest_edit_feedback(disposition: ChatDisposition) -> &'static str {
    match disposition {
        ChatDisposition::Ok => tr!("Guild action accepted"),
        // The server gives this one answer for a missing rank and for a name it cannot use.
        ChatDisposition::NotAllowed => tr!(
            "The guild chat guests did not change. Check your guild rank, the name and whether that player is online."
        ),
        ChatDisposition::ChatUnavailable => tr!("Chat is unavailable"),
        _ => tr!("Guild request refused by the server"),
    }
}

pub fn request_message(
    own: &guild::GuildSummary,
    text: &str,
) -> Result<GuildCommand, &'static str> {
    if own.own_rank != 1 {
        return Err(tr!("Guild request refused by the server"));
    }
    if (!text.is_empty() && text.trim().is_empty())
        || text.len() > 255
        || text.chars().any(char::is_control)
    {
        return Err(tr!("Guild request refused by the server"));
    }
    Ok(GuildCommand::SetMessage(guild::GuildTextIntent {
        guild: own.guild,
        expected_revision: own.revision,
        edit: guild::GuildTextEdit::Message(text.into()),
    }))
}

pub fn apply_result(panel: &mut GuildPanel, reply: &GuildReply) {
    panel.pending = false;
    let revoking = std::mem::take(&mut panel.revoking);
    match reply {
        // Code 5 says that there is no invitation: here the named character's.
        GuildReply::Intent {
            result: Some(guild::GuildIntentResult { code: 5, .. }),
            ..
        } if revoking => {
            panel.feedback =
                Some(tr!("That character has no open invitation to your guild").into());
        }
        GuildReply::GuestEdit(disposition) => {
            panel.feedback = Some(guest_edit_feedback(*disposition).into());
        }
        GuildReply::Intent {
            result: Some(result),
            ..
        } => panel.feedback = Some(guild_intent_feedback(result.code).into()),
        GuildReply::Intent { result: None, .. } | GuildReply::Query { result: None, .. } => {
            panel.feedback = Some(tr!("Guild request refused by the server").into())
        }
        GuildReply::Query {
            result: Some(guild::GuildQueryResult::Own(value)),
            ..
        } => {
            if panel.own.as_ref().map(|own| own.guild) != value.as_ref().map(|own| own.guild) {
                panel.roster.clear();
                panel.roster_revision = None;
                panel.next = None;
                panel.activity.entries = None;
                panel.activity.next = None;
            }
            panel.own.clone_from(value);
            panel.feedback = None;
        }
        GuildReply::Activity { before, result } => {
            crate::guild_activity::apply_result(panel, *before, result.as_ref());
        }
        // The chat console owns the guest rooms.
        GuildReply::GuestRooms { .. } => {}
        GuildReply::Query {
            result: Some(guild::GuildQueryResult::Invitations(value)),
            ..
        } => {
            panel.invitations.clone_from(value);
            panel.feedback = None;
        }
        GuildReply::Query {
            result:
                Some(guild::GuildQueryResult::Roster {
                    guild,
                    revision,
                    members,
                    next,
                }),
            ..
        } => {
            if panel.own.as_ref().is_some_and(|own| own.guild == *guild) {
                panel.roster.clone_from(members);
                panel.roster_revision = Some(*revision);
                panel.next = *next;
                panel.feedback = None;
            }
        }
    }
}

#[must_use]
pub fn panel_text(panel: &GuildPanel) -> String {
    if !panel.selected {
        return tr!("Guild unavailable in this session").into();
    }
    let mut lines = vec![panel.own.as_ref().map_or_else(
        || tr!("No guild").into(),
        |g| {
            lfmt!(
                "{} — {}\r\n{}\r\nRank: {}",
                g.name,
                g.title,
                g.message,
                g.own_rank
                    .checked_sub(1)
                    .and_then(|index| g.ranks.get(usize::from(index)))
                    .map_or("unknown", String::as_str)
            )
        },
    )];
    lines.push(lfmt!("Roster ({}):", panel.roster.len()));
    lines.extend(panel.roster.iter().map(|m| {
        let row = lfmt!("{} — {} (rank {})", m.name, m.title, m.level);
        match m.channel {
            Some(_) => format!(
                "{row} — {}",
                crate::social_channel::channel_text(&panel.channel_names, m.channel)
            ),
            None => row,
        }
    }));
    lines.push(lfmt!("Invitations ({}):", panel.invitations.len()));
    lines.extend(panel.invitations.iter().map(|i| i.name.clone()));
    lines.extend(crate::guild_activity::panel_lines(panel));
    if let Some(feedback) = &panel.feedback {
        lines.push(feedback.clone());
    }
    lines.join("\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn requests_and_refusals_are_visible() {
        let mut panel = GuildPanel {
            selected: true,
            ..Default::default()
        };
        assert!(matches!(
            request(&mut panel, Intent::Found("Knights".into())),
            Some(GuildCommand::Intent(guild::GuildIntent::Found { .. }))
        ));
        apply_result(
            &mut panel,
            &GuildReply::Intent {
                status: oteryn_client_runtime::guild::CommandStatus::Accepted,
                result: Some(guild::GuildIntentResult {
                    code: 5,
                    guild: [1; 16],
                    revision: None,
                }),
            },
        );
        assert!(panel_text(&panel).ends_with("You have not been invited to this guild"));
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod flow_tests;

#[cfg(test)]
#[path = "tests/e2e_s03.rs"]
mod e2e_s03;
