//! Current owner observations. Visibility supplies the exact player identities to read.
use super::*;
use crate::domain::carrier_values::CarrierError;
use crate::gameplay_transport::paced_movement::special_movement::{
    swimming_look_type, swimming_selection,
};
use oteryn_gameplay_foundation::foundation::condition::{
    ConditionStore, TemporaryDisplayedAppearance,
};
#[path = "observation/house.rs"]
mod house;
pub(super) use house::{current_runtime_for_read, read_state};

#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static APPEARANCE_HOUSE_READ_BUSY: std::sync::Arc<tokio::sync::Notify>;
    pub(in crate::gameplay_transport) static APPEARANCE_PEER_READ:
        (wire::EntityRef, std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>);
}

#[derive(Debug, Clone)]
pub struct Observation {
    pub catalogue: wire::Catalogue,
    pub bindings: Vec<wire::Binding>,
    /// Requested entities deliberately omitted while their appearance is unobservable.
    pub skipped: Vec<wire::EntityRef>,
}

/// A busy observation can defer an established observer's refresh.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ObservationError {
    HolderBusy,
    /// A periodic pass whose storage read failed or did not end in its window. The last sent
    /// state stays; the observer's session bounds how many of these in a row it defers.
    SlowReads,
    /// A coherent projection requires another observation of the current inputs.
    Changed {
        current_revision: Option<u64>,
    },
    /// A Character between a durable death and its respawn placement: its appearance state
    /// is fenced until the placement consumes the pending respawn. Not a lost observer.
    RespawnPending,
    Unavailable,
}

/// Why one attempt's durable read produced no value.
pub(super) enum ReadFailure {
    Durable(crate::durability::DurabilityError),
    Changed { current_revision: Option<u64> },
    RespawnPending,
}

tokio::task_local! {
    static JOIN_APPEARANCE: ();
}

pub(in crate::gameplay_transport) async fn with_join_deadline<F: std::future::Future>(
    deadline: tokio::time::Instant,
    read: F,
) -> Result<F::Output, tokio::time::error::Elapsed> {
    JOIN_APPEARANCE
        .scope((), super::super::within_operation(deadline, read))
        .await
}

pub(in crate::gameplay_transport) async fn observe(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    observer: ExactActorRef,
    session: GameSessionId,
    empty_outfit: bool,
    entities: Vec<wire::EntityRef>,
) -> Option<Observation> {
    observe_with_policy(admission, observer, session, empty_outfit, entities, false)
        .await
        .ok()
}

pub(in crate::gameplay_transport) async fn observe_result(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    observer: ExactActorRef,
    session: GameSessionId,
    empty_outfit: bool,
    entities: Vec<wire::EntityRef>,
    periodic: bool,
) -> Result<Observation, ObservationError> {
    observe_with_policy(
        admission,
        observer,
        session,
        empty_outfit,
        entities,
        periodic,
    )
    .await
}

async fn observe_with_policy(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    observer: ExactActorRef,
    session: GameSessionId,
    empty_outfit: bool,
    entities: Vec<wire::EntityRef>,
    periodic: bool,
) -> Result<Observation, ObservationError> {
    let unfinished = std::sync::Mutex::new(None);
    let read = observe_until(
        admission,
        observer,
        session,
        empty_outfit,
        entities,
        periodic,
        &unfinished,
    );
    // The initial snapshot already has a bounded appearance read. Its shared
    // holder deadline governs retries, so it must not cancel an issued read.
    if JOIN_APPEARANCE.try_with(|()| ()).is_ok() {
        return read.await;
    }
    let deadline = super::super::operation_deadline(super::super::COMMAND_HOLDER_WINDOW);
    super::super::within_operation(deadline, read)
        .await
        .unwrap_or_else(|_| {
            Err(unfinished
                .lock()
                .ok()
                .and_then(|reason| *reason)
                .unwrap_or(if periodic {
                    ObservationError::SlowReads
                } else {
                    ObservationError::Unavailable
                }))
        })
}

