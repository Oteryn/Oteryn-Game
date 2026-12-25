use super::{CorrectionPlan, Error, LockedCharacter, Refusal, Uuid};
use crate::durability::DurabilityError;
use crate::durability::experience_gate::direct_write;
use serde_json::json;

pub struct CorrectionAudit<'a> {
    pub environment: &'a str,
    pub issuer: &'a str,
    pub operation: Uuid,
    pub reason_ref: &'a str,
    /// SHA-256 of the canonical ADM logical intent from the effect owner.
    pub intent_digest: &'a [u8; 32],
}

/// The DB transaction still owns the effect. The ADM caller must record its
/// shared receipt before committing and emitting a success.
pub struct PendingCorrection {
    pub event_id: Uuid,
    pub character_revision: String,
}

impl LockedCharacter<'_, '_> {
    pub async fn stage_offline_stats(
        &mut self,
        plan: &CorrectionPlan,
        request: &oteryn_admin_contracts::Request,
        agent: &str,
        intent_digest: &[u8; 32],
    ) -> Result<PendingCorrection, Error> {
        if self.target != plan.target || self.read_stats().await? != plan.before {
            return Err(Error::Refused(Refusal::PreviewStale));
        }
        // No kill in memory may count from the value that changes here.
        direct_write(None, plan.target.character.as_bytes()).map_err(Error::WriteFailed)?;
        let event_id = sqlx::query_scalar::<_, Option<Uuid>>(
            "SELECT game_admin_apply_offline_stats($1,$2,$3,$4,$5,$6)",
        )
        .bind(sqlx::types::Json(request))
        .bind(agent)
        .bind(sqlx::types::Json(&plan.before))
        .bind(sqlx::types::Json(&plan.after))
        .bind(plan.formula_digest.as_slice())
        .bind(intent_digest.as_slice())
        .fetch_one(&mut **self.tx)
        .await?
        .ok_or(Error::Refused(Refusal::PreviewStale))?;
        self.revision.clone_from(&plan.after.character_revision);
        Ok(PendingCorrection {
            event_id,
            character_revision: plan.after.character_revision.clone(),
        })
    }

