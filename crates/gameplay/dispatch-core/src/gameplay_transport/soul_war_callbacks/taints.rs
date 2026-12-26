//! Core part of `gameplay_transport::soul_war_callbacks::taints`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::Digest;
use super::*;
use crate::content::PublishedWorldSourceFrame;
use crate::content::bosses::activity_template::PinnedActivitySourceRoom as Room;
use crate::durability::quest_state::soul_war::CurrentSoulWarTaintFacts;
use crate::foundation::GameSessionId;
use crate::foundation::RuntimeScopeRefV1;
use crate::foundation::ScopeOwnershipGeneration;

pub type Binding = (
    RuntimeScopeRefV1,
    ScopeOwnershipGeneration,
    [u8; 32],
    [u8; 32],
    [u8; 32],
);

#[derive(Debug, Clone, Copy)]
pub enum Geometry {
    Boss(Room),
    World(PublishedWorldSourceFrame),
}

impl Geometry {
    pub fn source_position(self, p: MovementLocalPosition) -> Option<RoomPosition> {
        match self {
            Self::Boss(_) => Some(RoomPosition {
                x: p.x,
                y: p.y,
                floor: p.floor,
            }),
            Self::World(frame) => {
                let [x, y, z] = frame.source_position((p.x, p.y, p.floor))?;
                Some(RoomPosition {
                    x,
                    y,
                    floor: i16::try_from(z).ok()?,
                })
            }
        }
    }
    pub fn physical_position(self, p: RoomPosition) -> Option<MovementLocalPosition> {
        match self {
            Self::Boss(_) => Some(MovementLocalPosition {
                x: p.x,
                y: p.y,
                floor: p.floor,
            }),
            Self::World(frame) => {
                let (x, y, floor) = frame.physical_position([p.x, p.y, i32::from(p.floor)])?;
                Some(MovementLocalPosition { x, y, floor })
            }
        }
    }
    pub fn contains(self, p: MovementLocalPosition) -> bool {
        match self {
            Self::Boss(room) => in_boss(room, p),
            Self::World(_) => self.source_position(p).is_some_and(
                oteryn_gameplay_encounters::soul_war_taint_teleport::in_soul_war_hunting_zone,
            ),
        }
    }
}

#[derive(Debug, Default)]
pub struct CurrentTaints {
    pub context: Option<(Binding, Geometry)>,
    pub observed_at: Option<u64>,
    pub players: Vec<CurrentSoulWarTaintFacts>,
}

pub fn binding(runtime: &ChannelRuntimeV1) -> Binding {
    (
        runtime.binding().runtime_scope(),
        runtime.binding().scope_generation(),
        runtime.content_pin().server_artifact_digest(),
        runtime.content_pin().frame_binding_digest(),
        runtime.map_revision_digest(),
    )
}

pub fn boss_room(room: Room) -> bool {
    matches!(
        room,
        Room::GoshnarsGreed
            | Room::GoshnarsMalice
            | Room::GoshnarsSpite
            | Room::GoshnarsHatred
            | Room::GoshnarsCruelty
            | Room::GoshnarsMegalomania
    )
}

pub fn in_boss(room: Room, p: MovementLocalPosition) -> bool {
    let (x0, y0, x1, y1, z) = match room {
        Room::GoshnarsGreed => (33737, 31658, 33755, 31673, 14),
        Room::GoshnarsMalice => (33699, 31590, 33718, 31607, 14),
        Room::GoshnarsSpite => (33734, 31624, 33751, 31640, 14),
        Room::GoshnarsHatred => (33735, 31592, 33751, 31606, 14),
        Room::GoshnarsCruelty => (33847, 31858, 33864, 31874, 7),
        Room::GoshnarsMegalomania => (33701, 31626, 33719, 31642, 14),
        _ => return false,
    };
    p.floor == z && (x0..=x1).contains(&p.x) && (y0..=y1).contains(&p.y)
}

