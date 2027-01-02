//! Core part of `gameplay_transport::rotten_blood_callbacks`, moved unchanged from `oteryn-gameplay-dispatch`.

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RottenRooms<'a> {
    pub murcion_range: u32,
    pub other_range: u32,
    pub vemiath_range: u32,
    pub bakragore_range: u32,
    pub pillar_range: u32,
    pub mushroom_effect: u16,
    pub elder_bloodjaw: &'a str,
    pub bakragore: &'a str,
    #[serde(skip)]
    pub radius: u32,
    pub delay_draw: u32,
    pub delay_ms: u64,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static ROTTEN_ROOMS: std::sync::LazyLock<RottenRooms<'static>> =
    std::sync::LazyLock::new(|| {
        let mut rooms: RottenRooms = serde_json::from_str(include_str!(
            "../../../../../content/encounters/rotten-blood-rooms.json"
        ))
        .expect("invalid rotten-blood-rooms content");
        rooms.radius = crate::content::native_rotten_blood_callbacks::rooms::RADIUS;
        rooms
    });

#[test]
fn loads_rotten_rooms() {
    assert!(ROTTEN_ROOMS.delay_draw > 0);
}

pub mod advanced;
pub mod mushroom;

use crate::content::native_gameplay::NativeGameplayState;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::foundation::MovementLocalPosition;
use crate::foundation::ThinkOccurrence;
use oteryn_gameplay_encounters::bosses::rotten_blood::RoomPosition;
use oteryn_gameplay_encounters::bosses::rotten_blood::area_icons;
use oteryn_gameplay_encounters::bosses::rotten_blood::ichgahal_think as ich;
use oteryn_gameplay_encounters::bosses::rotten_blood::murcion_think as mur;
use oteryn_gameplay_entities::carrier::rotten_blood::RottenBloodSpawnSource;
use std::collections::VecDeque;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceDue {
    pub at: u64,
    pub kind: SourceDueKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceDueKind {
    Effects,
    Mushroom,
    Advanced(advanced::DueKind),
}

#[cfg(any(test, feature = "test-support"))]
pub struct MassiveStateForTest {
    pub deadlines: Vec<(u8, u64)>,
    pub paused: bool,
    pub commits: usize,
}

#[cfg(any(test, feature = "test-support"))]
pub struct MushroomProgressForTest {
    pub actor: ExactActorRef,
    pub original_due: u64,
    pub cursor: usize,
    pub total: usize,
    pub players: Vec<(ExactActorRef, GameSessionId)>,
}

#[cfg(any(test, feature = "test-support"))]
pub struct PortalClockForTest {
    pub cycle_due: Option<u64>,
    pub think_sequence: Option<u64>,
    pub callbacks: Vec<(u64, u64, bool)>,
}

#[derive(Debug)]
pub struct Boss {
    pub actor: ExactActorRef,
    pub source: Arc<RottenBloodSpawnSource>,
    pub key: String,
    pub last: Option<ThinkOccurrence>,
    pub murcion: mur::MurcionThinkOwner,
    pub ichgahal: ich::IchgahalThinkOwner,
    pub wave: Vec<(u64, ExactActorRef)>,
    pub next_id: u64,
}

#[derive(Debug, Clone)]
pub enum Effect {
    Spawn {
        source: Arc<RottenBloodSpawnSource>,
        parent: ExactActorRef,
        sequence: u64,
        ordinal: u64,
        key: &'static str,
        around: RoomPosition,
        offset: u8,
        close: bool,
        wave: bool,
    },
    Remove {
        actor: ExactActorRef,
    },
}

#[derive(Debug, Default)]
pub struct RottenBloodCallbacks {
    pub advanced: advanced::AdvancedCallbacks,
    pub mushrooms: mushroom::Mushrooms,
    pub bosses: Vec<Boss>,
    pub pending: VecDeque<(u64, Effect)>,
    pub pending_due: Option<u64>,
    pub current_taints:
        Vec<crate::durability::quest_state::rotten_blood::CurrentRottenBloodTaintFacts>,
    pub prepared_bak: Option<crate::durability::quest_state::rotten_flame::PreparedBakEssences>,
    source_loot: Option<crate::durability::item_mint::BakragoreDeathLoot>,
    pub read_stamp: Option<crate::foundation::RuntimeWorkStamp>,
    pub read_context: Option<ReadContext>,
}

pub type ReadContext = (
    crate::foundation::RuntimeScopeRefV1,
    crate::foundation::ScopeOwnershipGeneration,
    u64,
    [u8; 32],
    [u8; 32],
    [u8; 32],
    [u8; 32],
);

pub fn context(runtime: &ChannelRuntimeV1) -> ReadContext {
    (
        runtime.binding().runtime_scope(),
        runtime.binding().scope_generation(),
        runtime.content_pin().activation_sequence(),
        runtime.content_pin().server_artifact_digest(),
        runtime.content_pin().client_artifact_digest(),
        runtime.content_pin().frame_binding_digest(),
        runtime.map_revision_digest(),
    )
}

impl RottenBloodCallbacks {
    pub fn next_source_due(&self, runtime: &ChannelRuntimeV1) -> Result<Option<SourceDue>, ()> {
        Ok(self
            .pending
            .front()
            .map(|(due, _)| SourceDue {
                at: *due,
                kind: SourceDueKind::Effects,
            })
            .into_iter()
            .chain(self.mushrooms.next_due_time().map(|due| SourceDue {
                at: due,
                kind: SourceDueKind::Mushroom,
            }))
            .chain(
                self.advanced
                    .next_source_due(runtime)?
                    .map(|(at, kind)| SourceDue {
                        at,
                        kind: SourceDueKind::Advanced(kind),
                    }),
            )
            .min_by_key(|work| work.at))
    }
    /// Original source occurrence time, including committed onMove records not
    /// yet wrapped by the Item consumer. Retry wakes are scheduling hints only.
    pub fn next_source_due_time(&self, runtime: &ChannelRuntimeV1) -> Result<Option<u64>, ()> {
        Ok(self.next_source_due(runtime)?.map(|work| work.at))
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn pause_mushroom_after_player_commit_for_test(&mut self) {
        self.mushrooms.pause_after_player_commit_for_test();
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn mushroom_progress_for_test(&self) -> Option<MushroomProgressForTest> {
        self.mushrooms.progress_for_test()
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn portal_clock_for_test(&self, actor: ExactActorRef) -> Option<PortalClockForTest> {
        self.advanced.portal_clock_for_test(actor)
    }
    pub fn critical_scope_pending(&self) -> bool {
        self.advanced.critical_scope_pending()
    }
    pub(super) fn pending_for_player(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        self.advanced.pending_for_player(actor, session)
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn actual_massive_commit_for_test(
        &self,
        actor: ExactActorRef,
        phase: u8,
    ) -> Option<(u32, u32, u32)> {
        self.advanced.massive_commit_for_test(actor, phase)
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn massive_state_for_test(
        &self,
        centre: MovementLocalPosition,
        actor: ExactActorRef,
    ) -> MassiveStateForTest {
        self.advanced.massive_state_for_test(pos(centre), actor)
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn actual_agony_commit_for_test(&self, actor: ExactActorRef) -> Option<(u32, u32, u32)> {
        self.advanced
            .agony_commit(actor)
            .map(|commit| (commit.before, commit.after, commit.amount))
    }
    fn accepts_source_death(
        &self,
        runtime: &ChannelRuntimeV1,
        begin: &oteryn_gameplay_entities::carrier::native_source_death::SourceCreatureDeathSeal,
    ) -> bool {
        let Ok(owner) = runtime.owner_fence() else {
            return false;
        };
        begin.current_for(runtime)
            && self
                .read_context
                .is_none_or(|previous| previous == context(runtime))
            && self
                .read_stamp
                .is_none_or(|stamp| owner.accepts_stamp(stamp))
            && runtime.source_creature_is_registered(begin.actor()) == Ok(true)
            && runtime
                .companion_snapshot_including_dead(begin.actor())
                .is_ok_and(|snapshot| {
                    snapshot.health == 0
                        && snapshot.state.master.is_none()
                        && snapshot.state.policy.definition_key == begin.definition_key()
                        && snapshot.state.policy.definition_revision == begin.definition_revision()
                })
            && runtime.native_summon_master(begin.actor()).is_none()
    }

    pub fn capture_bakragore_death_essences(
        &self,
        runtime: &ChannelRuntimeV1,
        begin: &oteryn_gameplay_entities::carrier::native_source_death::SourceCreatureDeathSeal,
    ) -> Result<u8, ()> {
        if begin.definition_key() != ROTTEN_ROOMS.bakragore
            || !self.accepts_source_death(runtime, begin)
        {
            return Err(());
        }
        self.advanced.actual_bakragore_essence_count(begin.actor())
    }

    pub fn retain_bakragore_death_loot(
        &mut self,
        runtime: &ChannelRuntimeV1,
        native: &NativeGameplayState,
        begin: &oteryn_gameplay_entities::carrier::native_source_death::SourceCreatureDeathSeal,
        loot: &crate::durability::item_mint::BakragoreDeathLoot,
    ) -> Result<(), ()> {
        if begin.has_reward_damage_credit()
            || !self.accepts_source_death(runtime, begin)
            || !loot.matches_source(begin)
            || !loot.current_for(runtime, native)
            || self
                .source_loot
                .as_ref()
                .is_some_and(|retained| retained != loot)
        {
            return Err(());
        }
        self.source_loot = Some(loot.clone());
        Ok(())
    }

    pub fn pending_bakragore_death_loot(
        &self,
        begin: &oteryn_gameplay_entities::carrier::native_source_death::SourceCreatureDeathSeal,
    ) -> Result<Option<crate::durability::item_mint::BakragoreDeathLoot>, ()> {
        if self
            .source_loot
            .as_ref()
            .is_some_and(|retained| !retained.matches_source(begin))
        {
            return Err(());
        }
        Ok(self.source_loot.clone())
    }

    pub fn clear_bakragore_death_loot(
        &mut self,
        begin: &oteryn_gameplay_entities::carrier::native_source_death::SourceCreatureDeathSeal,
    ) -> Result<(), ()> {
        if self
            .source_loot
            .as_ref()
            .is_some_and(|retained| !retained.matches_source(begin))
        {
            return Err(());
        }
        self.source_loot = None;
        Ok(())
    }

    pub(super) fn publish_mechanics_death(
        &mut self,
        runtime: &ChannelRuntimeV1,
        begin: &oteryn_gameplay_entities::carrier::native_source_death::SourceCreatureDeathSeal,
    ) -> Result<(), ()> {
        if !self.accepts_source_death(runtime, begin) {
            return Err(());
        }
        self.advanced
            .reset_mechanics_death_flags(begin.definition_key())
    }
    pub fn next_due_time(&self) -> Option<u64> {
        self.pending_due
            .into_iter()
            .chain(self.advanced.next_due_time())
            .chain(self.mushrooms.next_due_time())
            .min()
    }
    pub fn has_native_work(&self) -> bool {
        !self.pending.is_empty()
            || self.advanced.next_due_time().is_some()
            || self.mushrooms.next_due_time().is_some()
    }
    pub fn has_native_due(&self, now: u64) -> bool {
        self.next_due_time().is_some_and(|due| due <= now)
    }
    pub fn taint(&self, actor: ExactActorRef, session: GameSessionId) -> Option<u8> {
        self.current_taints
            .iter()
            .find(|f| f.actor == actor && f.session == session)
            .map(|f| area_icons::donor_taint_level(&f.state))
    }
}

pub fn at(p: RoomPosition) -> MovementLocalPosition {
    MovementLocalPosition {
        x: p.x,
        y: p.y,
        floor: p.floor,
    }
}

pub fn pos(p: MovementLocalPosition) -> RoomPosition {
    RoomPosition {
        x: p.x,
        y: p.y,
        floor: p.floor,
    }
}

#[derive(Debug, Clone)]
pub enum SourcePrefixBoundary {
    Timer(SourceDue),
    Death(oteryn_gameplay_entities::carrier::native_source_death::SourceCreatureDeathNotice),
    Profile {
        original:
            Arc<crate::gameplay_transport::monster_profile_cycle::retained::PendingProfilePass>,
        due: u64,
    },
    CreatureStep {
        original: Box<crate::movement::monster_map::PendingSourceCreatureStep>,
        due: u64,
    },
}

#[derive(Debug, Clone)]
pub struct SourcePrefix {
    pub boundary: SourcePrefixBoundary,
    pub through: u64,
}

impl SourcePrefix {
    pub fn current(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &crate::gameplay_transport::actor_spell::ChannelSpellStates,
    ) -> bool {
        match &self.boundary {
            SourcePrefixBoundary::Timer(original) => {
                runtime.next_source_creature_death().ok() == Some(None)
                    && states.rotten_blood_callbacks.next_source_due(runtime).ok()
                        == Some(Some(*original))
            }
            SourcePrefixBoundary::Death(notice) => {
                runtime.next_source_creature_death().ok().flatten().as_ref() == Some(notice)
            }
            SourcePrefixBoundary::Profile { original, due } => {
                runtime.next_source_creature_death().ok() == Some(None)
                    && states
                        .native_profile_pass
                        .pending()
                        .is_some_and(|current| Arc::ptr_eq(&current, original))
                    // next_due validates the original batch's current owner
                    // and every content/frame pin before exposing its clock.
                    && states.native_profile_pass.next_due(runtime).ok() == Some(Some(*due))
            }
            SourcePrefixBoundary::CreatureStep { original, due } => {
                runtime.next_source_creature_death().ok() == Some(None)
                    && states
                        .spite_steps
                        .creatures
                        .retains_head(runtime, original.as_ref())
                        .unwrap_or(false)
                    && states.spite_steps.creatures.next_due_us(runtime).ok() == Some(Some(*due))
            }
        }
    }
}
