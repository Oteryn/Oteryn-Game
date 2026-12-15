use serde::Deserialize;
use serde_json::Value;
use uuid::Uuid;

const MAX_EXACT_INTEGER: i64 = 9_007_199_254_740_991;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Rejection {
    Invalid,
    Unsupported,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    version: i64,
    event_id: Uuid,
    occurred_at_ms: i64,
    kind: String,
    actor: Value,
    session: Value,
    payload: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Actor {
    pub(crate) account_id: Uuid,
    pub(crate) character_id: Uuid,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SessionRef {
    game_session_id: Uuid,
    generation: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Started {
    client_version: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ended {
    duration_ms: i64,
    reason: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Died {
    level: i64,
    cause: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Leveled {
    previous_level: i64,
    level: i64,
}

pub(crate) enum Fact {
    SessionStarted(Option<String>),
    SessionEnded { duration_ms: i64, reason: String },
    Death { level: i64, cause: String },
    Level { previous_level: i64, level: i64 },
}

pub(crate) struct Event {
    pub(crate) at_ms: i64,
    pub(crate) actor: Actor,
    pub(crate) session_id: Uuid,
    pub(crate) generation: u64,
    pub(crate) fact: Fact,
}

fn decode<T: serde::de::DeserializeOwned>(value: Value) -> Result<T, Rejection> {
    serde_json::from_value(value).map_err(|_| Rejection::Invalid)
}

impl Event {
    pub(crate) fn decode(event_id: Uuid, value: Value) -> Result<Self, Rejection> {
        // Unknown revisions may have a different shape entirely.
        if value["version"]
            .as_i64()
            .is_some_and(|version| version != 1)
        {
            return Err(Rejection::Unsupported);
        }
        let envelope: Envelope = decode(value)?;
        if envelope.version != 1
            || envelope.event_id != event_id
            || event_id.is_nil()
            || !(0..=MAX_EXACT_INTEGER).contains(&envelope.occurred_at_ms)
        {
            return Err(Rejection::Invalid);
        }
        let fact = match envelope.kind.as_str() {
            "SESSION_STARTED" => {
                let Started { client_version } = decode(envelope.payload)?;
                let version: Option<String> = decode(client_version)?;
                if version.as_ref().is_some_and(|v| {
                    v.is_empty()
                        || v.len() > 64
                        || !v
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b".+_-".contains(&b))
                }) {
                    return Err(Rejection::Invalid);
                }
                Fact::SessionStarted(version)
            }
            "SESSION_ENDED" => {
                let Ended {
                    duration_ms,
                    reason,
                } = decode(envelope.payload)?;
                if !(0..=MAX_EXACT_INTEGER).contains(&duration_ms)
                    || !matches!(
                        reason.as_str(),
                        "LOGOUT"
                            | "DISCONNECTED"
                            | "KICKED"
                            | "HANDOFF"
                            | "SHUTDOWN"
                            | "REPLACED"
                            | "OTHER"
                    )
                {
                    return Err(Rejection::Invalid);
                }
                Fact::SessionEnded {
                    duration_ms,
                    reason,
                }
            }
            "PLAYER_DIED" => {
                let Died { level, cause } = decode(envelope.payload)?;
                if !(1..=MAX_EXACT_INTEGER).contains(&level)
                    || !matches!(
                        cause.as_str(),
                        "CREATURE" | "PLAYER" | "ENVIRONMENT" | "OTHER"
                    )
                {
                    return Err(Rejection::Invalid);
                }
                Fact::Death { level, cause }
            }
            "LEVEL_CHANGED" => {
                let Leveled {
                    previous_level,
                    level,
                } = decode(envelope.payload)?;
                if !(1..=MAX_EXACT_INTEGER).contains(&level)
                    || !(1..=MAX_EXACT_INTEGER).contains(&previous_level)
                    || level == previous_level
                {
                    return Err(Rejection::Invalid);
                }
                Fact::Level {
                    previous_level,
                    level,
                }
            }
            _ => return Err(Rejection::Unsupported),
        };
        let actor: Actor = decode(envelope.actor)?;
        let session: SessionRef = decode(envelope.session)?;
        let generation: u64 = session.generation.parse().map_err(|_| Rejection::Invalid)?;
        if generation == 0
            || generation.to_string() != session.generation
            || session.game_session_id.is_nil()
            || actor.account_id.is_nil()
            || actor.character_id.is_nil()
        {
            return Err(Rejection::Invalid);
        }

        Ok(Self {
            at_ms: envelope.occurred_at_ms,
            actor,
            session_id: session.game_session_id,
            generation,
            fact,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn level() -> (Uuid, Value) {
        let id = Uuid::from_u128(1);
        let event = json!({
            "version": 1,
            "event_id": id,
            "occurred_at_ms": 1_799_999_999_999_i64,
            "kind": "LEVEL_CHANGED",
            "actor": {"account_id": Uuid::from_u128(2), "character_id": Uuid::from_u128(3)},
            "session": {"game_session_id": Uuid::from_u128(4), "generation": "18446744073709551615"},
            "payload": {"previous_level": 6, "level": 7}
        });
        (id, event)
    }

    #[test]
    fn accepts_exact_session_fence_and_rejects_open_payload() -> Result<(), Rejection> {
        let (id, mut raw) = level();
        let event = Event::decode(id, raw.clone())?;
        assert_eq!(event.generation, u64::MAX);
        raw["payload"]["name"] = json!("unexpected");
        assert_eq!(Event::decode(id, raw).err(), Some(Rejection::Invalid));
        Ok(())
    }

    #[test]
    fn unsupported_revisions_and_invalid_fences_are_distinct() {
        let (id, mut raw) = level();
        raw["session"]["generation"] = json!("01");
        assert_eq!(
            Event::decode(id, raw.clone()).err(),
            Some(Rejection::Invalid)
        );
        raw["version"] = json!(2);
        assert_eq!(Event::decode(id, raw).err(), Some(Rejection::Unsupported));
    }
}
