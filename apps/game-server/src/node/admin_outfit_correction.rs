//! The GameNode side of a GPO-8 delivery admitted by the shared ADM authority.
use crate::content::ActiveGeneration;
use crate::domain::appearance::AppearanceSelection;
use crate::domain::{AccountId, CharacterId, CharacterRevision};
use crate::durability::character_appearance::admin_correction::{
    OutfitAuthorizationEffect, OutfitCorrectionChannel, OutfitCorrectionIntent,
    OutfitCorrectionOutcome, OutfitCorrectionReceipt, OutfitCorrectionRefusal,
    OutfitEffectAuthorization,
};
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::character_revision_sequencer::CharacterRevisionSequencer;
use crate::durability::runtime_scope_assignment::NodeIncarnationProof;
use crate::durability::{DurabilityError, DurabilityRoot};
use crate::foundation::{ChannelRuntimeV1, NodeId, RuntimeScopeRefV1, WorldId};
use crate::gameplay_transport::GameplaySeamOwners;
use oteryn_admin_contracts::{
    ErrorCode, NodeCommand, OutfitCorrectionResult, OutfitDisplayLook, Request,
};
use sqlx::{Postgres, Transaction, types::Uuid};
use std::sync::Arc;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use tokio::sync::Mutex;

pub(super) mod socket;

/// Custody and active content from this running Channel's composition root.
pub struct OutfitCorrectionExecutor<'a, 'f, 's> {
    root: &'a DurabilityRoot,
    character_authority: &'a ReconciledCharacterAuthority<'f, 's>,
    node: &'a NodeIncarnationProof,
    runtime: &'a Mutex<ChannelRuntimeV1>,
    revision_sequencer: Arc<CharacterRevisionSequencer>,
    active_generation: &'a ActiveGeneration,
}

/// The authenticated, canonical attempt from GPO-0. The effect authorization
/// provider must bind this exact attempt and enlist its receipt in the transaction.
pub struct AuthorizedOutfitDelivery<'a, A> {
    pub issuer_id: &'a str,
    pub intent_digest: [u8; 32],
    pub request: &'a Request,
    pub authorization: A,
}

/// Local owner outcome. ADM uses its shared ledger to prove terminal disposition.
#[derive(Debug, PartialEq, Eq)]
pub enum OutfitCorrectionExecution {
    NotIssued(ErrorCode),
    ReadFailed,
    IssuedUnknown,
    Committed(OutfitCorrectionResult),
}

impl<'a, 'f, 's> OutfitCorrectionExecutor<'a, 'f, 's> {
    /// Reuse the live Channel's exact runtime, active generation and gameplay
    /// revision queue for an operation that advances the Character root.
    pub fn from_channel_owners(owners: &GameplaySeamOwners<'a, 'f, 's>) -> Option<Self> {
        Some(Self {
            root: owners.root,
            character_authority: owners.character,
            node: owners.holder,
            runtime: owners.runtime,
            revision_sequencer: Arc::clone(&owners.revision_sequencer),
            active_generation: owners.active_generation?,
        })
    }

    pub async fn execute(
        &self,
        delivery: AuthorizedOutfitDelivery<'_, impl OutfitEffectAuthorization>,
    ) -> OutfitCorrectionExecution {
        use OutfitCorrectionExecution as Execution;
        let intent = match decode_intent(self.node.fact().node_id(), &delivery) {
            Ok(intent) => intent,
            Err(code) => return Execution::NotIssued(code),
        };
        let Some(content) = self
            .active_generation
            .native_gameplay()
            .and_then(|native| native.cosmetics())
        else {
            return Execution::NotIssued(ErrorCode::AdmTargetUnavailable);
        };
        let channel = {
            let runtime = self.runtime.lock().await;
            let binding = runtime.binding();
            if runtime.owner_fence().is_err()
                || runtime.content_pin().server_artifact_digest() != content.source_digest()
            {
                return Execution::NotIssued(ErrorCode::AdmTargetUnavailable);
            }
            OutfitCorrectionChannel {
                scope: binding.runtime_scope(),
                generation: binding.scope_generation(),
            }
        };
        if channel.scope.world_id() != intent.world_id {
            return Execution::NotIssued(ErrorCode::AdmTargetNotFound);
        }
        let mut slot = self.revision_sequencer.acquire(intent.character_id).await;
        slot.invalidate_for_admin_outfit_correction();
        let executed = self
            .root
            .commit_admin_outfit_correction_in_channel(
                self.character_authority,
                self.node,
                channel,
                intent,
                (content.clone(), content.content_revision().into()),
                GameOutfitEffectAuthorization {
                    request: delivery.request,
                    node_id: self.node.fact().node_id(),
                    delivery_authorization: delivery.authorization,
                },
            )
            .await;
        match executed.outcome {
            OutfitCorrectionOutcome::NotIssued(code) => Execution::NotIssued(refusal_code(code)),
            OutfitCorrectionOutcome::ReadFailed => Execution::ReadFailed,
            OutfitCorrectionOutcome::IssuedUnknown => Execution::IssuedUnknown,
            OutfitCorrectionOutcome::Committed(receipt) => {
                if let Some(fence) = executed.committed_fence {
                    let mount = receipt
                        .display_look
                        .mount_key
                        .as_deref()
                        .and_then(|key| content.mount_metadata(key))
                        .map_or((0, 0), |(id, speed, _)| (id, speed));
                    self.refresh_riding(fence, content.source_digest(), mount)
                        .await;
                }
                Execution::Committed(result_body(&receipt))
            }
        }
    }

