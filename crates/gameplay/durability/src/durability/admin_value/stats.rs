//! Fenced read of the canonical stats aggregates used by ADM-G10 previews.
use super::{Error, LockedCharacter, Refusal};
use serde::Serialize;

mod correction;
pub use correction::{
    CorrectionAudit, CorrectionPlan, CorrectionRules, PendingCorrection, StatsPatch,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StatsSnapshot {
    pub character_revision: String,
    pub lease_generation: String,
    pub admission_revision: String,
    pub ruleset_revision: String,
    pub profile_revision: String,
    pub policy_revision: String,
    pub reward_revision: String,
    pub simulation_revision: String,
    pub evidence_revision: String,
    pub declaration_revision: String,
    pub content_revision: String,
    pub level: i64,
    pub total_experience: i64,
    pub vocation: String,
    pub magic: (i32, i64),
    pub skills: [(i32, i64); 7],
    pub stamina_minutes: i32,
    pub position_saved: bool,
    pub saved_vitals: Option<(i32, i32)>,
    pub capacity_override: Option<u32>,
    pub blessings: Vec<String>,
}

impl LockedCharacter<'_, '_> {
    pub async fn read_stats(&mut self) -> Result<StatsSnapshot, Error> {
        if self.is_online() {
            return Err(Error::Refused(Refusal::PreconditionFailed));
        }
        let character = self.target.character;
        let blocked: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM game_character_pending_respawns WHERE character_id=$1)
              OR EXISTS(SELECT 1 FROM game_store_character_service_reservations
                        WHERE character_id=$1 AND state=1)
              OR EXISTS(SELECT 1 FROM game_activity_handoff_participants p
                        JOIN game_activity_handoff_groups g USING(handoff_id)
                        WHERE p.character_id=$1 AND g.state=1)",
        )
        .bind(character)
        .fetch_one(&mut **self.tx)
        .await?;
        if blocked {
            return Err(Error::Refused(Refusal::PreconditionFailed));
        }

        use sqlx::Row;
        let progression = sqlx::query(
            "SELECT level, total_experience, ruleset_revision, profile_revision, content_revision,
                    policy_revision, reward_revision, simulation_revision, evidence_revision,
                    declaration_revision
             FROM game_character_progression_state
             WHERE character_id=$1 AND character_revision=$2::numeric",
        )
        .bind(character)
        .bind(&self.revision)
        .fetch_optional(&mut **self.tx)
        .await?;
        let Some(progression) = progression else {
            return Err(Error::Refused(Refusal::PreconditionFailed));
        };

        let row = sqlx::query(
            "SELECT vocation, magic_level, mana_spent, fist_level, fist_tries, club_level,
                    club_tries, sword_level, sword_tries, axe_level, axe_tries, distance_level,
                    distance_tries, shielding_level, shielding_tries, fishing_level, fishing_tries,
                    stamina_minutes
             FROM game_character_build_state WHERE character_id=$1",
        )
        .bind(character)
        .fetch_optional(&mut **self.tx)
        .await?;
        let (vocation, magic, skills, stamina_minutes) = read_build(row.as_ref())?;
        let position: Option<(Option<i32>, Option<i32>)> = sqlx::query_as(
            "SELECT health, mana FROM game_character_last_positions
             WHERE character_id=$1 AND world_id=$2",
        )
        .bind(character)
        .bind(self.target.world)
        .fetch_optional(&mut **self.tx)
        .await?;
        let capacity_override = super::read_capacity_override(self.tx, character)
            .await
            .map_err(Error::ReadFailed)?;
        let blessings: Vec<String> = sqlx::query_scalar(
            "SELECT blessing_key FROM game_character_blessings
             WHERE character_id=$1 ORDER BY blessing_key COLLATE \"C\" LIMIT 33",
        )
        .bind(character)
        .fetch_all(&mut **self.tx)
        .await?;
        if blessings.len() > 32 {
            return Err(Error::ReadFailed(
                super::DurabilityError::InvalidStoredState,
            ));
        }

        Ok(StatsSnapshot {
            character_revision: self.revision.clone(),
            lease_generation: self.lease.clone(),
            admission_revision: self.admission_revision.clone(),
            ruleset_revision: progression.try_get("ruleset_revision")?,
            profile_revision: progression.try_get("profile_revision")?,
            content_revision: progression.try_get("content_revision")?,
            policy_revision: progression.try_get("policy_revision")?,
            reward_revision: progression.try_get("reward_revision")?,
            simulation_revision: progression.try_get("simulation_revision")?,
            evidence_revision: progression.try_get("evidence_revision")?,
            declaration_revision: progression.try_get("declaration_revision")?,
            level: progression.try_get("level")?,
            total_experience: progression.try_get("total_experience")?,
            vocation,
            magic,
            skills,
            stamina_minutes,
            position_saved: position.is_some(),
            saved_vitals: position.and_then(|(health, mana)| health.zip(mana)),
            capacity_override,
            blessings,
        })
    }
}

type Skills = [(i32, i64); 7];
type BuildStats = (String, (i32, i64), Skills, i32);

fn read_build(row: Option<&sqlx::postgres::PgRow>) -> Result<BuildStats, Error> {
    use sqlx::Row;
    let Some(row) = row else {
        return Ok((
            super::super::character_build::NO_VOCATION.to_owned(),
            (0, 0),
            [(i32::from(super::super::character_build::MIN_SKILL_LEVEL), 0); 7],
            2520,
        ));
    };
    let mut skills = [(0, 0); 7];
    for (index, skill) in skills.iter_mut().enumerate() {
        *skill = (row.try_get(3 + index * 2)?, row.try_get(4 + index * 2)?);
    }
    Ok((
        row.try_get("vocation")?,
        (row.try_get("magic_level")?, row.try_get("mana_spent")?),
        skills,
        row.try_get("stamina_minutes")?,
    ))
}
