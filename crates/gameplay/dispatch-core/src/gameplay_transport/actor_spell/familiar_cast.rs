//! Core part of `gameplay_transport::actor_spell::familiar_cast`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::ChannelSpellStates;
use super::SpellCastIntent;
use crate::durability::character_familiar::FamiliarStateOccurrence;
use crate::durability::character_familiar::FamiliarStateRequest;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::spell::cast::PlayerSpellState;
use crate::spell::combat_batch::SpellAnchor;
use crate::spell::companion_lifecycle::PreparedFamiliar;
use crate::spell::mana_training::PreparedPlayerTraining;
use crate::spell::owned_cast_facts::CastFactsBinding;
use crate::spell::owned_cast_facts::CurrentProjection;
use sha2::Digest;
use sha2::Sha256;
use std::num::NonZeroU32;

/// Source config/account projection. A registered owner supplies actual authenticated VIP/God
/// and server configuration with its independent revision and expiry; missing is unavailable.
#[derive(Debug, Clone, PartialEq)]
pub struct FamiliarSourceSettings {
    pub benefit_use: FamiliarBenefitUse,
    pub account_at_least_god: bool,
    pub premium: bool,
    pub premium_revision: u64,
    pub familiar_minutes: i64,
    pub vip: bool,
    pub vip_reduction_minutes: i64,
    pub cooldown_rate: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FamiliarBenefitUse {
    CurrentEligibility,
    RestoreDenied,
    RestoreWithoutPremium,
    NotApplicableEnd,
}

#[derive(Debug, Clone)]
pub struct PreparedFamiliarCast {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub command_id: u64,
    pub intent: SpellCastIntent,
    pub spell_index: NonZeroU32,
    pub fence: CurrentCharacterGameplayFence,
    pub request: FamiliarStateRequest,
    pub familiar: PreparedFamiliar,
    pub before: PlayerSpellState,
    pub paid: PlayerSpellState,
    pub anchor: SpellAnchor,
    pub facts_binding: CastFactsBinding,
    pub settings: CurrentProjection<FamiliarSourceSettings>,
    pub training: PreparedPlayerTraining,
    pub touches: Option<crate::foundation::QualifiedCompanionTouches>,
    pub physical: Option<crate::foundation::StagedSpellBatch>,
}

/// Exact genuine actor-end intent retained before a possibly ambiguous durable write.
#[derive(Debug, Clone, PartialEq)]
pub struct PreparedFamiliarLogout {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub end: FamiliarActorEnd,
    pub fence: CurrentCharacterGameplayFence,
    pub request: FamiliarStateRequest,
    pub before: PlayerSpellState,
}

impl PreparedFamiliarLogout {
    pub fn belongs_to(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        end: FamiliarActorEnd,
    ) -> bool {
        self.actor == actor && self.session == session && self.end == end
    }
}

#[cfg(any(test, feature = "test-support"))]
impl PreparedFamiliarLogout {
    pub fn test_original(
        &self,
    ) -> (
        FamiliarActorEnd,
        CurrentCharacterGameplayFence,
        FamiliarStateRequest,
    ) {
        (self.end, self.fence, self.request.clone())
    }

    pub fn test_set_fence(&mut self, fence: CurrentCharacterGameplayFence) {
        self.fence = fence;
    }
}

#[cfg(any(test, feature = "test-support"))]
impl PreparedFamiliarLogout {
    /// The retained save of an earlier actor end whose outcome stayed unknown.
    pub fn retained(
        actor: ExactActorRef,
        session: GameSessionId,
        end: FamiliarActorEnd,
        fence: CurrentCharacterGameplayFence,
        before: PlayerSpellState,
        policy_digest: [u8; 32],
    ) -> Result<Self, String> {
        use crate::durability::character_familiar::{
            DurableFamiliarState, FamiliarStateOccurrence,
        };
        let after = DurableFamiliarState {
            last_logout_unix: 1,
            ..DurableFamiliarState::default()
        };
        Ok(Self {
            actor,
            session,
            end,
            fence,
            request: FamiliarStateRequest {
                occurrence: FamiliarStateOccurrence::from_bytes(end.occurrence(actor, session))
                    .map_err(|error| format!("{error:?}"))?,
                before: DurableFamiliarState::default(),
                after,
                content_revision: "content:1".into(),
                policy_revision: "policy:1".into(),
                policy_digest,
            },
            before,
        })
    }
}

/// The genuine actor end a familiar save belongs to: the expired grace of the exact control-loss
/// epoch, or LOGOUT-WIRE-1's own logout of an ACTIVE session on its exact current transport.
/// A logout is keyed by its release's transition id too: an attempt answered `BUSY` after its
/// save committed leaves the session running, and the next attempt saves under its own
/// occurrence (#2127 Codex P2 4279467193).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FamiliarActorEnd {
    GraceExpiry(u64),
    Logout(crate::foundation::AuthenticatedTransportRefV1, u64),
}

