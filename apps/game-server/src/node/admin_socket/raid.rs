//! ADM-G13 composition of signed Game authority, the raid planner and the
//! shared ADM receipt transaction.
use super::{Scope, read_error, refused};
use crate::content::ProductionKey;
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::raid_schedule::{
    OperatorRaidTrigger, OperatorRaidTriggerError, RaidStoreError,
};
use crate::durability::runtime_scope_assignment::NodeIncarnationProof;
use crate::durability::{DurabilityError, DurabilityRoot};
use crate::foundation::{ChannelId, ScopeOwnershipGeneration, WorldId};
use crate::node::{config::AdminConfig, raid_scheduler::RaidScheduler, uuid_text};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use oteryn_admin_contracts::{
    Effect, EffectPreview, EffectPreviewImpact, ErrorCode as E, NodeAdminReply as Reply,
    NodeResult, Operation, Preview, Request,
    adm_g13::{RaidTriggerParams, RaidTriggerResult},
    digest,
};
use oteryn_gameplay_durability::admin_effects::{
    Attempt, AuthorityError, authorize_effect, store_effect_preview,
};
use oteryn_gameplay_encounter_rules::raid::{FiringState, RaidCatalogue, RaidError, RaidSchedule};
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::PgTransaction;

pub(in crate::node) struct Context<'a, 'f, 's> {
    root: &'a DurabilityRoot,
    character: &'a ReconciledCharacterAuthority<'f, 's>,
    node: &'a NodeIncarnationProof,
    world: WorldId,
    channel: ChannelId,
    generation: ScopeOwnershipGeneration,
    reset_epoch: u64,
    bundle_digest: [u8; 32],
    catalogue: RaidCatalogue,
    allowlist: &'a [String],
}

impl<'a, 'f, 's> Context<'a, 'f, 's> {
    pub(in crate::node) fn from_config(
        scheduler: &RaidScheduler<'a, 'f, 's>,
        config: Option<&'a AdminConfig>,
    ) -> Result<Option<Self>, RaidError> {
        let Some(config) = config.filter(|config| !config.raid_allowlist.is_empty()) else {
            return Ok(None);
        };
        let bundle_digest = scheduler.bundle_digest.ok_or(RaidError::InvalidState)?;
        let catalogue = RaidCatalogue::embedded()?;
        for name in &config.raid_allowlist {
            let key = ProductionKey::new(name).map_err(|_| RaidError::InvalidDefinition)?;
            if catalogue.get(&key).is_none_or(|raid| !raid.active) {
                return Err(RaidError::InvalidDefinition);
            }
        }
        Ok(Some(Self {
            root: scheduler.root,
            character: scheduler.character,
            node: scheduler.node,
            world: scheduler.world,
            channel: scheduler.channel,
            generation: ScopeOwnershipGeneration::new(scheduler.generation)
                .map_err(|_| RaidError::InvalidState)?,
            reset_epoch: scheduler.reset_epoch,
            bundle_digest,
            catalogue,
            allowlist: &config.raid_allowlist,
        }))
    }
}

#[derive(Serialize)]
struct ChannelRevision {
    channel_id: String,
    owner_generation: String,
}

#[derive(Serialize)]
struct TriggerImpact<'a> {
    kind: &'static str,
    raid_key: &'a str,
    bundle_digest: &'a str,
    raid_state_digest: &'a str,
    channels: &'a [ChannelRevision],
}

impl EffectPreviewImpact for TriggerImpact<'_> {
    fn operation(&self) -> &'static str {
        Operation::WorldRaidTrigger.name()
    }
}

fn expected_state(state: &RaidSchedule, key: &str) -> Result<String, Reply> {
    digest(&json!({
        "raid_key": key,
        "reset_epoch": state.reset_epoch.to_string(),
        "schedule_revision": state.revision.to_string(),
        "active_firing_id": state.latest_firing.as_ref()
            .filter(|firing| firing.state == FiringState::Running)
            .map(|firing| uuid_text(&firing.firing_id)),
    }))
    .map_err(|_| refused(E::AdmInternal))
}

