//! Attached GazHaragothHeal: one real source marker and one retained 7s event.

use super::Digest;
use super::*;
use crate::content::native_monster_callbacks::QualifiedGazEvents;
use crate::foundation::owner_timer::CatchUpPolicy;
use crate::foundation::owner_timer::FamilyPolicy;
use crate::foundation::owner_timer::OwnerClock;
use crate::foundation::owner_timer::OwnerTimerLane;
use crate::foundation::owner_timer::SemanticTimeMicros;
use crate::foundation::owner_timer::TimerFamily;
use oteryn_gameplay_encounters::bosses::source_callbacks::callback_speech::CallbackSpeech;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    Heal,
}

impl TimerFamily for Family {
    fn registered_maximum(self) -> usize {
        128
    }
}

pub struct Now(u64);

impl OwnerClock for Now {
    fn now(&self) -> SemanticTimeMicros {
        SemanticTimeMicros::from_micros(self.0)
    }
}

#[derive(Debug)]
pub struct Work {
    key: u64,
    actor: ExactActorRef,
}

#[derive(Debug, Default)]
pub struct NativeGaz {
    source: Option<QualifiedGazEvents>,
    timers: Option<OwnerTimerLane<Family, u64>>,
    work: Vec<Work>,
    seen: Vec<crate::foundation::ThinkOccurrence>,
    next: u64,
}