impl FamiliarActorEnd {
    pub fn occurrence(self, actor: ExactActorRef, session: GameSessionId) -> [u8; 16] {
        match self {
            Self::GraceExpiry(epoch) => nonce(b"oteryn:familiar-logout:v1", actor, session, epoch),
            Self::Logout(transport, attempt) => {
                let mut key = transport.to_bytes().to_vec();
                key.extend_from_slice(&attempt.to_be_bytes());
                nonce_bytes(b"oteryn:familiar-logout-intent:v1", actor, session, &key)
            }
        }
    }
}

impl ChannelSpellStates {
    pub fn has_pending_familiar(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        self.has_pending_familiar_cast(actor, session)
            || self.has_retained_familiar_logout(actor, session)
    }
    /// A paid or lifecycle familiar commit whose outcome is unknown.
    pub(super) fn has_pending_familiar_cast(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        self.pending_familiars
            .iter()
            .any(|v| v.is_for(actor, session))
            || self
                .pending_familiar_lifecycle
                .iter()
                .any(|v| v.actor == actor && v.session == session)
    }
    /// An actor-end save whose outcome is unknown. Only the next actor end resolves it: a later
    /// logout attempt's release or the grace expiry supersedes it (`save_familiar_logout`).
    pub fn has_retained_familiar_logout(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        self.pending_familiar_logouts
            .iter()
            .any(|v| v.actor == actor && v.session == session)
    }
}

pub fn nonce(tag: &[u8], actor: ExactActorRef, session: GameSessionId, command: u64) -> [u8; 16] {
    nonce_bytes(tag, actor, session, &command.to_be_bytes())
}

fn nonce_bytes(tag: &[u8], actor: ExactActorRef, session: GameSessionId, key: &[u8]) -> [u8; 16] {
    let hash = Sha256::new()
        .chain_update(tag)
        .chain_update(actor.placement_identity())
        .chain_update(session.as_bytes())
        .chain_update(key)
        .finalize();
    let mut id = [0; 16];
    id.copy_from_slice(&hash[..16]);
    id[6] = (id[6] & 15) | 0x70;
    id[8] = (id[8] & 63) | 0x80;
    id
}

pub fn current_owner(
    runtime: &crate::foundation::ChannelRuntimeV1,
    fence: &CurrentCharacterGameplayFence,
    actor: ExactActorRef,
    session: GameSessionId,
) -> bool {
    let b = runtime.binding();
    fence.game_session_id == session
        && fence.runtime_scope == b.runtime_scope()
        && fence.scope_ownership_generation == b.scope_generation()
        && runtime
            .player_control_facts(actor, session)
            .is_ok_and(|v| v.control_loss.is_none())
}

/// Retained actual owner-event intent. It contains immutable preparation/snapshots only,
/// never admission authority or a second creature owner; a retry revalidates current owners.
#[derive(Debug, Clone)]
pub struct PreparedFamiliarLifecycle {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub spell_index: NonZeroU32,
    pub fence: CurrentCharacterGameplayFence,
    pub request: Option<FamiliarStateRequest>,
    pub familiar: crate::spell::companion_lifecycle::PreparedLifecycleFamiliar,
    pub before: PlayerSpellState,
    pub login_successor: Option<PlayerSpellState>,
    pub facts_binding: CastFactsBinding,
    pub settings: CurrentProjection<FamiliarSourceSettings>,
    pub affected_actors: Vec<ExactActorRef>,
    pub source_event_id: [u8; 16],
    pub source_binding_digest: [u8; 32],
    pub reservation: Option<crate::foundation::SourceActorReservation>,
}

impl crate::foundation::source_reservation_seal::Sealed for PreparedFamiliarLifecycle {}

impl crate::foundation::SourceActorReservationProof for PreparedFamiliarLifecycle {
    fn owner(&self) -> (ExactActorRef, GameSessionId) {
        (self.actor, self.session)
    }
    fn event_identity(&self) -> [u8; 16] {
        self.source_event_id
    }
    fn source_binding_digest(&self) -> [u8; 32] {
        self.source_binding_digest
    }
    fn affected_actors(&self) -> &[ExactActorRef] {
        &self.affected_actors
    }
    fn current_for(&self, runtime: &crate::foundation::ChannelRuntimeV1) -> bool {
        current_owner(runtime, &self.fence, self.actor, self.session)
            && runtime.content_pin().server_artifact_digest() == self.facts_binding.content_digest
            && runtime
                .owner_fence()
                .is_ok_and(|f| f.accepts_stamp(self.familiar.binding().stamp()))
            && self
                .familiar
                .validate_current(runtime, self.familiar.owner_facts())
                .is_ok()
    }
}
