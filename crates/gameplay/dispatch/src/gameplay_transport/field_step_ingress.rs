//! A field is inspected once for an actual STEP destination. Periodic standing
//! reads only pause existing DOT; they never install or refresh an entry condition.
use super::super::ComposedFreshAdmission;
use super::ChannelSpellStates;
use crate::content::{ReferenceItemField, ReferenceItemType};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::spell_item_transaction::StandingTileRead;
use crate::foundation::{
    ChannelRuntimeV1, ExactActorRef, GameSessionId, GameSessionState, MovementLocalPosition,
    MovementPositionSnapshot,
};
use crate::map::floor::CellBlocker;
use crate::movement::{CardinalStep, MovementError};
use crate::spell::cast::PlayerSpellState;
use oteryn_gameplay_durability::durability::native_world_items::SpellGroundTarget;

struct EntryStepBlocker<'a> {
    inner: &'a dyn CellBlocker,
    doors: Option<std::collections::BTreeSet<crate::content::LogicalCell>>,
}

impl CellBlocker for EntryStepBlocker<'_> {
    fn blocks(&self, cell: crate::content::LogicalCell) -> bool {
        self.doors
            .as_ref()
            .is_some_and(|doors| doors.contains(&cell))
            || self.inner.blocks(cell)
    }

    fn admits_door_entry(&self, requirement: crate::map::door::DoorEntryRequirement) -> bool {
        self.inner.admits_door_entry(requirement)
    }

    fn suppresses_native_teleport(&self, cell: crate::content::LogicalCell) -> bool {
        self.inner.suppresses_native_teleport(cell)
    }

    fn owns_native_transition(&self, cell: crate::content::LogicalCell) -> bool {
        self.inner.owns_native_transition(cell)
    }
}

