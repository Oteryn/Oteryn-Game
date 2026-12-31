//! One targeting pass followed by the native attack/defence/summon schedule.
pub mod summon_path;
use super::near_players::NearPlayers;
use super::profile_schedule::{
    MonsterSummonFacts, NativeAttackFacts, ObservedSummonCount, ProfileScheduleInput,
};
use super::*;
use crate::foundation::ChannelRuntimeV1;

pub trait MonsterThinkReader {
    /// Resolve only the selected target under the current Map/Item transaction. Unknown
    /// must return None, which refuses before the defence/summon clock advances.
    fn summon_facts(
        &mut self,
        runtime: &ChannelRuntimeV1,
        occurrence: ThinkOccurrence,
        target: Option<ExactActorRef>,
        route: Option<&[MovementLocalPosition]>,
    ) -> impl Future<Output = Option<MonsterSummonFacts>> + Send;

    /// Whether nothing blocks a shot between two tiles; `None` when a tile between is not known.
    fn clear_shot(
        &mut self,
        _runtime: &ChannelRuntimeV1,
        _from: MovementLocalPosition,
        _to: MovementLocalPosition,
    ) -> impl Future<Output = Option<bool>> + Send {
        std::future::ready(None)
    }
}

pub(super) struct PreparedCreatureThink {
    report: ThinkReport,
    attack_target: Option<AttackTarget>,
    forced_target: Option<(ExactActorRef, u64)>,
    forced_distance: Option<u64>,
    change_ticks_ms: u64,
    target_disappeared: bool,
}

impl PreparedCreatureThink {
    pub(super) const fn sequence(&self) -> u64 {
        self.report.sequence
    }

    /// The target of a choice that met no refusal, flight, timed change or lost target.
    pub(super) fn settled_target(&self) -> Option<ExactActorRef> {
        let report = &self.report;
        (!report.over_budget
            && !report.fleeing
            && !report.target_changed
            && !self.target_disappeared)
            .then_some(report.target)
            .flatten()
    }
}

impl CreatureAiState {
    pub(super) fn current_flee_health(&self, runtime: &ChannelRuntimeV1) -> u64 {
        let base_flee = self.profile.behavior().targeting.flee_health;
        let Ok(snapshot) = runtime.companion_snapshot(self.actor) else {
            return base_flee;
        };
        flee_health_for_maximum(
            base_flee,
            snapshot.state.policy.maximum_health,
            snapshot.maximum_health,
            runtime.echo_variant(self.actor)
                == Some(oteryn_gameplay_domain::domain::echo_warden::EchoVariant::Warden)
                && snapshot.forge.is_none(),
        )
    }

    /// Whom a search of this think passes over: Crystal monster.cpp:796 (`searchTarget`) and
    /// 1249-1259 (`canUseAttack`), a creature that fights from a distance looks for an opponent
    /// within the range of an attack and with a clear shot. Empty when no search can happen.
    async fn without_a_shot(
        &self,
        sequence: u64,
        facts: &CreatureThinkFacts<'_>,
        flee_health: u64,
        runtime: &ChannelRuntimeV1,
        reader: &mut impl MonsterThinkReader,
    ) -> Vec<ExactActorRef> {
        let targeting = self.profile.targeting();
        if !self.profile.is_native()
            || targeting.target_distance_tiles <= 1
            || self
                .last
                .as_ref()
                .is_some_and(|last| sequence <= last.sequence)
            || self
                .forced_distance
                .is_some_and(|until| facts.now_us < until)
        {
            return Vec::new();
        }
        let position = facts.position;
        let fleeing = facts.health <= flee_health;
        let change_due = targeting.change_target.is_some_and(|change| {
            change.interval_ms > 0
                && self
                    .change_ticks_ms
                    .saturating_add(CREATURE_THINK_INTERVAL_MILLIS)
                    >= change.interval_ms
        });
        let keeps_target = self.target.is_some_and(|actor| {
            facts.players.iter().any(|candidate| {
                candidate.actor == actor && targeting::is_eligible(targeting, position, candidate)
            })
        });
        if keeps_target && !self.unreachable && !change_due && !fleeing {
            return Vec::new();
        }
        let reach = self
            .profile
            .behavior()
            .attacks
            .iter()
            .filter_map(|entry| {
                entry.range_tiles.or_else(|| {
                    let ability = self.profile.abilities().get(&entry.ability)?;
                    Some(ability.details.as_ref()?.range_tiles)
                })
            })
            .max()
            // Crystal monster.cpp:1252: an attack without a range (0) gives no reach here, though
            // `canUseSpell` lets it hit at any distance.
            .map_or(0, u64::from);
        let mut covered = Vec::new();
        for candidate in targeting::perceive_mode(true, position, facts.players)
            .iter()
            .filter(|candidate| targeting::is_eligible(targeting, position, candidate))
        {
            if targeting::plane_distance(position, candidate.position) > reach
                || reader
                    .clear_shot(runtime, position, candidate.position)
                    .await
                    == Some(false)
            {
                covered.push(candidate.actor);
            } else if !fleeing {
                // Every other search takes the nearest, and they come nearest first.
                break;
            }
        }
        covered
    }

