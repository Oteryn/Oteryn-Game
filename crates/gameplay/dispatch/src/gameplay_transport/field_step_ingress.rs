//! A field is inspected once for an actual STEP destination. Periodic standing
//! reads only pause existing DOT; they never install or refresh an entry condition.
use super::super::ComposedFreshAdmission;
use super::ChannelSpellStates;
use crate::gameplay_transport::paced_movement::MovementWitness;

#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static FIELD_STEP_BEFORE_RESUME:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
    pub(in crate::gameplay_transport) static FIELD_STEP_READ:
        std::cell::Cell<Option<(std::sync::Arc<tokio::sync::Notify>, std::sync::Arc<tokio::sync::Notify>)>>;
}
use crate::content::{ReferenceItemField, ReferenceItemType};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::spell_item_transaction::StandingTileRead;
use crate::foundation::{
    ChannelRuntimeV1, ExactActorRef, GameSessionId, GameSessionState, MovementLocalPosition,
    MovementPositionSnapshot,
};
use crate::movement::{CardinalStep, MovementError};
use crate::spell::cast::PlayerSpellState;
use oteryn_gameplay_durability::durability::native_world_items::SpellGroundTarget;

fn atrad_fire() -> MovementLocalPosition {
    let (x, y, floor) = CONTACT.atrad;
    MovementLocalPosition { x, y, floor }
}

fn environment_contact(
    source: &crate::content::native_gameplay::NativeGameplayState,
    recipe: &crate::content::field_condition::QualifiedFieldCondition,
    external_id: &str,
    identity: &str,
) -> Option<super::NonPlayerFieldContact> {
    let definition = oteryn_gameplay_foundation::foundation::condition::ConditionDefinition::new(
        &format!("native.field.i{external_id}"),
        1,
        recipe.condition_values().ok()??,
    )?;
    Some(super::NonPlayerFieldContact {
        origin: super::NonPlayerFieldOrigin::Environment,
        source: format!("environment:field:{identity}"),
        definition,
        element: recipe.element().ok()?,
        content: source.source_digest(),
    })
}

/// Bundle base placements have no durable Ground receipt. Qualify the fixed field
/// from the visible, top-level stack of the current bundle and its pinned Item profile.
pub(in crate::gameplay_transport) fn bundle_environment_contact(
    cells: &crate::content::NativeEntryMovementCells,
    runtime: &ChannelRuntimeV1,
    source: &crate::content::native_gameplay::NativeGameplayState,
    destination: MovementLocalPosition,
) -> Option<super::NonPlayerFieldContact> {
    use crate::content::native_cell_lookup::NativeMovementCollisionIndex;
    use crate::map::boot::BundleCollisionIndexExt;
    use crate::map::view::{EntrySource, compose_tile};
    use oteryn_protocol_oteryn::world_map::MapDefinition;

    let NativeMovementCollisionIndex::Bundle(index) = cells.index() else {
        return None;
    };
    if source.source_digest() != runtime.content_pin().server_artifact_digest() {
        return None;
    }
    let map = index.map();
    let pos = crate::content::bundle_spell_tiles::tile_pos(crate::content::LogicalCell {
        x: destination.x,
        y: destination.y,
        z: destination.floor.into(),
    })?;
    if map.zone_flags(pos)?.1 {
        return None;
    }
    // Atrad's hideout uses the permanent fire from the native base map.
    let field = if destination == atrad_fire() {
        CONTACT.fire
    } else {
        CONTACT.environment_energy_field
    };
    let external_id = field.strip_prefix("oteryn:item.tibia.i")?;
    let index = source.item_index()?;
    let revision = index.revision(field)?;
    let definition_ref = index.definition_ref("Item", field, revision)?;
    let tile = compose_tile(&map.overlay, &map.facts, pos).ok()??;
    let placement = tile.entries.iter().find_map(|entry| match entry.source {
        EntrySource::Base {
            placement_key,
            movable: false,
            ..
        } if entry.facts.definition == MapDefinition::Item(definition_ref) => Some(placement_key),
        _ => None,
    })?;
    let policy = source.item_policy(field, revision)?;
    environment_contact(
        source,
        policy.record().attributes.field_condition.as_ref()?,
        external_id,
        &format!("bundle:{placement}"),
    )
}

/// Detached read evidence grants no movement or damage authority. The private
/// constructor binds actual origin, source destination and predecessor owner.
struct StepIngressRead<'read, 'holder> {
    actor: ExactActorRef,
    session: GameSessionId,
    direction: CardinalStep,
    origin: MovementPositionSnapshot,
    destination: MovementLocalPosition,
    before: Option<PlayerSpellState>,
    read: &'read StandingTileRead,
    world:
        Option<&'read crate::durability::spell_field_policy::WorldFieldPolicyRead<'read, 'holder>>,
    creator: Option<CurrentFieldCreator>,
    player_fields_current: bool,
    now_us: u64,
}
struct CurrentFieldCreator {
    actor: ExactActorRef,
    session: GameSessionId,
    lease: u64,
    level: u32,
}

