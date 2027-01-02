//! Pinned Rotten callbacks consumed only by actual reserved native thinks.
use crate::content::{QualifiedNativeEntryRoom, native_gameplay::NativeGameplayState};
use crate::foundation::{
    ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition, ThinkOccurrence,
};
use crate::gameplay_transport::host::rotten_blood_callbacks::{
    Boss, Effect, SourceDueKind, at, context, pos,
};
use crate::gameplay_transport::host::{ChannelAttackStates, ChannelSpellStates, ServerMessageHub};
use crate::gameplay_transport::host::{MonsterHost, MonsterOwner};
use crate::movement::monster_map::CurrentMonsterMap;
use oteryn_gameplay_dispatch_core::gameplay_transport::rotten_blood_callbacks::advanced::DueKind;
use oteryn_gameplay_dispatch_core::gameplay_transport::rotten_blood_callbacks::{
    ROTTEN_ROOMS, SourceDue, SourcePrefix, SourcePrefixBoundary,
};
use oteryn_gameplay_encounters::bosses::rotten_blood::{
    RoomPosition, elder_bloodjaw_think as elder, ichgahal_think as ich, murcion_think as mur,
};
use oteryn_gameplay_entities::carrier::rotten_blood::RottenBloodSpawnSource;
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};
use sha2::{Digest, Sha256};
use std::sync::Arc;

pub mod advanced;
mod mushroom;