    pub(super) fn select_think(
        &self,
        sequence: u64,
        facts: &CreatureThinkFacts<'_>,
        flee_health: u64,
        covered: &[ExactActorRef],
    ) -> Result<PreparedCreatureThink, ThinkError> {
        if self
            .last
            .as_ref()
            .is_some_and(|last| sequence < last.sequence)
        {
            return Err(ThinkError::OccurrenceSuperseded);
        }
        if let Some(last) = &self.last
            && sequence == last.sequence
        {
            let attack_target = last.target.and_then(|actor| {
                let at = facts
                    .players
                    .iter()
                    .find(|candidate| candidate.actor == actor)?
                    .position;
                Some(AttackTarget {
                    actor,
                    same_floor_distance: (at.floor == facts.position.floor).then(|| {
                        u16::try_from(targeting::plane_distance(facts.position, at))
                            .unwrap_or(u16::MAX)
                    }),
                })
            });
            return Ok(PreparedCreatureThink {
                report: last.clone(),
                attack_target,
                forced_target: self.forced_target,
                forced_distance: self.forced_distance,
                change_ticks_ms: self.change_ticks_ms,
                target_disappeared: false,
            });
        }
        let position = facts.position;
        let targeting = self.profile.targeting();
        let perceived = targeting::perceive_mode(self.profile.is_native(), position, facts.players);
        let eligible = perceived
            .iter()
            .filter(|candidate| targeting::is_eligible(targeting, position, candidate))
            .copied()
            .collect::<Vec<_>>();
        let units = 1 + perceived.len() + eligible.len() + self.profile.entry_count();
        if units > CREATUREAI0_EVALUATION_UNITS_PER_THINK {
            return Ok(PreparedCreatureThink {
                report: ThinkReport {
                    sequence,
                    target: self.target,
                    target_changed: false,
                    goal: MovementGoal::Stand,
                    proposals: Vec::new(),
                    summon_proposals: Vec::new(),
                    voice_index: None,
                    refusal: None,
                    fleeing: false,
                    idle: false,
                    over_budget: true,
                    units,
                },
                attack_target: None,
                forced_target: self.forced_target,
                forced_distance: self.forced_distance,
                change_ticks_ms: self.change_ticks_ms,
                target_disappeared: false,
            });
        }

        let occurrence = ThinkOccurrence {
            actor: self.actor,
            sequence,
        };
        let draw_occurrence = decision_occurrence(occurrence);
        let draw = |purpose: &str, index: u64| {
            deterministic_decision_u64(facts.root, draw_occurrence, purpose, index)
                .map_err(|_| ThinkError::Draw)
        };
        let find =
            |actor: ExactActorRef| eligible.iter().find(|candidate| candidate.actor == actor);
        // Crystal monster.cpp:306-308 resets the attack clock and grants an extra melee
        // when the attacked creature disappears, including replacement in this same think.
        let target_disappeared = self.target.is_some_and(|actor| find(actor).is_none());
        let mut searched = eligible
            .iter()
            .filter(|candidate| !covered.contains(&candidate.actor))
            .copied()
            .collect::<Vec<_>>();
        let strategy_search = |searched: &[TargetCandidate],
                               index: u64|
         -> Result<Option<ExactActorRef>, ThinkError> {
            let strategy_draw = draw(PURPOSE_TARGET_SEARCH, index)?;
            let strategy = if self.profile.is_native() {
                targeting::pick_native_strategy(targeting.strategy_weights, strategy_draw)
            } else {
                targeting::pick_strategy(targeting.strategy_weights, strategy_draw)
            };
            let draw = draw(PURPOSE_TARGET_SEARCH, index + 1)?;
            Ok(if self.profile.is_native() {
                targeting::select_native(strategy, position, searched, draw)
            } else {
                targeting::select(strategy, position, searched, draw)
            })
        };

        // Overrides expire at their deadline; a forced target holds only while eligible.
        let forced_target = self
            .forced_target
            .filter(|(actor, until)| facts.now_us < *until && find(*actor).is_some());
        let forced_distance = self.forced_distance.filter(|until| facts.now_us < *until);
        let override_holds = forced_target.is_some() || forced_distance.is_some();
        let attack_distance = if forced_distance.is_some() {
            1
        } else {
            u64::from(targeting.target_distance_tiles.max(1))
        };
        let in_range = |actor: ExactActorRef| {
            find(actor).is_some_and(|candidate| {
                targeting::plane_distance(position, candidate.position) <= attack_distance
            })
        };

        // Crystal creature.cpp and monster.cpp:1155-1169: a summon attacks what its master
        // attacks, and changes its target with it.
        let ordered = self.master_target.filter(|actor| find(*actor).is_some());
        // Maintenance: an ineligible target is dropped.
        let mut target = forced_target
            .map(|(actor, _)| actor)
            .or(ordered)
            .or(self.target)
            .filter(|actor| find(*actor).is_some());
        // Crystal monster.cpp:476-493: a creature without a target takes an opponent that comes
        // into its view, with or without a shot at it.
        if target.is_none() && searched.is_empty() {
            searched.clone_from(&eligible);
        }
        // CREATURE-AI-0 §4.3: the ordinary search takes the nearest eligible candidate when
        // there is no target or it cannot be attacked from here, and never while an override
        // holds.
        if !override_holds
            && ordered.is_none()
            && (target.is_none() || self.unreachable)
            && let Some(found) = targeting::select(
                Strategy::Nearest,
                position,
                &searched,
                draw(PURPOSE_TARGET_SEARCH, 0)?,
            )
        {
            target = Some(found);
        }
        // The timed change.
        let mut change_ticks_ms = self.change_ticks_ms;
        let mut target_changed = false;
        if let Some(change) = targeting.change_target
            && change.interval_ms > 0
            && target.is_some()
            && !override_holds
            && !self.is_summon
        {
            change_ticks_ms = change_ticks_ms.saturating_add(CREATURE_THINK_INTERVAL_MILLIS);
            if change_ticks_ms >= change.interval_ms {
                change_ticks_ms = 0;
                if draw(PURPOSE_TARGET_CHANGE, 0)? % PPM < u64::from(change.chance_ppm) {
                    target_changed = true;
                    let strategy = if attack_distance <= 1 {
                        Strategy::Random
                    } else {
                        Strategy::Nearest
                    };
                    if let Some(found) = targeting::select(
                        strategy,
                        position,
                        &searched,
                        draw(PURPOSE_TARGET_SEARCH, 2)?,
                    ) {
                        target = Some(found);
                    }
                }
            }
        }
        // §2.1 item 6: flee while hurt and no override holds; the strategy draw picks whom
        // to flee from when the target cannot be attacked from here.
        let fleeing = !self.is_summon
            && !override_holds
            && facts.now_us >= self.fatal_hold_until
            && facts.health <= flee_health;
        if fleeing
            && target.is_none_or(|actor| !in_range(actor))
            && let Some(found) = strategy_search(&searched, 4)?
        {
            target = Some(found);
        }

        let target_position = target.and_then(find).map(|candidate| candidate.position);
        // A passive creature has nobody to attack, but it still walks after the nearest player.
        let followed = if targeting.hostile || self.is_summon {
            None
        } else {
            let near = perceived
                .iter()
                .filter(|candidate| targeting::is_followable(targeting, position, candidate))
                .copied()
                .collect::<Vec<_>>();
            targeting::select(
                Strategy::Nearest,
                position,
                &near,
                draw(PURPOSE_TARGET_SEARCH, 0)?,
            )
            .and_then(|actor| near.into_iter().find(|candidate| candidate.actor == actor))
            .map(|candidate| (candidate.actor, candidate.position))
        };
        let goal = self.choose_goal(
            position,
            target.zip(target_position).or(followed),
            fleeing,
            attack_distance,
            !perceived.is_empty(),
        );

        // §2.1 item 5: the profile's non-melee entries at this think's target.
        let attack_target = target.zip(target_position).map(|(actor, at)| AttackTarget {
            actor,
            same_floor_distance: (at.floor == position.floor).then(|| {
                u16::try_from(targeting::plane_distance(position, at)).unwrap_or(u16::MAX)
            }),
        });

        Ok(PreparedCreatureThink {
            report: ThinkReport {
                sequence,
                target,
                target_changed,
                goal,
                proposals: Vec::new(),
                summon_proposals: Vec::new(),
                voice_index: None,
                refusal: None,
                fleeing,
                idle: perceived.is_empty()
                    && target.is_none()
                    && !facts.has_active_condition
                    && !matches!(goal, MovementGoal::WalkBack { .. })
                    && !(self.profile.is_native()
                        && self.is_summon
                        && self.profile.default_source_faction()),
                over_budget: false,
                units,
            },
            attack_target,
            forced_target: forced_target.or(self
                .forced_target
                .filter(|(_, until)| facts.now_us < *until)),
            forced_distance,
            change_ticks_ms,
            target_disappeared,
        })
    }

