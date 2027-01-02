//! Game-owned planning for ADM world.broadcast.publish.
use oteryn_admin_contracts::{
    BroadcastAudience, BroadcastChannelId, BroadcastMessage, BroadcastPreview,
    BroadcastPublishParams, BroadcastRisk, BroadcastSchedule, BroadcastScope,
    BroadcastTemplateRevision, BroadcastWorldId, ErrorCode as E, NodeCommand, Operation, Request,
    RiskClass, digest,
};
use oteryn_protocol_oteryn::zones_nologout::MAX_SERVER_MOTD_BYTES;
use sqlx::{Postgres, Transaction};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug)]
pub struct ResolvedBroadcastPlan {
    pub preview: BroadcastPreview,
    pub preview_digest: String,
}

#[derive(Debug)]
pub enum BroadcastPlanError {
    NotIssued(E),
    ReadFailed(sqlx::Error),
}

impl From<E> for BroadcastPlanError {
    fn from(value: E) -> Self {
        Self::NotIssued(value)
    }
}

const SLOT_BYTES: usize = 64;
const SLOT_LIMIT: usize = 8;

/// Resolve a plan under Game's topology and template locks, including for
/// preview comparison on an execute request. The ADM caller must authenticate
/// the envelope and independently authorize the actor before exposing this
/// return value. A plan carries no authority to write or dispatch.
pub async fn resolve_broadcast_plan(
    tx: &mut Transaction<'_, Postgres>,
    request: &Request,
) -> Result<ResolvedBroadcastPlan, BroadcastPlanError> {
    let NodeCommand::WorldBroadcastPublish(params) = NodeCommand::decode(request)? else {
        return Err(E::AdmUnknownOperation.into());
    };
    let world = BroadcastWorldId(
        request
            .target
            .world_id
            .clone()
            .ok_or(E::AdmInvalidParams)?
            .try_into()
            .map_err(|_| E::AdmInvalidParams)?,
    );
    if request.actor.admin_id.trim().is_empty()
        || request.actor.permission != Operation::WorldBroadcastPublish.permission()
    {
        return Err(E::AdmForbidden.into());
    }
    let reason = request
        .reason
        .as_ref()
        .filter(|r| {
            !r.code.trim().is_empty()
                && !r.text.trim().is_empty()
                && r.ticket_ref.as_ref().is_some_and(|v| !v.trim().is_empty())
        })
        .ok_or(E::AdmControlMissing)?;
    if (request.dry_run && params.preview_digest.is_some())
        || !revision(&params.expected_topology_revision)
    {
        return Err(E::AdmInvalidParams.into());
    }
    if !locale(&params.locale) {
        return Err(E::MessageInvalid.into());
    }
    let start = BroadcastPublishParams::parse_schedule_time(&params.starts_at)
        .ok_or(E::AdmInvalidParams)?
        .unix_timestamp();
    let end = BroadcastPublishParams::parse_schedule_time(&params.broadcast_expires_at)
        .ok_or(E::AdmInvalidParams)?
        .unix_timestamp();
    if start >= end || end - start > 900 {
        return Err(E::AdmInvalidParams.into());
    }

    let expires_ms =
        BroadcastPublishParams::envelope_time_ms(&request.expires_at).ok_or(E::AdmExpired)?;
    let step_up_ms = request
        .actor
        .step_up_at
        .as_deref()
        .and_then(BroadcastPublishParams::envelope_time_ms)
        .ok_or(E::AdmControlMissing)?;

    let topology: Option<(String, Vec<String>, i64)> =
        sqlx::query_as("SELECT * FROM game_broadcast_lock_topology($1::text::uuid)")
            .bind(world.0.as_str())
            .fetch_optional(&mut **tx)
            .await
            .map_err(read_error)?;
    let (topology_revision, all_channels, lease_ms) = topology.ok_or(E::AudienceNotAllowed)?;
    if topology_revision != params.expected_topology_revision {
        return Err(E::AdmPreviewStale.into());
    }
    let selected = match &params.audience {
        BroadcastAudience::World {} => all_channels.as_slice(),
        BroadcastAudience::Channel { channel_id } => {
            let index = all_channels
                .binary_search_by(|id| id.as_str().cmp(channel_id.0.as_str()))
                .map_err(|_| E::AudienceNotAllowed)?;
            &all_channels[index..index + 1]
        }
    };
    let whole_world = selected.len() == all_channels.len();
    let effective_risk = if whole_world {
        BroadcastRisk::R4
    } else {
        BroadcastRisk::R3
    };
    if request.risk_class < RiskClass::from(effective_risk) {
        return Err(E::AdmRiskClassMismatch.into());
    }
    let channels = selected
        .iter()
        .map(|id| id.clone().try_into().map(BroadcastChannelId))
        .collect::<Result<_, _>>()
        .map_err(|_| E::AudienceNotAllowed)?;
    let (rendered_message, template) = render(tx, &params).await?;
    let now_ms: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()) * 1000)::bigint")
            .fetch_one(&mut **tx)
            .await
            .map_err(read_error)?;
    if now_ms >= expires_ms {
        return Err(E::AdmExpired.into());
    }
    if !(now_ms - 300_000..=now_ms).contains(&step_up_ms) {
        return Err(E::AdmControlMissing.into());
    }
    let now = now_ms.div_euclid(1000);
    if now >= end {
        return Err(E::BroadcastExpired.into());
    }
    if start > now + 86_400 {
        return Err(E::AdmInvalidParams.into());
    }
    if now_ms >= lease_ms {
        return Err(E::AudienceNotAllowed.into());
    }
    let message_digest = digest(&rendered_message).map_err(|_| E::AdmInternal)?;
    let scope = BroadcastScope {
        world_id: world,
        channel_ids: channels,
        reaches_whole_world: whole_world,
        effective_risk,
        topology_revision,
    };
    // An execution must sign the job; the preview digest below binds it too.
    params.signed_job_plan(request, &scope)?;
    let preview = BroadcastPreview {
        scope,
        schedule: BroadcastSchedule {
            starts_at: params.starts_at,
            broadcast_expires_at: params.broadcast_expires_at,
        },
        locale: params.locale,
        template,
        rendered_message,
        message_digest,
        plan_digest: params.plan_digest,
    };
    let preview_digest = preview
        .intent_digest(request, reason, &params.audience, &params.message)
        .map_err(|_| E::AdmInternal)?;
    if !request.dry_run && params.preview_digest.as_deref() != Some(&preview_digest) {
        return Err(E::AdmPreviewStale.into());
    }
    Ok(ResolvedBroadcastPlan {
        preview,
        preview_digest,
    })
}

