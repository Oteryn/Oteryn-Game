//! The pass of a login or a reconnect. It writes only for one account, one character and the
//! Channel that the character enters, so it runs beside the passes of other players.
use super::super::DurabilityError;
use super::super::admission_journal::JournalBackend;
use super::super::db::IssuedSemanticPass;
use super::super::db::pass_locks::{PassKey, PassKeys};
use crate::foundation::{CharacterId, RuntimeScopeRefV1};
use std::future::Future;

/// The owners of a player's admission into `scope`. The Channel is one of them because the
/// admission counts its players, and a count is wrong beside a second admission.
///
/// `None` keeps the pass alone: an Instance also has the rows of its House or activity, and those
/// belong to more players than this one.
pub(super) fn player_keys(
    account: &str,
    character: CharacterId,
    scope: RuntimeScopeRefV1,
) -> Option<PassKeys> {
    if !matches!(scope, RuntimeScopeRefV1::Channel { .. }) {
        return None;
    }
    Some(PassKeys::new([
        PassKey::account(account)?,
        PassKey::Character(*character.as_bytes()),
        PassKey::scope(scope),
    ]))
}

/// The pass of these owners beside the others, or the ordinary one with one write connection.
#[track_caller]
pub(super) fn issue_player_pass(
    backend: &JournalBackend,
    keys: Option<PassKeys>,
) -> impl Future<Output = Result<Option<IssuedSemanticPass>, DurabilityError>> + Send + '_ {
    let pass = match (backend, keys) {
        (JournalBackend::Root(root), Some(keys)) if root.has_write_lanes() => {
            Ok(root.issue_owned_pass(keys))
        }
        _ => Err(backend.try_issue_root()),
    };
    async move {
        match pass {
            Ok(shared) => shared.await.map(Some),
            Err(alone) => alone,
        }
    }
}

/// A shared pass that lost a deadlock wrote nothing, so its caller repeats it as busy.
pub(super) fn repeat_deadlock<T>(
    backend: &JournalBackend,
    result: Result<T, DurabilityError>,
) -> Result<T, DurabilityError> {
    match backend {
        JournalBackend::Root(root) => root.busy_after_deadlock(result),
        #[cfg(any(test, feature = "test-support"))]
        JournalBackend::Legacy(_) => result,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::foundation::{ChannelId, WorldId};

    #[test]
    fn only_an_admission_into_a_channel_runs_beside_others()
    -> Result<(), Box<dyn std::error::Error>> {
        let id = |last: u8| {
            let mut id = [0_u8; 16];
            (id[6], id[8], id[15]) = (0x70, 0x80, last);
            id
        };
        let account = "00112233-4455-6677-8899-aabbccddeeff";
        let character = CharacterId::from_bytes(id(1)).map_err(|error| format!("{error:?}"))?;
        let world = WorldId::from_bytes(id(2)).map_err(|error| format!("{error:?}"))?;
        let channel = ChannelId::from_bytes(id(3)).map_err(|error| format!("{error:?}"))?;
        let channel = RuntimeScopeRefV1::channel(world, channel);
        let keys = player_keys(account, character, channel).ok_or("no owners")?;
        for owner in [
            PassKey::account(account).ok_or("not an account")?,
            PassKey::Character(id(1)),
            PassKey::scope(channel),
        ] {
            assert!(keys.contains(&owner), "{owner:?}");
        }
        assert!(player_keys("not an account", character, channel).is_none());
        let house = RuntimeScopeRefV1::Instance {
            world_id: world,
            instance_id: id(4),
        };
        assert!(player_keys(account, character, house).is_none());
        Ok(())
    }
}