    fn finish_think(
        &mut self,
        mut selected: PreparedCreatureThink,
        facts: &CreatureThinkFacts<'_>,
        summons: Option<&MonsterSummonFacts>,
    ) -> ThinkReport {
        if selected.report.over_budget {
            return selected.report;
        }
        selected.report.proposals.clear();
        selected.report.summon_proposals.clear();
        selected.report.refusal = None;
        let occurrence = ThinkOccurrence {
            actor: self.actor,
            sequence: selected.report.sequence,
        };
        if !selected.report.idle
            && self
                .last
                .as_ref()
                .is_none_or(|last| last.sequence != occurrence.sequence)
        {
            selected.report.voice_index = self.select_voice(occurrence, facts.root);
        }
        let input = ProfileScheduleInput {
            occurrence,
            behavior: self.profile.behavior(),
            abilities: self.profile.abilities(),
            target: selected.attack_target,
            revisions: facts.revisions,
            root: facts.root,
        };
        let prepared = if self.profile.is_native() {
            self.schedule.prepare_native_with_summons(
                input,
                summons,
                NativeAttackFacts {
                    now_us: facts.now_us,
                    fleeing: selected.report.fleeing,
                    target_disappeared: selected.target_disappeared,
                },
            )
        } else {
            self.schedule.prepare_with_summons(input, summons)
        };
        match prepared {
            Ok(plan) => {
                selected.report.proposals = plan.proposals;
                selected.report.summon_proposals = plan.summon_proposals;
            }
            Err(error) => selected.report.refusal = Some(error),
        }
        if let Some(target) = selected.report.target
            && let Some(candidate) = facts
                .players
                .iter()
                .find(|candidate| candidate.actor == target)
        {
            self.update_attack_facing(facts.position, candidate.position);
        }
        self.target = selected.report.target;
        self.unreachable = false;
        self.forced_target = selected.forced_target;
        self.forced_distance = selected.forced_distance;
        self.change_ticks_ms = selected.change_ticks_ms;
        self.last = Some(selected.report.clone());
        selected.report
    }

