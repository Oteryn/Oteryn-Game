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
    /// A Character between a durable death and its respawn placement: its appearance state
    /// is fenced until the placement consumes the pending respawn. Not a lost observer.
    RespawnPending,
    Unavailable,
}

/// Why one attempt's durable read produced no value.
pub(super) enum ReadFailure {
    Durable(crate::durability::DurabilityError),
    HouseAccessBusy,
    ProjectionBusy,
    RevisionChanged,
    RespawnPending,
}

impl ReadFailure {
    pub(super) fn retryable(&self) -> bool {
        use crate::durability::{DurabilityError, SqlxFailureClass};
        matches!(self,
            Self::Durable(DurabilityError::RootUnavailable
                | DurabilityError::Database(SqlxFailureClass::RetryableStatement)))
    }
}

pub(in crate::gameplay_transport) async fn observe(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    observer: ExactActorRef,
    session: GameSessionId,
    empty_outfit: bool,
    entities: Vec<wire::EntityRef>,
) -> Option<Observation> {
    // An initial snapshot has no prior projection to preserve. Give brief
    // contention a chance to clear before reporting an unavailable snapshot.
    let retry = AdmissionRetryBudget::for_command(admission.root);
    loop {
        match observe_result(admission, observer, session, empty_outfit, entities.clone()).await {
            Err(ObservationError::HolderBusy)
                if retry.retries_unavailable(AdmissionRefusal::Unavailable).await => {}
            result => return result.ok(),
        }
    }
}