impl StepIngressRead<'_, '_> {
    /// Called before any physical write, under the same actual owner locks as
    /// the STEP. All fallible field checks finish before movement admission.
    #[allow(
        clippy::too_many_arguments,
        reason = "the owner turn binds every independently resolved fact explicitly"
    )]
    fn validate_current(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        room: &crate::content::QualifiedNativeEntryRoom,
        source: &crate::content::native_gameplay::NativeGameplayState,
        actor: ExactActorRef,
        session: GameSessionId,
        direction: CardinalStep,
        prepared: Option<&crate::movement::source_floor_change::PreparedCurrentSourceStep<'_>>,
        blocking: &dyn crate::map::floor::CellBlocker,
    ) -> Result<
        (
            Option<super::NonPlayerFieldContact>,
            Option<super::player_field::PlayerFieldContact>,
        ),
        MovementError,
    > {
        let fence = self.read.fence();
        if actor != self.actor
            || !self.player_fields_current
            || session != self.session
            || direction != self.direction
            || runtime
                .read_actor_position(actor)
                .map_err(MovementError::Actor)?
                != self.origin
            || self.origin.context() != runtime.pinned_movement_context()
            || states.get(runtime, actor, session) != self.before.as_ref()
            || states.has_pending_spell_commit(actor, session)
            || !runtime.player_step_allowed(actor, session, direction.delta())
            || fence.game_session_id != session
            || fence.runtime_scope != runtime.binding().runtime_scope()
            || fence.scope_ownership_generation != runtime.binding().scope_generation()
            || self.read.content_digest() != runtime.content_pin().server_artifact_digest()
            || source.source_digest() != self.read.content_digest()
            || if let Some(prepared) = prepared {
                prepared.validate_current(runtime)?;
                prepared.destination() != self.destination
            } else {
                destination(
                    runtime,
                    room.movement_cells(),
                    actor,
                    session,
                    self.origin,
                    direction,
                    blocking,
                )? != self.destination
            }
            || SpellGroundTarget::for_native_tile_read(room, runtime, self.destination)
                .map_err(|_| MovementError::NotQualified)?
                != *self.read.target()
        {
            return Err(MovementError::NotQualified);
        }
        // SQL rows are the actual ordered destination items. An expired row is
        // not silently erased here: only the durable expiry writer may remove it.
        let mut first_magic_field = true;
        let mut non_player_contact = None;
        let mut player_contact = None;
        for item in self.read.items() {
            if item.blocks_movement {
                return Err(MovementError::Blocked);
            }
            let policy = source
                .item_policy(
                    &item.definition.production_key,
                    &item.definition.revision_ref,
                )
                .ok_or(MovementError::NotQualified)?;
            let record = policy.record();
            let ReferenceItemField::Known(classification) = &record.semantics.classification else {
                return Err(MovementError::NotQualified);
            };
            match classification.item_type {
                ReferenceItemField::Known(ReferenceItemType::MagicField) => {
                    if !first_magic_field {
                        continue;
                    }
                    first_magic_field = false;
                    // Mutable door/item stacks need spell tile facts only when
                    // an actual field consumes their protection-zone metadata.
                    let tile = if let Some(prepared) = prepared {
                        std::borrow::Cow::Borrowed(
                            prepared
                                .tile(self.destination)
                                .ok_or(MovementError::NotQualified)?,
                        )
                    } else {
                        room.movement_cells()
                            .spell_tiles()
                            .lookup(
                                room.movement_cells().scope(),
                                crate::content::LogicalCell {
                                    x: self.destination.x,
                                    y: self.destination.y,
                                    z: i32::from(self.destination.floor),
                                },
                            )
                            .map_err(|_| MovementError::NotQualified)?
                    };
                    let recipe = record
                        .attributes
                        .field_condition
                        .as_ref()
                        .ok_or(MovementError::NotQualified)?;
                    let values = recipe
                        .condition_values()
                        .map_err(|_| MovementError::NotQualified)?;
                    if (item.native_map_origin || item.environment_field_origin)
                        && (item.field_origin.is_some() || item.creature_field_origin.is_some())
                    {
                        return Err(MovementError::NotQualified);
                    }
                    // Receipt joins prove this exact native or scripted field; an
                    // absent caster alone cannot bypass player-field policy.
                    let environmental = match item.definition.production_key.as_str() {
                        key if key == CONTACT.environment_energy_field => item.native_map_origin || item.environment_field_origin,
                        key => item.environment_field_origin
                            && crate::content::bosses::activity_template::herald::HeraldFireFieldAttack::FIRE_ITEMS.contains(&key),
                    };
                    if values.is_some() && !tile.flags().protection_zone && environmental {
                        non_player_contact = Some(
                            environment_contact(
                                source,
                                recipe,
                                &record.production_binding.external_id,
                                &super::hex(&item.item_instance_id),
                            )
                            .ok_or(MovementError::NotQualified)?,
                        );
                        continue;
                    }
                    if let Some(values) = values
                        && !tile.flags().protection_zone
                        && let Some(historical) = &item.creature_field_origin
                    {
                        if !historical.matches_current_content(runtime, source)
                            || historical.item_instance != item.item_instance_id
                            || historical.item_key != item.definition.production_key
                            || historical.item_revision != item.definition.revision_ref
                            || historical.created_at_unix_ms > self.read.observed_at_unix_ms()
                            || item.field_origin.is_some()
                        {
                            return Err(MovementError::NotQualified);
                        }
                        let element = recipe.element().map_err(|_| MovementError::NotQualified)?;
                        let definition = oteryn_gameplay_foundation::foundation::condition::ConditionDefinition::new(
                            &format!(
                                "native.field.{}",
                                historical
                                    .item_key
                                    .strip_prefix("oteryn:item.tibia.")
                                    .ok_or(MovementError::NotQualified)?
                            ),
                            1,
                            values,
                        )
                        .ok_or(MovementError::NotQualified)?;
                        non_player_contact = Some(super::NonPlayerFieldContact {
                            origin: super::NonPlayerFieldOrigin::Creature,
                            source: historical
                                .condition_source_key()
                                .ok_or(MovementError::NotQualified)?,
                            definition,
                            element,
                            content: source.source_digest(),
                        });
                        continue;
                    }
                    if values.is_some() && !tile.flags().protection_zone {
                        // Safe field identities remain harmless to players after
                        // their caster leaves. Historical ownership is not a
                        // requirement for crossing a non-damaging field.
                        if item.field_origin.as_ref().is_some_and(|origin| {
                            CONTACT.safe.contains(&origin.source_item_key.as_str())
                        }) {
                            continue;
                        }
                        // A current player owns this field, so source onStepInField
                        // attaches that owner in a NoPvP tile; canDoCombat rejects
                        // the initial hit. Other ordered rows still need inspection.
                        if item.field_origin.is_some() && tile.no_pvp_zone() == Some(true) {
                            continue;
                        }
                        let creator = self.creator.as_ref();
                        let world = self.world.ok_or(MovementError::NotQualified)?;
                        if world.world() != runtime.binding().world_id() {
                            return Err(MovementError::NotQualified);
                        }
                        let target = self.before.as_ref().ok_or(MovementError::NotQualified)?;
                        let protected = creator
                            .is_some_and(|creator| creator.level < world.protection_level())
                            || target.character_facts().level < world.protection_level();
                        if protected {
                            // Source isProtected rejects before combat flags,
                            // equipment absorption or initial HP application.
                            continue;
                        }
                        // PVP-0 §6.4: a `pvp_zone` tile grants nothing until ARENA-0, so a
                        // NoPvP World keeps no field-only exception.
                        if world.mode()
                            == crate::durability::spell_field_policy::FieldWorldType::NoPvp
                        {
                            continue;
                        }
                        let origin = item
                            .field_origin
                            .as_ref()
                            .ok_or(MovementError::NotQualified)?;
                        let age = self
                            .read
                            .observed_at_unix_ms()
                            .checked_sub(origin.created_at_unix_ms)
                            .filter(|v| *v >= 0)
                            .ok_or(MovementError::NotQualified)?;
                        let history = if let Some(creator) = creator {
                            target
                                .source_field_attack_history(
                                    creator.actor,
                                    creator.session,
                                    creator.lease,
                                    self.now_us,
                                    world.in_fight_ms(),
                                )
                                .ok_or(MovementError::NotQualified)?
                        } else {
                            false
                        };
                        let source_attaches_player_owner = creator.is_some()
                            && (world.mode()
                                == crate::durability::spell_field_policy::FieldWorldType::NoPvp
                                || age <= 5000
                                || history);
                        player_contact=Some(super::player_field::PlayerFieldContact{
                            origin:origin.clone(),item:item.item_instance_id,
                            attributed:source_attaches_player_owner,
                            definition:oteryn_gameplay_foundation::foundation::condition::ConditionDefinition::new(
                                &format!("native.field.{}",record.production_binding.external_id),1,values.ok_or(MovementError::NotQualified)?).ok_or(MovementError::NotQualified)?,
                            element:recipe.element().map_err(|_|MovementError::NotQualified)?,
                        });
                        continue;
                    }
                    // The accepted current PZ condition owner refuses harmful
                    // initial application, so no DOT instance or HP mutation is
                    // installed. A recipe with zero ticks likewise has no effect.
                    continue;
                }
                ReferenceItemField::Known(_) | ReferenceItemField::NotApplicable => {}
                ReferenceItemField::Unknown | ReferenceItemField::Conflict => {
                    return Err(MovementError::NotQualified);
                }
            }
        }
        if first_magic_field
            || (player_contact.is_none()
                && non_player_contact.is_none()
                && self.destination == atrad_fire())
        {
            non_player_contact = bundle_environment_contact(
                room.movement_cells(),
                runtime,
                source,
                self.destination,
            );
        }
        Ok((non_player_contact, player_contact))
    }
}
#[allow(clippy::too_many_arguments)]
pub(in crate::gameplay_transport) fn destination(
    runtime: &ChannelRuntimeV1,
    cells: &crate::content::NativeEntryMovementCells,
    actor: ExactActorRef,
    session: GameSessionId,
    origin: MovementPositionSnapshot,
    direction: CardinalStep,
    blocking: &dyn crate::map::floor::CellBlocker,
) -> Result<MovementLocalPosition, MovementError> {
    if crate::map::floor::table_of(cells).is_some() {
        return Ok(crate::map::floor::prepare_bundle_step(
            runtime, cells, actor, session, origin, direction, false, blocking,
        )?
        .destination());
    }
    if crate::movement::source_floor_change::is_source_profile(cells) {
        return Ok(crate::movement::source_floor_change::prepare_source_step(
            runtime, cells, actor, session, origin, direction,
        )?
        .destination());
    }
    let p = origin.position();
    let (dx, dy) = direction.delta();
    Ok(MovementLocalPosition {
        x: p.x
            .checked_add(dx)
            .ok_or(MovementError::CoordinateOverflow)?,
        y: p.y
            .checked_add(dy)
            .ok_or(MovementError::CoordinateOverflow)?,
        floor: p.floor,
    })
}
pub(in crate::gameplay_transport) struct FieldStepTurn<'owner> {
    pub permit: crate::durability::spell_owner_commit::SpellLanePermit,
    pub runtime: tokio::sync::MutexGuard<'owner, ChannelRuntimeV1>,
    pub states: tokio::sync::MutexGuard<'owner, ChannelSpellStates>,
    pub objects: Option<tokio::sync::MutexGuard<'owner, crate::world_runtime::LocalObjectRuntime>>,
}