    /// A companion's think: its target is the one its owner ordered, it chooses no goal, and of
    /// its schedule only the native melee clock counts.
    pub(super) fn think_ordered(
        &mut self,
        sequence: u64,
        facts: &CreatureThinkFacts<'_>,
    ) -> ThinkReport {
        let target = facts.players.first();
        let selected = PreparedCreatureThink {
            report: ThinkReport {
                sequence,
                target: target.map(|target| target.actor),
                target_changed: false,
                goal: MovementGoal::Stand,
                proposals: Vec::new(),
                summon_proposals: Vec::new(),
                voice_index: None,
                refusal: None,
                fleeing: false,
                idle: false,
                over_budget: false,
                units: 1 + self.profile.entry_count(),
            },
            attack_target: target.map(|target| AttackTarget {
                actor: target.actor,
                same_floor_distance: (target.position.floor == facts.position.floor).then(|| {
                    u16::try_from(targeting::plane_distance(facts.position, target.position))
                        .unwrap_or(u16::MAX)
                }),
            }),
            forced_target: None,
            forced_distance: None,
            change_ticks_ms: 0,
            target_disappeared: false,
        };
        // A summon summons nothing; the clock its entries share with the defences still runs.
        let summons = self
            .profile
            .behavior()
            .summons
            .as_ref()
            .map(|summons| MonsterSummonFacts {
                occurrence: ThinkOccurrence {
                    actor: self.actor,
                    sequence,
                },
                is_summon: true,
                target_with_path: None,
                total_count: 0,
                entry_counts: summons
                    .entries
                    .iter()
                    .map(|entry| ObservedSummonCount {
                        creature: entry.creature.clone(),
                        count: 0,
                    })
                    .collect(),
            });
        self.finish_think(selected, facts, summons.as_ref())
    }