fn revision(value: &str) -> bool {
    value
        .parse::<i64>()
        .is_ok_and(|n| n > 0 && n.to_string() == value)
}

fn locale(value: &str) -> bool {
    let (language, region) = value
        .split_once('-')
        .map_or((value, None), |(l, r)| (l, Some(r)));
    (2..=3).contains(&language.len())
        && language.bytes().all(|b| b.is_ascii_lowercase())
        && region.is_none_or(|r| r.len() == 2 && r.bytes().all(|b| b.is_ascii_uppercase()))
}

fn valid_key(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 32
        && value.as_bytes()[0].is_ascii_lowercase()
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn message_text(value: &str, limit: usize) -> bool {
    value.len() <= limit && !value.trim().is_empty() && !value.chars().any(|c| {
        c.is_control() || matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    })
}

async fn render(
    tx: &mut Transaction<'_, Postgres>,
    params: &BroadcastPublishParams,
) -> Result<(String, Option<BroadcastTemplateRevision>), BroadcastPlanError> {
    let (text, template) = match &params.message {
        BroadcastMessage::Text { text } => (text.clone(), None),
        BroadcastMessage::Template {
            template_id,
            template_revision,
            substitutions,
        } => {
            if !valid_key(template_id)
                || !revision(template_revision)
                || substitutions.len() > SLOT_LIMIT
                || substitutions
                    .iter()
                    .any(|(key, value)| !valid_key(key) || !message_text(value, SLOT_BYTES))
            {
                return Err(E::MessageInvalid.into());
            }
            let row: Option<(String, String)> =
                sqlx::query_as("SELECT * FROM game_broadcast_lock_template($1, $2)")
                    .bind(template_id)
                    .bind(&params.locale)
                    .fetch_optional(&mut **tx)
                    .await
                    .map_err(read_error)?;
            let (revision, body) = row.ok_or(E::TemplateStale)?;
            if &revision != template_revision {
                return Err(E::TemplateStale.into());
            }
            let text = substitute(&body, substitutions).ok_or(E::MessageInvalid)?;
            (
                text,
                Some(BroadcastTemplateRevision {
                    template_id: template_id.clone(),
                    template_revision: revision,
                }),
            )
        }
    };
    if !message_text(&text, MAX_SERVER_MOTD_BYTES) {
        return Err(E::MessageInvalid.into());
    }
    Ok((text, template))
}

fn substitute(body: &str, substitutions: &BTreeMap<String, String>) -> Option<String> {
    let mut rendered = String::new();
    let mut used = BTreeSet::new();
    let mut rest = body;
    while let Some((literal, slot)) = rest.split_once('{') {
        let (key, suffix) = slot.split_once('}')?;
        if literal.contains('}') {
            return None;
        }
        let value = substitutions.get(key)?;
        rendered.push_str(literal);
        rendered.push_str(value);
        used.insert(key);
        rest = suffix;
    }
    if rest.contains('}') || used.len() != substitutions.len() {
        return None;
    }
    rendered.push_str(rest);
    Some(rendered)
}

fn read_error(error: sqlx::Error) -> BroadcastPlanError {
    if error.as_database_error().and_then(|e| e.code()).as_deref() == Some("55P03") {
        return E::AdmBusy.into();
    }
    BroadcastPlanError::ReadFailed(error)
}