type BossSpawnPlan = (&'static str, RoomPosition, u8, bool);

type BossSummonChange = (Option<BossSpawnPlan>, Option<u64>);

pub fn near(a: RoomPosition, b: RoomPosition, r: u32) -> bool {
    a.floor == b.floor && a.x.abs_diff(b.x) <= r && a.y.abs_diff(b.y) <= r
}

fn draw(
    native: &NativeGameplayState,
    actor: ExactActorRef,
    sequence: u64,
    ordinal: u64,
    bound: u32,
) -> Result<u32, ()> {
    if bound == 0 {
        return Err(());
    }
    let seed = native.source_digest();
    #[cfg(any(test, feature = "test-support"))]
    let seed = crate::gameplay_transport::monster_profile_cycle::native_ai_seed_for_test(seed);
    let root = GameplayDecisionRoot::from_bytes(
        Sha256::new()
            .chain_update(b"srx3:rotten:source:v1")
            .chain_update(seed)
            .chain_update(actor.placement_identity())
            .finalize()
            .into(),
    );
    let mut bytes = [0; 16];
    bytes[..8].copy_from_slice(&sequence.to_be_bytes());
    bytes[8..].copy_from_slice(&ordinal.to_be_bytes());
    let occurrence = DecisionOccurrenceId::from_bytes(bytes);
    let limit = u64::MAX - u64::MAX % u64::from(bound);
    for n in 0..64 {
        let value = deterministic_decision_u64(&root, occurrence, "rotten_source_draw", n)
            .map_err(|_| ())?;
        if value < limit {
            return Ok((value % u64::from(bound)) as u32);
        }
    }
    Err(())
}

/// Deferred-death barrier port. A due callback remains pending until its
/// original-deadline consumer has been qualified; this port never reserves a
/// fresh think or advances the owner with a synthetic time.
#[allow(clippy::result_unit_err, clippy::too_many_arguments)]
pub async fn drive_due_before(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    attack: &mut ChannelAttackStates,
    notices: &ServerMessageHub,
    room: &QualifiedNativeEntryRoom,
    native: &NativeGameplayState,
    map: &mut CurrentMonsterMap<'_, '_>,
    eligible_through_us: u64,
    now: u64,
) -> Result<Option<u64>, ()> {
    let fence = runtime.owner_fence().map_err(|_| ())?;
    if !native.qualifies_rotten_blood_callbacks(runtime.content_pin().server_artifact_digest())
        || states.rotten_blood_callbacks.read_context != Some(context(runtime))
        || !states
            .rotten_blood_callbacks
            .read_stamp
            .is_some_and(|stamp| fence.accepts_stamp(stamp))
        || room.frame_binding().digest() != runtime.content_pin().frame_binding_digest()
        || room.map_revision_digest() != runtime.map_revision_digest()
    {
        return Err(());
    }
    let selected = states.rotten_blood_callbacks.next_source_due(runtime)?;
    if let Some(selected) = selected.filter(|work| work.at <= eligible_through_us && work.at <= now)
    {
        match selected.kind {
            SourceDueKind::Effects => {
                drain_pending_through(runtime, states, native, map, selected.at, now).await?
            }
            SourceDueKind::Mushroom => {
                mushroom::drive_one_due(
                    runtime,
                    states,
                    attack,
                    room,
                    native,
                    map,
                    selected.at,
                    now,
                )
                .await?
            }
            SourceDueKind::Advanced(_) => {
                advanced::drive_due_through(
                    runtime,
                    states,
                    attack,
                    notices,
                    room,
                    native,
                    map,
                    selected.at,
                    now,
                )
                .await?
            }
        }
    }
    states.rotten_blood_callbacks.next_source_due_time(runtime)
}

/// Executes only reserved source occurrences. Queued effects stay in the existing
/// owner across await/cancellation; no successful physical spawn is replayed.
#[allow(clippy::result_unit_err, clippy::too_many_arguments)]
pub async fn drive(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    attack: &mut ChannelAttackStates,
    notices: &ServerMessageHub,
    room: &QualifiedNativeEntryRoom,
    native: &NativeGameplayState,
    map: &mut CurrentMonsterMap<'_, '_>,
    occurrences: &[ThinkOccurrence],
    now: u64,
) -> Result<Option<u64>, ()> {
    if !native.qualifies_rotten_blood_callbacks(runtime.content_pin().server_artifact_digest()) {
        return Ok(None);
    }
    let fence = runtime.owner_fence().map_err(|_| ())?;
    if states.rotten_blood_callbacks.read_context != Some(context(runtime)) {
        return Ok(None);
    }
    if !states
        .rotten_blood_callbacks
        .read_stamp
        .is_some_and(|s| fence.accepts_stamp(s))
    {
        return Ok(None);
    }
    if states
        .rotten_blood_callbacks
        .advanced
        .critical_scope_pending()
    {
        return Err(());
    }
    drain_pending(runtime, states, native, map, now).await?;
    mushroom::drive(runtime, states, attack, room, native, map, occurrences, now).await?;
    for occurrence in occurrences {
        let actor = occurrence.actor;
        let Some(key) =
            crate::gameplay_transport::host::soul_war::source_actor(runtime, native, actor)
        else {
            continue;
        };
        if !matches!(key.as_str(), mur::MURCION_KEY | ich::ICHGAHAL_KEY)
            || !runtime.contains_live_creature(actor)
        {
            continue;
        }
        let source_room = room.pinned_activity_source_room();
        use crate::content::bosses::activity_template::PinnedActivitySourceRoom as Room;
        if !matches!(
            (key.as_str(), source_room),
            (mur::MURCION_KEY, Some(Room::Murcion)) | (ich::ICHGAHAL_KEY, Some(Room::Ichgahal))
        ) {
            continue;
        }
        if !states
            .rotten_blood_callbacks
            .bosses
            .iter()
            .any(|b| b.actor == actor)
        {
            let source = Arc::new(
                runtime
                    .qualify_rotten_blood_spawn_source(actor, native)
                    .map_err(|_| ())?,
            );
            states.rotten_blood_callbacks.bosses.push(Boss {
                actor,
                source,
                key: key.clone(),
                last: None,
                murcion: Default::default(),
                ichgahal: Default::default(),
                wave: Vec::new(),
                next_id: 1,
            });
        }
        let census = runtime.positioned_actor_census().map_err(|_| ())?;
        let boss_position = pos(runtime
            .read_actor_position(actor)
            .map_err(|_| ())?
            .position());
        use crate::content::native_rotten_blood_callbacks::rooms;
        let (x, y, floor) = if key == mur::MURCION_KEY {
            rooms::MURCION
        } else {
            rooms::ICHGAHAL
        };
        let center = RoomPosition { x, y, floor };
        let mut maximum = 0;
        for (a, p, s) in &census {
            if let Some(session) = s
                && near(center, pos(p.position()), ROTTEN_ROOMS.radius)
            {
                maximum = maximum.max(
                    states
                        .rotten_blood_callbacks
                        .taint(*a, *session)
                        .ok_or(())?,
                );
            }
        }
        let nearby = |child: &str, center: RoomPosition, range: u32| -> u8 {
            census
                .iter()
                .filter(|(a, p, s)| {
                    s.is_none()
                        && near(center, pos(p.position()), range)
                        && runtime.contains_live_creature(*a)
                        && crate::gameplay_transport::host::soul_war::source_actor(
                            runtime, native, *a,
                        )
                        .as_deref()
                            == Some(child)
                })
                .count()
                .min(255) as u8
        };
        let mushrooms = nearby(
            mur::MUSHROOM_KEY,
            boss_position,
            if key == mur::MURCION_KEY {
                ROTTEN_ROOMS.murcion_range
            } else {
                ROTTEN_ROOMS.other_range
            },
        );
        let jaws = nearby(mur::ELDER_BLOODJAW_KEY, boss_position, ROTTEN_ROOMS.radius);
        let owner = &mut states.rotten_blood_callbacks;
        let boss = owner
            .bosses
            .iter_mut()
            .find(|b| b.actor == actor)
            .ok_or(())?;
        if boss.last.is_some_and(|p| p.sequence >= occurrence.sequence) {
            continue;
        }
        let interval = 1000; // Crystal Monster::onThink passes the creature-check interval, not wall-clock drift.
        let mut waved = false;
        let mut interval_draw = || {
            waved = true;
            draw(
                native,
                actor,
                occurrence.sequence,
                0,
                ROTTEN_ROOMS.delay_draw,
            )
            .map_or(0, |n| ROTTEN_ROOMS.delay_ms + u64::from(n))
        };
        let effects: Vec<BossSummonChange> = if key == mur::MURCION_KEY {
            boss.murcion
                .think(
                    &mur::MurcionThinkFacts {
                        boss: boss_position,
                        interval_ms: interval,
                        nearby_mushrooms: mushrooms,
                        nearby_bloodjaws: jaws,
                        bloodjaw_target: elder::bloodjaw_target_count(maximum),
                        mechanics_disabled: false,
                        bloodjaw_spawn_paused: false,
                    },
                    &mut interval_draw,
                )
                .map_err(|_| ())?
                .into_iter()
                .map(|e| match e {
                    mur::MurcionEffect::Spawn {
                        creature_key,
                        around,
                        placement,
                    } => {
                        let (offset, close) = match placement {
                            mur::Placement::Close { offset_tiles } => (offset_tiles, true),
                            mur::Placement::Random { offset_tiles } => (offset_tiles, false),
                        };
                        (Some((creature_key, around, offset, close)), None)
                    }
                    mur::MurcionEffect::RemoveSummon { actor } => (None, Some(actor)),
                })
                .collect()
        } else {
            boss.ichgahal
                .think(
                    &ich::IchgahalThinkFacts {
                        boss: boss_position,
                        interval_ms: interval,
                        nearby_mushrooms: mushrooms,
                        nearby_bloodjaws: jaws,
                        bloodjaw_target: elder::bloodjaw_target_count(maximum),
                        mechanics_disabled: false,
                        bloodjaw_spawn_paused: false,
                    },
                    &mut interval_draw,
                )
                .map_err(|_| ())?
                .into_iter()
                .map(|e| match e {
                    ich::IchgahalEffect::Spawn {
                        creature_key,
                        around,
                        placement,
                    } => {
                        let (offset, close) = match placement {
                            ich::Placement::Close { offset_tiles } => (offset_tiles, true),
                            ich::Placement::Random { offset_tiles } => (offset_tiles, false),
                        };
                        (Some((creature_key, around, offset, close)), None)
                    }
                    ich::IchgahalEffect::RemoveSummon { actor } => (None, Some(actor)),
                })
                .collect()
        };
        let count = effects.len();
        for (index, (spawn, remove)) in effects.into_iter().enumerate() {
            if let Some((key, around, offset, close)) = spawn {
                owner.pending.push_back((
                    now,
                    Effect::Spawn {
                        source: boss.source.clone(),
                        parent: actor,
                        sequence: occurrence.sequence,
                        ordinal: index as u64 + 1,
                        key,
                        around,
                        offset,
                        close,
                        wave: waved && index + 3 >= count,
                    },
                ));
            }
            if let Some(id) = remove
                && let Some((_, actor)) = boss.wave.iter().find(|(n, _)| *n == id)
            {
                owner
                    .pending
                    .push_back((now, Effect::Remove { actor: *actor }));
                boss.wave.retain(|(n, _)| *n != id);
            }
        }
        boss.last = Some(*occurrence);
    }
    drain_pending(runtime, states, native, map, now).await?;
    let advanced_due = advanced::drive(
        runtime,
        states,
        attack,
        notices,
        room,
        native,
        map,
        occurrences,
        now,
    )
    .await?;
    Ok(advanced_due
        .into_iter()
        .chain(states.rotten_blood_callbacks.mushrooms.next_due_time())
        .min())
}

#[allow(clippy::too_many_arguments)]
async fn drain_pending(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    native: &NativeGameplayState,
    map: &mut CurrentMonsterMap<'_, '_>,
    now: u64,
) -> Result<(), ()> {
    drain_pending_through(runtime, states, native, map, now, now).await
}

#[allow(clippy::too_many_arguments)]
async fn drain_pending_through(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    native: &NativeGameplayState,
    map: &mut CurrentMonsterMap<'_, '_>,
    through: u64,
    now: u64,
) -> Result<(), ()> {
    if !states.rotten_blood_callbacks.pending.is_empty() {
        states.rotten_blood_callbacks.pending_due = Some(now.saturating_add(1_000_000));
    }
    while let Some((due, effect)) = states.rotten_blood_callbacks.pending.front().cloned() {
        if due > through || due > now {
            return Ok(());
        }
        match effect {
            Effect::Remove { actor } => {
                if runtime.contains_live_creature(actor) {
                    let stamp = runtime.issue_owner_work().map_err(|_| ())?;
                    runtime
                        .remove_current_native_encounter_subject(
                            stamp,
                            actor,
                            mur::MUSHROOM_KEY,
                            native.source_digest(),
                        )
                        .map_err(|_| ())?;
                }
            }
            Effect::Spawn {
                source,
                parent,
                sequence,
                ordinal,
                key,
                around,
                offset,
                close,
                wave,
            } => {
                if let Some(actor) = spawn_child(
                    runtime, states, native, map, &source, parent, sequence, ordinal, key, around,
                    offset, close, now,
                )
                .await?
                    && wave
                {
                    let boss = states
                        .rotten_blood_callbacks
                        .bosses
                        .iter_mut()
                        .find(|b| b.actor == parent)
                        .ok_or(())?;
                    let id = boss.next_id;
                    boss.next_id = id.checked_add(1).ok_or(())?;
                    boss.wave.push((id, actor));
                    if boss.key == mur::MURCION_KEY {
                        boss.murcion.record_wave_summon(id);
                    } else {
                        boss.ichgahal.record_wave_summon(id);
                    }
                }
            }
        }
        states.rotten_blood_callbacks.pending.pop_front();
    }
    states.rotten_blood_callbacks.pending_due = None;
    Ok(())
}

/// Source getClosePosition (ten attempts then centre) followed by the exact C++
/// default Map::placeCreature eight-neighbour fallback, sharing the current map owner.
#[allow(clippy::too_many_arguments)]
pub(super) async fn spawn_child(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    native: &NativeGameplayState,
    map: &mut CurrentMonsterMap<'_, '_>,
    source: &RottenBloodSpawnSource,
    parent: ExactActorRef,
    sequence: u64,
    ordinal: u64,
    child: &str,
    around: RoomPosition,
    offset: u8,
    close: bool,
    now: u64,
) -> Result<Option<ExactActorRef>, ()> {
    let mut center = at(around);
    for attempt in 0..if close { 10 } else { 1 } {
        let bound = 2 * u32::from(offset) + 1;
        let n = ordinal
            .checked_mul(1024)
            .and_then(|n| n.checked_add(attempt * 2))
            .ok_or(())?;
        let candidate = MovementLocalPosition {
            x: center.x + draw(native, parent, sequence, n, bound)? as i32 - i32::from(offset),
            y: center.y + draw(native, parent, sequence, n + 1, bound)? as i32 - i32::from(offset),
            floor: center.floor,
        };
        map.read(runtime, candidate).await;
        if !close || map.source_is_walkable(runtime, candidate).ok_or(())? {
            center = candidate;
            break;
        }
    }
    let mut n = 0;
    let plan = oteryn_gameplay_world::movement::source_placement::SourcePlacementPlan::prepare(
        center,
        false,
        false,
        |bound| {
            n += 1;
            draw(
                native,
                parent,
                sequence,
                ordinal.saturating_mul(1024).saturating_add(64 + n),
                bound,
            )
            .unwrap_or(bound)
        },
    )
    .map_err(|_| ())?;
    for p in plan.candidates() {
        map.read(runtime, *p).await;
        map.source_placement_cell(runtime, child, *p).ok_or(())?;
    }
    if !map.validate_transaction(runtime).await {
        return Err(());
    }
    let Some(destination) = plan
        .select(
            |p| map.source_placement_cell(runtime, child, p),
            |_, _| Some(true),
        )
        .map_err(|_| ())?
    else {
        return Ok(None);
    };
    let actor =
        match runtime.spawn_rotten_blood_child_from_source(source, child, destination, |r, p| {
            map.view()
                .matches(r)
                .then(|| map.source_placement_cell(r, child, p).map(|c| c.query_add))
                .flatten()
        }) {
            Ok(a) => a,
            Err(_) => return Ok(None),
        };
    let record = native
        .creature_profiles()
        .records
        .iter()
        .find(|r| r.profile.target.key == child)
        .ok_or(())?;
    if runtime.install_creature_policy(actor, child).is_err()
        || states
            .monster_melee
            .creature_ai
            .admit_native_creature(runtime, native, actor, &record.profile.target, now)
            .is_err()
    {
        let stamp = runtime.issue_owner_work().map_err(|_| ())?;
        runtime
            .remove_current_native_encounter_subject(stamp, actor, child, native.source_digest())
            .map_err(|_| ())?;
        return Err(());
    }
    Ok(Some(actor))
}

/// Ordinary detached entry points use the same source-death minimum as the
/// native owner. A retained Profile is also a bounded, immutable prefix.
#[allow(clippy::result_unit_err)]
pub fn source_prefix(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    native: &NativeGameplayState,
    kind: DueKind,
    now: u64,
) -> Result<Option<SourcePrefix>, ()> {
    let Some(notice) = runtime.next_source_creature_death().map_err(|_| ())? else {
        let profile = states.native_profile_pass.next_due(runtime)?;
        let step = states
            .spite_steps
            .creatures
            .next_due_us(runtime)
            .map_err(|_| ())?;
        let selected = states.rotten_blood_callbacks.next_source_due(runtime)?;
        let (boundary, cutoff) =
            if let Some(due) = profile.filter(|due| step.is_none_or(|step| *due <= step)) {
                (
                    SourcePrefixBoundary::Profile {
                        original: states.native_profile_pass.pending().ok_or(())?,
                        due,
                    },
                    due,
                )
            } else if let Some(due) = step {
                (
                    SourcePrefixBoundary::CreatureStep {
                        original: Box::new(
                            states
                                .spite_steps
                                .creatures
                                .front()
                                .map_err(|_| ())?
                                .ok_or(())?,
                        ),
                        due,
                    },
                    due,
                )
            } else if let Some(original) = selected {
                // The actual original timer also bounds a fresh owner turn.
                // This is not a synthetic Profile or a scheduler retry clock.
                (SourcePrefixBoundary::Timer(original), now)
            } else {
                return Ok(None);
            };
        let selected = selected.ok_or(())?;
        if selected.kind != SourceDueKind::Advanced(kind)
            || selected.at > cutoff
            || selected.at > now
            || crate::gameplay_transport::source_death::next_source_work(runtime, states, native)?
                != Some((
                    crate::gameplay_transport::source_death::SourceWorkFamily::RottenBlood,
                    selected.at,
                ))
        {
            return Err(());
        }
        return Ok(Some(SourcePrefix {
            boundary,
            through: selected.at,
        }));
    };
    let cutoff = notice.enqueued_at_us().ok_or(())?;
    let selected = states
        .rotten_blood_callbacks
        .next_source_due(runtime)?
        .ok_or(())?;
    if selected.kind != SourceDueKind::Advanced(kind) || selected.at > cutoff || selected.at > now {
        return Err(());
    }
    if states
        .native_callbacks
        .next_source_due_time()?
        .into_iter()
        .chain(
            crate::gameplay_transport::monster_profile_cycle::physical_spell::next_source_due_time(
                runtime, states,
            )?,
        )
        .chain(states.soul_war_callbacks.next_native_due())
        .chain(
            states
                .soul_war_callbacks
                .next_splinter_due(runtime, native)?,
        )
        .chain(states.spite_global.next_due_us())
        .chain(states.primal_callbacks.next_source_due_time()?)
        .chain(
            states
                .spite_steps
                .creatures
                .next_due_us(runtime)
                .map_err(|_| ())?,
        )
        .chain(states.native_profile_pass.next_due(runtime)?)
        .any(|due| due < selected.at && due <= now)
    {
        return Err(());
    }
    Ok(Some(SourcePrefix {
        boundary: SourcePrefixBoundary::Death(notice),
        through: selected.at,
    }))
}

impl<H: MonsterHost> MonsterOwner<'_, '_, '_, '_, H> {
    /// Consume one selected physical Item continuation outside the runtime lock.
    /// FIRST-think publication keeps its existing Source-before-Instance lanes
    /// and is admitted by its separate entry point before this permit is held.
    pub async fn drain_detached_rotten_before_source_death(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        now: u64,
    ) -> Result<bool, oteryn_gameplay_dispatch_core::gameplay_transport::source_death::KillDrainError>
    {
        let native = self
            .active_generation
            .and_then(|active| active.native_gameplay())
            .ok_or(())?;
        let kind = {
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.try_lock().map_err(|_| ())?;
            let Some(SourceDue {
                kind: SourceDueKind::Advanced(kind),
                at,
            }) = states.rotten_blood_callbacks.next_source_due(&runtime)?
            else {
                return Ok(false);
            };
            if !matches!(kind, DueKind::PortalItem | DueKind::Footprint)
                || crate::gameplay_transport::source_death::next_source_work(
                    &runtime, &states, native,
                )? != Some((
                    crate::gameplay_transport::source_death::SourceWorkFamily::RottenBlood,
                    at,
                ))
                || source_prefix(&runtime, &states, native, kind, now).is_err()
            {
                return Ok(false);
            }
            kind
        };
        match kind {
            DueKind::PortalItem => self.host.resolve_rotten_portal_callbacks(permit).await?,
            DueKind::Footprint => {
                // A pending or busy callback keeps its source cursor for the next unit.
                self.host.resolve_rotten_movement_callbacks(permit)
                    .await
                    .map_err(oteryn_gameplay_dispatch_core::gameplay_transport::source_death::KillDrainError::Busy)?;
            }
            _ => return Err(oteryn_gameplay_dispatch_core::gameplay_transport::source_death::KillDrainError::local(())),
        }
        Ok(true)
    }
}
