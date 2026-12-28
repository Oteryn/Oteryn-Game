//! Core part of `gameplay_transport::connection::join_recovery`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::durability::house_transfer::HouseTransferRecovery;
use crate::durability::house_transfer::HouseTransferRequest;
use crate::foundation::CompleteReconnectDurabilityOperationV1;
use crate::foundation::ControlLossEpochRefV1;
use crate::foundation::ReconnectIdentityV1;
use crate::foundation::fresh_admission_durability::FreshAdmissionCommitRequestV1;
use oteryn_gameplay_entities::carrier::PlayerActorReservation;
use oteryn_gameplay_entities::carrier::house_custody::HouseActorState;

#[doc(hidden)]
pub struct UnpublishedJoin {
    pub source: AdmittedSession,
    pub action: JoinAction,
    pub house: Option<PendingHouseJoin>,
    pub committed: bool,
}

pub enum JoinAction {
    Fresh {
        request: Box<FreshAdmissionCommitRequestV1>,
        reservation: PlayerActorReservation,
        channel_entry_started: bool,
    },
    Resume {
        identity: Box<ReconnectIdentityV1>,
        operation: Option<Box<CompleteReconnectDurabilityOperationV1>>,
        epoch: ControlLossEpochRefV1,
        house: bool,
    },
    NativeHouse {
        expected: Box<HouseTransferRecovery>,
        paused_views: Option<std::sync::Arc<super::super::spell_cooldowns::PausedTransportViews>>,
    },
    CapabilityMismatch {
        epoch: ControlLossEpochRefV1,
        activity_store: Option<Box<crate::durability::fresh_admission::FreshAdmissionStore>>,
    },
    // The native Activity registry owns reconciliation as soon as its socket guard drops.
    NativeActivity,
}

pub struct PendingHouseJoin {
    pub request: HouseTransferRequest,
    pub placement: HouseActorState,
    pub stage: HouseJoinStage,
}

pub enum HouseJoinStage {
    Prepared,
    Issuing,
    Committed(Box<AdmittedSession>),
    PlacementRefused(crate::durability::item_transfer::CurrentCharacterItemFence),
}

#[derive(Default)]
pub struct EntryRefusal {
    pub cause: Option<(&'static str, String)>,
    primary: bool,
}

#[derive(Default)]
pub struct JoinRecovery {
    pub fast_acceptance: std::sync::Mutex<Option<super::fast_reconnect_exchange::AcceptanceReplay>>,
    pub fresh_selection: std::sync::Mutex<Option<SelectedCapabilities>>,
    pub pending: std::sync::Mutex<Option<Box<UnpublishedJoin>>>,
    pub entry_refusal: std::sync::Mutex<EntryRefusal>,
    pub holder_preference: std::sync::Mutex<Option<crate::durability::ForegroundDemand>>,
    pub published: std::sync::atomic::AtomicBool,
    pub failed: std::sync::atomic::AtomicBool,
    name: std::sync::Mutex<
        Option<(
            ExactActorRef,
            oteryn_protocol_oteryn::entity_names::EntityDisplayName,
        )>,
    >,
}

tokio::task_local! {
    pub static JOIN_RECOVERY: JoinRecovery;
}

impl JoinRecovery {
    pub fn by(_deadline: tokio::time::Instant) -> Self {
        Self::default()
    }

