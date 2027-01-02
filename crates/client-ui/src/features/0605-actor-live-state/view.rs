use super::state::{ActorLiveState, QueryError};
use oteryn_client_runtime::{combat::EntityRef, raw_feature::live_status::ManaShieldStatus};

pub fn follow_caption(follow: Option<EntityRef>, row: EntityRef) -> Option<&'static str> {
    (follow == Some(row)).then_some(tr!("Following"))
}

pub fn shield_capacity(capacity: Option<ManaShieldStatus>) -> Option<String> {
    capacity.map(|shield| match shield.maximum {
        Some(maximum) => format!("{}/{maximum}", shield.remaining),
        None => shield.remaining.to_string(),
    })
}

/// Only what went wrong: a player who follows nobody reads nothing, as in OTClient.
pub fn follow_feedback(state: &ActorLiveState) -> Option<&'static str> {
    Some(match state.follow? {
        Ok(_) => return None,
        Err(QueryError::Refused) => tr!("Follow state query was refused."),
        Err(QueryError::Expired) => tr!("Follow state query result expired."),
        Err(QueryError::InvalidReply) => tr!("Invalid follow state reply."),
        Err(QueryError::Unavailable) => tr!("Follow state query is unavailable."),
    })
}

/// Only what went wrong: no shield is the usual state and needs no line.
pub fn shield_feedback(state: &ActorLiveState) -> Option<&'static str> {
    Some(match state.shield? {
        Ok(_) => return None,
        Err(QueryError::Refused) => tr!("Mana shield query was refused."),
        Err(QueryError::Expired) => tr!("Mana shield query result expired."),
        Err(QueryError::InvalidReply) => tr!("Invalid mana shield reply."),
        Err(QueryError::Unavailable) => tr!("Mana shield query is unavailable."),
    })
}
