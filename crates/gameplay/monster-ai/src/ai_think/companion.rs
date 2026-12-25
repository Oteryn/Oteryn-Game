//! Creatures owned by a player: summoned and convinced ones and familiars.
//!
//! They use the step timer, the paths and the planner of the wild creatures, but never think with
//! them. Their think chooses nothing: the owner names the creature to attack and the player to
//! follow (Crystal monster.cpp:1155-1169), and the profile's attack clock runs against that one
//! target. So their entry never has a pending think, and no player and no batch wakes it.
use super::targeting::{self, TargetCandidate};
use super::*;
use crate::foundation::ChannelRuntimeV1;
use crate::movement::monster_map::{MonsterPass, ZonePass};

const THINK_US: u64 = CREATURE_THINK_INTERVAL_MILLIS * 1_000;

/// What the Channel owner wants of one companion now. Legality is the owner's business.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CompanionOrder {
    pub attack: Option<ExactActorRef>,
    pub follow: Option<ExactActorRef>,
    /// Wild creatures may attack it: it stands outside a protection zone.
    pub exposed: bool,
    /// The protection zones it may walk into: a familiar's, while its master attacks nothing.
    pub protection: Option<ZonePass>,
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct CompanionWalk {
    pub(super) order: CompanionOrder,
    /// Where the lead stood when a path to it was last asked for. A blocked way is asked again
    /// when the lead moves, else at the next think.
    pub(super) tried: Option<MovementLocalPosition>,
}

/// What one companion chose in its think. The selected melee is read from its state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompanionThought {
    pub actor: ExactActorRef,
    pub target: Option<ExactActorRef>,
    /// Its due spells, on `target` or, for a defence, on itself.
    pub proposals: Vec<ProfileAbilityProposal>,
    pub voice_index: Option<usize>,
}

#[derive(Debug, Clone, Copy)]
struct CompanionRow {
    actor: ExactActorRef,
    due_us: u64,
}

/// The companions of the Channel by carrier slot, with the time of their next think. One whose
/// profile was refused has a row and no entry, and is tried again at that time.
#[derive(Debug, Default)]
pub(super) struct Companions(BTreeMap<u32, CompanionRow>);

impl Companions {
    pub(super) fn actors(&self) -> Vec<ExactActorRef> {
        self.0.values().map(|row| row.actor).collect()
    }
}

impl CreatureAiState {
    /// What the creature may walk on beyond open ground.
    pub(super) fn pass(&self) -> MonsterPass {
        MonsterPass {
            push_items: self.profile.behavior().movement.push_items,
            protection: self.companion.and_then(|walk| walk.order.protection),
        }
    }
}

impl CreatureAiTable {
    /// Whether `actor` walks and fights by its owner's orders.
    #[must_use]
    pub fn is_companion(&self, actor: ExactActorRef) -> bool {
        self.state(actor)
            .is_some_and(|state| state.companion.is_some())
    }

    /// Whether the Channel has creatures owned by players.
    #[must_use]
    pub fn has_companions(&self) -> bool {
        !self.companions.0.is_empty()
    }

    /// Forgets the companions that are not among `owned` any more.
    pub fn keep_companions(&mut self, owned: &BTreeMap<u32, ExactActorRef>) {
        let gone = self
            .companions
            .0
            .iter()
            .filter(|(slot, row)| owned.get(slot) != Some(&row.actor))
            .map(|(slot, row)| (*slot, row.actor))
            .collect::<Vec<_>>();
        for (slot, actor) in gone {
            self.companions.0.remove(&slot);
            if self.is_companion(actor) {
                self.remove(actor);
            }
        }
    }

    /// Whether `actor` has no entry as a companion and may be admitted at `now_us`.
    #[must_use]
    pub fn companion_unadmitted(&self, actor: ExactActorRef, now_us: u64) -> bool {
        !self.is_companion(actor)
            && self
                .companions
                .0
                .get(&actor.actor_local_id())
                .is_none_or(|row| row.actor != actor || row.due_us <= now_us)
    }

    /// Notes that `actor` could not be admitted; it is tried again one think later.
    pub(super) fn refuse_companion(&mut self, actor: ExactActorRef, now_us: u64) {
        self.companions.0.insert(
            actor.actor_local_id(),
            CompanionRow {
                actor,
                due_us: now_us.saturating_add(THINK_US),
            },
        );
    }

