//! The single test constructor for the composed gameplay owner.

use super::{AdmissionOwners, ComposedFreshAdmission, channel_states::ChannelSessionStates};
use crate::durability::DurabilityRoot;
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::runtime_scope_assignment::NodeIncarnationProof;
use crate::foundation::{ChannelId, ChannelRuntimeV1, WorldId};
use std::sync::Arc;
use tokio::sync::Mutex;

/// Borrow each test's existing harness and content; callers override deliberate deviations.
pub struct ComposedTestOwner<'a, 'f, 's> {
    pub root: &'a DurabilityRoot,
    pub character: &'a ReconciledCharacterAuthority<'f, 's>,
    pub holder: &'a NodeIncarnationProof,
    pub evidence: &'a super::FreshEvidenceSource,
    pub world_id: WorldId,
    pub channel_id: ChannelId,
    pub required_capabilities: Arc<super::world_required_capabilities::BoundRequiredCapabilities>,
    pub runtime: &'a Mutex<ChannelRuntimeV1>,
    pub room: &'a crate::content::QualifiedNativeEntryRoom,
    pub door: &'a Mutex<crate::world_runtime::LocalObjectRuntime>,
    pub spells: &'a crate::spell::SpellBook,
    pub achievements: &'a crate::achievement_catalogue::AchievementCatalogue,
    pub imported_charms: &'a crate::content::charm_source::CanonicalCharmCatalogue,
}

type TestRooms<'a> = super::SeamRooms<'a>;

pub(super) fn empty_test_rooms() -> TestRooms<'static> {
    test_rooms(None, None)
}

/// Bind the rooms supplied by a test fixture.
pub(super) fn test_rooms<'a>(
    qualified: Option<&'a crate::content::QualifiedNativeEntryRoom>,
    combat: Option<&'a crate::content::QualifiedNativeEntryRoom>,
) -> TestRooms<'a> {
    super::SeamRooms::new(qualified, combat)
}

impl<'a, 'f, 's> ComposedTestOwner<'a, 'f, 's> {
    pub fn build(self) -> ComposedFreshAdmission<'a, 'f, 's> {
        // As at node boot: no case pays the parse of the callbacks inside its first STEP.
        assert_eq!(super::load_step_content(), Ok(()), "step content");
        ComposedFreshAdmission {
            owners: AdmissionOwners {
                proficiency_catalogue: None,
                server_motd: "",
                reset_epoch: 0,
                emit: |_, _| {},
                root: self.root,
                character: self.character,
                holder: self.holder,
                world_id: self.world_id,
                channel_id: self.channel_id,
                premium_only: false,
                required_capabilities: self.required_capabilities,
                runtime: (self.runtime).into(),
                movement_cells: self.room.movement_cells().into(),
                door: (self.door).into(),
                chest: self.room.door(),
                spells: self.spells,
                active_generation: None,
                premium_coordinator: None,
                rooms: empty_test_rooms(),
                achievements: self.achievements,
                imported_charms: self.imported_charms,
                clock_origin: std::time::Instant::now(),
                revision_sequencer:
                    (crate::durability::character_revision_sequencer::CharacterRevisionSequencer::new())
                        .into(),
                quest_catalogue: None,
                quest_log_content: None,
                wheel_ruleset: None,
                premium: crate::premium::refresh::PremiumRefresher::new(
                    Default::default(),
                    self.root.clone(),
                    None,
                ),
                spell_lane: crate::durability::spell_owner_commit::SpellLane::new(
                    self.world_id,
                    self.channel_id,
                ),
                coins: None,
                states: (ChannelSessionStates::default()).into(),
            },
            analytics_spool: None,
            evidence: self.evidence,
            #[cfg(test)]
            test_step_wait_receipts: None,
            store: None,
            store_purchases: Default::default(),
            activity_runtimes: Default::default(),
        }
    }
}

// The dedicated PG target uses the same caller and constructor as in-crate tests.
pub use super::capabilities::SelectedCapabilities;
pub use super::character_progression_binding::{
    ProgressionBinding, ProgressionDurable, ProgressionRounds, bind_character_progression,
};
pub use super::connection::{
    AdmittedSession, ConnectionEnd, ControlLossResult, ControllerBinding, FirstEntryOutcome,
    FreshAdmissionAuthority, IDLE_LIVENESS, ResumeAttempt, SessionContinuity, UseCommand,
    serve_admitted,
};
pub use super::item_view::ItemKey;

pub fn interrupt_ground_use_after_commit(owner: &ComposedFreshAdmission<'_, '_, '_>) {
    owner
        .states
        .quest_callbacks
        .interrupt_ground_use_after_commit
        .store(true, std::sync::atomic::Ordering::Release);
}

pub fn empty_capabilities(
    world: WorldId,
    channel: ChannelId,
) -> Result<Arc<super::world_required_capabilities::BoundRequiredCapabilities>, String> {
    super::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
        &[],
        crate::foundation::RuntimeScopeRefV1::channel(world, channel),
        1,
        "policy-1",
        super::world_required_capabilities::offered_for_scope(false, None),
    )
    .map_err(|error| format!("{error:?}"))
}

pub async fn load_quests(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: crate::foundation::GameSessionId,
) -> Result<crate::durability::character_progression::CurrentCharacterGameplayFence, String> {
    owner.refresh_quest_session(session, true).await;
    if owner
        .states
        .quest_sessions
        .lock()
        .map_err(|_| "quest copy lock")?
        .get(&session)
        .and_then(|entry| entry.copy.as_ref())
        .is_none()
    {
        return Err("quest copy unavailable".into());
    }
    owner
        .current_quest_fence(session)
        .await
        .map_err(|_| "current quest fence")?
        .ok_or("terminal quest session".into())
}