    async fn refresh_riding(
        &self,
        fence: CurrentCharacterGameplayFence,
        content_digest: [u8; 32],
        mount: (u32, u16),
    ) {
        let mut runtime = self.runtime.lock().await;
        if runtime.binding().runtime_scope() != fence.runtime_scope
            || runtime.binding().scope_generation() != fence.scope_ownership_generation
            || runtime.content_pin().server_artifact_digest() != content_digest
        {
            return;
        }
        let Ok(Some((actor, _))) = runtime.positioned_player_for_session(fence.game_session_id)
        else {
            return;
        };
        if runtime
            .bound_attacker_lease(actor, fence.game_session_id)
            .is_ok_and(|lease| {
                lease.generation() == fence.character_lease_generation
                    && lease.character_id().as_bytes() == fence.character_id.as_bytes()
            })
            && runtime
                .actor_motion(actor)
                .is_some_and(|motion| motion.2 != 0)
        {
            let _ = runtime.set_riding(actor, fence.game_session_id, mount.0, mount.1);
        }
    }
}

/// Call the shared authority installed by GPO-0 in the same transaction as
/// the appearance receipt. The delivery owner still proves the attempt and
/// supplies its ledger evidence through the existing authorization seam.
struct GameOutfitEffectAuthorization<'a, A> {
    request: &'a Request,
    node_id: NodeId,
    delivery_authorization: A,
}

impl<A: OutfitEffectAuthorization> OutfitEffectAuthorization
    for GameOutfitEffectAuthorization<'_, A>
{
    async fn recheck(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        intent: &OutfitCorrectionIntent,
        effect: OutfitAuthorizationEffect<'_>,
    ) -> Result<Result<(), OutfitCorrectionRefusal>, DurabilityError> {
        if let OutfitAuthorizationEffect::Commit { fence, .. } = &effect {
            let Some(target) = authority_target(self.node_id, intent, fence.runtime_scope) else {
                return Ok(Err(OutfitCorrectionRefusal::Busy));
            };
            let targets = [target];
            let decision: String =
                sqlx::query_scalar("SELECT game_admin_authorize_effect($1,$2,true)")
                    .bind(sqlx::types::Json(self.request))
                    .bind(sqlx::types::Json(&targets))
                    .fetch_one(&mut **tx)
                    .await?;
            match decision.as_str() {
                "authorized" => {}
                "expired" => return Ok(Err(OutfitCorrectionRefusal::Expired)),
                _ => return Ok(Err(OutfitCorrectionRefusal::Forbidden)),
            }
        }
        self.delivery_authorization
            .recheck(tx, intent, effect)
            .await
    }
}

fn authority_target(
    node_id: NodeId,
    intent: &OutfitCorrectionIntent,
    scope: RuntimeScopeRefV1,
) -> Option<serde_json::Value> {
    let RuntimeScopeRefV1::Channel {
        world_id,
        channel_id,
    } = scope
    else {
        return None;
    };
    if world_id != intent.world_id {
        return None;
    }
    Some(serde_json::json!({
        "node_id": super::uuid_text(node_id.as_bytes()),
        "world_id": super::uuid_text(world_id.as_bytes()),
        "channel_id": super::uuid_text(channel_id.as_bytes()),
        "account_ref": super::uuid_text(intent.account_id.as_bytes()),
        "character_id": super::uuid_text(intent.character_id.as_bytes()),
    }))
}