    pub fn take_pending(&self) -> Option<Box<UnpublishedJoin>> {
        (!self.published.load(std::sync::atomic::Ordering::Relaxed))
            .then(|| self.pending.lock().ok()?.take())
            .flatten()
    }
    pub fn published(&self) -> bool {
        self.published.load(std::sync::atomic::Ordering::Relaxed)
    }
}

pub fn retain_entry_refusal(stage: &'static str, cause: impl std::fmt::Display) {
    let _ = JOIN_RECOVERY.try_with(|join| {
        if let Ok(mut refusal) = join.entry_refusal.lock()
            && !refusal.primary
        {
            refusal.cause = Some((stage, cause.to_string()));
        }
    });
}

// Later participants can fail because first entry already left no playable actor.
pub fn retain_primary_entry_refusal() {
    let _ = JOIN_RECOVERY.try_with(|join| {
        if let Ok(mut refusal) = join.entry_refusal.lock() {
            refusal.primary = refusal.cause.is_some();
        }
    });
}

/// Keep the connection's foreground preference until its initial snapshot is published.
pub fn retain_holder_preference(preference: crate::durability::ForegroundDemand) {
    let _ = JOIN_RECOVERY.try_with(|join| {
        if !join.published()
            && let Ok(mut held) = join.holder_preference.lock()
            && held.is_none()
        {
            *held = Some(preference);
        }
    });
}

pub fn fresh_selection() -> Option<SelectedCapabilities> {
    JOIN_RECOVERY
        .try_with(|join| *join.fresh_selection.lock().ok()?)
        .ok()
        .flatten()
}

pub fn retain_join(source: AdmittedSession, action: JoinAction) -> bool {
    JOIN_RECOVERY
        .try_with(|join| {
            let Ok(mut pending) = join.pending.lock() else {
                return false;
            };
            *pending = Some(Box::new(UnpublishedJoin {
                source,
                action,
                house: None,
                committed: false,
            }));
            true
        })
        .unwrap_or(false)
}

pub fn clear_join() {
    let _ = JOIN_RECOVERY.try_with(|join| {
        if let Ok(mut pending) = join.pending.lock() {
            *pending = None;
        }
    });
}

pub fn retain_committed_session(source: AdmittedSession) {
    update_pending(|join| {
        join.source = source;
        join.committed = true;
    });
}

pub fn retain_channel_entry_started() {
    update_pending(|join| {
        if let JoinAction::Fresh {
            channel_entry_started,
            ..
        } = &mut join.action
        {
            *channel_entry_started = true;
        }
    });
}

pub fn retain_resume_operation(operation: &CompleteReconnectDurabilityOperationV1) {
    update_pending(|join| {
        if let JoinAction::Resume {
            operation: pending, ..
        } = &mut join.action
        {
            *pending = Some(Box::new(operation.clone()));
        }
    });
}

fn update_pending(f: impl FnOnce(&mut UnpublishedJoin)) {
    let _ = JOIN_RECOVERY.try_with(|join| {
        if let Ok(mut pending) = join.pending.lock()
            && let Some(record) = pending.as_deref_mut()
        {
            f(record);
        }
    });
}

pub fn retain_house_join(
    source: AdmittedSession,
    request: &HouseTransferRequest,
    placement: &HouseActorState,
) {
    update_pending(|join| {
        join.source = source;
        join.house = Some(PendingHouseJoin {
            request: request.clone(),
            placement: placement.clone(),
            stage: HouseJoinStage::Prepared,
        });
    });
}

pub fn retain_house_stage(stage: HouseJoinStage) {
    update_pending(|join| {
        if let Some(house) = join.house.as_mut() {
            house.stage = stage;
        }
    });
}

pub fn retain_join_name(
    actor: ExactActorRef,
    name: oteryn_protocol_oteryn::entity_names::EntityDisplayName,
) {
    let _ = JOIN_RECOVERY.try_with(|join| {
        if let Ok(mut saved) = join.name.lock() {
            *saved = Some((actor, name));
        }
    });
}

pub fn join_name(
    actor: ExactActorRef,
) -> Option<oteryn_protocol_oteryn::entity_names::EntityDisplayName> {
    JOIN_RECOVERY
        .try_with(|join| {
            if join.published() {
                return None;
            }
            let (owner, name) = join.name.lock().ok()?.as_ref().copied()?;
            (actor == owner).then_some(name)
        })
        .ok()
        .flatten()
}

pub fn require_join_recovery() {
    let _ = JOIN_RECOVERY.try_with(|join| {
        join.failed
            .store(true, std::sync::atomic::Ordering::Relaxed)
    });
}