pub(super) async fn trigger(
    tx: &mut PgTransaction<'_>,
    scope: &Scope<'_, '_, '_>,
    request: &Request,
    request_json: &Value,
    params: RaidTriggerParams,
    attempt: Attempt,
) -> Result<(NodeResult, Option<Preview>), Reply> {
    let context = scope
        .raid
        .as_ref()
        .ok_or_else(|| refused(E::AdmForbidden))?;
    let raid_key = params.raid_key.as_str();
    if attempt == Attempt::ConflictRecorded {
        return Err(refused(E::AdmIdempotencyConflict));
    }
    if attempt != Attempt::Registered
        || request.actor.permission != Operation::WorldRaidTrigger.permission()
        || !context.allowlist.iter().any(|key| key == raid_key)
    {
        return Err(refused(E::AdmForbidden));
    }
    if request
        .reason
        .as_ref()
        .and_then(|reason| reason.ticket_ref.as_deref())
        .is_none_or(|ticket| ticket.trim().is_empty())
    {
        return Err(refused(E::AdmControlMissing));
    }
    let bundle = URL_SAFE_NO_PAD.encode(context.bundle_digest);
    if params.expected_bundle_digest.as_str() != bundle {
        return Err(refused(E::AdmPreviewStale));
    }
    let key = ProductionKey::new(raid_key).map_err(|_| refused(E::AdmInvalidParams))?;
    // Preview and execution select the same catalogue variant for the same
    // world and revision. Successful admission advances the schedule revision.
    let identity = digest(&(
        "oteryn:adm-raid-trigger:v1",
        &scope.world,
        raid_key,
        params.expected_raid_state_digest.as_str(),
    ))
    .map_err(|_| refused(E::AdmInternal))?;
    let bytes = URL_SAFE_NO_PAD
        .decode(identity)
        .map_err(|_| refused(E::AdmInternal))?;
    let mut firing_id = [0_u8; 16];
    firing_id.copy_from_slice(&bytes[..16]);
    firing_id[6] = 0x70 | (firing_id[6] & 0x0f);
    firing_id[8] = 0x80 | (firing_id[8] & 0x3f);
    let mut plan = context
        .root
        .prepare_operator_raid_trigger(
            tx,
            context.character,
            context.node,
            &context.catalogue,
            OperatorRaidTrigger {
                world: context.world,
                channel: context.channel,
                generation: context.generation,
                reset_epoch: context.reset_epoch,
                bundle_digest: context.bundle_digest,
                key: &key,
                firing_id,
            },
        )
        .await
        .map_err(plan_error)?;
    let state = expected_state(plan.before(), raid_key)?;
    let channels: Vec<_> = plan
        .targets()
        .iter()
        .map(|target| ChannelRevision {
            channel_id: uuid_text(target.channel.as_bytes()),
            owner_generation: target.generation.get().to_string(),
        })
        .collect();
    let channel_digest = digest(&channels).map_err(|_| refused(E::AdmInternal))?;
    if state != params.expected_raid_state_digest.as_str()
        || channel_digest != params.expected_channel_set_digest.as_str()
    {
        return Err(refused(E::AdmPreviewStale));
    }
    let artifact = EffectPreview::new(
        request,
        TriggerImpact {
            kind: "raid_trigger",
            raid_key,
            bundle_digest: &bundle,
            raid_state_digest: &state,
            channels: &channels,
        },
    )
    .map_err(|_| refused(E::AdmInternal))?;
    if !request.dry_run {
        artifact.require_match(request).map_err(refused)?;
    }
    let targets = channels
        .iter()
        .map(|channel| {
            json!({
                "world_id": scope.world,
                "node_id": null,
                "character_id": null,
                "account_ref": null,
                "channel_id": channel.channel_id,
            })
        })
        .collect::<Vec<_>>();
    authorize_effect(plan.connection(), request_json, &targets)
        .await
        .map_err(auth_error)?;
    let firing_id = uuid_text(&plan.firing().map_err(store_error)?.firing_id)
        .try_into()
        .map_err(|_| refused(E::AdmInternal))?;
    let preview = if request.dry_run {
        let digest = artifact.digest().map_err(|_| refused(E::AdmInternal))?;
        let body = serde_json::to_value(&artifact).map_err(|_| refused(E::AdmInternal))?;
        store_effect_preview(plan.connection(), request_json, &digest, &body)
            .await
            .map_err(auth_error)?;
        let mut effects = vec![
            Effect {
                aggregate: "raid_bundle".into(),
                id: raid_key.into(),
                before_revision: Some(bundle.clone()),
                after_revision: Some(bundle),
            },
            Effect {
                aggregate: "raid_state".into(),
                id: raid_key.into(),
                before_revision: Some(state),
                after_revision: None,
            },
        ];
        effects.extend(channels.into_iter().map(|channel| Effect {
            aggregate: "raid_channel".into(),
            id: channel.channel_id,
            before_revision: Some(channel.owner_generation.clone()),
            after_revision: Some(channel.owner_generation),
        }));
        Some(Preview { effects, digest })
    } else {
        plan.apply().await.map_err(store_error)?;
        None
    };
    Ok((
        NodeResult::WorldRaidTrigger(RaidTriggerResult { firing_id }),
        preview,
    ))
}