    pub(super) async fn think_current(
        &mut self,
        sequence: u64,
        facts: &CreatureThinkFacts<'_>,
        runtime: &ChannelRuntimeV1,
        mut reader: Option<&mut impl MonsterThinkReader>,
        route_hint: Option<(ExactActorRef, Vec<MovementLocalPosition>)>,
        planned: Option<PreparedCreatureThink>,
    ) -> Result<ThinkReport, ThinkError> {
        let selected = match planned {
            Some(planned) => planned,
            None => {
                let flee_health = self.current_flee_health(runtime);
                let covered = match reader.as_deref_mut() {
                    Some(reader) => {
                        self.without_a_shot(sequence, facts, flee_health, runtime, reader)
                            .await
                    }
                    None => Vec::new(),
                };
                self.select_think(sequence, facts, flee_health, &covered)?
            }
        };
        let summons = if self.profile.behavior().summons.is_some()
            && !selected.report.over_budget
            && let Some(reader) = reader
        {
            reader
                .summon_facts(
                    runtime,
                    ThinkOccurrence {
                        actor: self.actor,
                        sequence,
                    },
                    selected.report.target,
                    route_hint
                        .as_ref()
                        .filter(|(target, _)| Some(*target) == selected.report.target)
                        .map(|(_, route)| route.as_slice()),
                )
                .await
        } else {
            None
        };
        Ok(self.finish_think(selected, facts, summons.as_ref()))
    }

    pub(super) fn think_legacy(
        &mut self,
        sequence: u64,
        facts: &CreatureThinkFacts<'_>,
    ) -> Result<ThinkReport, ThinkError> {
        if let Some(last) = &self.last {
            if sequence < last.sequence {
                return Err(ThinkError::OccurrenceSuperseded);
            }
            if sequence == last.sequence {
                return Ok(last.clone());
            }
        }
        let selected = self.select_think(
            sequence,
            facts,
            self.profile.behavior().targeting.flee_health,
            &[],
        )?;
        Ok(self.finish_think(selected, facts, None))
    }
}

fn flee_health_for_maximum(
    authored: u64,
    authored_maximum: i64,
    current_maximum: i64,
    scales_with_maximum: bool,
) -> u64 {
    // Crystal monster.cpp:52-54 applies the type health multiplier to max HP and
    // runAwayHealth together. Forge applyStacks at :2752-2757 changes only max HP,
    // while applyEchoWarden at :2699-2701 changes both.
    if authored == 0
        || !scales_with_maximum
        || authored_maximum <= 0
        || current_maximum <= authored_maximum
    {
        return authored;
    }
    let numerator = u128::from(authored).saturating_mul(current_maximum as u128);
    let denominator = authored_maximum as u128;
    u64::try_from(numerator.div_ceil(denominator)).unwrap_or(u64::MAX)
}

/// A bounded, single-consumption reservation from the current owner's existing
/// think budget. It describes occurrences; it grants no authority to mutate actors.
pub struct ReservedNativeThinkBatch {
    now_us: u64,
    stamp: crate::foundation::RuntimeWorkStamp,
    pin: NativeThinkPin,
    occurrences: Vec<ThinkOccurrence>,
    entries: Vec<ReservedNativeThink>,
}
struct ReservedNativeThink {
    occurrence: ThinkOccurrence,
    sequence_before: u64,
    due_before: Option<u64>,
}
type NativeThinkPin = ([u8; 32], [u8; 32], [u8; 32], [u8; 32], u64);
fn native_think_pin(runtime: &ChannelRuntimeV1) -> NativeThinkPin {
    let pin = runtime.content_pin();
    (
        pin.server_artifact_digest(),
        pin.client_artifact_digest(),
        pin.frame_binding_digest(),
        pin.map_revision_digest(),
        pin.activation_sequence(),
    )
}
impl ReservedNativeThinkBatch {
    pub fn occurrences(&self) -> &[ThinkOccurrence] {
        &self.occurrences
    }
    /// Original owner clock, not a newly issued reservation.
    pub fn observed_at_us(&self) -> u64 {
        self.now_us
    }
    /// Read-only continuity check for a retained original reservation.
    pub fn current_for(&self, runtime: &ChannelRuntimeV1) -> bool {
        runtime
            .owner_fence()
            .is_ok_and(|fence| fence.accepts_stamp(self.stamp))
            && native_think_pin(runtime) == self.pin
    }
}
impl CreatureAiTable {
    /// Reserve only thinks admitted by the existing bounded owner window, without
    /// advancing their native schedules or deadlines before source callbacks run.
    pub fn reserve_current_thinks(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        now_us: u64,
    ) -> Option<ReservedNativeThinkBatch> {
        self.reserve_current_thinks_up_to(runtime, now_us, CREATUREAI0_THINKS_PER_WINDOW)
    }