    pub async fn stage_stats(
        &mut self,
        plan: &CorrectionPlan,
        audit: CorrectionAudit<'_>,
    ) -> Result<PendingCorrection, Error> {
        if self.target != plan.target || self.read_stats().await? != plan.before {
            return Err(Error::Refused(Refusal::PreviewStale));
        }
        let character = plan.target.character;
        let before = &plan.before;
        let after = &plan.after;
        direct_write(None, character.as_bytes()).map_err(Error::WriteFailed)?;
        let occurrence: Uuid = sqlx::query_scalar("SELECT game_character_uuid_v7()")
            .fetch_one(&mut **self.tx)
            .await?;
        let before_families = family_values(before.magic, &before.skills);
        let after_families = family_values(after.magic, &after.skills);
        require_one(
            sqlx::query(
                "INSERT INTO game_character_build_receipts
                    (build_occurrence_id, command_binding, policy_digest, character_id,
                     original_character_revision, committed_character_revision, cause,
                     level_before, level_after, experience_before, experience_after,
                     vocation_before, vocation_after,
                     magic_level_before, mana_spent_before, fist_level_before, fist_tries_before,
             club_level_before, club_tries_before, sword_level_before, sword_tries_before,
             axe_level_before, axe_tries_before, distance_level_before, distance_tries_before,
             shielding_level_before, shielding_tries_before, fishing_level_before, fishing_tries_before,
                     magic_level_after, mana_spent_after, fist_level_after, fist_tries_after,
             club_level_after, club_tries_after, sword_level_after, sword_tries_after,
             axe_level_after, axe_tries_after, distance_level_after, distance_tries_after,
             shielding_level_after, shielding_tries_after, fishing_level_after, fishing_tries_after,
                     profile_revision, ruleset_revision, content_revision, simulation_revision,
                     evidence_revision, declaration_revision, policy_revision, reward_revision,
                     committed_at, stamina_minutes_before, stamina_minutes_after, offline_pool_s_before,
                     offline_pool_s_after, offline_skill_before, offline_skill_after)
                 SELECT $1,$2,$3,s.character_id,s.character_revision,s.character_revision+1,'admin_correction',
                     s.level,$4,s.total_experience,$5,$6,$6,
                     ($7::bigint[])[1]::integer, ($7::bigint[])[2], ($7::bigint[])[3]::integer, ($7::bigint[])[4],
             ($7::bigint[])[5]::integer, ($7::bigint[])[6], ($7::bigint[])[7]::integer, ($7::bigint[])[8],
             ($7::bigint[])[9]::integer, ($7::bigint[])[10], ($7::bigint[])[11]::integer, ($7::bigint[])[12],
             ($7::bigint[])[13]::integer, ($7::bigint[])[14], ($7::bigint[])[15]::integer, ($7::bigint[])[16],
                     ($8::bigint[])[1]::integer, ($8::bigint[])[2], ($8::bigint[])[3]::integer, ($8::bigint[])[4],
             ($8::bigint[])[5]::integer, ($8::bigint[])[6], ($8::bigint[])[7]::integer, ($8::bigint[])[8],
             ($8::bigint[])[9]::integer, ($8::bigint[])[10], ($8::bigint[])[11]::integer, ($8::bigint[])[12],
             ($8::bigint[])[13]::integer, ($8::bigint[])[14], ($8::bigint[])[15]::integer, ($8::bigint[])[16],
                     s.profile_revision,s.ruleset_revision,s.content_revision,s.simulation_revision,
                     s.evidence_revision,s.declaration_revision,s.policy_revision,s.reward_revision,
                     floor(extract(epoch FROM clock_timestamp())*1000)::bigint,
                     $9,$10,coalesce(b.offline_pool_s,43200),coalesce(b.offline_pool_s,43200),
                     coalesce(b.offline_skill,-1),coalesce(b.offline_skill,-1)
                 FROM game_character_progression_state s
                 LEFT JOIN game_character_build_state b USING(character_id)
                 WHERE s.character_id=$11 AND s.character_revision=$12::numeric",
            )
            .bind(occurrence)
            .bind(audit.intent_digest.as_slice())
            .bind(plan.formula_digest.as_slice())
            .bind(after.level)
            .bind(after.total_experience)
            .bind(&before.vocation)
            .bind(before_families)
            .bind(after_families)
            .bind(before.stamina_minutes)
            .bind(after.stamina_minutes)
            .bind(character)
            .bind(&before.character_revision)
            .execute(&mut **self.tx)
            .await,
        )?;

        require_one(
            sqlx::query(
                "INSERT INTO game_adm_g10_stats_receipts
                    (environment,issuer,operation_id,build_occurrence_id,character_id,before_state,after_state)
                 VALUES($1,$2,$3,$4,$5,$6,$7)",
            )
            .bind(audit.environment)
            .bind(audit.issuer)
            .bind(audit.operation)
            .bind(occurrence)
            .bind(character)
            .bind(json!(before))
            .bind(json!(after))
            .execute(&mut **self.tx)
            .await,
        )?;

        require_one(
            sqlx::query(
                "UPDATE game_character_roots SET character_revision=$2::numeric
                 WHERE character_id=$1 AND character_revision=$3::numeric",
            )
            .bind(character)
            .bind(&after.character_revision)
            .bind(&before.character_revision)
            .execute(&mut **self.tx)
            .await,
        )?;
        require_one(
            sqlx::query(
                "UPDATE game_character_progression_state
                 SET character_revision=$2::numeric, level=$4, total_experience=$5
                 WHERE character_id=$1 AND character_revision=$3::numeric",
            )
            .bind(character)
            .bind(&after.character_revision)
            .bind(&before.character_revision)
            .bind(after.level)
            .bind(after.total_experience)
            .execute(&mut **self.tx)
            .await,
        )?;
        require_one(
            sqlx::query(
                "INSERT INTO game_character_build_state
                    (character_id, vocation, magic_level, mana_spent, fist_level, fist_tries,
             club_level, club_tries, sword_level, sword_tries,
             axe_level, axe_tries, distance_level, distance_tries,
             shielding_level, shielding_tries, fishing_level, fishing_tries,
                     committed_character_revision, last_build_occurrence_id,
                     offline_pool_s, offline_skill)
                 SELECT b.character_id, b.vocation_after, b.magic_level_after, b.mana_spent_after, b.fist_level_after, b.fist_tries_after,
             b.club_level_after, b.club_tries_after, b.sword_level_after, b.sword_tries_after,
             b.axe_level_after, b.axe_tries_after, b.distance_level_after, b.distance_tries_after,
             b.shielding_level_after, b.shielding_tries_after, b.fishing_level_after, b.fishing_tries_after,
                     b.committed_character_revision, b.build_occurrence_id,
                     b.offline_pool_s_after, b.offline_skill_after
                 FROM game_character_build_receipts b WHERE b.build_occurrence_id=$1
                 ON CONFLICT (character_id) DO UPDATE SET vocation=EXCLUDED.vocation,
                     magic_level=EXCLUDED.magic_level, mana_spent=EXCLUDED.mana_spent, fist_level=EXCLUDED.fist_level,
             fist_tries=EXCLUDED.fist_tries, club_level=EXCLUDED.club_level, club_tries=EXCLUDED.club_tries,
             sword_level=EXCLUDED.sword_level, sword_tries=EXCLUDED.sword_tries, axe_level=EXCLUDED.axe_level,
             axe_tries=EXCLUDED.axe_tries, distance_level=EXCLUDED.distance_level, distance_tries=EXCLUDED.distance_tries,
             shielding_level=EXCLUDED.shielding_level, shielding_tries=EXCLUDED.shielding_tries, fishing_level=EXCLUDED.fishing_level,
             fishing_tries=EXCLUDED.fishing_tries,
                     committed_character_revision=EXCLUDED.committed_character_revision,
                     last_build_occurrence_id=EXCLUDED.last_build_occurrence_id",
            )
            .bind(occurrence)
            .execute(&mut **self.tx)
            .await,
        )?;
        if let Some((health, mana)) = after.saved_vitals
            && before.saved_vitals != after.saved_vitals
        {
            require_one(
                sqlx::query(
                    "UPDATE game_character_last_positions SET health=$3, mana=$4,
                         character_lease_generation=$5::numeric, write_sequence=write_sequence+1
                     WHERE character_id=$1 AND world_id=$2 AND character_lease_generation <= $5::numeric",
                )
                .bind(character).bind(plan.target.world).bind(health).bind(mana)
                .bind(&after.lease_generation)
                .execute(&mut **self.tx).await,
            )?;
        }
        if let Some(capacity) = after.capacity_override
            && before.capacity_override != after.capacity_override
        {
            require_one(
                sqlx::query(
                    "INSERT INTO game_adm_g10_capacity (character_id,capacity_centi_ounces,build_occurrence_id)
                     VALUES ($1,$2,$3) ON CONFLICT(character_id) DO UPDATE SET
                         capacity_centi_ounces=EXCLUDED.capacity_centi_ounces,
                         build_occurrence_id=EXCLUDED.build_occurrence_id",
                )
                .bind(character).bind(i64::from(capacity)).bind(occurrence)
                .execute(&mut **self.tx).await,
            )?;
        }
        sqlx::query("SELECT game_adm_g10_project_stamina_and_blessings($1)")
            .bind(occurrence)
            .execute(&mut **self.tx)
            .await
            .map_err(|e| Error::WriteFailed(e.into()))?;
        let event_id = sqlx::query_scalar(
            "INSERT INTO game_adm_g10_admin_outbox
                (environment,issuer,operation_id,operation,reason_ref,occurred_at)
             VALUES ($1,$2,$3,'player.stats.set',$4,floor(extract(epoch FROM clock_timestamp()))::bigint)
             RETURNING event_id",
        )
        .bind(audit.environment).bind(audit.issuer).bind(audit.operation).bind(audit.reason_ref)
        .fetch_one(&mut **self.tx).await.map_err(|e| Error::WriteFailed(e.into()))?;
        self.revision.clone_from(&after.character_revision);
        Ok(PendingCorrection {
            event_id,
            character_revision: after.character_revision.clone(),
        })
    }
}

fn family_values(magic: (i32, i64), skills: &[(i32, i64); 7]) -> Vec<i64> {
    std::iter::once(magic)
        .chain(skills.iter().copied())
        .flat_map(|(level, progress)| [i64::from(level), progress])
        .collect()
}

fn require_one(result: Result<sqlx::postgres::PgQueryResult, sqlx::Error>) -> Result<(), Error> {
    if result
        .map_err(|error| Error::WriteFailed(error.into()))?
        .rows_affected()
        != 1
    {
        return Err(Error::WriteFailed(DurabilityError::InvalidStoredState));
    }
    Ok(())
}
