use super::{BTreeMap, DurabilityError, DurabilityRoot, QuestTrackChange};
use crate::foundation::WorldId;
use oteryn_gameplay_quests::quest::last_creep_native::{self as last_creep, CompetitiveTrial};
use sqlx::PgConnection;

enum Action {
    Enter,
    Finish,
    Claim,
}

pub(super) struct TrialAction {
    rules: CompetitiveTrial,
    action: Action,
}

impl TrialAction {
    pub(super) fn for_transition(key: &str) -> Option<Self> {
        let action = match key {
            last_creep::START => Action::Enter,
            last_creep::FINISH => Action::Finish,
            last_creep::CLAIM => Action::Claim,
            _ => return None,
        };
        Some(Self {
            rules: last_creep::TRIAL,
            action,
        })
    }

    pub(super) fn reset_tracks(&self) -> Vec<String> {
        match self.action {
            Action::Enter => last_creep::form_tracks().collect(),
            Action::Finish | Action::Claim => Vec::new(),
        }
    }

    pub(super) async fn apply(
        &self,
        tx: &mut PgConnection,
        world: WorldId,
        character: &[u8],
        now: i64,
        stored: &BTreeMap<String, i64>,
        changes: &mut Vec<QuestTrackChange>,
    ) -> Result<bool, sqlx::Error> {
        let world = world.as_bytes().as_slice();
        let key = self.rules.key;
        if !matches!(self.action, Action::Finish) {
            let won: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM game_competitive_quest_winners
                 WHERE winner=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid
                 AND trial_key=$3)",
            )
            .bind(character)
            .bind(world)
            .bind(key)
            .fetch_one(&mut *tx)
            .await?;
            if won || matches!(self.action, Action::Claim) {
                return Ok(won);
            }
        }

        let Some((first, end)) = calendar(tx, self.rules, now).await? else {
            return Ok(true);
        };
        let Some(round) = self.rules.round(now, first, end) else {
            return Ok(true);
        };
        match self.action {
            Action::Enter => {
                let enrolled = sqlx::query(
                    "INSERT INTO game_competitive_quest_entries AS entry
                       (character_id,world_id,trial_key,round_start)
                     SELECT encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,$4
                     WHERE NOT EXISTS (SELECT 1 FROM game_competitive_quest_winners
                       WHERE world_id=encode($2,'hex')::uuid AND trial_key=$3 AND round_start=$4)
                     ON CONFLICT (character_id,world_id,trial_key) DO UPDATE
                     SET round_start=excluded.round_start WHERE entry.round_start < excluded.round_start",
                )
                .bind(character)
                .bind(world)
                .bind(key)
                .bind(round.starts)
                .execute(&mut *tx)
                .await?;
                if enrolled.rows_affected() == 1 {
                    for track in self.reset_tracks() {
                        let before = stored.get(&track).copied().unwrap_or(0);
                        if before != 0 {
                            changes.push(QuestTrackChange { track, before, after: 0 });
                        }
                    }
                }
            }
            Action::Finish => {
                sqlx::query(
                    "INSERT INTO game_competitive_quest_winners
                       (world_id,trial_key,round_start,winner,won_at,bonus_until,respawn_rate)
                     SELECT world_id,trial_key,round_start,character_id,$5,$6,$7
                     FROM game_competitive_quest_entries
                     WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid
                       AND trial_key=$3 AND round_start=$4
                     ON CONFLICT (world_id,trial_key,round_start) DO NOTHING",
                )
                .bind(character)
                .bind(world)
                .bind(key)
                .bind(round.starts)
                .bind(now)
                .bind(end)
                .bind(self.rules.respawn_rate)
                .execute(&mut *tx)
                .await?;
            }
            Action::Claim => return Ok(false),
        }
        Ok(true)
    }
}

// The source uses the local server-save calendar. Fixed four-hour boundaries
// use scheduled Berlin 10:00 when the save's actual completion minute varies.
async fn calendar(tx: &mut PgConnection, rules: CompetitiveTrial, now: i64) -> Result<Option<(i64, i64)>, sqlx::Error> {
    sqlx::query_as(
        "WITH local_clock AS (
           SELECT timezone('Europe/Berlin', to_timestamp($1::bigint)) AS local
         )
         SELECT extract(epoch FROM (date_trunc('month', local) + make_interval(days => $2, hours => $4))
                  AT TIME ZONE 'Europe/Berlin')::bigint,
                extract(epoch FROM (date_trunc('month', local) + make_interval(days => $3, hours => $4))
                  AT TIME ZONE 'Europe/Berlin')::bigint
         FROM local_clock WHERE extract(month FROM local)::integer <> ALL($5)",
    )
    .bind(now)
    .bind(rules.first_day - 1)
    .bind(rules.final_day - 1)
    .bind(rules.save_hour)
    .bind(rules.excluded_months)
    .fetch_optional(tx)
    .await
}

impl DurabilityRoot {
    /// Read the strongest current competitive-trial modifier with its absolute expiry.
    pub async fn competitive_quest_respawn(
        &self,
        world: WorldId,
    ) -> Result<Option<(u32, i64)>, DurabilityError> {
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = super::begin_semantic_transaction(holder, deadline).await?;
                    let row: Option<(i32, i64)> = sqlx::query_as(
                        "SELECT respawn_rate, bonus_until FROM game_competitive_quest_winners
                         WHERE world_id=encode($1,'hex')::uuid
                           AND bonus_until > floor(extract(epoch FROM statement_timestamp()))::bigint
                         ORDER BY respawn_rate DESC,bonus_until DESC LIMIT 1",
                    )
                    .bind(world.as_bytes().as_slice())
                    .fetch_optional(&mut *tx)
                    .await?;
                    super::commit_semantic_transaction(tx, deadline).await?;
                    row.map(|(rate, until)| {
                        Ok((u32::try_from(rate).map_err(|_| DurabilityError::InvalidStoredState)?, until))
                    }).transpose()
                })
            })
            .await
    }
}