fn decode_intent<A>(
    node_id: NodeId,
    delivery: &AuthorizedOutfitDelivery<'_, A>,
) -> Result<OutfitCorrectionIntent, ErrorCode> {
    use ErrorCode as E;
    let request = delivery.request;
    let NodeCommand::CharacterOutfitCorrect(params) = NodeCommand::decode(request)? else {
        return Err(E::AdmUnknownOperation);
    };
    if request
        .target
        .node_id
        .as_ref()
        .is_some_and(|id| *id != super::uuid_text(node_id.as_bytes()))
    {
        return Err(E::AdmTargetNotFound);
    }
    let parse_uuid = |text: &str| {
        Uuid::parse_str(text)
            .ok()
            .filter(|id| id.to_string() == text)
    };
    let identifier = |text: Option<&str>| {
        text.and_then(parse_uuid)
            .map(|id| *id.as_bytes())
            .ok_or(E::AdmInvalidParams)
    };
    let reason = request.reason.as_ref().ok_or(E::AdmControlMissing)?;
    Ok(OutfitCorrectionIntent {
        issuer_id: delivery.issuer_id.into(),
        signed_intent_digest: delivery.intent_digest,
        operation_id: parse_uuid(&request.admin_operation_id).ok_or(E::AdmInvalidParams)?,
        admin_id: request.actor.admin_id.clone(),
        account_id: AccountId::from_bytes(identifier(request.target.account_ref.as_deref())?)
            .map_err(|_| E::AdmInvalidParams)?,
        character_id: CharacterId::from_bytes(identifier(request.target.character_id.as_deref())?)
            .map_err(|_| E::AdmInvalidParams)?,
        world_id: WorldId::decode(&identifier(request.target.world_id.as_deref())?)
            .map_err(|_| E::AdmInvalidParams)?,
        reason_code: reason.code.clone(),
        case_ref: reason.ticket_ref.clone().ok_or(E::AdmControlMissing)?,
        evidence_ref: params.evidence_ref,
        issued_at_ms: bound_millis(&request.issued_at, MillisBound::Lower)?,
        expires_at_ms: bound_millis(&request.expires_at, MillisBound::Upper)?,
        content_revision: params.content_revision,
        expected_appearance_revision: CharacterRevision::new(
            params
                .expected_appearance_revision
                .parse()
                .map_err(|_| E::AdmInvalidParams)?,
        )
        .map_err(|_| E::AdmInvalidParams)?,
        expected_entitlement_revision: params.expected_entitlement_revision,
        selection: AppearanceSelection {
            outfit_key: params.outfit_key,
            colours: params.colours,
            addons: params.addons,
            mount_key: params.mount_key,
        },
    })
}

enum MillisBound {
    Lower,
    Upper,
}

fn bound_millis(text: &str, bound: MillisBound) -> Result<i64, ErrorCode> {
    let nanos = OffsetDateTime::parse(text, &Rfc3339)
        .map_err(|_| ErrorCode::AdmExpired)?
        .unix_timestamp_nanos();
    let rounded = match bound {
        MillisBound::Lower => -(-nanos).div_euclid(1_000_000),
        MillisBound::Upper => nanos.div_euclid(1_000_000),
    };
    i64::try_from(rounded).map_err(|_| ErrorCode::AdmExpired)
}

fn result_body(receipt: &OutfitCorrectionReceipt) -> OutfitCorrectionResult {
    OutfitCorrectionResult {
        display_look: OutfitDisplayLook {
            outfit_key: receipt.display_look.outfit_key.clone(),
            colours: receipt.display_look.colours,
            addons: receipt.display_look.addons,
            mount_key: receipt.display_look.mount_key.clone(),
        },
        appearance_revision: receipt.appearance_revision.get().to_string(),
        character_revision: receipt.character_revision.get().to_string(),
        projection_revision: receipt.projection_revision.to_string(),
    }
}