fn plan_error(error: OperatorRaidTriggerError) -> Reply {
    use OperatorRaidTriggerError as B;
    match error {
        B::UnknownRaid => refused(E::AdmTargetNotFound),
        B::Ineligible => refused(E::AdmPreconditionFailed),
        B::Busy => refused(E::AdmBusy),
        B::StaleBinding => refused(E::AdmPreviewStale),
        B::ChannelUnavailable => refused(E::AdmTargetUnavailable),
        B::TooManyChannels => refused(E::AdmLimitExceeded),
        B::Store(error) => match error {
            RaidStoreError::Unavailable(DurabilityError::Database(
                crate::durability::SqlxFailureClass::RetryableStatement,
            )) => refused(E::AdmBusy),
            _ => Reply::ReadFailed,
        },
    }
}

fn store_error(error: RaidStoreError) -> Reply {
    match error {
        RaidStoreError::Unavailable(DurabilityError::Database(
            crate::durability::SqlxFailureClass::RetryableStatement,
        )) => refused(E::AdmBusy),
        _ => refused(E::AdmInternal),
    }
}

fn auth_error(error: AuthorityError) -> Reply {
    match error {
        AuthorityError::Forbidden => refused(E::AdmForbidden),
        AuthorityError::Expired => refused(E::AdmExpired),
        AuthorityError::Database(error) => read_error(error),
    }
}

#[cfg(test)]
pub(crate) async fn dispatch_fixture(
    h: &crate::bestiary_postgres_harness::Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    envelope: oteryn_admin_contracts::NodeAdminRequest,
) -> crate::bestiary_postgres_harness::TestResult<Reply> {
    use crate::bestiary_postgres_harness::{CHANNEL, WORLD, id};
    let world = WorldId::decode(&id(WORLD))?;
    let channel = ChannelId::decode(&id(CHANNEL))?;
    let context = Context {
        root: &h.root,
        character: authority,
        node: &h.node,
        world,
        channel,
        generation: ScopeOwnershipGeneration::new(1)?,
        reset_epoch: 1,
        bundle_digest: [7; 32],
        catalogue: RaidCatalogue::embedded()?,
        allowlist: &["raid:badger".into()],
    };
    let scope = Scope {
        world: uuid_text(world.as_bytes()),
        channel: uuid_text(channel.as_bytes()),
        registration: h.node.fact(),
        generation: 1,
        raid: Some(context),
    };
    h.root.await_ready().await?;
    Ok(super::execute(&h.root, &scope, envelope).await)
}
