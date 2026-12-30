//! Core part of `gameplay_transport::native_activity`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::activity_runtime::RegisteredRuntime;
use super::actor_spell::PreparedActivitySpellStates;
use super::attack::PreparedActivityAttackStates;
use super::connection::AdmittedSession;
use super::kill_reward::KillReleaseMark;
use crate::durability::activity_handoff::ActivityEnterReceipt;
use crate::durability::activity_handoff::ActivityEnterRequest;
use crate::durability::activity_handoff::ActivityRefusal;
use crate::foundation::ActivityTransferReservation;
use crate::foundation::ActivityTransferredActor;
use crate::foundation::GameSessionId;
use crate::gameplay_transport::AdmissionOwners;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ActivityAttemptKey {
    pub session: GameSessionId,
    pub connection_generation: u64,
    pub command: u64,
}

/// The caller emits the accepted generic scope barrier for each pair, then
/// selects the complete destination owner before its first state snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeActivityCommit {
    pub handoff_id: [u8; 16],
    pub deadline_unix_ms: Option<i64>,
    pub connections: Vec<(AdmittedSession, AdmittedSession)>,
    pub entry_effect_starts: Vec<(GameSessionId, u64)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NativeActivityOutcome {
    Committed(NativeActivityCommit),
    Refused(ActivityRefusal),
}

pub struct NativeActivityAttempt<'a> {
    pub source: RegisteredRuntime<'a>,
    pub destination: RegisteredRuntime<'a>,
    pub request: ActivityEnterRequest,
    pub boss_room: bool,
    pub soulpit: Option<crate::durability::soulpit::SoulpitEntryRequest>,
    pub boss_pad_wire: Option<[u8; 32]>,
    pub boss_pad_prefix:
        Option<crate::durability::activity_handoff::boss_room::QualifiedBossPadPrefix>,
    pub sources: Vec<AdmittedSession>,
    pub physical: ActivityTransferReservation,
    pub spells: PreparedActivitySpellStates,
    pub attacks: PreparedActivityAttackStates,
    pub kill_marks: Vec<KillReleaseMark>,
    pub receipt: Option<ActivityEnterReceipt>,
    /// The entry was sent at least once, so its answer may be lost behind a commit.
    pub enter_issued: bool,
    pub moved: Option<Vec<ActivityTransferredActor>>,
    pub entry_effect_starts: Option<Vec<(GameSessionId, u64)>>,
    pub states_installed: bool,
    pub outcome: Option<NativeActivityOutcome>,
}

impl<'a, 'f, 's> AdmissionOwners<'a, 'f, 's> {
    pub async fn seed_herald_party_views(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        connections: &[(AdmittedSession, AdmittedSession)],
    ) -> Result<(), ()> {
        let mut runtime = self.runtime.lock().await;
        let views = self
            .root
            .read_current_world_party_views(permit, self.character, self.holder, &runtime)
            .await
            .map_err(|_| ())?;
        for (_, participant) in connections {
            let character = participant.item_fence.ok_or(())?.character_id;
            let view = views
                .iter()
                .find(|view| &view.character == character.as_bytes())
                .ok_or(())?;
            runtime
                .project_world_party(
                    participant.runtime_actor.ok_or(())?,
                    participant.game_session_id,
                    view.clone(),
                )
                .map_err(|_| ())?;
        }
        Ok(())
    }
}
