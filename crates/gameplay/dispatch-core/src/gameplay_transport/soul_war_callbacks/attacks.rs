//! Core part of `gameplay_transport::soul_war_callbacks::attacks`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod area;

use super::Digest;
use super::*;
use crate::content::bosses::activity_template::PinnedActivitySourceRoom as Room;
use crate::content::native_soul_war::QualifiedSoulWarAttackKind as Kind;
use crate::creature_auto_attack::ProfileAbilityProposal;
use crate::foundation::GameSessionId;
use crate::foundation::RuntimeScopeRefV1;
use crate::foundation::ScopeOwnershipGeneration;
pub use area::PreparedSoulWarArea;
use std::sync::Arc;

pub type AttackOwnerBinding = (
    RuntimeScopeRefV1,
    ScopeOwnershipGeneration,
    [u8; 32],
    [u8; 32],
    [u8; 32],
    [u8; 32],
    u64,
);

pub fn binding(runtime: &ChannelRuntimeV1) -> AttackOwnerBinding {
    (
        runtime.binding().runtime_scope(),
        runtime.binding().scope_generation(),
        runtime.content_pin().server_artifact_digest(),
        runtime.content_pin().client_artifact_digest(),
        runtime.content_pin().frame_binding_digest(),
        runtime.map_revision_digest(),
        runtime.content_pin().activation_sequence(),
    )
}

#[derive(Debug)]
pub struct RetainedSoulWarAttack {
    pub binding: AttackOwnerBinding,
    pub stamp: crate::foundation::RuntimeWorkStamp,
    pub issuer: ExactActorRef,
    pub occurrence: String,
    pub kind: Kind,
    pub observed_at_us: u64,
}

impl RetainedSoulWarAttack {
    pub fn current(&self, runtime: &ChannelRuntimeV1, native: &NativeGameplayState) -> bool {
        self.binding == binding(runtime)
            && native.source_digest() == runtime.content_pin().server_artifact_digest()
            && runtime
                .owner_fence()
                .is_ok_and(|fence| fence.accepts_stamp(self.stamp))
    }
}

#[derive(Debug)]
pub struct Scheduled {
    pub source: Arc<RetainedSoulWarAttack>,
    pub original_due: u64,
    pub due: u64,
    pub target: Option<(ExactActorRef, GameSessionId)>,
    pub telegraph: Option<MovementLocalPosition>,
    pub geometry: Option<area::Geometry>,
    pub area: Option<PreparedSoulWarArea>,
}

impl Scheduled {
    pub fn next_due(&self) -> u64 {
        if self.telegraph.is_some() {
            self.original_due
        } else {
            self.due
        }
    }
}

#[derive(Debug, Default)]
pub struct SoulWarAttacks {
    pub binding: Option<AttackOwnerBinding>,
    pub scheduled: Vec<Scheduled>,
    pub seen: Vec<(ExactActorRef, String)>,
    #[cfg(any(test, feature = "test-support"))]
    pub pause_after_player_commit: bool,
}

impl SoulWarAttacks {
    pub fn next_due(&self) -> Option<u64> {
        self.scheduled.iter().map(Scheduled::next_due).min()
    }
}

fn current_source(
    runtime: &ChannelRuntimeV1,
    native: &NativeGameplayState,
    proposal: &ProfileAbilityProposal,
) -> Option<Kind> {
    if proposal.list != crate::ai_think::profile_schedule::ScheduleList::Attack {
        return None;
    }
    let current = runtime.companion_snapshot(proposal.issuer).ok()?;
    if current.state.master.is_some() || runtime.native_summon_master(proposal.issuer).is_some() {
        return None;
    }
    let row = native.creature_record_at(
        &current.state.policy.definition_key,
        &current.state.policy.definition_revision,
    )?;
    let source = native.soul_war_source_attacks(&row.profile.target)?;
    if source.behavior().attacks.get(proposal.entry_index)?.ability != proposal.ability {
        return None;
    }
    source.kind(&proposal.ability)
}

/// Synchronous DATA intake immediately beside the original AI report commit.
/// Target selection and all outward effects wait for the shared proposal cursor.
pub fn capture_attack_proposal(
    runtime: &mut ChannelRuntimeV1,
    room: &QualifiedNativeEntryRoom,
    native: &NativeGameplayState,
    proposal: &ProfileAbilityProposal,
    observed_at_us: u64,
) -> Result<Option<RetainedSoulWarAttack>, ()> {
    if proposal.list != crate::ai_think::profile_schedule::ScheduleList::Attack
        || !proposal
            .ability
            .key
            .starts_with("oteryn:ability.srx3.soul-war.")
        || !matches!(
            runtime.binding().runtime_scope(),
            RuntimeScopeRefV1::Instance { .. }
        )
        || !matches!(
            room.pinned_activity_source_room(),
            Some(Room::GoshnarsCruelty | Room::GoshnarsMegalomania)
        )
    {
        return Ok(None);
    }
    if runtime.content_pin().frame_binding_digest() != room.frame_binding().digest()
        || runtime.map_revision_digest() != room.map_revision_digest()
        || native.source_digest() != runtime.content_pin().server_artifact_digest()
    {
        return Err(());
    }
    let kind = current_source(runtime, native, proposal).ok_or(())?;
    let expected = if kind == Kind::CrueltyElemental {
        Room::GoshnarsCruelty
    } else {
        Room::GoshnarsMegalomania
    };
    if room.pinned_activity_source_room() != Some(expected) {
        return Err(());
    }
    Ok(Some(RetainedSoulWarAttack {
        binding: binding(runtime),
        stamp: runtime.issue_owner_work().map_err(|_| ())?,
        issuer: proposal.issuer,
        occurrence: proposal.occurrence.id().as_str().to_owned(),
        kind,
        observed_at_us,
    }))
}

#[cfg(any(test, feature = "test-support"))]
impl SoulWarCallbacks {
    /// Observe the real accepted queue; this creates no source proposal or timer.
    pub fn source_attack_schedule_for_test(&self) -> Vec<(ExactActorRef, String, u64, u64)> {
        self.attacks
            .scheduled
            .iter()
            .map(|pending| {
                (
                    pending.source.issuer,
                    pending.source.occurrence.clone(),
                    pending.original_due,
                    pending.due,
                )
            })
            .collect()
    }

    pub fn pause_attack_after_player_commit_for_test(&mut self) {
        self.attacks.pause_after_player_commit = true;
    }

    pub fn source_attack_seen_for_test(&self, issuer: ExactActorRef, occurrence: &str) -> bool {
        self.attacks
            .seen
            .iter()
            .any(|(actor, seen)| *actor == issuer && seen == occurrence)
    }
}