    /// Reserve a smaller cohort for a holder-backed pass. Actors beyond the
    /// cap retain their due times and priority in the next reservation.
    pub fn reserve_current_thinks_up_to(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        now_us: u64,
        limit: usize,
    ) -> Option<ReservedNativeThinkBatch> {
        self.reserve_current_thinks_where(runtime, now_us, limit, |_, _, _| true)
    }

    fn reserve_current_thinks_where(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        now_us: u64,
        limit: usize,
        accepts: impl Fn(&ChannelRuntimeV1, ExactActorRef, &CreatureAiState) -> bool,
    ) -> Option<ReservedNativeThinkBatch> {
        let stamp = runtime.issue_owner_work().ok()?;
        let pin = native_think_pin(runtime);
        let (taken, _) = self
            .take_due_bounded_where(now_us, limit, |actor, state| accepts(runtime, actor, state));
        let mut entries = Vec::with_capacity(taken.len());
        for actor in taken {
            if runtime.live_creature_health(actor).is_none() {
                self.remove(actor);
                continue;
            }
            let Ok(position) = runtime.read_actor_position(actor) else {
                self.remove(actor);
                continue;
            };
            if position.context() != runtime.pinned_movement_context() {
                continue;
            }
            let entry = self.entries.get(&actor.placement_identity())?;
            let Some(sequence) = entry.sequence.checked_add(1) else {
                continue;
            };
            entries.push(ReservedNativeThink {
                occurrence: ThinkOccurrence { actor, sequence },
                sequence_before: entry.sequence,
                due_before: entry.due_us,
            });
        }
        let occurrences = entries.iter().map(|entry| entry.occurrence).collect();
        Some(ReservedNativeThinkBatch {
            now_us,
            stamp,
            pin,
            occurrences,
            entries,
        })
    }
}

impl CreatureAiTable {
    /// Production one-pass thinking. Awaited Map reads precede sequence/deadline publication.
    #[allow(clippy::too_many_arguments)]
    pub async fn run_due_current_thinks<R: MonsterThinkReader>(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        now_us: u64,
        root: &GameplayDecisionRoot,
        revisions: &RevisionSet,
        players: &[TargetCandidate],
        reader: &mut R,
        consume: impl FnMut(&mut ChannelRuntimeV1, &mut Self, ExactActorRef, &ThinkReport, &mut R),
    ) -> Vec<(ExactActorRef, ThinkReport)> {
        let Some(batch) = self.reserve_current_thinks(runtime, now_us) else {
            return Vec::new();
        };
        self.run_reserved_current_thinks(runtime, batch, root, revisions, players, reader, consume)
            .await
    }

    /// Consume the bounded reservation after source onThink callbacks. Every physical
    /// fact and schedule is read again; callbacks cannot publish a stale actor's think.
    #[allow(clippy::too_many_arguments)]
    pub async fn run_reserved_current_thinks<R: MonsterThinkReader>(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        batch: ReservedNativeThinkBatch,
        root: &GameplayDecisionRoot,
        revisions: &RevisionSet,
        players: &[TargetCandidate],
        reader: &mut R,
        consume: impl FnMut(&mut ChannelRuntimeV1, &mut Self, ExactActorRef, &ThinkReport, &mut R),
    ) -> Vec<(ExactActorRef, ThinkReport)> {
        self.run_reserved_current_thinks_borrowed(
            runtime, &batch, root, revisions, players, reader, consume,
        )
        .await
    }

