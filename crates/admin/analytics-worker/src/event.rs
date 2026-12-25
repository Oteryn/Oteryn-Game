use serde::Deserialize;
use serde_json::Value;
use uuid::Uuid;

const MINUTE_MS: i64 = 60_000;
const MAX_KEY_BYTES: usize = 128;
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Kills {
    creature_key: String,
    count: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Drops {
    creature_key: String,
    item_key: String,
    count: i64,
}

/// What one producer counted in one UTC minute. Nobody's Character is in it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct MinuteCount {
    pub(crate) at_ms: i64,
    pub(crate) creature_key: String,
    /// `None` for the kills of the creature.
    pub(crate) item_key: Option<String>,
    pub(crate) count: i64,
}

pub(crate) enum Observation {
    Individual(Event),
    Minute(MinuteCount),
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

impl MinuteCount {
    fn of(envelope: Envelope) -> Result<Self, Rejection> {
        let (creature_key, item_key, count) = if envelope.kind == "LOOT_DROP_AGG" {
            let drops: Drops = decode(envelope.payload)?;
            (drops.creature_key, Some(drops.item_key), drops.count)
        } else {
            let kills: Kills = decode(envelope.payload)?;
            (kills.creature_key, None, kills.count)
        };
        // PostgreSQL stores no NUL in a text.
        let valid = |key: &String| (1..=MAX_KEY_BYTES).contains(&key.len()) && !key.contains('\0');
        if !envelope.actor.is_null()
            || !envelope.session.is_null()
            || envelope.occurred_at_ms % MINUTE_MS != 0
            || !(1..=MAX_EXACT_INTEGER).contains(&count)
            || !valid(&creature_key)
            || !item_key.as_ref().is_none_or(valid)
        {
            return Err(Rejection::Invalid);
        }
        Ok(Self {
            at_ms: envelope.occurred_at_ms,
            creature_key,
            item_key,
            count,
        })
    }
}

impl Observation {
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
        match envelope.kind.as_str() {
            "LOOT_DROP_AGG" | "CREATURE_KILL_AGG" => MinuteCount::of(envelope).map(Self::Minute),
            _ => Event::of(envelope).map(Self::Individual),
        }
    }
}

impl Event {
    fn of(envelope: Envelope) -> Result<Self, Rejection> {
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

    impl Event {
        fn decode(id: Uuid, value: Value) -> Result<Self, Rejection> {
            match Observation::decode(id, value)? {
                Observation::Individual(event) => Ok(event),
                Observation::Minute(_) => Err(Rejection::Unsupported),
            }
        }
    }

    fn minute(raw: Value) -> Result<MinuteCount, Rejection> {
        match Observation::decode(Uuid::from_u128(1), raw)? {
            Observation::Minute(count) => Ok(count),
            Observation::Individual(_) => Err(Rejection::Unsupported),
        }
    }

    /// The same envelopes that the producer of the Game is tested with.
    #[test]
    fn counts_of_a_minute_come_without_an_actor() -> Result<(), Box<dyn std::error::Error>> {
        let of = |fixture: &str| -> Result<Value, serde_json::Error> {
            let mut raw: Value = serde_json::from_str(fixture)?;
            raw["event_id"] = json!(Uuid::from_u128(1));
            Ok(raw)
        };
        let kills = of(include_str!(
            "../../../../docs/contracts/admin-control/v1/fixtures/adm-g9/creature-kill-agg.json"
        ))?;
        let drops = of(include_str!(
            "../../../../docs/contracts/admin-control/v1/fixtures/adm-g9/loot-drop-agg.json"
        ))?;
        let expected = |item_key: Option<&str>, count| MinuteCount {
            at_ms: 1_796_625_000_000,
            creature_key: "oteryn:creature.rat".into(),
            item_key: item_key.map(Into::into),
            count,
        };
        assert_eq!(minute(kills), Ok(expected(None, 12)));
        assert_eq!(
            minute(drops.clone()),
            Ok(expected(Some("oteryn:item.tibia.i3031"), 31))
        );
        let wrong = [
            ("/occurred_at_ms", json!(1_796_625_000_001_i64)),
            ("/actor", json!({})),
            ("/session", json!({})),
            ("/payload/count", json!(0)),
            ("/payload/item_key", json!("")),
            ("/payload/item_key", json!("a\0b")),
            ("/payload/creature_key", json!("k".repeat(129))),
        ];
        for (field, value) in wrong {
            let mut raw = drops.clone();
            *raw.pointer_mut(field).ok_or("the field")? = value;
            assert_eq!(minute(raw), Err(Rejection::Invalid), "{field}");
        }
        Ok(())
    }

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