fn refusal_code(code: OutfitCorrectionRefusal) -> ErrorCode {
    use OutfitCorrectionRefusal as Refusal;
    match code {
        Refusal::InvalidInput => ErrorCode::AdmInvalidParams,
        Refusal::Forbidden => ErrorCode::AdmForbidden,
        Refusal::TargetMismatch => ErrorCode::AdmTargetNotFound,
        Refusal::Expired => ErrorCode::AdmExpired,
        Refusal::IdempotencyConflict => ErrorCode::AdmIdempotencyConflict,
        Refusal::StaleRevision => ErrorCode::AdmPreviewStale,
        Refusal::Busy => ErrorCode::AppearanceStateBusy,
        Refusal::OutfitUnknown => ErrorCode::OutfitUnknown,
        Refusal::CombinationInvalid => ErrorCode::AppearanceCombinationInvalid,
        Refusal::NotEntitled => ErrorCode::CosmeticNotEntitled,
        Refusal::NotReversible => ErrorCode::AppearanceNotReversible,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpo_8_executor_returns_platform_appearance_refusals() {
        use OutfitCorrectionRefusal as Refusal;
        for (owner, expected, retryable) in [
            (Refusal::OutfitUnknown, ErrorCode::OutfitUnknown, false),
            (
                Refusal::CombinationInvalid,
                ErrorCode::AppearanceCombinationInvalid,
                false,
            ),
            (Refusal::NotEntitled, ErrorCode::CosmeticNotEntitled, false),
            (Refusal::Busy, ErrorCode::AppearanceStateBusy, true),
            (
                Refusal::NotReversible,
                ErrorCode::AppearanceNotReversible,
                false,
            ),
        ] {
            let wire = refusal_code(owner);
            assert_eq!(wire, expected);
            assert_eq!(wire.retryable(), retryable);
        }
    }

    #[test]
    fn gpo_8_executor_socket_is_off_by_default() -> Result<(), Box<dyn std::error::Error>> {
        let config: super::super::config::AdminConfig =
            serde_json::from_value(serde_json::json!({
                "socket_path": "/run/oteryn/admin.sock",
                "agent_uid": 60101,
            }))?;
        assert!(!config.outfit_correction_enabled);
        Ok(())
    }

    #[test]
    fn gpo_8_executor_binds_signed_target_and_window() -> Result<(), Box<dyn std::error::Error>> {
        let mut request: Request = serde_json::from_slice(include_bytes!(
            "../../../../docs/contracts/admin-control/v1/fixtures/gpo-8/request.json"
        ))?;
        let node = NodeId::decode(&[1, 0, 0, 0, 0, 3, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 3])
            .map_err(|error| format!("{error:?}"))?;
        fn delivery(request: &Request) -> AuthorizedOutfitDelivery<'_, ()> {
            AuthorizedOutfitDelivery {
                issuer_id: "platform-test",
                intent_digest: [87; 32],
                request,
                authorization: (),
            }
        }
        let intent =
            decode_intent(node, &delivery(&request)).map_err(|code| format!("{code:?}"))?;
        assert_eq!(intent.issuer_id, "platform-test");
        assert_eq!(intent.signed_intent_digest, [87; 32]);
        assert_eq!(intent.selection.colours, [1, 2, 3, 4]);
        assert_eq!(intent.expected_appearance_revision.get(), 17);
        let channel = crate::foundation::ChannelId::decode(&[
            1, 0, 0, 0, 0, 4, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 4,
        ])
        .map_err(|error| format!("{error:?}"))?;
        let target = authority_target(
            node,
            &intent,
            RuntimeScopeRefV1::channel(intent.world_id, channel),
        )
        .ok_or("target binding")?;
        assert_eq!(
            target["world_id"],
            request.target.world_id.as_deref().ok_or("world")?
        );
        assert_eq!(
            target["channel_id"],
            super::super::uuid_text(channel.as_bytes())
        );
        assert_eq!(
            target["character_id"],
            request.target.character_id.as_deref().ok_or("character")?
        );

        assert_eq!(intent.expires_at_ms - intent.issued_at_ms, 60_000);
        assert_eq!(
            bound_millis("1970-01-01T00:00:00.000001Z", MillisBound::Lower),
            Ok(1)
        );
        assert_eq!(
            bound_millis("1970-01-01T00:00:00.000001Z", MillisBound::Upper),
            Ok(0)
        );

        let mut foreign = request.clone();
        foreign.target.node_id = Some("019a0000-0000-7000-8000-000000000302".into());
        assert_eq!(
            decode_intent(node, &delivery(&foreign)).err(),
            Some(ErrorCode::AdmTargetNotFound)
        );
        request.expires_at = "not-an-ADM-timestamp".into();
        assert_eq!(
            decode_intent(node, &delivery(&request)).err(),
            Some(ErrorCode::AdmExpired)
        );
        Ok(())
    }
}
