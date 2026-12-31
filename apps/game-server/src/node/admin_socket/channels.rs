//! Which Channel of this node a socket request runs on.
use super::{CheckoutOutcome, DurabilityRoot, E, FRAME_TIMEOUT, Reply, RescuePlacementMap, Scope};
use super::{read_error, refused};
use crate::foundation::GameSessionId;
use crate::node::admin_outfit_correction::OutfitCorrectionExecutor;
use crate::node::uuid_bytes;
use oteryn_admin_contracts::{Operation, Request};
use tokio::time::{Instant, timeout_at};

/// One Channel of this node as the socket reaches it.
pub(in crate::node) struct ChannelAdmin<'a, 'f, 's> {
    pub scope: Scope<'a>,
    pub rescue_map: RescuePlacementMap<'a>,
    pub outfit_correction: Option<OutfitCorrectionExecutor<'a, 'f, 's>>,
}

/// How a request finds its Channel when the node has several.
#[derive(Debug, PartialEq, Eq)]
enum Way<'r> {
    /// The Channel that the request names.
    Named(&'r str),
    /// The Channel that holds the current session of this character.
    Session(&'r str),
    /// The first Channel, whose own checks answer the request.
    First,
}

/// A command that names its Channel goes there. One about a character that names none goes to the
/// Channel of that character's session. All others concern the World or the node, and the first
/// Channel is their fence.
fn way(request: &Request) -> Way<'_> {
    match Operation::parse(&request.operation) {
        Some(
            Operation::CharacterRescueTeleport
            | Operation::CharacterSessionDisconnect
            | Operation::WorldSpawnCreature,
        ) => request
            .params
            .get("channel_id")
            .and_then(serde_json::Value::as_str)
            .map_or(Way::First, Way::Named),
        Some(
            Operation::CharacterOutfitCorrect | Operation::PlayerKick | Operation::PlayerMessage,
        ) => request
            .target
            .character_id
            .as_deref()
            .filter(|id| uuid_bytes(id).is_some())
            .map_or(Way::First, Way::Session),
        _ => Way::First,
    }
}

/// The Channel that serves this request. With one Channel it is always that one, and nothing is
/// read.
///
/// A name or a session of no Channel here goes to the first Channel. The Channel that is found
/// proves the session again under its own locks, so a character that moved meanwhile is answered
/// as not found and never reached twice.
pub(super) async fn route<'c, 'a, 'f, 's>(
    root: &DurabilityRoot,
    request: &Request,
    channels: &'c [ChannelAdmin<'a, 'f, 's>],
) -> Result<Option<&'c ChannelAdmin<'a, 'f, 's>>, Reply> {
    let found = if channels.len() <= 1 {
        None
    } else {
        match way(request) {
            Way::First => None,
            Way::Named(named) => channels
                .iter()
                .find(|channel| channel.scope.channel == named),
            Way::Session(character) => session(root, character, channels).await?,
        }
    };
    Ok(found.or(channels.first()))
}

/// Where the character plays now. A player in an instance or a house has no Channel in the
/// session; the Channel that carries the connection serves this player.
async fn session<'c, 'a, 'f, 's>(
    root: &DurabilityRoot,
    character: &str,
    channels: &'c [ChannelAdmin<'a, 'f, 's>],
) -> Result<Option<&'c ChannelAdmin<'a, 'f, 's>>, Reply> {
    let Some(first) = channels.first() else {
        return Ok(None);
    };
    let deadline = Instant::now() + FRAME_TIMEOUT;
    let CheckoutOutcome::Acquired(mut holder) = root.checkout_ready().checkout_outcome() else {
        return Err(refused(E::AdmBusy));
    };
    let read = timeout_at(
        deadline,
        sqlx::query_as::<_, (Option<String>, String, String)>(CURRENT_SESSION)
            .bind(character)
            .bind(&first.scope.world)
            .fetch_optional(&mut *holder),
    )
    .await;
    let current = match read {
        Ok(read) => read.map_err(read_error)?,
        Err(_) => return Err(refused(E::AdmBusy)),
    };
    // The command checks out the same connection next.
    holder.return_to_pool().await;
    if root.await_ready_by(deadline).await.is_err() {
        return Err(refused(E::AdmBusy));
    }
    let Some((channel, session, generation)) = current else {
        return Ok(None);
    };
    if let Some(channel) = channel {
        return Ok(channels.iter().find(|here| here.scope.channel == channel));
    }
    let (Some(session), Ok(generation)) = (
        uuid_bytes(&session).and_then(|id| GameSessionId::decode(&id).ok()),
        generation.parse(),
    ) else {
        return Err(Reply::ReadFailed);
    };
    Ok(channels.iter().find(|here| {
        here.scope
            .messages
            .as_ref()
            .is_some_and(|messages| messages.holds(session, generation))
    }))
}

/// A character has one guard row, and the guard names one session.
const CURRENT_SESSION: &str = "SELECT s.runtime_scope_channel_id::text, s.game_session_id::text,
            s.current_generation::text
     FROM game_durability_admission_character_guards c
     JOIN game_durability_reconnect_sessions s
       ON s.game_session_id = c.holder_game_session_id AND s.character_id = c.character_id
     WHERE c.character_id = $1::text::uuid AND c.world_id = $2::text::uuid AND s.session_state = 2";

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]
    use super::*;

    const CHANNEL: &str = "01890a4c-3b2a-7c01-8d11-9a321b7c0004";
    const CHARACTER: &str = "01890a4c-3b2a-7c01-8d11-9a321b7c0005";

    fn request(
        operation: Operation,
        params: serde_json::Value,
        character: Option<&str>,
    ) -> Request {
        let mut request: Request = serde_json::from_slice(include_bytes!(
            "../../../../../docs/contracts/admin-control/v1/fixtures/gpo-2/publish-request.json"
        ))
        .expect("fixture request");
        request.operation = operation.name().into();
        request.params = params;
        request.target.character_id = character.map(Into::into);
        request
    }

    #[test]
    fn a_command_that_names_its_channel_goes_there() {
        for operation in [
            Operation::CharacterRescueTeleport,
            Operation::CharacterSessionDisconnect,
            Operation::WorldSpawnCreature,
        ] {
            let named = serde_json::json!({ "channel_id": CHANNEL });
            let named = request(operation, named, Some(CHARACTER));
            assert_eq!(way(&named), Way::Named(CHANNEL));
            let unnamed = request(operation, serde_json::json!({}), Some(CHARACTER));
            assert_eq!(way(&unnamed), Way::First);
        }
    }

    #[test]
    fn a_command_about_a_character_follows_the_session() {
        for operation in [
            Operation::CharacterOutfitCorrect,
            Operation::PlayerKick,
            Operation::PlayerMessage,
        ] {
            let request = |character| request(operation, serde_json::json!({}), character);
            assert_eq!(way(&request(Some(CHARACTER))), Way::Session(CHARACTER));
            for invalid in [None, Some("not-a-uuid")] {
                assert_eq!(way(&request(invalid)), Way::First);
            }
        }
    }

    #[test]
    fn a_command_about_the_world_or_the_node_runs_on_the_first_channel() {
        for operation in [
            Operation::NodeDrain,
            Operation::WorldBroadcast,
            Operation::WorldSaveNow,
        ] {
            let request = request(operation, serde_json::json!({}), None);
            assert_eq!(way(&request), Way::First);
        }
    }
}
