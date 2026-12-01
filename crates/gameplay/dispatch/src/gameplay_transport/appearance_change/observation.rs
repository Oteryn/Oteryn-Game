//! Current owner observations. Visibility supplies the exact player identities to read.
use super::*;
use crate::domain::carrier_values::CarrierError;
use crate::gameplay_transport::paced_movement::special_movement::{
    SWIMMING_LOOK_TYPE, swimming_selection,
};
use oteryn_gameplay_foundation::foundation::condition::TemporaryDisplayedAppearance;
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
    /// A coherent projection requires another observation of the current inputs.
    Changed,
    /// A Character between a durable death and its respawn placement: its appearance state
    /// is fenced until the placement consumes the pending respawn. Not a lost observer.
    RespawnPending,
    Unavailable,
}

/// Why one attempt's durable read produced no value.
pub(super) enum ReadFailure {
    Durable(crate::durability::DurabilityError),
    Busy,
    Changed,
    RespawnPending,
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
    mut entities: Vec<wire::EntityRef>,
    periodic: bool,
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
        let mut failure = None;
        let observation = observe_once(
            admission,
            observer,
            session,
            empty_outfit,
            &entities,
            periodic,
            &mut failure,
        )
        .await;
        match failure {
            Some(ReadFailure::Durable(error)) => Err(error),
            Some(ReadFailure::Busy) => Ok(Err(ObservationError::HolderBusy)),
            Some(ReadFailure::Changed) => Ok(Err(ObservationError::Changed)),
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
        // Reserve priority while the preceding owner finishes. Start the
        // checkout budget only after the preceding runtime turn has drained.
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
                Ok(Err(ObservationError::HolderBusy | ObservationError::Changed)) => {
                    #[cfg(test)]
                    if matches!(result, Ok(Err(ObservationError::HolderBusy))) {
                        let _ = APPEARANCE_HOUSE_READ_BUSY.try_with(|busy| busy.notify_one());
                    }
                    if !retry.retries_changed_snapshot().await {
                        break result;
                    }
                }
                _ => break result,
            }
        }
    };
    result.map_err(|error| match error {
        crate::durability::DurabilityError::RootUnavailable => ObservationError::HolderBusy,
        _ => ObservationError::Unavailable,
    })?
}

async fn projection_lock<'a, T>(
    lock: &'a tokio::sync::Mutex<T>,
    periodic: bool,
    failure: &mut Option<ReadFailure>,
) -> Option<tokio::sync::MutexGuard<'a, T>> {
    if periodic {
        lock.try_lock()
            .map_err(|_| *failure = Some(ReadFailure::Busy))
            .ok()
    } else {
        Some(lock.lock().await)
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
        Err(CharacterAuthorityError::Unavailable(error)) => Err(error),
        Err(_) => Ok(None),
    }
}

