use super::{
    Actor, CorrectionAudit, CorrectionRules, E, Effect, LockedCharacter, NodeResult, Owner,
    Preview, Reply, StatsPatch, StatsSetParams, bind_effect_preview, domain_error, refused,
};
use crate::durability::admin_value::stats::{CorrectionPlan, StatsSnapshot};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use oteryn_admin_contracts::adm_g10::{
    NodeStatsSetResult, StatChanges, StatMagic, StatProgression, StatSkill, StatSkills,
    StatsSetImpact, StatsSetResult, ValueChangeImpact,
};
use oteryn_admin_contracts::effect_intent_digest;

pub(super) async fn correct(
    character: &mut LockedCharacter<'_, '_>,
    owner: &Owner<'_>,
    actor: Actor<'_>,
    params: StatsSetParams,
) -> Result<(NodeResult, Option<Preview>), Reply> {
    if params.preview_digest.is_some()
        && character.character_revision() != params.expected_character_revision
    {
        return Err(refused(E::AdmPreviewStale));
    }
    let native = owner
        .native
        .ok_or_else(|| refused(E::AdmPreconditionFailed))?;
    let snapshot = character.read_stats().await.map_err(domain_error)?;
    let content = native
        .progression()
        .ok_or_else(|| refused(E::AdmPreconditionFailed))?;
    let progression = content
        .policy_for(
            &snapshot.profile_revision,
            &snapshot.ruleset_revision,
            &snapshot.content_revision,
        )
        .map_err(|_| refused(E::AdmPreconditionFailed))?;
    let rules = CorrectionRules {
        progression: &progression,
        formula: native
            .training_formula()
            .ok_or_else(|| refused(E::AdmPreconditionFailed))?,
        blessings: &owner.blessings,
    };
    let change = &params.changes;
    let patch = patch(change).map_err(refused)?;
    let plan = character
        .plan_stats(&params.expected_character_revision, &patch, &rules)
        .await
        .map_err(domain_error)?;
    let result = StatsSetResult {
        before: values(
            change,
            plan.before(),
            plan.before_vitals(),
            plan.before_capacity(),
        )
        .map_err(refused)?,
        after: values(
            change,
            plan.after(),
            plan.after_vitals(),
            plan.after_capacity(),
        )
        .map_err(refused)?,
    };
    let impact = preview_impact(actor.environment, &plan, result.clone());
    let digest = bind_effect_preview(character.connection(), actor.request, impact).await?;
    let revision = plan.after().character_revision.clone();
    let (audit_event_id, preview) = if actor.request.dry_run {
        let effect = Effect {
            aggregate: "character_stats".into(),
            id: actor
                .request
                .target
                .character_id
                .clone()
                .ok_or_else(|| refused(E::AdmInvalidParams))?,
            before_revision: Some(plan.before().character_revision.clone()),
            after_revision: Some(revision.clone()),
        };
        (
            None,
            Some(Preview {
                effects: vec![effect],
                digest,
            }),
        )
    } else {
        let binding = effect_intent_digest(actor.request).map_err(|_| refused(E::AdmInternal))?;
        let mut intent_digest = [0; 32];
        if URL_SAFE_NO_PAD.decode_slice(binding, &mut intent_digest) != Ok(32) {
            return Err(refused(E::AdmInternal));
        }
        let audit = CorrectionAudit {
            environment: actor.environment,
            issuer: actor.issuer,
            operation: actor.operation,
            reason_ref: actor.reason,
            intent_digest: &intent_digest,
        };
        let committed = character
            .stage_stats(&plan, audit)
            .await
            .map_err(domain_error)?;
        (Some(committed.event_id.to_string()), None)
    };
    Ok((
        NodeResult::PlayerStatsSet(Box::new(NodeStatsSetResult {
            value: Box::new(result),
            audit_event_id,
            effective_revision: revision,
        })),
        preview,
    ))
}

