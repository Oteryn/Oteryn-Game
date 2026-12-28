//! The experience and the Bestiary count of an ordinary kill, decided in memory and saved later (channel memory save
//! design 8.2).
//!
//! The plan is the one of the transaction: the same split of the damage, the same bonuses and the
//! same amount. Only the facts come from memory: pictures of the stored rows that are at most
//! three seconds old, and the level and total of the experience gate. Whatever this route is not
//! sure about keeps the route of today. The route of a death is chosen once, so its experience is
//! never in the list and in a transaction of its own.

use crate::domain::CharacterId;
use crate::foundation::{ChannelRuntimeV1, GameSessionId};
use std::collections::BTreeMap;

/// Every Character with a body here, and its session.
pub fn local_characters(
    runtime: &ChannelRuntimeV1,
) -> Option<BTreeMap<CharacterId, GameSessionId>> {
    let mut local = BTreeMap::new();
    for (actor, _, session) in runtime.positioned_player_census().ok()? {
        let Ok(lease) = runtime.bound_attacker_lease(actor, session) else {
            continue;
        };
        local.insert(
            CharacterId::from_bytes(*lease.character_id().as_bytes()).ok()?,
            session,
        );
    }
    Some(local)
}