impl FieldStepTurn<'_> {
    pub(in crate::gameplay_transport) fn try_resume<'owner>(
        owner: &'owner ComposedFreshAdmission<'_, '_, '_>,
        lane: &crate::durability::spell_owner_commit::SpellLaneReadFence,
        object_revision: Option<u64>,
    ) -> Result<FieldStepTurn<'owner>, crate::durability::DurabilityError> {
        use crate::durability::DurabilityError::Unavailable;
        let permit = owner.spell_lane.try_resume_read(lane).ok_or(Unavailable)?;
        Self::bind(owner, permit, object_revision)
    }

    fn bind<'owner>(
        owner: &'owner ComposedFreshAdmission<'_, '_, '_>,
        permit: crate::durability::spell_owner_commit::SpellLanePermit,
        object_revision: Option<u64>,
    ) -> Result<FieldStepTurn<'owner>, crate::durability::DurabilityError> {
        use crate::durability::DurabilityError::Unavailable;
        let runtime = owner.runtime.try_lock().map_err(|_| Unavailable)?;
        let states = owner
            .states
            .spell_states
            .try_lock()
            .map_err(|_| Unavailable)?;
        let objects = if let Some(revision) = object_revision {
            let objects = owner.door.try_lock().map_err(|_| Unavailable)?;
            if objects.revision() != revision {
                return Err(Unavailable);
            }
            Some(objects)
        } else {
            None
        };
        Ok(FieldStepTurn {
            permit,
            runtime,
            states,
            objects,
        })
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// A bypassed field read still returns its checked-out holder observably
    /// before a subsequent movement callback acquires current authority.
    pub(in crate::gameplay_transport) async fn return_unused_field_step_pass(
        pass: Result<
            crate::durability::IssuedSemanticPass,
            crate::gameplay_transport::connection::AdmissionRefusal,
        >,
    ) -> Result<(), MovementError> {
        if let Ok(pass) = pass {
            pass.run(|_, _| Box::pin(async { Ok(()) }))
                .await
                .map_err(|_| MovementError::NotQualified)?;
        }
        Ok(())
    }

    /// Acquire before taking either Channel guard; only checkout is retryable.
    pub(in crate::gameplay_transport) fn checkout_field_step_pass(
        &self,
    ) -> crate::durability::CheckoutResult<crate::durability::IssuedSemanticPass> {
        self.root.checkout_semantic_pass()
    }

    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn acquire_field_step_pass(
        &self,
    ) -> Result<
        crate::durability::IssuedSemanticPass,
        crate::gameplay_transport::connection::AdmissionRefusal,
    > {
        super::super::AdmissionRetryBudget::for_command(self.root)
            .retry_unavailable(async || {
                use crate::durability::CheckoutOutcome;
                use crate::gameplay_transport::connection::AdmissionRefusal;
                match self.checkout_field_step_pass().checkout_outcome() {
                    CheckoutOutcome::Acquired(pass) => Ok(pass),
                    CheckoutOutcome::Busy(_) => Err(AdmissionRefusal::Unavailable),
                    CheckoutOutcome::Failed(error) => {
                        crate::gameplay_transport::report_checkout_failure(&error);
                        Err(AdmissionRefusal::Rejected)
                    }
                }
            })
            .await
    }

    #[cfg(test)]
    #[allow(
        clippy::too_many_arguments,
        reason = "preserves the field-only test entry point"
    )]
    pub(in crate::gameplay_transport) async fn step_with_field_ingress<'owner>(
        &'owner self,
        turn: &mut Option<FieldStepTurn<'owner>>,
        pass: Result<
            crate::durability::IssuedSemanticPass,
            crate::gameplay_transport::connection::AdmissionRefusal,
        >,
        actor: ExactActorRef,
        session: GameSessionId,
        now_us: u64,
        direction: CardinalStep,
        blocking: &dyn crate::map::floor::CellBlocker,
        equipment_delta: Option<i32>,
        witness: Option<MovementWitness>,
    ) -> super::actor_movement::StepInChannel {
        self.step_with_field_publication(
            turn,
            pass,
            actor,
            session,
            now_us,
            direction,
            blocking,
            equipment_delta,
            witness,
            None,
        )
        .await
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "preserves the qualified STEP inputs"
    )]
    pub(in crate::gameplay_transport) async fn step_without_field_ingress(
        &self,
        turn: &mut FieldStepTurn<'_>,
        pass: Option<crate::durability::IssuedSemanticPass>,
        actor: ExactActorRef,
        session: GameSessionId,
        now_us: u64,
        direction: CardinalStep,
        blocking: &dyn crate::map::floor::CellBlocker,
        equipment_delta: Option<i32>,
        mut publication: Option<
            &mut crate::gameplay_transport::paced_movement::StepPublication<'_>,
        >,
    ) -> super::actor_movement::StepInChannel {
        use super::super::paced_movement::special_movement::{
            publish_snow_departures, snow_departures,
        };
        let FieldStepTurn {
            permit,
            runtime,
            states,
            ..
        } = turn;
        if let Some(publication) = publication.as_ref() {
            publication.reserve(self, runtime, states)?;
        }
        let mut publish = |runtime: &mut ChannelRuntimeV1,
                           states: &mut ChannelSpellStates,
                           (step, duration)| {
            if let Some(publication) = publication.as_mut() {
                publication.stage(self, runtime, states, step, duration, false);
                let _ =
                    super::super::spite_step::stage(self, runtime, states, actor, session, step);
            }
        };
        let origin = runtime
            .read_actor_position(actor)
            .map_err(MovementError::Actor)?;
        if let Some(map) = self.bundle_map() {
            let snow = snow_departures(map, actor, session, origin, now_us)?;
            if !snow.is_empty() {
                if map.overlay.runtime_scope() != runtime.binding().runtime_scope() {
                    return Err(MovementError::ScopeMismatch);
                }
                let step = super::actor_movement::prepare_bundle_player_step(
                    runtime,
                    states,
                    self.movement_cells(),
                    actor,
                    session,
                    now_us,
                    direction,
                    blocking,
                    equipment_delta,
                    &|| self.owner_now().get(),
                )?;
                if step.proof().destination() != origin.position() {
                    let pass = pass.ok_or(MovementError::NotQualified)?;
                    let pin = runtime.content_pin().server_artifact_digest();
                    let step = step.stage(runtime)?;
                    let mut outcome = None;
                    self.commit_snowbunny_departure(
                        pass,
                        permit,
                        session,
                        actor,
                        pin,
                        &snow,
                        || {
                            let (runtime, result) = step.publish(states, actor, session);
                            outcome = Some(result);
                            publish_snow_departures(states, map, now_us, &snow);
                            publish(runtime, states, result);
                        },
                    )
                    .await;
                    return outcome.ok_or(MovementError::NotQualified);
                }
            }
        }
        drop(pass);
        let cells = self.movement_cells();
        let contact = self
            .active_generation
            .and_then(|active| active.native_gameplay())
            .and_then(|source| {
                let to = destination(runtime, cells, actor, session, origin, direction, blocking)
                    .ok()?;
                bundle_environment_contact(cells, runtime, source, to)
            });
        let result = states.step_with_non_player_field_contact(
            runtime,
            cells,
            actor,
            session,
            now_us,
            direction,
            blocking,
            equipment_delta,
            None,
            contact,
            &|| self.owner_now().get(),
        )?;
        publish(runtime, states, result);
        Ok(result)
    }

    /// Capture the physical predecessor, return the Channel guards during the
    /// SQL read, and resume only if the same lane and actor still qualify.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::gameplay_transport) async fn step_with_field_publication<'owner>(
        &'owner self,
        turn: &mut Option<FieldStepTurn<'owner>>,
        pass: Result<
            crate::durability::IssuedSemanticPass,
            crate::gameplay_transport::connection::AdmissionRefusal,
        >,
        actor: ExactActorRef,
        session: GameSessionId,
        now_us: u64,
        direction: CardinalStep,
        blocking: &dyn crate::map::floor::CellBlocker,
        equipment_delta: Option<i32>,
        witness: Option<MovementWitness>,
        step_publication: Option<
            &mut crate::gameplay_transport::paced_movement::StepPublication<'_>,
        >,
    ) -> super::actor_movement::StepInChannel {
        let fail = || Err(MovementError::NotQualified);
        let Some(current) = turn.as_mut() else {
            return fail();
        };
        let FieldStepTurn {
            runtime, states, ..
        } = current;
        let source = self
            .active_generation
            .and_then(|active| active.native_gameplay());
        let Ok(origin) = runtime.read_actor_position(actor) else {
            return fail();
        };
        // Preserve original accepted entry movement without inventing an empty
        // field owner. Field casts cannot qualify against its absent metadata.
        let source_profile =
            crate::movement::source_floor_change::is_source_profile(self.movement_cells());
        if source.is_none()
            || (!source_profile
                && matches!(
                    self.movement_cells().spell_tiles().lookup(
                        self.movement_cells().scope(),
                        crate::content::LogicalCell {
                            x: origin.position().x,
                            y: origin.position().y,
                            z: i32::from(origin.position().floor)
                        }
                    ),
                    Err(crate::content::SpellTileLookupError::Unknown)
                ))
        {
            return self
                .step_without_field_ingress(
                    current,
                    pass.ok(),
                    actor,
                    session,
                    now_us,
                    direction,
                    blocking,
                    equipment_delta,
                    step_publication,
                )
                .await;
        }
        let (Some(source), Some(room)) = (source, self.rooms().gate_field_step_ingress()) else {
            return fail();
        };
        if source.source_digest() != runtime.content_pin().server_artifact_digest()
            || states.has_pending_spell_commit(actor, session)
        {
            return fail();
        }
        let before = states.get(runtime, actor, session).cloned();
        let pz_blocked =
            super::super::pvp_live::pz_blocked(states, actor, session, self.owner_now());
        let pass = match pass {
            Ok(pass) => pass,
            Err(crate::gameplay_transport::connection::AdmissionRefusal::Unavailable) => {
                super::super::operator_event("event=step_rejected_holder_busy");
                return fail();
            }
            Err(_) => return fail(),
        };
        let Ok(step) = crate::durability::spell_item_transaction::PlayerStepRead::capture(
            runtime, actor, session,
        ) else {
            return fail();
        };
        let planned_destination = if source_profile {
            None
        } else {
            match destination(
                runtime,
                self.movement_cells(),
                actor,
                session,
                origin,
                direction,
                blocking,
            ) {
                Ok(at) => Some(at),
                Err(error) => {
                    // A closed raid gate can reject the step before the field
                    // transaction. Return its checkout outside the channel guards.
                    drop(turn.take());
                    Self::return_unused_field_step_pass(Ok(pass)).await?;
                    return Err(error);
                }
            }
        };
        let Some(previous) = turn.take() else {
            return fail();
        };
        let lane = previous.permit.read_fence();
        let object_revision = previous.objects.as_ref().map(|objects| objects.revision());
        // The first read leaves the lane to others. A repeated one keeps it, so that a lane
        // that changes hands faster than one read cannot overtake the step for ever.
        let keep_lane = step_publication
            .as_ref()
            .is_some_and(|publication| publication.keeps_lane());
        let held = if keep_lane {
            let FieldStepTurn {
                permit,
                runtime,
                states,
                objects,
            } = previous;
            drop((runtime, states, objects));
            Some(permit)
        } else {
            drop(previous);
            None
        };
        // A movement already committed locally stays committed even if
        // pool-return or an associated receipt's acknowledgement fails.
        let mut context = (self, blocking, None, None, step_publication);
        let result = pass.run_with_context(&mut context, move |holder, deadline, ctx| Box::pin(async move {
            use crate::durability::DurabilityError;
            let (owner, blocking, outcome, publication, step_publication) = ctx;
            let mut tx = crate::durability::spell_item_transaction::begin_field_owner_transaction(holder, deadline).await?;
            let store = FreshAdmissionStore::from_root(owner.root.clone());
            let current = store.current_session_in_transaction(&mut tx, session).await?;
            let fence = CurrentCharacterItemFence {
                character_id: crate::domain::CharacterId::from_bytes(*current.commit().character_id().as_bytes()).map_err(|_| DurabilityError::Unavailable)?,
                game_session_id: session,
                connection_generation: current.current_connection_generation(),
                character_lease_generation: current.current_character_lease().generation(),
                runtime_scope: current.current_runtime_scope(),
                scope_ownership_generation: current.current_scope_generation(),
            };
            // The holder is already checked out. Resume the lane without waiting
            // before minting a standing read, then revalidate at publication.
            let Some(permit) = held.or_else(|| owner.spell_lane.try_resume_read(&lane)) else {
                if let Some(publication) = step_publication.as_deref_mut() {
                    publication.recollect_from_origin();
                }
                return Err(DurabilityError::Unavailable);
            };
            let prepared = if source_profile {
                match crate::movement::source_floor_change::collect_current_source_step(
                    &mut tx, &permit, &step, owner.root, owner.character, owner.holder, &fence,
                    room, source, actor, session, origin, direction,
                ).await {
                    Ok(prepared) => Some(prepared),
                    Err(error) => {
                        *outcome = Some(Err(error));
                        tx.into_inner().rollback().await?;
                        return Ok(());
                    }
                }
            } else {
                None
            };
            let destination = prepared.as_ref().map(|step| step.destination())
                .or(planned_destination).ok_or(DurabilityError::Unavailable)?;
            let target = step.target(room, destination).map_err(|_| DurabilityError::Unavailable)?;
            let read = step.read_tile(&mut tx, &permit, owner.root, owner.character, owner.holder, &fence, &target)
                .await.map_err(|_| DurabilityError::Unavailable)?;
            let lane = permit.read_fence();
            let held = keep_lane.then_some(permit);
            let player_fields_current = if read.items().iter().any(|item| item.field_origin.is_some() && source.item_policy(&item.definition.production_key, &item.definition.revision_ref).is_none_or(|policy| {
                !matches!(crate::durability::native_world_items::source_magic_field(policy), Ok(false))
            })) {
                FreshAdmissionStore::from_root(owner.root.clone()).check_current_runtime_capabilities(
                    &mut tx, fence.runtime_scope, fence.scope_ownership_generation.get(),
                    &crate::gameplay_transport::world_required_field_guard::current_check(&owner.required_capabilities)).await?
            } else { true };
            let mut fresh_creator = None;
            if let Some(historical) = read.items().iter().find(|item| {
                source.item_policy(&item.definition.production_key, &item.definition.revision_ref)
                    .is_some_and(|policy| matches!(
                        &policy.record().semantics.classification,
                        ReferenceItemField::Known(class)
                            if matches!(class.item_type, ReferenceItemField::Known(ReferenceItemType::MagicField))
                    ))
            }).and_then(|item| item.field_origin.as_ref())
                && let Ok(source_session) = GameSessionId::decode(&historical.game_session_id)
            {
                // Check local presence under a short guard. A departed actor's
                // historical session is evidence of lineage, not attribution.
                let has_source = {
                    let states = owner.states.spell_states.try_lock()
                        .map_err(|_| DurabilityError::Unavailable)?;
                    states.actors.iter().any(|(actor, session, _)| {
                        *session == source_session
                            && actor.placement_identity() == historical.actor_placement_digest
                    })
                };
                if has_source {
                let fresh = store.current_session_in_transaction(&mut tx, source_session).await?;
                if fresh.session_state() == GameSessionState::Active
                    && fresh.commit().character_id().as_bytes() == &historical.character_id
                    && fresh.current_character_lease().generation() == historical.character_lease_generation
                    && fresh.current_runtime_scope() == fence.runtime_scope
                    && fresh.current_scope_generation() == fence.scope_ownership_generation
                    && historical.source_scope_generation == fence.scope_ownership_generation.get()
                    && historical.content_digest == step.content_digest()
                {
                    fresh_creator = Some((historical, source_session));
                }
                }
            }
            let world_data=if read.items().iter().any(|item|item.field_origin.is_some()) || read.items().iter().any(|item|CONTACT.no_pvp_removal.contains(&item.definition.production_key.as_str())){crate::durability::spell_field_policy::read_world_field_policy_in_transaction(&mut tx,owner.root,fence.runtime_scope,fence.scope_ownership_generation.get()).await?}else{None};
            let removal = world_data.as_ref()
                .is_some_and(|policy| policy.mode() == crate::durability::spell_field_policy::FieldWorldType::NoPvp)
                .then(|| {
                    read.items().iter().find(|item| CONTACT.no_pvp_removal.contains(&item.definition.production_key.as_str()))
                        .map(|item| item.item_instance_id)
                })
                .flatten();
            #[cfg(test)]
            if let Ok(Some((read, resume))) = FIELD_STEP_READ.try_with(std::cell::Cell::take) {
                read.notify_one();
                resume.notified().await;
            }
            let mut step_tx = crate::movement::source_floor_change::CurrentStepTransaction::bind(&mut tx, prepared)
                .await.map_err(|_| DurabilityError::Unavailable)?;
            // The holder and its transaction are ours. Never wait for a
            // Channel owner that may itself need that holder.
            let resumed = match held {
                Some(permit) => FieldStepTurn::bind(owner, permit, object_revision),
                None => FieldStepTurn::try_resume(owner, &lane, object_revision),
            };
            let current = match resumed {
                Ok(current) => current,
                Err(error) => {
                    if let Some(publication) = step_publication.as_deref_mut() {
                        publication.recollect_from_origin();
                    }
                    return Err(error);
                }
            };
            let (runtime, states) = (&current.runtime, &current.states);
            if !step.matches_current(runtime)
                || witness.is_some_and(|witness| {
                    !witness.is_current(runtime, states, actor, owner.owner_now())
                })
                || (!pz_blocked && super::super::pvp_live::pz_blocked(states, actor, session, owner.owner_now()))
            {
                return Err(DurabilityError::Unavailable);
            }
            let creator = fresh_creator.and_then(|(historical, source_session)| {
                states.actors.iter().find_map(|(actor, session, state)| {
                    (*session == source_session
                        && actor.placement_identity() == historical.actor_placement_digest
                        && runtime.player_control_facts(*actor, *session).is_ok_and(|facts| facts.control_loss.is_none()))
                        .then_some(CurrentFieldCreator {
                            actor: *actor, session: *session, lease: historical.character_lease_generation,
                            level: state.character_facts().level,
                        })
                })
            });
            let validation={
                let world=world_data.map(|data|data.bind(step_tx.transaction_ref()));
                let ingress=StepIngressRead{actor,session,direction,origin,destination,before,read:&read,world:world.as_ref(),creator,player_fields_current,now_us};
                ingress.validate_current(runtime,states,room,source,actor,session,direction,step_tx.prepared(),*blocking)
            };
            match validation {
                Ok((contact, player)) => {
                    let entry = if let Some(contact) = player {
                        let damage_room = owner.rooms().gate_periodic_damage()
                            .ok_or(DurabilityError::Unavailable)?;
                        let entry = super::player_field::PreparedPlayerFieldEntry::capture(
                            damage_room, runtime, states, current.objects.as_deref().ok_or(DurabilityError::Unavailable)?,
                            actor, session, destination, now_us, contact,
                        )?;
                        Some((entry, damage_room, states.mint_death))
                    } else {
                        None
                    };
                    let (current, mut player) = if removal.is_some() || entry.is_some() {
                        let FieldStepTurn { permit, runtime, states, objects } = current;
                        drop((runtime, states, objects));
                        let write = read.authorize_write(step_tx.transaction(), &permit, owner.root)
                            .await.map_err(|_| DurabilityError::Unavailable)?;
                        if let Some(item) = removal {
                            crate::durability::field_removal::remove_field_in_transaction(
                                step_tx.transaction(), owner.root, &write, item, None, None, None,
                            ).await.map_err(|_| DurabilityError::Unavailable)?;
                        }
                        let player = if let Some((entry, damage_room, mint_death)) = &entry {
                            entry.record(owner, step_tx.transaction(), &write, &step, damage_room, *mint_death).await?
                        } else {
                            None
                        };
                        let mut current = FieldStepTurn::bind(owner, permit, object_revision)?;
                        if !step.matches_current(&current.runtime)
                            || entry.as_ref().is_some_and(|(entry, _, _)| !entry.matches_current(&current.runtime, &current.states))
                            || current.runtime.read_actor_position(actor) != Ok(origin)
                            || !current.runtime.player_step_allowed(actor, session, direction.delta())
                            || current.states.has_pending_spell_commit(actor, session)
                            || witness.is_some_and(|witness| {
                                !witness.is_current(&current.runtime, &current.states, actor, owner.owner_now())
                            })
                            || (!pz_blocked && super::super::pvp_live::pz_blocked(&current.states, actor, session, owner.owner_now()))
                        {
                            return Err(DurabilityError::Unavailable);
                        }
                        if let Some(player) = &player {
                            player.reserve_install(&mut current.states)?;
                        }
                        (current, player)
                    } else {
                        (current, None)
                    };
                    let FieldStepTurn {
                        permit, runtime: mut runtime_guard, states: mut states_guard, objects,
                    } = current;
                    let (runtime, states) = (&mut *runtime_guard, &mut *states_guard);
                    let blood=read.items().iter().any(|item|crate::durability::creature_source_items::cloak_blood_percentage(&item.definition.production_key).is_some());
                    if blood {
                        if !source.qualifies_soul_war_callbacks(source.source_digest()) || states.cloak_blood_steps.len()>=32 {return Err(crate::durability::DurabilityError::Unavailable)}
                        states.cloak_blood_steps.try_reserve(1).map_err(|_|crate::durability::DurabilityError::Unavailable)?;
                    }
                    if let Some(publication) = step_publication.as_ref() {
                        publication.reserve(owner, runtime, states).map_err(|error| {
                            *outcome = Some(Err(error));
                            DurabilityError::Unavailable
                        })?;
                    }
                    use super::super::paced_movement::special_movement::{
                        publish_snow_departures, snow_departures,
                    };
                    if origin.position() != destination
                        && let Some(map) = owner.bundle_map()
                    {
                        let snow = snow_departures(map, actor, session, origin, now_us)
                            .map_err(|_| DurabilityError::Unavailable)?;
                        if !snow.is_empty() {
                            if map.overlay.runtime_scope() != fence.runtime_scope
                                || step_tx.prepared().is_some()
                            {
                                return Err(DurabilityError::Unavailable);
                            }
                            let step = super::actor_movement::prepare_bundle_player_step(
                                runtime, states, owner.movement_cells(), actor, session, now_us,
                                direction, *blocking, equipment_delta, &|| owner.owner_now().get(),
                            ).map_err(|_| DurabilityError::Unavailable)?;
                            if step.proof().destination() != destination {
                                return Err(DurabilityError::Unavailable);
                            }
                            let field = contact.map(|contact| states.prepare_non_player_field_contact(
                                runtime, actor, session, now_us, destination, contact,
                            )).transpose().map_err(|_| DurabilityError::Unavailable)?;
                            // Route the snow writes through the same commit and detached
                            // receipt as the destination's durable effects.
                            let staged = step.stage(runtime).map_err(|_| DurabilityError::Unavailable)?;
                            let (last, prior) = snow.split_last().ok_or(DurabilityError::Unavailable)?;
                            let receipt_pending = player.is_some() || removal.is_some();
                            let events = if receipt_pending { snow.as_slice() } else { prior };
                            for departure in events {
                                crate::durability::account_achievement::add_snowbunny_progress(
                                    step_tx.transaction(), fence.character_id, &departure.event(),
                                ).await?;
                            }

                            let publish = |field_receipt_pending| {
                                let (runtime, (committed, duration)) = staged.publish(states, actor, session);
                                *outcome = Some(Ok((committed, duration)));
                                publish_snow_departures(states, map, now_us, &snow);
                                if let Some(field) = field {
                                    states.publish_non_player_field_contact(
                                        runtime, actor, session, destination, field,
                                    );
                                }
                                if !blood {
                                    states.cloak_blood_cells.remove(&(destination.x, destination.y, destination.floor));
                                }
                                if let Some(publication) = step_publication.as_mut() {
                                    publication.stage(owner, runtime, states, committed, duration, field_receipt_pending);
                                }
                                super::super::spite_step::stage_from_current_read(
                                    owner, runtime, states, actor, session, committed, &read,
                                ).map_err(|_| DurabilityError::Unavailable)?;
                                if blood {
                                    super::super::soul_war_cloak_blood::step::stage(
                                        runtime, states, room, source, &read, actor, session, committed, now_us,
                                    )?;
                                }
                                Ok::<_, DurabilityError>((runtime, states))
                            };
                            if let Some(mut pending) = player.take() {
                                // Publish before COMMIT, as the non-snow STEP does: a lost
                                // acknowledgement parks the receipt with the actor already at
                                // its destination, so recovery can reinstall it.
                                let (runtime, states) = publish(true)?;
                                pending.retain_step_cooldowns(runtime, states);
                                let mut receipt = permit.detach_receipt(pending, super::player_field::park);
                                drop((objects, states_guard, runtime_guard));
                                #[cfg(test)]
                                if super::super::field_removal::faults::take(super::super::field_removal::faults::PLAYER,false) {
                                    tx.into_inner().rollback().await?;
                                    return Err(DurabilityError::Unavailable);
                                }
                                receipt.commit(tx.into_inner(), deadline).await?;
                                #[cfg(test)]
                                if super::super::field_removal::faults::take(super::super::field_removal::faults::PLAYER,true) {
                                    return Err(DurabilityError::Unavailable);
                                }
                                let (mut permit, pending) = receipt.try_resume().ok_or(DurabilityError::Unavailable)?;
                                let window = permit.open_commit_window(pending, super::player_field::park);
                                let mut runtime = owner.runtime.try_lock().map_err(|_| DurabilityError::Unavailable)?;
                                let mut states = owner.states.spell_states.try_lock().map_err(|_| DurabilityError::Unavailable)?;
                                if !window.attempt().matches_current(&runtime, &states) {
                                    return Err(DurabilityError::Unavailable);
                                }
                                window.install().install(&mut runtime, &mut states);
                                *publication = Some(permit.read_fence());
                            } else if let Some(item) = removal {
                                let pending = super::super::field_removal::PendingFieldRemoval {
                                    actor, fence, content: source.source_digest(), target: read.target().clone(),
                                    item, tool: None, command: None, binding: None,
                                };
                                publish(false)?;
                                let mut receipt = permit.detach_receipt(pending, super::super::field_removal::park);
                                drop((objects, states_guard, runtime_guard));
                                #[cfg(test)]
                                if super::super::field_removal::faults::take(super::super::field_removal::faults::REMOVAL,false) {
                                    tx.into_inner().rollback().await?;
                                    return Err(DurabilityError::Unavailable);
                                }
                                receipt.commit(tx.into_inner(), deadline).await?;
                                #[cfg(test)]
                                if super::super::field_removal::faults::take(super::super::field_removal::faults::REMOVAL,true) {
                                    return Err(DurabilityError::Unavailable);
                                }
                                let (permit, _pending) = receipt.try_resume().ok_or(DurabilityError::Unavailable)?;
                                owner.states.loop_ground.invalidate();
                                *publication = Some(permit.read_fence());
                            } else {
                                crate::durability::account_achievement::commit_snowbunny_progress(
                                    tx.into_inner(), fence.character_id, &last.event(), deadline,
                                ).await?;
                                publish(false)?;
                                *publication = Some(permit.read_fence());
                            }
                            return Ok(());
                        }
                    }
                    if !blood { states.cloak_blood_cells.remove(&(destination.x,destination.y,destination.floor)); }
                    let proof = step_tx.take_proof(runtime).map_err(|_| DurabilityError::Unavailable)?;
                    *outcome=Some(states.step_with_non_player_field_contact(runtime,owner.movement_cells(),actor,session,now_us,direction,*blocking,equipment_delta,proof,contact,&|| owner.owner_now().get()));
                    if let Some(publication) = step_publication.as_mut()
                        && let Some(Ok((committed, duration))) = outcome.as_ref()
                    {
                        publication.stage(owner, runtime, states, *committed, *duration, player.is_some());
                    }
                    if let Some(Ok((committed,_)))=outcome.as_ref() {
                        // Retain the actual translation and its actor reservation
                        // before COMMIT, rollback or pool-return can be cancelled.
                        // PlayerField installs only PlayerSpellState; its lane
                        // receipt and this fixed-slot reservation can coexist.
                        super::super::spite_step::stage_from_current_read(owner,runtime,states,actor,session,*committed,&read)
                            .map_err(|_|crate::durability::DurabilityError::Unavailable)?;
                        #[cfg(test)]
                        super::super::spite_step::pause_captured_step_for_test().await;
                    }
                    if blood && let Some(Ok((committed,_)))=outcome.as_ref() {
                        super::super::soul_war_cloak_blood::step::stage(runtime,states,room,source,&read,actor,session,*committed,now_us)?;
                    }
                    if let Some(mut pending) = player.take() && outcome.as_ref().is_some_and(Result::is_ok) {
                        pending.retain_step_cooldowns(runtime,states);
                        let mut receipt = permit.detach_receipt(pending, super::player_field::park);
                        drop((objects, states_guard, runtime_guard));
                        #[cfg(test)]
                        if super::super::field_removal::faults::take(super::super::field_removal::faults::PLAYER,false) {
                            tx.into_inner().rollback().await?;
                            return Err(DurabilityError::Unavailable);
                        }
                        receipt.commit(tx.into_inner(), deadline).await?;
                        #[cfg(test)]
                        if super::super::field_removal::faults::take(super::super::field_removal::faults::PLAYER,true) {
                            return Err(DurabilityError::Unavailable);
                        }
                        let (mut permit, pending) = receipt.try_resume().ok_or(DurabilityError::Unavailable)?;
                        let window = permit.open_commit_window(pending, super::player_field::park);
                        let mut runtime = owner.runtime.try_lock().map_err(|_| DurabilityError::Unavailable)?;
                        let mut states = owner.states.spell_states.try_lock().map_err(|_| DurabilityError::Unavailable)?;
                        if !window.attempt().matches_current(&runtime, &states) {
                            return Err(DurabilityError::Unavailable);
                        }
                        window.install().install(&mut runtime, &mut states);
                        *publication = Some(permit.read_fence());
                        return Ok(());
                    }
                    if let Some(item) = removal && outcome.as_ref().is_some_and(Result::is_ok) {
                        let pending=super::super::field_removal::PendingFieldRemoval{actor,fence,content:source.source_digest(),target:read.target().clone(),item,tool:None,command:None,binding:None};
                        let mut receipt = permit.detach_receipt(pending, super::super::field_removal::park);
                        drop((objects, states_guard, runtime_guard));
                        #[cfg(test)]
                        if super::super::field_removal::faults::take(super::super::field_removal::faults::REMOVAL,false) {
                            tx.into_inner().rollback().await?;
                            return Err(DurabilityError::Unavailable);
                        }
                        receipt.commit(tx.into_inner(), deadline).await?;
                        #[cfg(test)]
                        if super::super::field_removal::faults::take(super::super::field_removal::faults::REMOVAL,true) {
                            return Err(DurabilityError::Unavailable);
                        }
                        let (permit, _pending) = receipt.try_resume().ok_or(DurabilityError::Unavailable)?;
                        owner.states.loop_ground.invalidate();
                        *publication = Some(permit.read_fence());
                        return Ok(());
                    }
                    *publication = Some(permit.read_fence());
                    drop((objects, states_guard, runtime_guard, permit));
                },
                Err(error) => {
                    drop(current);
                    *outcome = Some(Err(error));
                },
            }
            tx.into_inner().rollback().await?;
            Ok(())
        })).await;
        let (_, _, outcome, publication, step_publication) = context;
        if let Err(error) = &result
            && outcome.is_none()
            && !step_publication.is_some_and(|publication| publication.recollects())
        {
            crate::gameplay_transport::report_checkout_failure(error);
        }
        if let Some(lane) = publication {
            #[cfg(test)]
            if let Ok(barrier) = FIELD_STEP_BEFORE_RESUME.try_with(std::sync::Arc::clone) {
                barrier.0.notify_one();
                barrier.1.notified().await;
            }
            *turn = FieldStepTurn::try_resume(self, &lane, None).ok();
        }
        outcome.unwrap_or_else(fail)
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;

    #[test]
    fn shared_cardinal_deltas_match_field_entry_destinations()
    -> Result<(), Box<dyn std::error::Error>> {
        let world = crate::foundation::WorldId::decode(&[
            1, 0, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1,
        ])?;
        let room = crate::content::qualify_native_entry_room(world)?;
        let session =
            GameSessionId::decode(&[1, 0, 0, 0, 0, 2, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 2])?;
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world,
            crate::foundation::ChannelId::decode(&[
                1, 0, 0, 0, 0, 3, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 3,
            ])?,
            crate::foundation::NodeId::decode(&[
                1, 0, 0, 0, 0, 4, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 4,
            ])?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            2,
            oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin::test(world),
        )?;
        let reservation = runtime.reserve_fresh_session(session)?;
        let actor = runtime.commit_fresh_session(reservation)?;
        runtime.initialize_first_entry_position(actor)?;
        let origin = runtime.read_actor_position(actor)?;
        for (direction, dx, dy) in [
            (CardinalStep::North, 0, -1),
            (CardinalStep::East, 1, 0),
            (CardinalStep::South, 0, 1),
            (CardinalStep::West, -1, 0),
        ] {
            assert_eq!(
                destination(
                    &runtime,
                    room.movement_cells(),
                    actor,
                    session,
                    origin,
                    direction,
                    &std::collections::BTreeSet::<crate::content::LogicalCell>::new(),
                )?,
                MovementLocalPosition {
                    x: origin.position().x + dx,
                    y: origin.position().y + dy,
                    floor: origin.position().floor,
                },
            );
        }
        assert_eq!(runtime.read_actor_position(actor)?, origin);
        Ok(())
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ContactContent {
    environment_energy_field: &'static str,
    atrad: (i32, i32, i16),
    fire: &'static str,
    safe: Vec<&'static str>,
    no_pvp_removal: Vec<&'static str>,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static CONTACT: std::sync::LazyLock<ContactContent> = std::sync::LazyLock::new(|| {
    let content: ContactContent = serde_json::from_str(include_str!(
        "../../../../../content/combat/field-contact.json"
    ))
    .expect("invalid combat/field-contact content");

    content
});

#[test]
fn load_contact_content() {
    assert!(!CONTACT.environment_energy_field.is_empty());
}