/// Detached read evidence grants no movement or damage authority. The private
/// constructor binds actual origin, source destination and predecessor owner.
struct StepIngressRead<'read, 'holder> {
    _transaction: &'read sqlx::Transaction<'holder, sqlx::Postgres>,
    actor: ExactActorRef,
    session: GameSessionId,
    direction: CardinalStep,
    origin: MovementPositionSnapshot,
    destination: MovementLocalPosition,
    before: Option<&'read PlayerSpellState>,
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
            || states.get(runtime, actor, session) != self.before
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
                    // M49's 2126 has one entry hit and no residual DOT schedule.
                    if let Some(values) = values
                        && !tile.flags().protection_zone
                        && (item.native_map_origin || item.environment_field_origin)
                        && item.definition.production_key == "oteryn:item.tibia.i2126"
                    {
                        let definition = oteryn_gameplay_foundation::foundation::condition::ConditionDefinition::new(
                            "native.field.i2126", 1, values,
                        ).ok_or(MovementError::NotQualified)?;
                        non_player_contact = Some(super::NonPlayerFieldContact {
                            origin: super::NonPlayerFieldOrigin::Environment,
                            source: format!(
                                "environment:field:{}",
                                super::hex(&item.item_instance_id)
                            ),
                            definition,
                            element: recipe.element().map_err(|_| MovementError::NotQualified)?,
                            content: source.source_digest(),
                        });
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
                            matches!(
                                origin.source_item_key.as_str(),
                                "oteryn:item.tibia.i2134"
                                    | "oteryn:item.tibia.i2135"
                                    | "oteryn:item.tibia.i21465"
                            )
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
                        let target = self.before.ok_or(MovementError::NotQualified)?;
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
        Ok((non_player_contact, player_contact))
    }
}
#[allow(clippy::too_many_arguments)]
pub(super) fn destination(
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
#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static BEFORE_STEP_ACTOR_REACQUIRE: std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

#[cfg(test)]
pub(in crate::gameplay_transport) async fn pause_before_step_actor_reacquire() {
    if let Ok(barrier) = BEFORE_STEP_ACTOR_REACQUIRE.try_with(std::sync::Arc::clone) {
        barrier.0.notify_one();
        barrier.1.notified().await;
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
    pub(in crate::gameplay_transport) async fn acquire_field_step_pass(
        &self,
    ) -> Result<
        crate::durability::IssuedSemanticPass,
        crate::gameplay_transport::connection::AdmissionRefusal,
    > {
        // Retry only RootUnavailable. Keep transaction,
        // field refusal and reconciliation results outside this retry scope.
        super::super::AdmissionRetryBudget::for_command(self.root)
            .retry_unavailable(async || {
                self.root
                    .try_issue_semantic_pass()
                    .map_err(|error| match error {
                        crate::durability::DurabilityError::RootUnavailable => {
                            crate::gameplay_transport::connection::AdmissionRefusal::Unavailable
                        }
                        _ => crate::gameplay_transport::connection::AdmissionRefusal::Rejected,
                    })
            })
            .await
    }

    async fn field_step_actors<'b>(
        &self,
        blocking: &'b dyn CellBlocker,
    ) -> (
        super::player_field::FieldActorGuards<'_>,
        EntryStepBlocker<'b>,
    ) {
        let legacy = self.bundle_map().is_none()
            && !self
                .rooms()
                .gate_source_world()
                .is_some_and(|room| room.source_world().is_some());
        loop {
            let actors = self.field_actors().await;
            let doors = if legacy {
                let Ok(door) = self.door.try_lock() else {
                    // A peer reader can hold the door lock. Wait without actors,
                    // then snapshot under runtime so USE cannot race the STEP.
                    drop(actors);
                    drop(self.door.lock().await);
                    continue;
                };
                Some(door.blocking_cells().clone())
            } else {
                None
            };
            return (
                actors,
                EntryStepBlocker {
                    inner: blocking,
                    doors,
                },
            );
        }
    }

    /// The transport caller supplies the initial owner observation. Ground
    /// advisory and SQL row locks remain held through the synchronous physical
    /// movement commit. This read-only transaction creates no cast command.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::gameplay_transport) async fn step_with_field_ingress(
        &self,
        permit: &mut crate::durability::spell_owner_commit::SpellLanePermit,
        pass: Result<
            crate::durability::IssuedSemanticPass,
            crate::gameplay_transport::connection::AdmissionRefusal,
        >,
        actors: super::player_field::FieldActorGuards<'_>,
        actor: ExactActorRef,
        session: GameSessionId,
        now_us: u64,
        direction: CardinalStep,
        blocking: &dyn crate::map::floor::CellBlocker,
        equipment_delta: Option<i32>,
        follow: Option<(ExactActorRef, MovementPositionSnapshot)>,
    ) -> super::actor_movement::StepInChannel {
        use super::actor_movement::step_in_channel_with_source_step;
        let (runtime_guard, states_guard) = actors;
        let (runtime, states) = (&*runtime_guard, &*states_guard);
        let fail = || Err(MovementError::NotQualified);
        let current_step = |runtime: &ChannelRuntimeV1, states: &ChannelSpellStates, origin| {
            runtime.read_actor_position(actor).ok() == origin
                && !states.is_dead(actor)
                && super::super::paced_movement::step_target_current(runtime, states, follow)
        };

        let Some(source) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
        else {
            let origin = runtime.read_actor_position(actor).ok();
            drop((runtime_guard, states_guard));
            Self::return_unused_field_step_pass(pass).await?;
            #[cfg(test)]
            pause_before_step_actor_reacquire().await;
            let ((mut runtime, mut states), blocking) = self.field_step_actors(blocking).await;
            if !current_step(&runtime, &states, origin) {
                return fail();
            }
            return step_in_channel_with_source_step(
                &mut runtime,
                &mut states,
                self.movement_cells(),
                actor,
                session,
                now_us,
                direction,
                &blocking,
                equipment_delta,
                None,
                &|| self.owner_now().get(),
            );
        };
        let Some(_room) = self.rooms().gate_field_step_ingress() else {
            return fail();
        };
        let Ok(origin) = runtime.read_actor_position(actor) else {
            return fail();
        };
        // Preserve original accepted entry movement without inventing an empty
        // field owner. Field casts cannot qualify against its absent metadata.
        if !crate::movement::source_floor_change::is_source_profile(self.movement_cells())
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
            )
        {
            let origin = runtime.read_actor_position(actor).ok();
            drop((runtime_guard, states_guard));
            Self::return_unused_field_step_pass(pass).await?;
            #[cfg(test)]
            pause_before_step_actor_reacquire().await;
            let ((mut runtime, mut states), blocking) = self.field_step_actors(blocking).await;
            if !current_step(&runtime, &states, origin) {
                return fail();
            }
            return step_in_channel_with_source_step(
                &mut runtime,
                &mut states,
                self.movement_cells(),
                actor,
                session,
                now_us,
                direction,
                &blocking,
                equipment_delta,
                None,
                &|| self.owner_now().get(),
            );
        }
        if source.source_digest() != runtime.content_pin().server_artifact_digest()
            || states.has_pending_spell_commit(actor, session)
        {
            return fail();
        }
        let before = states.get(runtime, actor, session).cloned();
        let pass = match pass {
            Ok(pass) => pass,
            Err(crate::gameplay_transport::connection::AdmissionRefusal::Unavailable) => {
                super::super::operator_event("event=step_rejected_holder_busy");
                return fail();
            }
            Err(_) => return fail(),
        };
        // The physical result is retained before rollback/pool-return awaits.
        // Transaction cleanup failure cannot turn an actual movement commit
        // into a reported rejection or trigger a second movement. Field writes
        // retain their own exact occurrence for reconciliation.
        drop((runtime_guard, states_guard));
        let mut context = (self, blocking, None);
        let result=pass.run_with_context(&mut context,move|holder,deadline,ctx|Box::pin(async move{
            let(owner,blocking,outcome)=ctx;
            let mut tx=crate::durability::spell_item_transaction::begin_field_owner_transaction(holder,deadline).await?;
            let current=FreshAdmissionStore::from_root(owner.root.clone()).current_session_in_transaction(&mut tx,session).await?;
            #[cfg(test)]
            pause_before_step_actor_reacquire().await;
            let (runtime_guard, states_guard) = owner.field_actors().await;
            let (runtime,states)=(&*runtime_guard,&*states_guard);
            if !current_step(runtime, states, Some(origin))
                || states.get(runtime, actor, session) != before.as_ref()
                || states.has_pending_spell_commit(actor, session)
            {
                return Err(crate::durability::DurabilityError::Unavailable);
            }
            if current.session_state()!=GameSessionState::Active && !(current.session_state()==GameSessionState::Reconnectable && runtime.forced_player_step_current(actor,session)){return Err(crate::durability::DurabilityError::Unavailable)}
            let fence=CurrentCharacterItemFence{
                character_id:crate::domain::CharacterId::from_bytes(*current.commit().character_id().as_bytes()).map_err(|_|crate::durability::DurabilityError::Unavailable)?,
                game_session_id:session,connection_generation:current.current_connection_generation(),character_lease_generation:current.current_character_lease().generation(),runtime_scope:current.current_runtime_scope(),scope_ownership_generation:current.current_scope_generation(),
            };
            let source=owner.active_generation.and_then(|active|active.native_gameplay()).ok_or(crate::durability::DurabilityError::Unavailable)?;
            let room=owner.rooms().gate_field_step_ingress().ok_or(crate::durability::DurabilityError::Unavailable)?;
            let tile_reader = crate::durability::spell_item_transaction::PlayerStepTileRead::capture(
                runtime, actor, fence, source.source_digest(),
            ).map_err(|_| crate::durability::DurabilityError::Unavailable)?;
            let tile_context = crate::durability::native_world_read::NativeTileReadContext::for_step(room, runtime)
                .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
            let static_destination = if crate::movement::source_floor_change::is_source_profile(owner.movement_cells()) {
                None
            } else {
                Some(destination(runtime, owner.movement_cells(), actor, session, origin, direction, *blocking))
            };
            drop((runtime_guard, states_guard));
            let destination = if let Some(destination) = static_destination {
                destination.map(|destination| (destination, None))
            } else {
                crate::movement::source_floor_change::collect_current_source_step(
                    &mut tx, permit, owner.root, owner.character, owner.holder, &tile_reader,
                    &tile_context, source, actor, session, origin, direction,
                ).await.map(|prepared| (prepared.destination(), Some(prepared)))
            };
            let (destination, prepared) = match destination {
                Ok(destination) => destination,
                Err(error) => {
                    *outcome = Some(Err(error));
                    tx.into_inner().rollback().await.map_err(|_|crate::durability::DurabilityError::Unavailable)?;
                    return Ok(());
                }
            };
            let target = tile_context.target(destination).map_err(|_| crate::durability::DurabilityError::Unavailable)?;
            let read = tile_reader.read_in_transaction(&mut tx, permit, owner.root, owner.character, owner.holder, &target)
                .await.map_err(|_| crate::durability::DurabilityError::Unavailable)?;
            let player_fields_current = if read.items().iter().any(|item| item.field_origin.is_some() && source.item_policy(&item.definition.production_key, &item.definition.revision_ref).is_none_or(|policy| {
                !matches!(crate::durability::native_world_items::source_magic_field(policy), Ok(false))
            })) {
                FreshAdmissionStore::from_root(owner.root.clone()).check_current_runtime_capabilities(
                    &mut tx, fence.runtime_scope, fence.scope_ownership_generation.get(),
                    &crate::gameplay_transport::world_required_field_guard::current_check(&owner.required_capabilities)).await?
            } else { true };
            let historical = read.items().iter().find(|item| {
                source.item_policy(&item.definition.production_key, &item.definition.revision_ref)
                    .is_some_and(|policy| {
                        matches!(&policy.record().semantics.classification, ReferenceItemField::Known(class)
                            if matches!(class.item_type, ReferenceItemField::Known(ReferenceItemType::MagicField)))
                    })
            }).and_then(|item| item.field_origin.as_ref());
            let find_creator = |states: &ChannelSpellStates| {
                let historical = historical?;
                states.actors.iter()
                    .find(|(actor, session, _)| *session.as_bytes() == historical.game_session_id
                        && actor.placement_identity() == historical.actor_placement_digest)
                    .map(|(actor, session, _)| (*actor, *session))
            };
            let candidate = if historical.is_some() {
                let (_runtime, states) = owner.field_actors().await;
                find_creator(&states)
            } else {
                None
            };
            let fresh = if let Some((_, source_session)) = candidate {
                Some(FreshAdmissionStore::from_root(owner.root.clone())
                    .current_session_in_transaction(&mut tx, source_session).await?)
            } else {
                None
            };
            let world_data=if read.items().iter().any(|item|item.field_origin.is_some()) || read.items().iter().any(|item|matches!(item.definition.production_key.as_str(),"oteryn:item.tibia.i10181"|"oteryn:item.tibia.i10182")){crate::durability::spell_field_policy::read_world_field_policy_in_transaction(&mut tx,owner.root,fence.runtime_scope,fence.scope_ownership_generation.get()).await?}else{None};
            let (runtime_guard, states_guard) = owner.field_actors().await;
            let (runtime, states) = (&*runtime_guard, &*states_guard);
            if !current_step(runtime, states, Some(origin)) || !tile_reader.current_for(runtime) || find_creator(states) != candidate {
                return Err(crate::durability::DurabilityError::Unavailable);
            }
            let creator = match (historical, candidate, fresh) {
                (Some(historical), Some((source_actor, source_session)), Some(fresh))
                    if fresh.session_state() == GameSessionState::Active
                        && fresh.commit().character_id().as_bytes() == &historical.character_id
                        && fresh.current_character_lease().generation() == historical.character_lease_generation
                        && fresh.current_runtime_scope() == fence.runtime_scope
                        && fresh.current_scope_generation() == fence.scope_ownership_generation
                        && historical.source_scope_generation == runtime.binding().scope_generation().get()
                        && historical.content_digest == runtime.content_pin().server_artifact_digest()
                        && runtime.player_control_facts(source_actor, source_session).is_ok_and(|f| f.control_loss.is_none()) =>
                {
                    states.get(runtime, source_actor, source_session).map(|state| CurrentFieldCreator {
                        actor: source_actor, session: source_session, lease: historical.character_lease_generation,
                        level: state.character_facts().level,
                    })
                }
                _ => None,
            };
            let world = world_data.map(|data| data.bind(&tx));
            let ingress = StepIngressRead {
                _transaction: &tx, actor, session, direction, origin, destination, before: before.as_ref(),
                read: &read, world: world.as_ref(), creator, player_fields_current, now_us,
            };
            let validation = ingress.validate_current(runtime, states, room, source, actor, session, direction, prepared.as_ref(), *blocking);
            let remove_magic_wall = world.as_ref().is_some_and(|policy| policy.mode() == crate::durability::spell_field_policy::FieldWorldType::NoPvp);
            match validation {
                Ok((contact, player)) => {
                    let mut player = if let Some(contact) = player {
                        owner.stage_player_field_entry(
                            &mut tx, permit, (runtime_guard, states_guard), &read, actor, session, destination, now_us, contact,
                        ).await?
                    } else {
                        drop((runtime_guard, states_guard));
                        None
                    };
                    let removal = read.items().iter().find(|item| remove_magic_wall && matches!(item.definition.production_key.as_str(),"oteryn:item.tibia.i10181"|"oteryn:item.tibia.i10182")).map(|item|item.item_instance_id);
                    if let Some(item) = removal {
                        crate::durability::field_removal::remove_field_in_transaction(&mut tx,owner.root,&read,item,None,None,None).await.map_err(|_|crate::durability::DurabilityError::Unavailable)?;
                    }
                    let uses_static_step = prepared.is_none();
                    let proof = if let Some(prepared) = prepared {
                        Some(crate::movement::source_floor_change::bind_current_source_step(&mut tx, prepared)
                            .await.map_err(|_| crate::durability::DurabilityError::Unavailable)?)
                    } else {
                        None
                    };
                    let ((mut runtime_guard, mut states_guard), step_blocking) = owner.field_step_actors(*blocking).await;
                    let (runtime, states) = (&mut *runtime_guard, &mut *states_guard);
                    if !current_step(runtime, states, Some(origin))
                        || states.get(runtime, actor, session) != before.as_ref()
                        || states.has_pending_spell_commit(actor, session)
                        || (uses_static_step
                            && self::destination(runtime, owner.movement_cells(), actor, session, origin, direction, &step_blocking)
                                != Ok(destination))
                        || !tile_reader.current_for(runtime)
                        || player.as_ref().is_some_and(|field| !field.staging_players_current(runtime, states))
                    {
                        return Err(crate::durability::DurabilityError::Unavailable);
                    }
                    let blood=read.items().iter().any(|item|crate::durability::creature_source_items::cloak_blood_percentage(&item.definition.production_key).is_some());
                    if !blood { states.cloak_blood_cells.remove(&(destination.x,destination.y,destination.floor)); }
                    if blood {
                        if !source.qualifies_soul_war_callbacks(source.source_digest()) || states.cloak_blood_steps.len()>=32 {return Err(crate::durability::DurabilityError::Unavailable)}
                        states.cloak_blood_steps.try_reserve(1).map_err(|_|crate::durability::DurabilityError::Unavailable)?;
                    }
                    *outcome=Some(states.step_with_non_player_field_contact(runtime,owner.movement_cells(),actor,session,now_us,direction,&step_blocking,equipment_delta,proof,contact,&|| owner.owner_now().get()));
                    if let Some(Ok((committed,_)))=outcome.as_ref() {
                        // Retain the actual translation and its actor reservation
                        // before COMMIT, rollback or pool-return can be cancelled.
                        // PlayerField installs only PlayerSpellState; its lane
                        // receipt and this fixed-slot reservation can coexist.
                        super::super::spite_step::stage_from_current_read(owner,runtime,states,actor,session,*committed,&read)
                            .map_err(|_|crate::durability::DurabilityError::Unavailable)?;
                    }
                    if blood && let Some(Ok((committed,_)))=outcome.as_ref() {
                        super::super::soul_war_cloak_blood::step::stage(runtime,states,room,source,&read,actor,session,*committed,now_us)?;
                    }
                    if let Some(mut pending)=player.take() && outcome.as_ref().is_some_and(Result::is_ok) {
                        pending.retain_step_cooldowns(runtime,states);
                        let mut window=permit.open_commit_window(pending,super::player_field::park);
                        drop((runtime_guard, states_guard));
                        #[cfg(test)]
                        super::super::spite_step::pause_captured_step_for_test().await;
                        #[cfg(test)]
                        if super::super::field_removal::faults::take(super::super::field_removal::faults::PLAYER,false) {
                            window.mark_already_committed();
                            tx.into_inner().rollback().await?;
                            return Err(crate::durability::DurabilityError::Unavailable);
                        }
                        crate::durability::pvp_live::commit_live_pvp_transaction(tx.into_inner(),deadline,&mut window).await?;
                        #[cfg(test)]
                        if super::super::field_removal::faults::take(super::super::field_removal::faults::PLAYER,true) {return Err(crate::durability::DurabilityError::Unavailable);}
                        let (mut runtime, mut states) = owner.field_actors().await;
                        if !window.attempt().matches_committed_predecessor(&runtime,&states) {return Err(crate::durability::DurabilityError::Unavailable)}
                        window.install().install(&mut runtime,&mut states);
                        return Ok(());
                    }
                    if let Some(item) = removal && outcome.as_ref().is_some_and(Result::is_ok) {
                        let pending=super::super::field_removal::PendingFieldRemoval{fence,content:source.source_digest(),target:read.target().clone(),item,tool:None,command:None,binding:None};
                        let mut window=permit.open_commit_window(pending,super::super::field_removal::park);
                        drop((runtime_guard, states_guard));
                        #[cfg(test)]
                        super::super::spite_step::pause_captured_step_for_test().await;
                        #[cfg(test)]
                        if super::super::field_removal::faults::take(super::super::field_removal::faults::REMOVAL,false) {
                            window.mark_already_committed();
                            tx.into_inner().rollback().await?;
                            return Err(crate::durability::DurabilityError::Unavailable);
                        }
                        crate::durability::pvp_live::commit_live_pvp_transaction(tx.into_inner(),deadline,&mut window).await?;
                        #[cfg(test)]
                        if super::super::field_removal::faults::take(super::super::field_removal::faults::REMOVAL,true) {return Err(crate::durability::DurabilityError::Unavailable);}
                        window.install();
                        owner.states.loop_ground.invalidate();
                        return Ok(());
                    }
                    drop((runtime_guard, states_guard));
                    #[cfg(test)]
                    if outcome.as_ref().is_some_and(Result::is_ok) {
                        super::super::spite_step::pause_captured_step_for_test().await;
                    }
                },
                Err(error) => {
                    drop((runtime_guard, states_guard));
                    *outcome = Some(Err(error));
                },
            }
            tx.into_inner().rollback().await.map_err(|_|crate::durability::DurabilityError::Unavailable)?;
            Ok(())
        })).await;
        if let Some(outcome) = context.2 {
            outcome
        } else {
            let _ = result;
            fail()
        }
    }
}

#[cfg(test)]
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