    /// Puts `state` in place of the entry the creature had while it was wild.
    pub(super) fn admit_companion_state(&mut self, mut state: CreatureAiState, now_us: u64) {
        let actor = state.actor();
        state.is_summon = true;
        state.companion = Some(CompanionWalk::default());
        self.admit(state, now_us);
        if let Some(entry) = self.entry_mut(actor) {
            entry.due_us = None;
        }
        self.companions.0.insert(
            actor.actor_local_id(),
            CompanionRow {
                actor,
                due_us: now_us,
            },
        );
    }

    /// Sets what `actor` attacks and follows from now on.
    pub fn order_companion(&mut self, actor: ExactActorRef, order: CompanionOrder) {
        // An unchanged order leaves the entry in its indexes.
        if self
            .state(actor)
            .and_then(|state| state.companion)
            .is_none_or(|walk| walk.order == order)
        {
            return;
        }
        if let Some(entry) = self.entry_mut(actor)
            && let Some(walk) = &mut entry.state.companion
        {
            walk.order = order;
            walk.tried = None;
        }
    }

    /// Runs the companion thinks due at `now_us` and returns what each chose. A companion
    /// without a target still speaks and casts its defences, as any creature does.
    pub fn think_companions(
        &mut self,
        runtime: &ChannelRuntimeV1,
        now_us: u64,
        root: &GameplayDecisionRoot,
        revisions: &RevisionSet,
    ) -> Vec<CompanionThought> {
        let due = self
            .companions
            .0
            .values_mut()
            .filter(|row| row.due_us <= now_us)
            .map(|row| {
                let next = row.due_us.saturating_add(THINK_US);
                row.due_us = if next > now_us {
                    next
                } else {
                    now_us.saturating_add(THINK_US)
                };
                row.actor
            })
            .collect::<Vec<_>>();
        let mut thoughts = Vec::with_capacity(due.len());
        for actor in due {
            let (Some(health), Ok(at)) = (
                runtime.live_creature_health(actor),
                runtime.read_actor_position(actor),
            ) else {
                continue;
            };
            let Some(entry) = self.entry_mut(actor) else {
                continue;
            };
            let Some(walk) = &mut entry.state.companion else {
                continue;
            };
            walk.tried = None;
            let target = walk.order.attack.and_then(|target| {
                // The health of one candidate ranks nothing, so a player needs only to be there.
                let health = runtime.live_creature_health(target).or_else(|| {
                    runtime
                        .positioned_player_session(target)
                        .is_some()
                        .then_some(1)
                })?;
                let position = runtime.read_actor_position(target).ok()?;
                (position.context() == at.context()
                    && position.position().floor == at.position().floor)
                    .then_some(TargetCandidate {
                        actor: target,
                        position: position.position(),
                        eligible: true,
                        invisible: false,
                        recifar_disguise: false,
                        health,
                        damage: 0,
                    })
            });
            let players = target.into_iter().collect::<Vec<_>>();
            let facts = CreatureThinkFacts {
                position: at.position(),
                health,
                has_active_condition: false,
                players: &players,
                now_us,
                root,
                revisions,
            };
            let Some(sequence) = entry.sequence.checked_add(1) else {
                continue;
            };
            entry.state.read_physical_facing(at.facing());
            let report = entry.state.think_ordered(sequence, &facts);
            entry.sequence = sequence;
            // The think sets no goal; `follow_orders` does.
            entry.motion.seen_think = sequence;
            thoughts.push(CompanionThought {
                actor,
                target: report.target,
                proposals: report.proposals,
                voice_index: report.voice_index,
            });
        }
        thoughts
    }

    /// The companions a wild creature may choose as a target (Crystal monster.cpp `isOpponent`).
    pub(super) fn companion_candidates(
        &self,
        runtime: &ChannelRuntimeV1,
        now_us: u64,
    ) -> Vec<TargetCandidate> {
        self.companions
            .0
            .values()
            .filter_map(|row| {
                let walk = self.state(row.actor)?.companion?;
                let health = runtime.live_creature_health(row.actor)?;
                let position = runtime.read_actor_position(row.actor).ok()?;
                (walk.order.exposed && position.context() == runtime.pinned_movement_context())
                    .then_some(TargetCandidate {
                        actor: row.actor,
                        position: position.position(),
                        eligible: true,
                        invisible: runtime
                            .actor_conditions(row.actor, None)
                            .is_ok_and(|conditions| conditions.invisible_at(now_us)),
                        recifar_disguise: false,
                        health,
                        damage: 0,
                    })
            })
            .collect()
    }
}

/// Whether a companion at `at` may attack `target` standing at `on`: seen, on its floor.
#[must_use]
pub fn companion_sees(at: MovementLocalPosition, on: MovementLocalPosition) -> bool {
    at.floor == on.floor && targeting::sees_native(at, on)
}