#[allow(
    clippy::too_many_arguments,
    reason = "the last unresolved reason belongs to this observation"
)]
async fn observe_until(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    observer: ExactActorRef,
    session: GameSessionId,
    empty_outfit: bool,
    mut entities: Vec<wire::EntityRef>,
    periodic: bool,
    unfinished: &std::sync::Mutex<Option<ObservationError>>,
) -> Result<Observation, ObservationError> {
    if entities.len() > 256 {
        operator_event("event=appearance_observation_failed class=visibility reason=entity_limit");
        return Err(ObservationError::Unavailable);
    }
    entities.sort_unstable();
    if entities.windows(2).any(|p| p[0] == p[1]) {
        operator_event(
            "event=appearance_observation_failed class=visibility reason=duplicate_entity",
        );
        return Err(ObservationError::Unavailable);
    }
    let read = async || {
        // A periodic read that its window ends inside the fence read observed nothing yet:
        // the last sent state stays and the next refresh reads again.
        if let Ok(mut reason) = unfinished.lock() {
            *reason = periodic.then_some(ObservationError::HolderBusy);
        }
        let mut failure = None;
        let observation = observe_once(
            admission,
            observer,
            session,
            empty_outfit,
            &entities,
            periodic,
            unfinished,
            &mut failure,
        )
        .await;
        if let Ok(mut reason) = unfinished.lock() {
            *reason = match &failure {
                Some(ReadFailure::Durable(error)) if error.is_holder_unavailable() => {
                    Some(ObservationError::HolderBusy)
                }
                Some(ReadFailure::Changed { current_revision }) => {
                    Some(ObservationError::Changed {
                        current_revision: *current_revision,
                    })
                }
                _ => None,
            };
        }
        match failure {
            Some(ReadFailure::Durable(error)) => Err(error),
            Some(ReadFailure::Changed { current_revision }) => {
                Ok(Err(ObservationError::Changed { current_revision }))
            }
            Some(ReadFailure::RespawnPending) => Ok(Err(ObservationError::RespawnPending)),
            None => Ok(observation.ok_or(ObservationError::Unavailable)),
        }
    };
    let result = if periodic {
        // Checkout is a single nonblocking attempt. An issued SQL pass must
        // report its own outcome, including a storage deadline.
        AdmissionRetryBudget::for_optional_read(admission.root)
            .retry_durability("appearance_observation", read)
            .await
    } else {
        // Mark foreground demand while the previous runtime turn drains under
        // the same deadline. The FIFO ticket is acquired only at checkout.
        let _foreground = admission
            .root
            .foreground_demand()
            .map_err(|_| ObservationError::Unavailable)?;
        {
            let _runtime = admission.runtime.lock().await;
            let _states = admission.states.spell_states.lock().await;
        }
        let retry = AdmissionRetryBudget::for_command(admission.root);
        loop {
            let result = retry.retry_durability("appearance_observation", read).await;
            match result {
                Ok(Err(ObservationError::HolderBusy | ObservationError::Changed { .. })) => {
                    if !retry.retries_changed_snapshot().await {
                        break result;
                    }
                }
                _ => break result,
            }
        }
    };
    result.map_err(|error| match error {
        error if error.is_holder_unavailable() => ObservationError::HolderBusy,
        crate::durability::DurabilityError::RootPassDeadlineExceeded if periodic => ObservationError::HolderBusy,
        // One failed read says nothing about the observer: its session repeats it, up to a bound.
        _ => ObservationError::SlowReads,
    })?
}

async fn projection_lock<'a, T>(
    root: &crate::durability::DurabilityRoot,
    lock: &'a tokio::sync::Mutex<T>,
    periodic: bool,
    failure: &mut Option<ReadFailure>,
) -> Option<tokio::sync::MutexGuard<'a, T>> {
    match lock.try_lock() {
        Ok(guard) => Some(guard),
        Err(_) if !periodic => Some(root.without_holder_reservation(lock.lock()).await),
        Err(_) => {
            *failure = Some(ReadFailure::Changed {
                current_revision: None,
            });
            None
        }
    }
}

fn read_result<T>(
    result: Result<Option<T>, crate::durability::DurabilityError>,
    failure: &mut Option<ReadFailure>,
    class: &'static str,
) -> Option<T> {
    match result {
        Ok(value) => note_none(value, class),
        Err(error) => {
            // A durable error belongs to the existing retry owner, not a logical
            // refusal. A busy attempt must not emit diagnostics on every retry.
            *failure = Some(ReadFailure::Durable(error));
            None
        }
    }
}

