//! Typed guild requests over capability 40.
use guild::activity::{self, ActivityCursor, ActivityPage, ActivityQuery};
use oteryn_session::guild_guest::{self, GuestRoom};
pub use oteryn_session::{ChatDisposition, CommandStatus, guild};
use oteryn_session::{Session, SessionError, SessionStream};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuildCommand {
    Intent(guild::GuildIntent),
    Query(guild::GuildQuery),
    ChatOwn,
    SetMessage(guild::GuildTextIntent),
    /// One page of the member activity history (capability 657).
    Activity(ActivityQuery),
    /// Every guild chat this session was invited to as a guest (capability 656).
    GuestRooms,
    /// Invite a guest to the own guild's chat, or exclude one, by name (capability 801).
    GuestEdit {
        name: String,
        invite: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuildReply {
    Intent {
        status: CommandStatus,
        result: Option<guild::GuildIntentResult>,
    },
    Query {
        status: CommandStatus,
        result: Option<guild::GuildQueryResult>,
    },
    Activity {
        /// The cursor the page continues; `None` for the first page.
        before: Option<ActivityCursor>,
        result: Option<ActivityPage>,
    },
    GuestRooms {
        result: Option<Vec<GuestRoom>>,
    },
    GuestEdit(ChatDisposition),
}

/// Activity and guest rooms extend `GUILD_QUERY`, so capability 40 owns their command.
async fn query_extension<S: SessionStream>(
    session: &mut Session<S>,
    capability: u32,
    payload: &[u8],
) -> Result<Option<Vec<u8>>, SessionError> {
    if !session.is_selected(capability) {
        return Err(SessionError::CapabilityNotSelected { capability });
    }
    let reply = session
        .gated_command(
            guild::CAPABILITY_GUILD_V1,
            guild::COMMAND_TYPE_GUILD_QUERY,
            payload,
        )
        .await?;
    Ok(matches!(
        reply.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    )
    .then_some(reply.payload))
}

async fn activity_page<S: SessionStream>(
    session: &mut Session<S>,
    query: &ActivityQuery,
) -> Result<GuildReply, SessionError> {
    let capability = activity::CAPABILITY_GUILD_ACTIVITY_V1;
    let payload =
        activity::encode_activity_query(query).map_err(|_| SessionError::SessionUnusable)?;
    let result = query_extension(session, capability, &payload)
        .await?
        .map(|payload| activity::decode_activity_page(&payload))
        .transpose()
        .map_err(|_| SessionError::SessionUnusable)?;
    // The decoder keeps one page in order; the page as a whole must lie before its cursor.
    if result.as_ref().is_some_and(|page| {
        page.guild != query.guild
            || query
                .before
                .zip(page.entries.first())
                .is_some_and(|(before, first)| {
                    (first.occurred_at_ms, first.event) >= (before.occurred_at_ms, before.event)
                })
    }) {
        return Err(SessionError::SessionUnusable);
    }
    Ok(GuildReply::Activity {
        before: query.before,
        result,
    })
}

/// One read of the room list stops here; a character is invited to far fewer guilds.
const MAX_GUEST_ROOM_PAGES: usize = 4;

/// Reads the room list: a full page continues after its last guild, within the page bound.
async fn guest_rooms<S: SessionStream>(
    session: &mut Session<S>,
) -> Result<GuildReply, SessionError> {
    let mut rooms: Vec<GuestRoom> = Vec::new();
    for _ in 0..MAX_GUEST_ROOM_PAGES {
        let after = rooms.last().map(|room| room.guild);
        let payload = guild_guest::encode_rooms_query(after)?;
        let Some(payload) = query_extension(
            session,
            guild_guest::CAPABILITY_CHAT_GUILD_GUEST_V1,
            &payload,
        )
        .await?
        else {
            return Ok(GuildReply::GuestRooms { result: None });
        };
        let page = guild_guest::decode_rooms(&payload)?;
        // The server pages in guild order, so a page that does not advance never ends.
        if page
            .first()
            .is_some_and(|room| after.is_some_and(|after| room.guild <= after))
        {
            return Err(SessionError::SessionUnusable);
        }
        let more = page.len() == guild_guest::MAX_GUEST_ROOMS;
        rooms.extend(page);
        if !more {
            break;
        }
    }
    Ok(GuildReply::GuestRooms {
        result: Some(rooms),
    })
}

pub async fn send<S: SessionStream>(
    session: &mut Session<S>,
    command: &GuildCommand,
) -> Result<GuildReply, SessionError> {
    let (kind, payload) = match command {
        GuildCommand::Activity(query) => return activity_page(session, query).await,
        GuildCommand::GuestRooms => return guest_rooms(session).await,
        GuildCommand::GuestEdit { name, invite } => {
            let outcome = session.guild_guest_edit(name, *invite).await?;
            return Ok(GuildReply::GuestEdit(outcome.disposition));
        }
        GuildCommand::Intent(value) => {
            let capability = value.required_capability();
            if !session.is_selected(capability) {
                return Err(SessionError::CapabilityNotSelected { capability });
            }
            (
                guild::COMMAND_TYPE_GUILD_INTENT,
                guild::encode_guild_intent(value),
            )
        }
        GuildCommand::ChatOwn => (
            guild::COMMAND_TYPE_GUILD_QUERY,
            guild::encode_guild_query(&guild::GuildQuery::Own),
        ),
        GuildCommand::SetMessage(value) => (
            guild::COMMAND_TYPE_GUILD_TEXT_INTENT,
            guild::encode_guild_text_intent(value),
        ),
        GuildCommand::Query(value) => (
            guild::COMMAND_TYPE_GUILD_QUERY,
            guild::encode_guild_query(value),
        ),
    };
    let capability = if matches!(command, GuildCommand::SetMessage(_)) {
        guild::CAPABILITY_GUILD_TEXT_V1
    } else {
        guild::CAPABILITY_GUILD_V1
    };
    let payload = payload.map_err(|_| SessionError::CapabilityNotSelected { capability })?;
    let reply = session.gated_command(capability, kind, &payload).await?;
    let accepted = matches!(
        reply.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    );
    match command {
        GuildCommand::Intent(_) | GuildCommand::SetMessage(_) => Ok(GuildReply::Intent {
            status: reply.status,
            result: accepted
                .then(|| guild::decode_guild_intent_result(&reply.payload))
                .transpose()
                .map_err(|_| SessionError::SessionUnusable)?,
        }),
        _ => Ok(GuildReply::Query {
            status: reply.status,
            result: accepted
                .then(|| guild::decode_guild_query_result(&reply.payload))
                .transpose()
                .map_err(|_| SessionError::SessionUnusable)?,
        }),
    }
}