async fn observe_once(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    observer: ExactActorRef,
    session: GameSessionId,
    empty_outfit: bool,
    entities: &[wire::EntityRef],
    periodic: bool,
    failure: &mut Option<ReadFailure>,
) -> Option<Observation> {
    let (context, content) = note_none(admission.appearance_context(), "content")?;
    let own_fence = read_result(
        observation_fence(admission, session, false).await,
        failure,
        "fence",
    )?;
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
    let (census, hirelings) = {
        let runtime = projection_lock(&admission.runtime, periodic, failure).await?;
        if !house::current_runtime_for_read(&runtime, observer, session, &own_fence, &content) {
            return note_none(None, "fence");
        }
        note_none(
            house::census(&runtime, observer, session),
            "visibility reason=census_unavailable",
        )?
    };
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
        let runtime = projection_lock(&admission.runtime, periodic, failure).await?;
        let states = projection_lock(&admission.states.spell_states, periodic, failure).await?;
        let now = admission.owner_now();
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
                let item = &note_none(
                    native.item_policy_for_source_id(note_none(
                        creature.state.object_look_type,
                        "content",
                    )?),
                    "content",
                )?
                .record()
                .production_definition;
                wire::Look::Item {
                    definition_ref: note_none(
                        note_none(native.item_index(), "content")?.definition_ref(
                            "Item",
                            &item.production_key,
                            &item.revision_ref,
                        ),
                        "content",
                    )?
                    .get(),
                }
            };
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
        // Visibility may contain many players. Use owned identities for
        // their durable reads so logout and movement can take the runtime turn.
        drop(states);
        drop(runtime);
        let observed = observation_fence(admission, target_session, true).await;
        if matches!(observed, Ok(None)) && target_session != session {
            skip_entity(&mut skipped, entity, "entity_left_census");
            continue;
        }
        let fence = read_result(observed, failure, "fence")?;
        if target_session == session && fence != own_fence {
            *failure = Some(ReadFailure::Changed);
            return None;
        }
        if fence.runtime_scope != own_fence.runtime_scope
            || fence.scope_ownership_generation != own_fence.scope_ownership_generation
        {
            return note_none(None, "fence");
        }
        let current = match house::read_state(admission, fence, content.earned_grant_keys()).await {
            // Another player between its durable death and the respawn placement has no
            // observable appearance yet: it gets no binding, as a hidden player does, and
            // the observer's projection is not lost to it.
            Ok(None) | Err(ReadFailure::RespawnPending) if target_session != session => {
                skipped.push(entity);
                continue;
            }
            result => read_state_result(result, failure)?,
        };
        // An intervening appearance revision invalidates this projection.
        let reread = match house::read_state(admission, fence, content.earned_grant_keys()).await {
            Ok(None) | Err(ReadFailure::RespawnPending) if target_session != session => {
                skipped.push(entity);
                continue;
            }
            result => read_state_result(result, failure)?,
        };
        if reread != current {
            *failure = Some(ReadFailure::Changed);
            return None;
        }
        #[cfg(test)]
        if let Ok(Some(barrier)) = APPEARANCE_PEER_READ.try_with(|(target, barrier)| {
            (*target == entity).then(|| std::sync::Arc::clone(barrier))
        }) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        let runtime = projection_lock(&admission.runtime, periodic, failure).await?;
        let states = projection_lock(&admission.states.spell_states, periodic, failure).await?;
        if !house::current_runtime_for_read(&runtime, observer, session, &own_fence, &content) {
            return note_none(None, "fence");
        }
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
        let now = admission.owner_now();
        if states.player_hidden_from(&runtime, observer, *actor, now) {
            skip_entity(&mut skipped, entity, "player_hidden");
            continue;
        }
        let now = now.get();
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
        let (base, selection_revision) = super::catalogue::base(&content, &current);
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
            *failure = Some(ReadFailure::Changed);
            return None;
        }
        let spell_value = spell.displayed_temporary_appearance_at(now);
        let owned_value = owned.displayed_temporary_appearance_at(now);
        if (spell
            .active_at(crate::domain::condition::ConflictKey::Outfit, now)
            .is_some()
            && spell_value.is_none())
            || (owned
                .active_at(crate::domain::condition::ConflictKey::Outfit, now)
                .is_some()
                && owned_value.is_none())
        {
            return note_none(None, "conditions");
        }
        let spell_look = note_none(
            temporary(
                spell_value,
                spell.outfit_at(now),
                &content,
                note_none(admission.active_generation, "content")?,
            ),
            "conditions",
        )?;
        let owned_look = note_none(
            temporary(
                owned_value,
                owned.outfit_at(now),
                &content,
                note_none(admission.active_generation, "content")?,
            ),
            "conditions",
        )?;
        if let (Some(a), Some(b)) = (&spell_look, &owned_look)
            && a != b
        {
            return note_none(None, "conditions");
        }
        // Crystal 201189f8 protocolgame.cpp:9233 and player.cpp:1383-1396: an
        // invisible player remains observable, but other players receive no outfit.
        if empty_outfit
            && target_session != session
            && (admission.states.staff_world.invisible(*actor)
                && admission.states.staff_world.group(observer) < 4
                || player.equipped_invisible()
                || spell.invisible_at(now)
                || owned.invisible_at(now))
        {
            look = wire::Look::EmptyOutfit;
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
    let runtime = projection_lock(&admission.runtime, periodic, failure).await?;
    if !house::current_runtime_for_read(&runtime, observer, session, &own_fence, &content) {
        return note_none(None, "fence");
    }
    Some(Observation {
        catalogue,
        bindings,
        skipped,
    })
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
            if look_type != SWIMMING_LOOK_TYPE || *selection != swimming_selection() {
                let registry = generation.native_gameplay()?.spell_appearances()?;
                let member = registry.for_selection(look_type, selection)?;
                if member.source_digest() != content.source_digest() {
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
            if item.artifact_digest() != content.source_digest() {
                return None;
            }
            generation
                .native_gameplay()?
                .spell_appearances()?
                .for_item(item.definition_key(), item.revision_ref())?;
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