fn read_state_result<T>(
    result: Result<Option<T>, ReadFailure>,
    failure: &mut Option<ReadFailure>,
) -> Option<T> {
    match result {
        Ok(value) => note_none(value, "state"),
        Err(error) => {
            *failure = Some(error);
            None
        }
    }
}

fn note_none<T>(value: Option<T>, class: &'static str) -> Option<T> {
    if value.is_none() {
        operator_event(&format!(
            "event=appearance_observation_failed class={class}"
        ));
    }
    value
}

/// Object looks without a pinned item that this process already logged.
static UNPINNED_LOOKS: std::sync::Mutex<std::collections::BTreeSet<u32>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());

fn skip_entity(skipped: &mut Vec<wire::EntityRef>, entity: wire::EntityRef, reason: &'static str) {
    let identity = entity
        .identity
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    operator_event(&format!(
        "event=appearance_observation_skipped class=visibility reason={reason} identity={identity} generation={}",
        entity.generation,
    ));
    skipped.push(entity);
}

async fn observation_fence(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    session: GameSessionId,
    reconnectable: bool,
) -> Result<
    Option<crate::durability::character_progression::CurrentCharacterGameplayFence>,
    crate::durability::DurabilityError,
> {
    use crate::durability::character_authority::CharacterAuthorityError;
    match admission
        .root
        .observe_current_gameplay_fence(admission.character, session, reconnectable)
        .await
    {
        Ok(fence) => Ok(fence),
        Err(CharacterAuthorityError::Unavailable(error)) => Err(
            crate::gameplay_transport::periodic_read_contention("appearance_fence", error),
        ),
        Err(_) => Ok(None),
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "the last unresolved reason belongs to this observation"
)]
async fn observe_once(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    observer: ExactActorRef,
    session: GameSessionId,
    empty_outfit: bool,
    entities: &[wire::EntityRef],
    periodic: bool,
    unfinished: &std::sync::Mutex<Option<ObservationError>>,
    failure: &mut Option<ReadFailure>,
) -> Option<Observation> {
    let (context, content) = note_none(admission.appearance_context(), "content")?;
    let own_fence = read_result(
        observation_fence(admission, session, false).await,
        failure,
        "fence",
    )?;
    // From here a storage read that does not end in the window is a slow read.
    if let Ok(mut reason) = unfinished.lock() {
        *reason = None;
    }
    let own = read_state_result(
        house::read_state(admission, own_fence, content.earned_grant_keys()).await,
        failure,
    )?;
    let catalogue = note_none(
        super::catalogue::catalogue(
            &content,
            &own,
            own_fence.expected_character_revision.get(),
            context,
        ),
        "content",
    )?;
    use crate::durability::character_appearance::{
        AppearancePredecessor, AppearancePredecessorState,
    };
    let players = {
        let runtime =
            projection_lock(admission.root, &admission.runtime, periodic, failure).await?;
        let states = projection_lock(
            admission.root,
            &admission.states.spell_states,
            periodic,
            failure,
        )
        .await?;
        if !house::current_runtime_for_read(&runtime, observer, session, &own_fence, &content) {
            return note_none(None, "fence");
        }
        let (census, _) = house::census(&runtime, observer, session)?;
        let now = admission.owner_now();
        census
            .into_iter()
            .filter_map(|(actor, peer)| {
                let peer = peer?;
                let entity = wire::EntityRef {
                    identity: actor.placement_identity(),
                    generation: actor.actor_local_generation(),
                };
                (peer != session
                    && entities.contains(&entity)
                    && !states.player_hidden_from(&runtime, observer, actor, now))
                .then_some((entity, peer))
            })
            .collect::<Vec<_>>()
    };
    let mut predecessors = vec![AppearancePredecessor {
        session,
        reconnectable: false,
        fence: Some(own_fence),
        state: AppearancePredecessorState::Visible,
    }];
    let mut player_reads = std::collections::BTreeMap::new();
    for (entity, peer) in players {
        let observed = match observation_fence(admission, peer, true).await {
            Ok(observed) => observed,
            Err(error) => {
                *failure = Some(ReadFailure::Durable(error));
                return None;
            }
        };
        let (state, read) = match observed {
            Some(fence)
                if fence.runtime_scope == own_fence.runtime_scope
                    && fence.scope_ownership_generation == own_fence.scope_ownership_generation =>
            {
                match house::read_state(admission, fence, content.earned_grant_keys()).await {
                    Ok(Some(read)) => (AppearancePredecessorState::Visible, Some((fence, read))),
                    Ok(None) => (AppearancePredecessorState::Unavailable, None),
                    Err(ReadFailure::RespawnPending) => {
                        (AppearancePredecessorState::RespawnPending, None)
                    }
                    Err(error) => {
                        *failure = Some(error);
                        return None;
                    }
                }
            }
            _ => (AppearancePredecessorState::Unavailable, None),
        };
        predecessors.push(AppearancePredecessor {
            session: peer,
            reconnectable: true,
            fence: observed,
            state,
        });
        player_reads.insert(entity, read);
        #[cfg(test)]
        if let Ok(Some(barrier)) = APPEARANCE_PEER_READ.try_with(|(target, barrier)| {
            (*target == entity).then(|| std::sync::Arc::clone(barrier))
        }) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
    }
    if let Err(error) = admission
        .root
        .validate_appearance_projection(
            admission.character,
            admission.holder,
            matches!(own_fence.runtime_scope, RuntimeScopeRefV1::Instance { .. })
                .then_some(*admission.channel_id.as_bytes()),
            predecessors,
        )
        .await
    {
        *failure = house::classify_read_error(error);
        return None;
    }
    // A blocked live owner must cause a new durable validation. Publication
    // cannot wait with a previously validated snapshot in hand.
    let (Ok(runtime), Ok(states)) = (
        admission.runtime.try_lock(),
        admission.states.spell_states.try_lock(),
    ) else {
        *failure = Some(ReadFailure::Changed {
            current_revision: None,
        });
        return None;
    };
    if !house::current_runtime_for_read(&runtime, observer, session, &own_fence, &content) {
        return note_none(None, "fence");
    }
    if !states.current_cooldown_transport(observer, session, own_fence.connection_generation.get())
    {
        *failure = Some(ReadFailure::Changed {
            current_revision: Some(own_fence.expected_character_revision.get()),
        });
        return None;
    }
    // All peer, creature, hireling, and observer bindings are composed in this
    // same live turn after the entire durable predecessor was revalidated.
    let (census, hirelings) = house::census(&runtime, observer, session)?;
    let now = admission.owner_now();
    let mut bindings = Vec::new();
    let mut skipped = Vec::new();
    for &entity in entities {
        if let Some(entry) = hirelings.iter().find(|entry| {
            entry.actor.placement_identity() == entity.identity
                && entry.actor.actor_local_generation() == entity.generation
        }) {
            bindings.push(wire::Binding {
                context,
                appearance_ref: 1,
                entity,
                root_revision: 1,
                condition_revision: entry.revision,
                owner_time_us: admission.owner_now().get(),
                look: wire::Look::Outfit {
                    look_type: u32::from(entry.look_type),
                    colours: entry.colors.map(u16::from),
                    addons: 0,
                },
                selection_revision: None,
                forge_stacks: None,
            });
            continue;
        }
        let Some((actor, target_session)) = census.iter().find(|(actor, _)| {
            actor.placement_identity() == entity.identity
                && actor.actor_local_generation() == entity.generation
        }) else {
            if entity.identity == observer.placement_identity()
                && entity.generation == observer.actor_local_generation()
            {
                return note_none(None, "fence reason=observer_missing_from_census");
            }
            // Visibility released the runtime lock before this fresh census. A terminal
            // retirement, creature death/despawn or House departure can remove a peer in
            // that interval. Omit its presentation; the observer's fence was proved above.
            skip_entity(&mut skipped, entity, "entity_left_census");
            continue;
        };
        if states.player_hidden_from(&runtime, observer, *actor, now) {
            skip_entity(&mut skipped, entity, "player_hidden");
            continue;
        }
        let now = now.get();
        let Some(target_session) = *target_session else {
            let creature = match runtime.companion_snapshot(*actor) {
                Ok(creature) => creature,
                Err(error @ (CarrierError::NotCreature | CarrierError::CreatureNotActionable)) => {
                    skip_entity(&mut skipped, entity, "companion_snapshot_unavailable");
                    operator_event(&format!(
                        "event=appearance_companion_unavailable error={error:?}"
                    ));
                    continue;
                }
                Err(error) => {
                    operator_event(&format!(
                        "event=appearance_observation_failed class=fence reason=companion_authority error={error:?}"
                    ));
                    return None;
                }
            };
            let look = if let Some(look_type) = creature.state.policy.outfit_appearance() {
                wire::Look::Outfit {
                    look_type,
                    colours: [0; 4],
                    addons: 0,
                }
            } else {
                let native = note_none(
                    note_none(admission.active_generation, "content")?.native_gameplay(),
                    "content",
                )?;
                let source_id =
                    note_none(creature.state.object_look_type, "content reason=object_look_missing")?;
                let Some(definition_ref) = native.object_look_item_ref(source_id) else {
                    // A content gap of this one creature: the rest of the view stays live.
                    // Every observation meets the gap again, so each look is logged once.
                    if UNPINNED_LOOKS
                        .lock()
                        .is_ok_and(|mut looks| looks.insert(source_id))
                    {
                        skip_entity(&mut skipped, entity, "object_look_unpinned");
                    } else {
                        skipped.push(entity);
                    }
                    continue;
                };
                wire::Look::Item { definition_ref: definition_ref.get() }
            };
            // A look that a spell gave the creature for a while; one that this content cannot
            // show leaves the usual look.
            let look = runtime
                .actor_conditions_at(*actor, None, now)
                .ok()
                .and_then(|owned| {
                    temporary(
                        owned.displayed_temporary_appearance_at(now),
                        owned.outfit_at(now),
                        &content,
                        admission.active_generation?,
                    )
                })
                .flatten()
                .unwrap_or(look);
            bindings.push(wire::Binding {
                context,
                appearance_ref: 1,
                entity,
                root_revision: 1,
                condition_revision: creature.state.lifecycle_epoch,
                owner_time_us: now,
                look,
                selection_revision: None,
                forge_stacks: creature.forge.map(|f| f.reward_stacks()),
            });
            continue;
        };
        let (fence, current) = if target_session == session {
            (own_fence, &own)
        } else {
            match player_reads.get(&entity) {
                Some(Some((fence, current))) if fence.game_session_id == target_session => {
                    (*fence, current)
                }
                Some(None) => {
                    skip_entity(&mut skipped, entity, "peer_appearance_unavailable");
                    continue;
                }
                _ => {
                    *failure = Some(ReadFailure::Changed {
                        current_revision: None,
                    });
                    return None;
                }
            }
        };
        let character = note_none(
            crate::foundation::CharacterId::decode(fence.character_id.as_bytes()).ok(),
            "fence",
        )?;
        let lease = note_none(
            crate::foundation::CharacterLease::new(character, fence.character_lease_generation)
                .ok(),
            "fence",
        )?;
        let matches_lease = if let Ok(house) = runtime.house_actor_state(*actor, target_session) {
            house.lease == lease
        } else {
            runtime.player_slot_matches_lease(*actor, target_session, lease)
        };
        if !matches_lease {
            skip_entity(&mut skipped, entity, "entity_left_census");
            continue;
        }
        if !states.current_cooldown_transport(
            *actor,
            target_session,
            fence.connection_generation.get(),
        ) {
            *failure = Some(ReadFailure::Changed {
                current_revision: Some(fence.expected_character_revision.get()),
            });
            return None;
        }
        let in_house = runtime.house_actor_state(*actor, target_session).is_ok();
        let player = if in_house {
            note_none(
                states
                    .actors
                    .iter()
                    .find(|(held, held_session, _)| {
                        *held == *actor && *held_session == target_session
                    })
                    .map(|(_, _, state)| state),
                "visibility reason=house_player_state_missing",
            )?
        } else {
            note_none(
                states.get(&runtime, *actor, target_session),
                "visibility reason=player_state_missing",
            )?
        };
        let (base, selection_revision) = super::catalogue::base(&content, current);
        let mut look = wire::Look::Outfit {
            look_type: note_none(content.look_type(&base.outfit_key, current.sex), "content")?,
            colours: base.colours,
            addons: base.addons,
        };
        let owned = if in_house {
            note_none(
                runtime
                    .house_actor_conditions_at(*actor, target_session, now)
                    .ok(),
                "conditions",
            )?
        } else {
            note_none(
                runtime
                    .actor_conditions_at(*actor, Some(target_session), now)
                    .ok(),
                "conditions",
            )?
        };
        let spell = player.owned_conditions();
        if !spell.accepts_time(now) || !owned.accepts_time(now) {
            *failure = Some(ReadFailure::Changed {
                current_revision: Some(fence.expected_character_revision.get()),
            });
            return None;
        }
        let generation = note_none(admission.active_generation, "content")?;
        let spell_look = shown_or_base(spell, now, &content, generation);
        let owned_look = shown_or_base(owned, now, &content, generation);
        // Crystal 201189f8 protocolgame.cpp:9233 and player.cpp:1383-1396: an
        // invisible player remains observable, but other players receive no outfit.
        if empty_outfit
            && target_session != session
            && (admission.states.staff_world.invisible(*actor)
                && admission.states.staff_world.group(observer) < 4
                || player.equipped_invisible(now)
                || spell.invisible_at(now)
                || owned.invisible_at(now))
        {
            look = wire::Look::EmptyOutfit;
        } else if let Some(look_type) = states
            .encounter_phases
            .nightmare_curse_look(&runtime, *actor, target_session, now / 1000)
            .or_else(|| states.encounter_phases.grave_form_look(&runtime, *actor))
        {
            look = wire::Look::Outfit {
                look_type,
                colours: [0; 4],
                addons: 0,
            };
        } else if let Some(temporary) = spell_look.or(owned_look) {
            look = temporary;
        }
        bindings.push(wire::Binding {
            context,
            appearance_ref: 1,
            entity,
            root_revision: fence.expected_character_revision.get(),
            condition_revision: note_none(
                player.revision().checked_add(
                    note_none(
                        runtime
                            .actor_staff_visibility(*actor)
                            .or_else(|_| runtime.house_staff_visibility(*actor, target_session))
                            .ok(),
                        "visibility reason=staff_visibility_missing",
                    )?
                    .2,
                ),
                "revision",
            )?,
            owner_time_us: now,
            look,
            selection_revision,
            forge_stacks: None,
        });
    }
    Some(Observation {
        catalogue,
        bindings,
        skipped,
    })
}
/// Temporary looks without a pinned appearance that this process already logged.
static UNRESOLVED_LOOKS: std::sync::Mutex<std::collections::BTreeSet<String>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());