fn preview_impact(
    environment: &str,
    plan: &CorrectionPlan,
    changes: StatsSetResult,
) -> ValueChangeImpact {
    let before = plan.before();
    ValueChangeImpact::PlayerStatsSet(Box::new(StatsSetImpact {
        environment: environment.to_owned(),
        character_revision: before.character_revision.clone(),
        next_character_revision: plan.after().character_revision.clone(),
        admission_revision: before.admission_revision.clone(),
        lease_generation: before.lease_generation.clone(),
        ruleset_revision: before.ruleset_revision.clone(),
        content_revision: before.content_revision.clone(),
        changes,
        before_vitals: plan.before_vitals(),
        after_vitals: plan.after_vitals(),
        before_capacity: plan.before_capacity().to_string(),
        after_capacity: plan.after_capacity().to_string(),
    }))
}

fn patch(change: &StatChanges) -> Result<StatsPatch, E> {
    fn number(value: &str) -> Result<i64, E> {
        value.parse().map_err(|_| E::AdmInvalidParams)
    }
    let mut skills = [None; 7];
    if let Some(changes) = &change.skills {
        for (requested, planned) in skill_list(changes).into_iter().zip(skills.iter_mut()) {
            if let Some(skill) = requested {
                *planned = Some((i32::from(skill.level), number(&skill.tries)?));
            }
        }
    }
    Ok(StatsPatch {
        progression: change
            .progression
            .as_ref()
            .map(|p| Ok((p.level, number(&p.total_experience)?)))
            .transpose()?,
        magic: change
            .magic
            .as_ref()
            .map(|m| Ok((i32::from(m.level), number(&m.mana_spent)?)))
            .transpose()?,
        skills,
        stamina_minutes: change.stamina_minutes,
        blessings: change.blessings.clone(),
        health: change.health,
        mana: change.mana,
        capacity_centi_ounces: change.capacity_centi_ounces,
    })
}

fn skill_list(skills: &StatSkills) -> [Option<&StatSkill>; 7] {
    [
        skills.fist.as_ref(),
        skills.club.as_ref(),
        skills.sword.as_ref(),
        skills.axe.as_ref(),
        skills.distance.as_ref(),
        skills.shielding.as_ref(),
        skills.fishing.as_ref(),
    ]
}

fn values(
    requested: &StatChanges,
    snapshot: &StatsSnapshot,
    vitals: (i32, i32),
    capacity: u64,
) -> Result<StatChanges, E> {
    let level16 = |value| u16::try_from(value).map_err(|_| E::AdmInternal);
    let skills = if let Some(changes) = &requested.skills {
        let mut fields = [const { None }; 7];
        for ((requested, field), (level, tries)) in skill_list(changes)
            .into_iter()
            .zip(fields.iter_mut())
            .zip(snapshot.skills)
        {
            if requested.is_some() {
                *field = Some(StatSkill {
                    level: level16(level)?,
                    tries: tries.to_string(),
                });
            }
        }
        let [fist, club, sword, axe, distance, shielding, fishing] = fields;
        Some(StatSkills {
            fist,
            club,
            sword,
            axe,
            distance,
            shielding,
            fishing,
        })
    } else {
        None
    };
    Ok(StatChanges {
        progression: requested
            .progression
            .as_ref()
            .map(|_| {
                Ok(StatProgression {
                    level: u32::try_from(snapshot.level).map_err(|_| E::AdmInternal)?,
                    total_experience: snapshot.total_experience.to_string(),
                })
            })
            .transpose()?,
        magic: requested
            .magic
            .as_ref()
            .map(|_| {
                Ok(StatMagic {
                    level: level16(snapshot.magic.0)?,
                    mana_spent: snapshot.magic.1.to_string(),
                })
            })
            .transpose()?,
        skills,
        health: requested.health.map(|_| vitals.0),
        mana: requested.mana.map(|_| vitals.1),
        capacity_centi_ounces: requested
            .capacity_centi_ounces
            .map(|_| u32::try_from(capacity).map_err(|_| E::AdmPreconditionFailed))
            .transpose()?,
        stamina_minutes: requested
            .stamina_minutes
            .map(|_| level16(snapshot.stamina_minutes))
            .transpose()?,
        blessings: requested
            .blessings
            .as_ref()
            .map(|_| snapshot.blessings.clone()),
    })
}