    /// Consume the SAME opaque reservation retained by a source continuation.
    /// All original sequence/deadline, incarnation, stamp and pin guards remain.
    #[allow(clippy::too_many_arguments)]
    pub async fn run_reserved_current_thinks_borrowed<R: MonsterThinkReader>(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        batch: &ReservedNativeThinkBatch,
        root: &GameplayDecisionRoot,
        revisions: &RevisionSet,
        players: &[TargetCandidate],
        reader: &mut R,
        consume: impl FnMut(&mut ChannelRuntimeV1, &mut Self, ExactActorRef, &ThinkReport, &mut R),
    ) -> Vec<(ExactActorRef, ThinkReport)> {
        self.run_reserved_thinks(
            runtime,
            batch,
            (root, revisions, players),
            Some(reader),
            consume,
        )
        .await
    }

    /// Run thinks whose profile has only melee. They have no Map-dependent
    /// summons or profile proposals to publish. The caller fences older source work.
    pub async fn run_due_melee_only_thinks(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        now_us: u64,
        root: &GameplayDecisionRoot,
        revisions: &RevisionSet,
        players: &[TargetCandidate],
        independent: impl Fn(&str) -> bool,
    ) -> Vec<(ExactActorRef, ThinkReport)> {
        use crate::content::{ProjectV2AbilityKind, ProjectV2BehaviorEvent};

        let Some(batch) = self.reserve_current_thinks_where(
            runtime,
            now_us,
            CREATUREAI0_THINKS_PER_WINDOW,
            |runtime, actor, state| {
                let profile = state.profile();
                let behavior = profile.behavior();
                profile.is_native()
                    && behavior.targeting.hostile
                    && behavior.targeting.can_target
                    && behavior.summons.is_none()
                    && behavior.defenses.is_empty()
                    && !behavior.attacks.is_empty()
                    && behavior
                        .event_bindings
                        .iter()
                        .all(|binding| binding.event != ProjectV2BehaviorEvent::Think)
                    && behavior.attacks.iter().all(|entry| {
                        profile
                            .abilities()
                            .get(&entry.ability)
                            .and_then(|ability| ability.details.as_ref())
                            .is_some_and(|details| details.kind == ProjectV2AbilityKind::Melee)
                    })
                    && state.creature_key().is_some_and(&independent)
                    && !runtime.is_tibiadrome(actor)
                    && runtime.companion_snapshot(actor).is_ok_and(|snapshot| {
                        let policy = &snapshot.state.policy;
                        state.creature_key() == Some(policy.definition_key.as_str())
                            && state.creature_revision.as_deref()
                                == Some(policy.definition_revision.as_str())
                    })
            },
        ) else {
            return Vec::new();
        };
        self.run_reserved_thinks(
            runtime,
            &batch,
            (root, revisions, players),
            None::<&mut summon_path::NativeMonsterThinkRead<'_, '_, '_>>,
            |_, _, _, _, _| {},
        )
        .await
    }