/// The temporary look of `conditions` at `now`. One that the active content cannot show leaves
/// the base look: it must not end the session of its player or of anyone who sees them, and it
/// is stored, so it would refuse the next login too.
fn shown_or_base<S: Clone>(
    conditions: &ConditionStore<S>,
    now: u64,
    content: &NativeCosmeticsView,
    generation: &crate::content::ActiveGeneration,
) -> Option<wire::Look> {
    if let Some(look) = spell_temporary(conditions, now, content, generation) {
        return look;
    }
    let look = match conditions.displayed_temporary_appearance_at(now) {
        Some(TemporaryDisplayedAppearance::Item(item)) => item.definition_key().to_owned(),
        Some(TemporaryDisplayedAppearance::Outfit(outfit)) => outfit.outfit_key.clone(),
        None => format!("look_type:{}", conditions.outfit_at(now).unwrap_or(0)),
    };
    // Every observation meets it again, so each look is logged once.
    if UNRESOLVED_LOOKS
        .lock()
        .is_ok_and(|mut looks| looks.len() < 256 && looks.insert(look.clone()))
    {
        operator_event(&format!(
            "event=appearance_observation_unresolved class=conditions look={look}"
        ));
    }
    None
}
/// The temporary look of the cast conditions at `now`; `None` when it cannot be observed.
/// An Avatar cast stores only its look type, so the pinned spell appearance registry
/// supplies the selection that observers need.
fn spell_temporary<S: Clone>(
    spell: &ConditionStore<S>,
    now: u64,
    content: &NativeCosmeticsView,
    generation: &crate::content::ActiveGeneration,
) -> Option<Option<wire::Look>> {
    let stored = spell.displayed_temporary_appearance_at(now);
    let look_type = spell.outfit_at(now);
    let registered = look_type
        .filter(|_| stored.is_none())
        .and_then(|look_type| {
            let registry = generation.native_gameplay()?.spell_appearances()?;
            Some(registry.for_look_type(look_type)?.selection())
        });
    let value = stored.or_else(|| {
        registered
            .as_ref()
            .map(TemporaryDisplayedAppearance::Outfit)
    });
    if value.is_none()
        && spell
            .active_at(crate::domain::condition::ConflictKey::Outfit, now)
            .is_some()
    {
        return None;
    }
    temporary(value, look_type, content, generation)
}