impl NativeGaz {
    pub(super) fn next_due(&self) -> Option<u64> {
        self.timers
            .as_ref()
            .and_then(OwnerTimerLane::earliest_due)
            .map(|time| time.get())
    }
    #[allow(
        clippy::too_many_arguments,
        reason = "one actual reserved occurrence shares current source, condition and physical HP owners"
    )]
    pub(super) fn think(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        room: &QualifiedNativeEntryRoom,
        native: &NativeGameplayState,
        occurrences: &[crate::foundation::ThinkOccurrence],
        now: u64,
    ) -> Result<(), ()> {
        if self.work.is_empty()
            && !occurrences
                .iter()
                .any(|o| runtime.matches_live_creature_identity(o.actor, GAZ.creature.as_bytes()))
        {
            return Ok(());
        }
        if !matches!(
            room.movement_cells().index(),
            crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(_)
        ) {
            return Err(());
        }
        if self.source.is_none() {
            self.source = Some(native.gaz_events_source().map_err(|_| ())?);
        }
        let source = self.source.as_ref().ok_or(())?;
        if source.content() != native.source_digest()
            || source.content() != runtime.content_pin().server_artifact_digest()
        {
            return Err(());
        }
        if self.timers.is_none() {
            self.timers = Some(
                OwnerTimerLane::for_generation(
                    runtime.binding().runtime_scope(),
                    runtime.binding().scope_generation(),
                    [(
                        Family::Heal,
                        FamilyPolicy {
                            max_pending: 128,
                            catch_up: CatchUpPolicy::DeadlineState,
                        },
                    )],
                )
                .map_err(|_| ())?,
            );
        }
        for occurrence in occurrences {
            if !runtime
                .matches_live_creature_identity(occurrence.actor, source.parent().key.as_bytes())
                || self
                    .seen
                    .iter()
                    .any(|old| old.actor == occurrence.actor && old.sequence >= occurrence.sequence)
            {
                continue;
            }
            let snapshot = runtime
                .companion_snapshot(occurrence.actor)
                .map_err(|_| ())?;
            if snapshot.state.policy.definition_revision != source.parent().revision {
                return Err(());
            }
            let marker = oteryn_gameplay_domain::domain::condition::ConflictKey::SpellRegeneration(
                GAZ.sub_id,
            );
            if i128::from(snapshot.health) * 8 < i128::from(snapshot.maximum_health)
                && runtime
                    .actor_conditions_at(occurrence.actor, None, now)
                    .map_err(|_| ())?
                    .get(marker)
                    .is_none()
            {
                use crate::foundation::{
                    ActorConditionTransition, ApplicationFacts, ConditionDefinition,
                    ConditionSource, ConditionSourceKind, ConditionValues,
                };
                let definition = ConditionDefinition::new(
                    GAZ.marker,
                    1,
                    ConditionValues::SpellRegeneration {
                        duration_ms: GAZ.duration_ms,
                        sub_id: GAZ.sub_id,
                        health_gain: 0,
                        health_interval_ms: GAZ.duration_ms,
                        mana_gain: 0,
                        mana_interval_ms: GAZ.mana_interval_ms,
                    },
                )
                .ok_or(())?;
                let digest = Sha256::new()
                    .chain_update(b"oteryn:gaz-source-heal:v1")
                    .chain_update(occurrence.actor.placement_identity())
                    .chain_update(occurrence.actor.actor_local_generation().to_be_bytes())
                    .chain_update(occurrence.sequence.to_be_bytes())
                    .finalize();
                let mut id = [0; 16];
                id.copy_from_slice(&digest[..16]);
                let root = GameplayDecisionRoot::from_bytes(native.source_digest());
                let condition_at =
                    oteryn_simulation_determinism::SemanticTimeMicros::from_micros(now);
                let condition = runtime
                    .prepare_actor_condition(
                        occurrence.actor,
                        None,
                        ActorConditionTransition::Apply {
                            definition: &definition,
                            source: ConditionSource {
                                actor: occurrence.actor,
                                session: None,
                                kind: ConditionSourceKind::SelfUse,
                            },
                            immunities: &[],
                            facts: ApplicationFacts {
                                now,
                                base_speed: 0,
                                mana_shield_capacity: 0,
                                target_reentry_protected: false,
                                source_reentry_protected: false,
                                target_is_player: false,
                                decision_root: &root,
                                occurrence: DecisionOccurrenceId::from_bytes(id),
                            },
                        },
                        condition_at,
                    )
                    .map_err(|_| ())?;
                if self.work.len() >= 128 {
                    return Err(());
                }
                self.work.try_reserve(1).map_err(|_| ())?;
                let key = self.next.checked_add(1).ok_or(())?;
                let stamp = runtime.issue_owner_work().map_err(|_| ())?;
                let mut timers = self.timers.as_ref().ok_or(())?.clone();
                timers
                    .schedule(
                        runtime.owner_fence().map_err(|_| ())?,
                        stamp,
                        Family::Heal,
                        key,
                        Some(occurrence.actor),
                        SemanticTimeMicros::from_micros(now.checked_add(GAZ.delay_us).ok_or(())?),
                    )
                    .map_err(|_| ())?;
                let speech =
                    CallbackSpeech::gaz_heal(runtime, occurrence.actor, false).map_err(|_| ())?;
                runtime
                    .commit_actor_condition(&condition, condition_at)
                    .map_err(|_| ())?;
                self.next = key;
                self.work.push(Work {
                    key,
                    actor: occurrence.actor,
                });
                self.timers = Some(timers);
                spawns::emit_speech(room, vec![speech]);
            }
            self.seen.retain(|old| {
                runtime.contains_live_creature(old.actor) && old.actor != occurrence.actor
            });
            if self.seen.len() >= CREATURE_DEFENCE_MEMOS_PER_CHANNEL_MAX {
                return Err(());
            }
            self.seen.push(*occurrence);
        }
        self.drive_due_through(runtime, room, native, now, now)
    }

    /// A retained heal runs through its selected original deadline without
    /// admitting another Think or consuming a later actor's source timer.
    pub(super) fn drive_due_through(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        room: &QualifiedNativeEntryRoom,
        native: &NativeGameplayState,
        eligible_through_us: u64,
        now: u64,
    ) -> Result<(), ()> {
        let Some(timers) = self.timers.as_ref() else {
            return Ok(());
        };
        let mut preview = timers.clone();
        for due in preview.drain_due(
            &Now(eligible_through_us.min(now)),
            runtime.owner_fence().map_err(|_| ())?,
            |_| true,
        ) {
            let Some(index) = self.work.iter().position(|work| work.key == due.occurrence) else {
                continue;
            };
            let actor = self.work[index].actor;
            if runtime.contains_live_creature(actor) {
                let snapshot = runtime.companion_snapshot(actor).map_err(|_| ())?;
                let speech = CallbackSpeech::gaz_heal(runtime, actor, true).map_err(|_| ())?;
                let at = visual_position(
                    runtime
                        .read_actor_position(actor)
                        .map_err(|_| ())?
                        .position(),
                )
                .ok_or(())?;
                use crate::map::boot::BundleCollisionIndexExt;
                let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
                    room.movement_cells().index()
                else {
                    return Err(());
                };
                runtime
                    .commit_source_creature_heal_batch(
                        native.source_digest(),
                        &[(
                            actor,
                            snapshot.state.policy.definition_key.clone(),
                            snapshot.maximum_health as u64,
                            GAZ.heal,
                        )],
                    )
                    .map_err(|_| ())?;
                index.map().facts.emit_movement_effect(at, GAZ.effect);
                spawns::emit_speech(room, vec![speech]);
            }
            self.timers
                .as_mut()
                .ok_or(())?
                .cancel(Family::Heal, due.occurrence);
            self.work.remove(index);
        }
        Ok(())
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct GazContent {
    creature: &'static str,
    marker: &'static str,
    sub_id: u32,
    duration_ms: u32,
    mana_interval_ms: u32,
    heal: u64,
    delay_us: u64,
    effect: u16,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static GAZ: std::sync::LazyLock<GazContent> = std::sync::LazyLock::new(|| {
    let content: GazContent = serde_json::from_str(include_str!(
        "../../../../../../../content/encounters/gaz-callbacks.json"
    ))
    .expect("invalid encounters/gaz-callbacks content");
    assert!(content.duration_ms > 0 && content.marker.ends_with(&content.sub_id.to_string()));
    content
});

#[test]
fn load_gaz_content() {
    assert!(!GAZ.creature.is_empty());
}
