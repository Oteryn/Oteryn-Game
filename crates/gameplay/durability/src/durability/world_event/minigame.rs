//! Event occurrence scoring under the physical quest callback's fenced transaction.
use super::{DurabilityError, Postgres, Transaction, WorldId};
use crate::domain::CharacterId;
use crate::foundation::ChannelId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use oteryn_gameplay_quests::quest::world_callbacks::{
    Callback,
    event_minigames::{Action, Currency, Policy, policy},
};

#[derive(Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Activity {
    hits: u16,
    awards: u16,
    ready_at: i64,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Feast {
    channel: [u8; 16],
    expires_at: i64,
    phase: u8,
    hits: u16,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Scorecard {
    joined: bool,
    festive_points: u32,
    entry_points: u32,
    activities: BTreeMap<u8, Activity>,
    feast: Option<Feast>,
}

#[cfg(test)]
mod tests;

impl Scorecard {
    fn apply(&mut self, action: Action, channel: [u8; 16], now: i64) -> bool {
        match action {
            Action::Join {} => {
                self.joined = true;
                true
            }
            _ if !self.joined => false,
            Action::Score {
                activity,
                hits,
                points,
                max_awards,
                cooldown_seconds,
                currency,
            } => {
                let score = self.activities.entry(activity).or_default();
                if now < score.ready_at || score.awards >= max_awards || score.hits >= hits {
                    return false;
                }
                if score.hits + 1 == hits {
                    let balance = match currency {
                        Currency::Reward => &mut self.festive_points,
                        Currency::Entry => &mut self.entry_points,
                    };
                    let Some(credited) = balance.checked_add(points) else {
                        return false;
                    };
                    *balance = credited;
                    score.awards += 1;
                    score.hits = 0;
                } else {
                    score.hits += 1;
                }
                score.ready_at = now.saturating_add(cooldown_seconds);
                true
            }
            Action::EnterFeast {
                cost,
                duration_seconds,
            } => {
                if self
                    .feast
                    .as_ref()
                    .is_some_and(|feast| feast.expires_at > now)
                {
                    return false;
                }
                let Some(balance) = self.entry_points.checked_sub(cost) else {
                    return false;
                };
                self.entry_points = balance;
                self.feast = Some(Feast {
                    channel,
                    expires_at: now.saturating_add(duration_seconds),
                    phase: 0,
                    hits: 0,
                });
                true
            }
            Action::FeastStep { phase, hits } => {
                let Some(feast) = self
                    .feast
                    .as_mut()
                    .filter(|f| f.allows(channel, now, phase))
                else {
                    return false;
                };
                if feast.hits >= hits {
                    return false;
                }
                feast.hits += 1;
                if feast.hits == hits {
                    feast.phase += 1;
                    feast.hits = 0;
                }
                true
            }
            Action::Settle { phase, points } => {
                if !self
                    .feast
                    .as_ref()
                    .is_some_and(|f| f.allows(channel, now, phase))
                {
                    return false;
                }
                let Some(credited) = self.festive_points.checked_add(points) else {
                    return false;
                };
                self.festive_points = credited;
                self.feast = None;
                true
            }
        }
    }
}

impl Feast {
    fn allows(&self, channel: [u8; 16], now: i64, phase: u8) -> bool {
        self.channel == channel && now < self.expires_at && self.phase == phase
    }
}

fn occurrence_day(policy: &Policy, month: i32, day: i32, weekday: i32) -> Option<i32> {
    let start = day - (weekday - policy.weekday).rem_euclid(7);
    let first = 1 + (policy.week - 1) * 7;
    (policy.months.contains(&month) && (first..first + 7).contains(&start)).then_some(start)
}

/// The quest writer has already authenticated the session and exact physical
/// admission. Its immutable command receipt returns before fresh effects, and
/// any later refusal rolls back this participant along with the quest writes.
pub(in crate::durability) async fn apply_callback(
    tx: &mut Transaction<'_, Postgres>,
    (world, channel): (WorldId, ChannelId),
    epoch: u64,
    character: CharacterId,
    callback: &Callback,
) -> Result<bool, DurabilityError> {
    let Some(policy) = policy(callback).map_err(|_| DurabilityError::InvalidStoredState)? else {
        return Ok(true);
    };
    if epoch == 0 {
        return Ok(false);
    }
    let date: Option<(i32, i32, i32, i32, i64)> = sqlx::query_as(
        "SELECT extract(year FROM save)::int, extract(month FROM save)::int,             extract(day FROM save)::int, extract(isodow FROM save)::int,             floor(extract(epoch FROM statement_timestamp()))::bigint          FROM game_world_reset_active a JOIN game_world_reset_epochs e USING(world_id,reset_epoch)          CROSS JOIN LATERAL (SELECT e.activated_at AT TIME ZONE 'Europe/Berlin' AS save) d          WHERE a.world_id=encode($1,'hex')::uuid AND a.reset_epoch=$2::text::numeric FOR SHARE OF a",
    )
    .bind(world.as_bytes().as_slice())
    .bind(epoch.to_string())
    .fetch_optional(&mut **tx)
    .await?;
    let Some((year, month, day, weekday, now)) = date else {
        return Ok(false);
    };
    let Some(start) = occurrence_day(policy, month, day, weekday) else {
        return Ok(false);
    };
    let stored: Option<serde_json::Value> = sqlx::query_scalar(
        "SELECT score FROM game_event_minigame_scores          WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid            AND event_key=$3 AND season_start=make_date($4,$5,$6) FOR UPDATE",
    )
    .bind(character.as_bytes().as_slice())
    .bind(world.as_bytes().as_slice())
    .bind(&policy.event)
    .bind(year)
    .bind(month)
    .bind(start)
    .fetch_optional(&mut **tx)
    .await?;
    let mut score: Scorecard = stored
        .map(serde_json::from_value)
        .transpose()
        .map_err(|_| DurabilityError::InvalidStoredState)?
        .unwrap_or_default();
    if !score.apply(policy.action, *channel.as_bytes(), now) {
        return Ok(false);
    }
    let score = serde_json::to_value(score).map_err(|_| DurabilityError::InvalidStoredState)?;
    sqlx::query(
        "INSERT INTO game_event_minigame_scores(character_id,world_id,event_key,season_start,score)          VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,make_date($4,$5,$6),$7)          ON CONFLICT (character_id,world_id,event_key,season_start) DO UPDATE SET score=excluded.score",
    )
    .bind(character.as_bytes().as_slice())
    .bind(world.as_bytes().as_slice())
    .bind(&policy.event)
    .bind(year)
    .bind(month)
    .bind(start)
    .bind(score)
    .execute(&mut **tx)
    .await?;
    Ok(true)
}