fn temporary(
    value: Option<TemporaryDisplayedAppearance<'_>>,
    look_type: Option<u32>,
    content: &NativeCosmeticsView,
    generation: &crate::content::ActiveGeneration,
) -> Option<Option<wire::Look>> {
    Some(match value {
        None => None,
        Some(TemporaryDisplayedAppearance::Outfit(selection)) => {
            let look_type = look_type?;
            if selection
                .colours
                .iter()
                .any(|c| *c >= content.palette_size())
            {
                return None;
            }
            // Committed movement owns this built-in outfit. Other temporary selections
            // still require membership in the pinned spell appearance registry.
            if look_type != swimming_look_type() || *selection != swimming_selection() {
                let native = generation.native_gameplay()?;
                let registry = native.spell_appearances()?;
                if !registry
                    .for_selection(look_type, selection)
                    .is_some_and(|member| member.source_digest() == content.source_digest())
                    && !super::super::quest_disguise::qualified_carried_disguise(
                        native, look_type, selection,
                    )
                {
                    return None;
                }
            }
            Some(wire::Look::Outfit {
                look_type,
                colours: selection.colours,
                addons: selection.addons,
            })
        }
        Some(TemporaryDisplayedAppearance::Item(item)) => {
            // The Chameleon rune takes the look of any Item, and a stored one can come from an
            // earlier artifact: the active Item index alone says whether it can be shown.
            Some(wire::Look::Item {
                definition_ref: generation
                    .native_gameplay()?
                    .item_index()?
                    .definition_ref("Item", item.definition_key(), item.revision_ref())?
                    .get(),
            })
        }
    })
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    use crate::content::native_gameplay::test_support::cosmetics_fixture::{
        activated_with_optional_cosmetics, cosmetics_test_packet,
    };
    use crate::spell::Vocation;
    use crate::spell::cast::{CharacterCastFacts, PlayerSpellState};
    use crate::spell::combat_batch::{AvatarState, OwnerCombatChange};

    fn store_with(
        definition: &oteryn_gameplay_foundation::foundation::condition::ConditionDefinition,
    ) -> Result<ConditionStore<String>, String> {
        use oteryn_gameplay_foundation::foundation::condition::{
            ApplicationFacts, ConditionSourceKind,
        };
        let root = oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes([4; 32]);
        let mut store = ConditionStore::default();
        store
            .apply(
                definition,
                Some("rune".to_owned()),
                ConditionSourceKind::SelfUse,
                &[],
                &ApplicationFacts {
                    now: 1,
                    base_speed: 220,
                    mana_shield_capacity: 0,
                    target_reentry_protected: false,
                    source_reentry_protected: false,
                    target_is_player: true,
                    decision_root: &root,
                    occurrence: oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes(
                        [5; 16],
                    ),
                },
            )
            .map_err(|error| format!("{error:?}"))?;
        Ok(store)
    }

    #[test]
    fn a_chameleon_shows_any_known_item_and_an_unknown_one_leaves_the_base_look()
    -> Result<(), String> {
        use oteryn_gameplay_domain::domain::condition::ConditionValues;
        use oteryn_gameplay_foundation::foundation::condition::ConditionDefinition;
        let mut world = [0; 16];
        world[6] = 0x70;
        world[8] = 0x80;
        world[15] = 42;
        let world = crate::foundation::WorldId::decode(&world).map_err(|e| format!("{e:?}"))?;
        let mut packet = cosmetics_test_packet();
        packet["authoring"]["document"]["content_revision"] = "content-1".into();
        let packet = serde_json::to_vec(&packet).map_err(|e| e.to_string())?;
        let (controller, _) = activated_with_optional_cosmetics(world, None, Some(&packet));
        let generation = controller.active().ok_or("active generation")?;
        let native = generation.native_gameplay().ok_or("native gameplay")?;
        let content = native.cosmetics().ok_or("cosmetics")?;
        let index = native.item_index().ok_or("Item index")?;
        // Gold coins have no row in the spell appearance registry.
        let known = "oteryn:item.tibia.i3031";
        let registry = native.spell_appearances().ok_or("appearances")?;
        assert!(registry.for_item(known, "definition-r1").is_none());
        let reference = index
            .definition_ref("Item", known, "definition-r1")
            .ok_or("Item reference")?
            .get();
        let rune = |key: &str| {
            ConditionDefinition::new(
                "spell.chameleon",
                0,
                ConditionValues::ItemOutfit {
                    duration_ms: 200_000,
                },
            )
            .and_then(|definition| definition.with_item_appearance(key, "definition-r1", [3; 32]))
            .ok_or("rune condition")
        };
        let shown = store_with(&rune(known)?)?;
        assert_eq!(
            shown_or_base(&shown, 2, content, generation),
            Some(wire::Look::Item {
                definition_ref: reference
            })
        );
        let unknown = store_with(&rune("oteryn:item.tibia.i65000")?)?;
        assert_eq!(shown_or_base(&unknown, 2, content, generation), None);
        Ok(())
    }

    #[test]
    fn a_cast_avatar_shows_its_pinned_outfit_to_observers() -> Result<(), String> {
        let mut world = [0; 16];
        world[6] = 0x70;
        world[8] = 0x80;
        world[15] = 42;
        let world = crate::foundation::WorldId::decode(&world).map_err(|e| format!("{e:?}"))?;
        let mut packet = cosmetics_test_packet();
        packet["authoring"]["document"]["content_revision"] = "content-1".into();
        let packet = serde_json::to_vec(&packet).map_err(|e| e.to_string())?;
        let (controller, _) = activated_with_optional_cosmetics(world, None, Some(&packet));
        let generation = controller.active().ok_or("active generation")?;
        let native = generation.native_gameplay().ok_or("native gameplay")?;
        let content = native.cosmetics().ok_or("cosmetics")?;
        let pinned = native
            .spell_appearances()
            .and_then(|registry| registry.for_look_type(1593))
            .ok_or("pinned Avatar appearance")?
            .selection();

        let mut state = PlayerSpellState::new(
            CharacterCastFacts {
                vocation: Vocation::Knight,
                level: 300,
                magic_level: 10,
                max_health: 1000,
                max_mana: 500,
                max_soul: 100,
            },
            0,
            0,
        )
        .ok_or("cast state")?;
        crate::spell::actor_conditions::apply_combat_change(
            &mut state,
            &OwnerCombatChange::Avatar(AvatarState {
                expires_ms: 15_000,
                outfit_look_type: 1593,
                incoming_reduction_percent: 5,
                critical_chance_percent: 100,
                critical_extra_percentage_points: 15,
            }),
            0,
        )
        .map_err(|e| format!("{e:?}"))?;
        let conditions = state.owned_conditions();
        assert!(
            conditions
                .displayed_temporary_appearance_at(1_000)
                .is_none()
        );

        assert_eq!(
            spell_temporary(conditions, 1_000, content, generation),
            Some(Some(wire::Look::Outfit {
                look_type: 1593,
                colours: pinned.colours,
                addons: pinned.addons,
            }))
        );
        assert_eq!(
            spell_temporary(conditions, 15_000_000, content, generation),
            Some(None)
        );
        Ok(())
    }
}
