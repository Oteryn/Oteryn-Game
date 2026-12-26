//! Core part of `gameplay_transport::native_activity_return`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::activity_runtime::RegisteredRuntime;
use super::actor_spell::PreparedActivitySpellStates;
use super::attack::PreparedActivityAttackStates;
use super::connection::AdmittedSession;
use super::kill_reward::KillReleaseMark;
use super::native_activity::NativeActivityOutcome;
use crate::durability::activity_handoff::ActivityReturnPlacement;
use crate::durability::activity_handoff::ActivityReturnReason;
use crate::durability::activity_handoff::ActivityReturnReceipt;
use crate::durability::activity_handoff::ActivityReturnRequest;
use crate::foundation::ActivityTransferReservation;
use crate::foundation::ActivityTransferredActor;
use crate::foundation::GameSessionId;

/// Client commands and autonomous lifecycle occurrences occupy separate keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ActivityReturnAttemptKey {
    pub session: GameSessionId,
    pub connection_generation: u64,
    pub command: Option<u64>,
    pub server_reason: u8,
    pub death_occurrence: Option<[u8; 16]>,
    pub native_step_occurrence: Option<[u8; 32]>,
}

pub struct NativeActivityReturnAttempt<'a> {
    pub source: RegisteredRuntime<'a>,
    pub source_exit: Option<super::source_boss_exit::SourceBossExitProof>,
    pub exit_effect_start: Option<u64>,
    pub destination: RegisteredRuntime<'a>,
    pub admitted: AdmittedSession,
    // The original autonomous trigger keeps its exact retry identity even when
    // a proven native death selects the temple return instead of a room exit.
    pub trigger_reason: ActivityReturnReason,
    pub placement: ActivityReturnPlacement,
    pub request: ActivityReturnRequest,
    pub physical: ActivityTransferReservation,
    pub spells: PreparedActivitySpellStates,
    pub attacks: PreparedActivityAttackStates,
    pub kill_marks: Vec<KillReleaseMark>,
    pub receipt: Option<ActivityReturnReceipt>,
    pub moved: Option<ActivityTransferredActor>,
    pub states_installed: bool,
    pub ancillary_installed: bool,
    pub death_completed: bool,
    pub outcome: Option<NativeActivityOutcome>,
}