// Retain the existing typed admission fixture inside its owning crate, where
// its canonical UUID binding helper is available without widening production API.
type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;
mod fixture {
    pub(super) fn debug(error: impl std::fmt::Debug) -> Box<dyn std::error::Error> {
        format!("{error:?}").into()
    }
    pub(super) fn id(seed: u8) -> [u8; 16] {
        [
            seed, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, seed,
        ]
    }
}
#[allow(
    dead_code,
    reason = "shared fixture includes activity and appearance producers unused by this consumer"
)]
#[path = "monk_save_fresh_fixture.rs"]
pub mod fresh_fixture;

/// Exercise the dispatch guard after the fixture's real Root capture transaction.
pub fn finish_capture(
    runtime: &mut ChannelRuntimeV1,
    target: crate::foundation::ExactActorRef,
    key: &str,
    outcome: &crate::durability::quest_state::QuestTransitionOutcome,
) -> Result<(), String> {
    use super::cosmetic_item_use::capture_commit::{Capture, CaptureCommitGuard};
    let mut guard = CaptureCommitGuard::new(runtime, true);
    guard.arm();
    let capture = Capture {
        key,
        driven_out: None,
    };
    guard
        .finish(outcome, Some(target), Some(capture))
        .map_err(|_| "capture retirement failed".into())
}

/// Dropping an armed commit is the same path used by cancellation or an unknown DB result.
pub fn cancel_capture(runtime: &mut ChannelRuntimeV1) {
    let guard = super::cosmetic_item_use::capture_commit::CaptureCommitGuard::new(runtime, true);
    guard.arm();
}

/// Same read-only offer selector as NPC prepare, with the test's real persisted tracks.
pub fn rafzan_resume_offer(
    npc: &str,
    topic: u16,
    text: &str,
    catalogue: &oteryn_gameplay_quests::quest::QuestStateCatalogue,
    tracks: &std::collections::BTreeMap<String, i64>,
) -> Option<(u16, Vec<String>)> {
    super::npc_command::reward_callbacks::fixture_rafzan_resume(npc, topic, text, catalogue, tracks)
}

/// Resolve the real World target and expose only the selected carried-tool keys.
pub fn world_tool_callbacks(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    target: &oteryn_protocol_oteryn::world_object::WorldObjectTarget,
) -> Result<Vec<String>, String> {
    let map = owner.bundle_map().ok_or("Bundle map")?;
    let view = super::world_map::MapViewSource {
        overlay: &map.overlay,
        facts: &map.facts,
        content_generation: owner
            .active_generation
            .ok_or("active generation")?
            .identity()
            .client_artifact_digest(),
        reset_epoch: owner.reset_epoch,
    };
    let resolved = super::world_map::resolve_map_target(&view, target, |_| None::<()>)
        .map_err(|e| format!("{e:?}"))?;
    Ok(owner
        .callback_content()
        .iter()
        .filter(|c| {
            super::mount_taming::quest_objects::accepts(c)
                && super::quest_callbacks::matches(map, c, resolved.placement_key)
        })
        .map(|c| c.key.clone())
        .collect())
}

/// Use the live creature death and kill reward owners for a spawned test encounter.
pub async fn defeat_spawned_creature(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    target: crate::foundation::ExactActorRef,
    command: u64,
    creature: &str,
) -> TestResult {
    use super::kill_reward::{DrainOutcome, KillSink, record_creature_kill};
    use crate::foundation::{CommandId, CommandRef, OwnerDamageCommand};

    let actor = admitted.runtime_actor.ok_or("hunter")?;
    if !owner
        .refresh_source_party_presence(actor, admitted.game_session_id)
        .await
    {
        return Err("hunter presence unavailable".into());
    }
    let native = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .ok_or("native gameplay")?;
    let queue = owner.states.attack.lock().await.kills().clone();
    let observed = owner.owner_now();
    let now = observed.get() / 1000;
    {
        let mut runtime = owner.runtime.lock().await;
        let lease = runtime
            .bound_attacker_lease(actor, admitted.game_session_id)
            .map_err(fixture::debug)?;
        let health = runtime
            .companion_snapshot(target)
            .map_err(fixture::debug)?
            .health;
        runtime
            .borrow_exact_actor_commit_at(now)
            .commit_swing_damage_for_bound_attacker(
                target,
                actor,
                CommandRef::new(
                    admitted.game_session_id,
                    CommandId::new(command).map_err(fixture::debug)?,
                ),
                1,
                OwnerDamageCommand {
                    target: creature.as_bytes(),
                    occurrence: admitted.game_session_id.as_bytes(),
                    binding: b"shipped-encounter",
                    damage: health,
                },
            )
            .map_err(fixture::debug)?;
        record_creature_kill(
            &mut runtime,
            KillSink {
                prey: None,
                activity: &[],
                queue: &queue,
                rewards: native.reward_table(),
                charms: None,
            },
            target,
            crate::combat::CapturedRewardPrincipal {
                character: lease.character_id(),
                lease_generation: lease.generation(),
                session: admitted.game_session_id,
                actor,
            },
            now,
            Some(observed),
        );
    }
    assert_eq!(
        owner.drain_kill_rewards(admitted.game_session_id).await,
        DrainOutcome::Drained
    );
    Ok(())
}

/// Run the Channel owner's durable Item decay and projection invalidation.
pub async fn drain_source_item_deadlines(owner: &ComposedFreshAdmission<'_, '_, '_>) {
    owner.drain_source_item_deadlines().await;
}

/// Run the Channel's ordinary corpse-retirement unit against its current scope.
pub async fn drain_corpse_deadlines(owner: &ComposedFreshAdmission<'_, '_, '_>) {
    owner.drain_corpse_deadlines().await;
}