    async fn run_reserved_thinks<R: MonsterThinkReader>(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        batch: &ReservedNativeThinkBatch,
        (root, revisions, players): (&GameplayDecisionRoot, &RevisionSet, &[TargetCandidate]),
        mut reader: Option<&mut R>,
        mut consume: impl FnMut(&mut ChannelRuntimeV1, &mut Self, ExactActorRef, &ThinkReport, &mut R),
    ) -> Vec<(ExactActorRef, ThinkReport)> {
        if !runtime
            .owner_fence()
            .is_ok_and(|fence| fence.accepts_stamp(batch.stamp))
            || native_think_pin(runtime) != batch.pin
        {
            return Vec::new();
        }
        let now_us = batch.now_us;
        // The current pass may have committed player chase before starting these thinks.
        // Preserve the owner's eligibility/vitals facts, refresh only its positioned census.
        // By area, so a think looks at the players near its creature and not at all of them.
        let companions = self.companion_candidates(runtime, now_us);
        let players = NearPlayers::new(players.iter().chain(&companions).filter_map(|candidate| {
            let position = runtime.read_actor_position(candidate.actor).ok()?;
            (position.context() == runtime.pinned_movement_context()).then_some(TargetCandidate {
                position: position.position(),
                ..*candidate
            })
        }));
        let rivals = self.rivals(
            runtime,
            batch.entries.iter().map(|entry| entry.occurrence.actor),
            now_us,
        );
        let mut reports = Vec::new();
        for reserved in &batch.entries {
            if !runtime
                .owner_fence()
                .is_ok_and(|fence| fence.accepts_stamp(batch.stamp))
            {
                break;
            }
            let actor = reserved.occurrence.actor;
            if !self
                .entries
                .get(&actor.placement_identity())
                .is_some_and(|entry| {
                    entry.state.actor() == actor
                        && entry.sequence == reserved.sequence_before
                        && entry.due_us == reserved.due_before
                })
            {
                continue;
            }
            let Some(health) = runtime.live_creature_health(actor) else {
                self.remove(actor);
                continue;
            };
            let Ok(position) = runtime.read_actor_position(actor) else {
                self.remove(actor);
                continue;
            };
            // Challenge is staged on the physical creature; consume its current owner read
            // before selecting a target. Spell expiry is in ms, think deadlines in µs.
            if let Ok(combat) = runtime.creature_combat_facts(actor, now_us / 1_000)
                && let Some((caster, expires_ms)) =
                    combat.monster_ai.and_then(|ai| ai.challenged_to)
            {
                self.set_override(
                    actor,
                    CreatureAiOverride::ForcedTarget {
                        actor: caster,
                        until_us: expires_ms.saturating_mul(1_000),
                    },
                );
            }
            self.follow_master_target(actor, |actor| runtime.native_summon_master(actor));
            let route = self.retained_summon_route(runtime, actor);
            let planned = self.take_planned_think(
                runtime,
                reserved.occurrence,
                position.position(),
                health,
                now_us,
                &players,
            );
            let (planned, players) = if let Some((planned, target)) = planned {
                (Some(planned), vec![target])
            } else {
                let near = players
                    .around(position.position())
                    .copied()
                    .collect::<Vec<_>>();
                let Some(mut players) = targeting::with_current_damage(
                    runtime,
                    actor,
                    position.position(),
                    &near,
                    self.entry(actor)
                        .is_some_and(|entry| entry.state.profile.is_native()),
                ) else {
                    continue;
                };
                self.add_rivals(actor, position.position(), &rivals, &mut players);
                for player in &mut players {
                    player.eligible &= runtime.tibiadrome_combat_compatible(actor, player.actor);
                }
                (None, players)
            };
            let Some(entry) = self.entry_mut(actor) else {
                continue;
            };
            if entry.state.profile.is_native() {
                entry.state.read_physical_facing(position.facing());
            }
            let facts = CreatureThinkFacts {
                position: position.position(),
                health,
                has_active_condition: runtime
                    .actor_conditions(actor, None)
                    .is_ok_and(|store| !store.instances().is_empty()),
                players: &players,
                now_us,
                root,
                revisions,
            };
            let sequence = reserved.occurrence.sequence;
            if let Ok(mut report) = entry
                .state
                .think_current(
                    sequence,
                    &facts,
                    runtime,
                    reader.as_deref_mut(),
                    route,
                    planned,
                )
                .await
            {
                entry.sequence = sequence;
                entry.due_us = (!report.idle)
                    .then_some(now_us.saturating_add(CREATURE_THINK_INTERVAL_MILLIS * 1000));
                if report.idle && !report.over_budget {
                    runtime.clear_source_player_damage(actor);
                }
                self.record_native_attack_positions(actor, runtime);
                // The spell owners hit players by their session; what is meant for a creature
                // waits for the owner of creature fights.
                self.set_creature_casts_aside(actor, &mut report.proposals);
                if let Some(reader) = reader.as_deref_mut() {
                    consume(runtime, self, actor, &report, reader);
                }
                self.run_think_hook(actor, position.position(), now_us, &report);
                reports.push((actor, report));
            }
        }
        reports
    }
}

#[cfg(test)]
mod flee_health_tests {
    use super::flee_health_for_maximum;

    #[test]
    fn health_multiplier_scales_every_positive_authored_flee_threshold() {
        assert_eq!(flee_health_for_maximum(5, 100, 400, true), 20);
        assert_eq!(flee_health_for_maximum(3, 100, 151, true), 5);
        assert_eq!(flee_health_for_maximum(0, 100, 400, true), 0);
    }

    #[test]
    fn forge_health_stacks_keep_the_authored_flee_threshold() {
        assert_eq!(flee_health_for_maximum(5, 100, 360, false), 5);
    }
}