impl CurrentTaints {
    pub fn for_room(runtime: &ChannelRuntimeV1, room: &QualifiedNativeEntryRoom) -> Self {
        let context = room
            .pinned_activity_source_room()
            .filter(|r| boss_room(*r))
            .filter(|_| {
                runtime.content_pin().frame_binding_digest() == room.frame_binding().digest()
                    && runtime.map_revision_digest() == room.map_revision_digest()
            })
            .map(|r| (binding(runtime), Geometry::Boss(r)));
        Self {
            context,
            ..Default::default()
        }
    }
    pub fn geometry(&self, runtime: &ChannelRuntimeV1) -> Option<Geometry> {
        self.context
            .filter(|(expected, _)| *expected == binding(runtime))
            .map(|(_, geometry)| geometry)
    }
    /// A failed or stale read is distinct from a successful empty census. Timer
    /// owners must retain their original occurrence until this read is known.
    pub fn current_player_read(
        &self,
        runtime: &ChannelRuntimeV1,
        now: u64,
    ) -> Option<&[CurrentSoulWarTaintFacts]> {
        (self
            .context
            .is_some_and(|(expected, _)| expected == binding(runtime))
            && self.observed_at == Some(now))
        .then_some(self.players.as_slice())
    }
    pub fn third_policy(
        &self,
        runtime: &ChannelRuntimeV1,
        issuer: ExactActorRef,
        target: ExactActorRef,
        now: u64,
    ) -> Option<QualifiedThirdTaintPolicy> {
        let position = runtime.read_actor_position(target).ok()?.position();
        let mut current = None;
        let mut role = None;
        if let Some((expected, room)) = self.context {
            if expected != binding(runtime) {
                return None;
            }
            role = Some(room);
            if self.observed_at == Some(now) {
                current = self
                    .players
                    .iter()
                    .find(|facts| {
                        facts.actor == target
                            && runtime.player_control_facts(target, facts.session).is_ok()
                    })
                    .map(|facts| (facts.session, facts.count_at_use()));
            }
            if room.contains(position)
                && runtime.contains_live_creature(issuer)
                && current.is_none()
            {
                return None;
            }
        }
        Some(QualifiedThirdTaintPolicy {
            binding: binding(runtime),
            issuer,
            target,
            now,
            role,
            current,
        })
    }
}

/// A private-construction numerical policy, copied into the current source
/// reader before its mutable HP commit. It grants no actor, damage or SQL write.
#[derive(Debug, Clone, Copy)]
pub struct QualifiedThirdTaintPolicy {
    pub binding: Binding,
    issuer: ExactActorRef,
    pub target: ExactActorRef,
    pub now: u64,
    role: Option<Geometry>,
    pub current: Option<(GameSessionId, u8)>,
}

impl QualifiedThirdTaintPolicy {
    /// A Mushroom's already scheduled native event can precede its canonical
    /// onDeath while the exact registered creature is HP0. Keep the same
    /// target/geometry/taint policy; this is no generic dead-source admission.
    pub(in crate::gameplay_transport) fn apply_registered_mushroom(
        &self,
        runtime: &ChannelRuntimeV1,
        issuer: ExactActorRef,
        target: ExactActorRef,
        now: u64,
        raw: u32,
    ) -> Option<u32> {
        if !runtime.source_creature_is_registered(issuer).ok()? {
            return None;
        }
        let source = runtime.companion_snapshot_including_dead(issuer).ok()?;
        if source.state.policy.definition_key != "oteryn:creature.mushroom"
            || source.state.master.is_some()
            || runtime.native_summon_master(issuer).is_some()
        {
            return None;
        }
        self.apply_current(runtime, issuer, target, now, raw, true)
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "existing component policy receives the exact opaque retained callback stage"
    )]
    pub fn apply_retained(
        &self,
        runtime: &ChannelRuntimeV1,
        issuer: ExactActorRef,
        target: ExactActorRef,
        now: u64,
        raw: u32,
        caster: &oteryn_gameplay_entities::NativeRetainedCallbackCaster,
        stage: &crate::content::native_monster_callbacks::QualifiedNativeCallbackStage,
    ) -> Option<u32> {
        if !caster.matches_stage(runtime, issuer, stage) {
            return None;
        }
        self.apply_current(runtime, issuer, target, now, raw, true)
    }
    pub fn apply(
        &self,
        runtime: &ChannelRuntimeV1,
        issuer: ExactActorRef,
        target: ExactActorRef,
        now: u64,
        raw: u32,
    ) -> Option<u32> {
        self.apply_current(runtime, issuer, target, now, raw, false)
    }
    #[allow(
        clippy::too_many_arguments,
        reason = "one current component policy preserves ordinary and sealed retained issuer validation"
    )]
    fn apply_current(
        &self,
        runtime: &ChannelRuntimeV1,
        issuer: ExactActorRef,
        target: ExactActorRef,
        now: u64,
        raw: u32,
        retained: bool,
    ) -> Option<u32> {
        if runtime.owner_fence().is_err()
            || self.binding != binding(runtime)
            || self.issuer != issuer
            || self.target != target
            || self.now != now
            || (!retained && !runtime.borrow_exact_actor_lookup().contains(issuer))
            || !runtime.borrow_exact_actor_lookup().contains(target)
        {
            return None;
        }
        let Some(room) = self.role else {
            return Some(raw);
        };
        if !room.contains(runtime.read_actor_position(target).ok()?.position())
            || (!retained && !runtime.contains_live_creature(issuer))
        {
            return Some(raw);
        }
        let (session, count) = self.current?;
        runtime.player_control_facts(target, session).ok()?;
        if count < 3 {
            return Some(raw);
        }
        // Signed Lua -n+ceil(-n*.15) means n+floor(n*.15), before block/armor.
        u32::try_from(u64::from(raw) + u64::from(raw) * 15 / 100).ok()
    }
}

pub fn third_policy(
    states: &ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    issuer: ExactActorRef,
    target: ExactActorRef,
    now: u64,
) -> Option<QualifiedThirdTaintPolicy> {
    states
        .soul_war_callbacks
        .taints
        .third_policy(runtime, issuer, target, now)
}