pub(in crate::gameplay_transport) async fn observe_result(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    observer: ExactActorRef,
    session: GameSessionId,
    empty_outfit: bool,
    mut entities: Vec<wire::EntityRef>,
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
    let _foreground = admission.root.foreground_demand().map_err(|_| {
        operator_event("event=appearance_observation_failed class=fence");
        ObservationError::Unavailable
    })?;
    {
        // Monster profiles hold both guards while using the durable holder. Wait
        // for that existing owner before starting the command's one-second retry
        // window; the foreground demand prevents a new profile from overtaking us.
        let _runtime = admission.runtime.lock().await;
        let _states = admission.states.spell_states.lock().await;
    }
    let retry = AdmissionRetryBudget::for_command(admission.root);
    retry
        .retry_durability("appearance_observation", async || {
            let mut failure = None;
            let mut observation =
                observe_once(admission, observer, session, empty_outfit, &entities, &mut failure)
                    .await;
            if matches!(failure, Some(ReadFailure::RevisionChanged)) {
                failure = None;
                observation =
                    observe_once(admission, observer, session, empty_outfit, &entities, &mut failure)
                        .await;
            }
            // All runtime/spell guards belong to observe_once and have dropped
            // before retry_durability can wait for the holder. Its durable reads
            // acquire with try_issue_root/try_issue_semantic_pass, never a wait.
            match failure {
                Some(ReadFailure::HouseAccessBusy | ReadFailure::ProjectionBusy | ReadFailure::RevisionChanged) =>
                    Ok(Err(ObservationError::HolderBusy)),
                Some(error) if error.retryable() => Err(crate::durability::DurabilityError::RootUnavailable),
                Some(ReadFailure::Durable(error)) => Err(error),
                Some(ReadFailure::RespawnPending) => Ok(Err(ObservationError::RespawnPending)),
                None => Ok(observation.ok_or(ObservationError::Unavailable)),
            }
        })
        .await
        .map_err(|error| match error {
            crate::durability::DurabilityError::RootUnavailable => ObservationError::HolderBusy,
            _ => ObservationError::Unavailable,
        })?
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

async fn observe_once(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    observer: ExactActorRef,
    session: GameSessionId,
    empty_outfit: bool,
    entities: &[wire::EntityRef],
    failure: &mut Option<ReadFailure>,
) -> Option<Observation> {
    let (context, content) = note_none(admission.appearance_context(), "content")?;
    #[cfg(test)]
    super::super::character_gameplay_fence::test_pause::after_appearance_read(
        super::super::character_gameplay_fence::test_pause::Read::AppearanceCapture,
        session,
    ).await;
    let (in_house, captured) = {
        let runtime = admission.runtime.lock().await;
        let Ok(states) = admission.states.spell_states.try_lock() else {
            *failure = Some(ReadFailure::ProjectionBusy);
            return None;
        };
        let in_house = runtime.house_actor_state(observer, session).is_ok();
        let now = admission.owner_now();
        let (census, _) = note_none(house::census(&runtime, observer, session), "visibility reason=census_unavailable")?;
        let players: Vec<_> = census.into_iter().filter_map(|(actor, session)| {
            let session = session?;
            let entity = wire::EntityRef {
                identity: actor.placement_identity(),
                generation: actor.actor_local_generation(),
            };
            entities.binary_search(&entity).ok()?;
            if states.player_hidden_from(&runtime, observer, actor, now) {
                return None;
            }
            Some((entity, actor, session, runtime.house_actor_state(actor, session).is_ok()))
        }).collect();
        (in_house, players)
    };
    let own_fence = read_result(
        super::super::character_gameplay_fence::observe(admission, session, false).await,
        failure,
        "fence",
    )?;
    let own = read_state_result(
        house::read_state(admission, own_fence, content.earned_grant_keys(), in_house).await,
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

    let mut appearances = BTreeMap::new();
    for (entity, actor, target, house_custody) in captured {
        let resolved = super::super::character_gameplay_fence::observe(admission, target, true).await;
        if target != session && matches!(resolved, Ok(None)) {
            continue;
        }
        let fence = read_result(resolved, failure, "fence")?;
        if target == session && fence != own_fence {
            if fence.item_fence() == own_fence.item_fence() {
                *failure = Some(ReadFailure::RevisionChanged);
                return None;
            }
            return note_none(None, "fence");
        }
        if fence.runtime_scope != own_fence.runtime_scope
            || fence.scope_ownership_generation != own_fence.scope_ownership_generation
        {
            continue;
        }
        let read = house::read_state(admission, fence, content.earned_grant_keys(), house_custody).await;
        #[cfg(test)]
        super::super::character_gameplay_fence::test_pause::after_appearance_read(
            super::super::character_gameplay_fence::test_pause::Read::Appearance,
            target,
        ).await;
        let current = match read {
            Ok(None) | Err(ReadFailure::RespawnPending) if target != session => continue,
            result => read_state_result(result, failure)?,
        };
        let reread = house::read_state(admission, fence, content.earned_grant_keys(), house_custody).await;
        #[cfg(test)]
        super::super::character_gameplay_fence::test_pause::after_appearance_read(
            super::super::character_gameplay_fence::test_pause::Read::AppearanceReread,
            target,
        ).await;
        let reread = match reread {
            Ok(None) | Err(ReadFailure::RespawnPending) if target != session => continue,
            result => read_state_result(result, failure)?,
        };
        if reread != current || (target == session && reread != own) {
            *failure = Some(ReadFailure::RevisionChanged);
            return None;
        }
        appearances.insert(entity, (actor, target, house_custody, fence, reread));
    }

    #[cfg(test)]
    super::super::character_gameplay_fence::test_pause::after_appearance_read(
        super::super::character_gameplay_fence::test_pause::Read::AppearancePublication,
        session,
    ).await;
    let runtime = admission.runtime.lock().await;
    let Ok(states) = admission.states.spell_states.try_lock() else {
        *failure = Some(ReadFailure::ProjectionBusy);
        return None;
    };
    if !house::current_runtime_for_read(&runtime, observer, session, &own_fence, &content)
        || runtime.house_actor_state(observer, session).is_ok() != in_house
        || !super::super::character_gameplay_fence::current_activity_connection(admission, observer, &own_fence.item_fence())
    {
        return note_none(None, "fence");
    }
    let (census, hirelings) = note_none(
        house::census(&runtime, observer, session),
        "visibility reason=census_unavailable",
    )?;
    let mut bindings = Vec::new();
    let mut skipped = Vec::new();
    let now = admission.owner_now().get();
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
                owner_time_us: now,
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
        if states.player_hidden_from(
            &runtime,
            observer,
            *actor,
            oteryn_simulation_determinism::SemanticTimeMicros::from_micros(now),
        ) {
            skip_entity(&mut skipped, entity, "player_no_longer_visible");
            continue;
        }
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
                wire::Look::Item {
                    definition_ref: note_none(
                        native.object_look_item_ref(source_id),
                        "content reason=object_look_item_ref",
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
        let Some((read_actor, read_session, in_house, fence, current)) = appearances.get(&entity) else {
            if target_session == session {
                return note_none(None, "fence reason=observer_missing_appearance");
            }
            skip_entity(&mut skipped, entity, "player_appearance_unavailable");
            continue;
        };
        let lease_current = if *in_house {
            runtime.house_actor_state(*actor, target_session)
                .is_ok_and(|state| state.scope == fence.runtime_scope
                    && state.generation == fence.scope_ownership_generation
                    && state.lease.generation() == fence.character_lease_generation
                    && state.lease.character_id().as_bytes() == fence.character_id.as_bytes())
        } else {
            runtime.bound_attacker_lease(*actor, target_session)
                .is_ok_and(|lease| lease.generation() == fence.character_lease_generation
                    && lease.character_id().as_bytes() == fence.character_id.as_bytes())
        };
        if *read_actor != *actor || *read_session != target_session || !lease_current
            || runtime.house_actor_state(*actor, target_session).is_ok() != *in_house
            || !super::super::character_gameplay_fence::current_activity_connection(admission, *actor, &fence.item_fence())
        {
            if target_session == session {
                return note_none(None, "fence reason=observer_custody_changed");
            }
            skip_entity(&mut skipped, entity, "player_custody_changed");
            continue;
        }
        let player = if *in_house {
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
        let owned = if *in_house {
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
            return note_none(None, "conditions");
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
            if selection.colours.iter().any(|c| *c >= content.palette_size()) {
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
