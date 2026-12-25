use super::*;

/// MAP-ITEM-REF-1 Part B: the durable corpse Item a projected death materialized as. The runtime
/// owner binds it once the corpse's MINT has committed: KILL-REWARD part B calls
/// [`ChannelRuntimeV1::bind_corpse_item`] with the item instance id `commit_corpse_mint` returned
/// and the corpse's typed definition. Not durable, like the projection it belongs to: an unbound
/// corpse is neither shown nor usable, so nothing ever names a corpse Item by a made-up id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeCorpseItem {
    pub item_instance_id: [u8; 16],
    pub family: String,
    pub production_key: String,
    pub revision_ref: String,
}

/// MAP-ITEM-REF-1 Part B: one bound corpse of [`ChannelRuntimeV1::visible_corpses`], at its
/// projected position. `identity` is [`ExactActorRef::corpse_identity`] of the dead actor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisibleRuntimeCorpse {
    pub identity: [u8; 16],
    pub position: MovementLocalPosition,
    pub revision: u64,
    pub item: RuntimeCorpseItem,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct CorpseItemBinding {
    pub(super) actor: ExactActorRef,
    // Original MINT binding stays immutable when the displayed Item transforms.
    minted_item: RuntimeCorpseItem,
    pub(super) item: RuntimeCorpseItem,
    ground_position: Option<MovementLocalPosition>,
    revision: u64,
}

impl ChannelActorCarrier {
    pub(super) fn bind_corpse_item_inner(
        &mut self,
        actor: ExactActorRef,
        item: RuntimeCorpseItem,
    ) -> Result<(), CarrierError> {
        // Crystal boss_lever.lua:241 and boss_lever_death.lua:1-39 retain
        // the physical body in an isolated Instance too. The durable caller
        // supplies the committed MINT; this projection independently requires
        // the same exact scope, ownership generation and lethal occurrence.
        if actor.runtime_scope() != self.runtime_scope
            || actor.scope_generation() != self.scope_generation
        {
            return Err(CarrierError::CommittedLethalUnavailable);
        }
        let projection = self
            .corpse_projections
            .iter()
            .find(|projection| projection.occurrence.actor == actor)
            .ok_or(CarrierError::CommittedLethalUnavailable)?;
        let position = projection.position();
        let revision = projection.position_revision();
        if let Some(bound) = self
            .corpse_item_bindings
            .iter()
            .find(|binding| binding.actor == actor)
        {
            return if bound.minted_item == item {
                Ok(())
            } else {
                Err(CarrierError::CorpseProjectionConflict)
            };
        }
        if self
            .corpse_item_bindings
            .iter()
            .any(|binding| binding.item.item_instance_id == item.item_instance_id)
        {
            return Err(CarrierError::CorpseProjectionConflict);
        }
        let projections = &self.corpse_projections;
        self.corpse_item_bindings.retain(|binding| {
            projections
                .iter()
                .any(|projection| projection.occurrence.actor == binding.actor)
        });
        self.corpse_item_bindings
            .try_reserve(1)
            .map_err(|_| CarrierError::AllocationFailed)?;
        self.corpse_item_bindings.push(CorpseItemBinding {
            actor,
            minted_item: item.clone(),
            item,
            ground_position: Some(position),
            revision,
        });
        Ok(())
    }

    pub(super) fn bound_corpses(
        &self,
        context: Option<PreProductionPositionContext>,
    ) -> Vec<VisibleRuntimeCorpse> {
        self.bound_corpses_where(context, |_| true)
    }

    /// The corpses whose place `shown` accepts. The others are neither copied nor searched for.
    fn bound_corpses_where(
        &self,
        context: Option<PreProductionPositionContext>,
        shown: impl Fn(MovementLocalPosition) -> bool,
    ) -> Vec<VisibleRuntimeCorpse> {
        let bindings = self
            .corpse_item_bindings
            .iter()
            .filter_map(|binding| Some((binding, binding.ground_position.filter(|at| shown(*at))?)))
            .collect::<Vec<_>>();
        if bindings.is_empty() {
            return Vec::new();
        }
        self.corpse_projections
            .iter()
            .filter(|projection| {
                context.is_none_or(|context| projection.position.context == context)
            })
            .filter_map(|projection| {
                let actor = projection.occurrence.actor;
                let (binding, position) = bindings
                    .iter()
                    .find(|(binding, _)| binding.actor == actor)?;
                Some(VisibleRuntimeCorpse {
                    identity: actor.corpse_identity(),
                    position: *position,
                    revision: binding.revision,
                    item: binding.item.clone(),
                })
            })
            .collect()
    }
}

impl ChannelRuntimeV1 {
    /// MAP-ITEM-REF-1 Part B: bind `actor`'s projected corpse to the corpse Item its committed
    /// MINT created (`item_instance_id` and the typed definition `commit_corpse_mint` was given).
    /// The projection must be retained in this generation (`CommittedLethalUnavailable`
    /// otherwise); binding the same Item again is a no-op and another Item, or an Item bound to
    /// another corpse, is `CorpseProjectionConflict`. Bindings whose projection was evicted are
    /// dropped here, so there is at most one per retained projection.
    #[allow(
        dead_code,
        reason = "the interface KILL-REWARD part B calls after commit_corpse_mint"
    )]
    pub fn bind_corpse_item(
        &mut self,
        actor: ExactActorRef,
        item_instance_id: [u8; 16],
        family: &str,
        production_key: &str,
        revision_ref: &str,
    ) -> Result<(), CarrierError> {
        self.owner_fence()?;
        self.carrier.bind_corpse_item_inner(
            actor,
            RuntimeCorpseItem {
                item_instance_id,
                family: family.to_owned(),
                production_key: production_key.to_owned(),
                revision_ref: revision_ref.to_owned(),
            },
        )
    }

    /// Codex 4248192466 (LOOT-LIVE-1): keep `actor`'s retained corpse projection from eviction
    /// until [`Self::unpin_corpse_projection`], so the kill settlement the queue accepted for it
    /// can still bind its committed corpse Item. Pinning a pinned projection is a no-op. A
    /// projection that is not retained in this generation is `CommittedLethalUnavailable`; more
    /// than `MAX_PINNED_CORPSE_PROJECTIONS` pins are `CapacityExceeded`. Runtime memory only.
    pub fn pin_corpse_projection(&mut self, actor: ExactActorRef) -> Result<(), CarrierError> {
        self.carrier.pin_corpse_projection_inner(actor)
    }

    /// Codex 4248192466: release `actor`'s pin once its kill settlement is final. The projection
    /// stays retained until the bounded FIFO evicts it. Unpinning an unpinned actor is a no-op.
    pub fn unpin_corpse_projection(&mut self, actor: ExactActorRef) {
        self.carrier.unpin_corpse_projection_inner(actor);
    }

    /// Codex 4248192466: release every pin whose actor is not in `held`, the killed actors of the
    /// kill settlements still queued, parked or in flight. An entry freed without a settle (a
    /// `principal_gone` refusal) leaves its pin until this runs.
    pub fn retain_corpse_projection_pins(&mut self, held: &[ExactActorRef]) {
        self.carrier
            .corpse_projection_pins
            .retain(|pinned| held.contains(pinned));
    }

    /// Retain the canonical FIFO's one qualified rowless source corpse through
    /// its copied handlers and physical MINT. Ordinary reward cleanup cannot
    /// release this independent pin or consume its one-slot source capacity.
    pub fn pin_uncredited_source_corpse_projection(
        &mut self,
        begin: &native_source_death::SourceCreatureDeathSeal,
    ) -> Result<(), CarrierError> {
        self.owner_fence()?;
        if !begin.current_for(self)
            || begin.uncredited_corpse_item_key().is_none()
            || !self.next_source_creature_death()?.is_some_and(|notice| {
                notice.actor() == begin.actor() && notice.death_key() == begin.death_key()
            })
            || !self.carrier.retains_corpse_projection(begin.actor())
            || self
                .carrier
                .source_corpse_projection_pin
                .as_ref()
                .is_some_and(|retained| retained != begin)
        {
            return Err(CarrierError::PlanConflict);
        }
        self.carrier.source_corpse_projection_pin = Some(begin.clone());
        Ok(())
    }

    /// Release only the retained source's exact completed task after the
    /// physical writer bound its committed corpse; Unknown keeps the pin.
    pub fn release_uncredited_source_corpse_projection(
        &mut self,
        completed: &native_source_death::SourceCreatureDeathCompletion,
    ) -> Result<(), CarrierError> {
        self.owner_fence()?;
        let corpse = completed
            .begin()
            .uncredited_corpse_item_key()
            .ok_or(CarrierError::PlanConflict)?;
        if !completed.current_for(self)
            || self.carrier.source_corpse_projection_pin.as_ref() != Some(completed.begin())
            || !self.carrier.corpse_item_bindings.iter().any(|binding| {
                binding.actor == completed.actor()
                    && binding.minted_item.family == "Item"
                    && binding.minted_item.production_key == corpse
                    && binding.minted_item.revision_ref == "definition-r1"
            })
        {
            return Err(CarrierError::PlanConflict);
        }
        if corpse == "oteryn:item.tibia.i33891" {
            // Its exact binding above proves the physical ACK. Mortal Essence
            // stays a plain Ground Item, never an openable corpse projection.
            self.carrier
                .corpse_item_bindings
                .retain(|binding| binding.actor != completed.actor());
        }
        self.carrier.source_corpse_projection_pin = None;
        Ok(())
    }

    /// Release a completed source after its physical writer has reconciled a
    /// terminal refusal to no MINT. The dispatch owner retains that proof;
    /// neither an Unknown outcome nor a capacity error alone permits this call.
    /// An existing Item binding always wins over a claimed absence.
    pub fn release_unminted_source_corpse_projection(
        &mut self,
        completed: &native_source_death::SourceCreatureDeathCompletion,
    ) -> Result<(), CarrierError> {
        self.owner_fence()?;
        if !completed.current_for(self)
            || self.carrier.source_corpse_projection_pin.as_ref() != Some(completed.begin())
            || self
                .carrier
                .corpse_item_bindings
                .iter()
                .any(|binding| binding.actor == completed.actor())
        {
            return Err(CarrierError::PlanConflict);
        }
        self.carrier.source_corpse_projection_pin = None;
        Ok(())
    }

    /// Whether `actor`'s corpse projection is pinned against production guardian eviction.
    pub fn corpse_projection_pinned(&self, actor: ExactActorRef) -> bool {
        self.carrier.corpse_projection_pins.contains(&actor)
            || self
                .carrier
                .source_corpse_projection_pin
                .as_ref()
                .is_some_and(|seal| seal.actor() == actor)
    }

    /// Whether `actor`'s committed death is still projected and retained in this generation.
    pub fn retains_corpse_projection(&self, actor: ExactActorRef) -> bool {
        self.carrier.retains_corpse_projection(actor)
    }

    /// Retained death position for observer publication after the live slot is removed.
    pub fn projected_death_actor(&self, actor: ExactActorRef) -> Option<VisibleRuntimeActor> {
        let projection = self
            .carrier
            .corpse_projections
            .iter()
            .find(|projection| projection.occurrence.actor == actor)?;
        (projection.position.context == self.pinned_position_context()).then(|| {
            VisibleRuntimeActor {
                actor,
                generation: actor.actor_local_generation(),
                position: projection.position(),
                revision: projection.position_revision(),
            }
        })
    }

    pub fn pending_source_corpse_actor(&self) -> Option<ExactActorRef> {
        self.carrier
            .source_corpse_projection_pin
            .as_ref()
            .map(|seal| seal.actor())
    }

    /// [`Self::knows_creature_death`] of an actor already resolved: reads its own slot.
    pub fn knows_death_of(&self, actor: ExactActorRef) -> bool {
        self.carrier
            .corpse_projections
            .iter()
            .any(|corpse| corpse.occurrence.actor == actor)
            || usize::try_from(actor.actor_local_id())
                .ok()
                .and_then(|id| self.carrier.slots.get(id.checked_sub(1)?))
                .is_some_and(|slot| {
                    matches!(
                        slot,
                        Slot::CreatureOccupied {
                            health,
                            position: Some(position),
                            ..
                        } if *health <= 0
                            && actor
                                == ExactActorRef(ActorRef::from_scoped_owner_parts(
                                    self.carrier.runtime_scope,
                                    self.carrier.scope_generation,
                                    position.actor_local_id,
                                    position.actor_local_generation,
                                ))
                    )
                })
    }

    /// Death evidence for an opaque placement reference, including lethal slots whose
    /// corpses have not been bound to a durable item yet.
    pub fn knows_creature_death(&self, identity: [u8; 16], generation: u64) -> bool {
        let matches = |actor: ExactActorRef| {
            actor.actor_local_generation() == generation && actor.placement_identity() == identity
        };
        self.carrier
            .corpse_projections
            .iter()
            .any(|corpse| matches(corpse.occurrence.actor))
            || self.carrier.occupied.iter().any(|index| {
                let Some(Slot::CreatureOccupied {
                    health,
                    position: Some(position),
                    ..
                }) = usize::try_from(*index)
                    .ok()
                    .and_then(|index| self.carrier.slots.get(index))
                else {
                    return false;
                };
                *health <= 0
                    && matches(ExactActorRef(ActorRef::from_scoped_owner_parts(
                        self.carrier.runtime_scope,
                        self.carrier.scope_generation,
                        position.actor_local_id,
                        position.actor_local_generation,
                    )))
            })
    }

    /// MAP-ITEM-REF-1 Part B: every bound corpse of this generation under the pinned Movement
    /// context, in projection order. A corpse without a binding, or whose projection is gone, is
    /// left out. Read-only.
    pub fn visible_corpses(&self) -> Vec<VisibleRuntimeCorpse> {
        self.carrier
            .bound_corpses(Some(self.pinned_position_context()))
    }

    /// The part of [`Self::visible_corpses`] at most `reach` columns and rows from `centre`, on
    /// every floor, in the same order.
    pub fn visible_corpses_near(
        &self,
        centre: MovementLocalPosition,
        reach: u16,
    ) -> Vec<VisibleRuntimeCorpse> {
        let reach = u32::from(reach);
        self.carrier
            .bound_corpses_where(Some(self.pinned_position_context()), |at| {
                at.x.abs_diff(centre.x) <= reach && at.y.abs_diff(centre.y) <= reach
            })
    }

    /// Include carried bindings so an interrupted drop can be reconciled.
    pub fn corpse_item_binding_ids(&self) -> Vec<[u8; 16]> {
        self.carrier
            .corpse_item_bindings
            .iter()
            .map(|binding| binding.item.item_instance_id)
            .collect()
    }

    /// A carried corpse retains its binding while absent from the visible Ground list.
    pub fn has_corpse_item_binding(&self, item: [u8; 16]) -> bool {
        self.carrier
            .corpse_item_bindings
            .iter()
            .any(|binding| binding.item.item_instance_id == item)
    }

    /// Refresh an existing projection from the current durable Item definition.
    /// The caller holds the item lane across its complete read and this update;
    /// this never creates a binding or changes a death's reward provenance.
    pub fn refresh_corpse_item(
        &mut self,
        item_instance_id: [u8; 16],
        family: &str,
        production_key: &str,
        revision_ref: &str,
    ) -> Result<(), CarrierError> {
        self.owner_fence()?;
        if let Some(binding) = self
            .carrier
            .corpse_item_bindings
            .iter_mut()
            .find(|binding| binding.item.item_instance_id == item_instance_id)
        {
            binding.item.family = family.to_owned();
            binding.item.production_key = production_key.to_owned();
            binding.item.revision_ref = revision_ref.to_owned();
        }
        Ok(())
    }

    /// Relocate a corpse from its durable Ground placement in runtime coordinates.
    pub fn relocate_corpse_item(
        &mut self,
        item_instance_id: [u8; 16],
        position: MovementLocalPosition,
    ) -> Result<(), CarrierError> {
        self.set_corpse_item_ground_position(item_instance_id, Some(position))
    }

    /// Publish a bound corpse's committed location while the item lane is held.
    /// A carried corpse has no Ground position. Keep its original MINT binding
    /// so replaying death settlement cannot show it again.
    pub fn set_corpse_item_ground_position(
        &mut self,
        item_instance_id: [u8; 16],
        position: Option<MovementLocalPosition>,
    ) -> Result<(), CarrierError> {
        self.owner_fence()?;
        if let Some(binding) = self
            .carrier
            .corpse_item_bindings
            .iter_mut()
            .find(|binding| binding.item.item_instance_id == item_instance_id)
            && binding.ground_position != position
        {
            binding.ground_position = position;
            binding.revision = binding.revision.saturating_add(1);
        }
        Ok(())
    }

    /// Reconcile visible bindings against the owner's complete durable Ground read.
    /// The caller holds the Channel's item writer lane through both steps. A
    /// hidden binding can be carried, so preserve its MINT identity for replay
    /// and a later drop until the bounded death projection is evicted.
    pub fn retain_live_corpse_items(&mut self, live: &[[u8; 16]]) -> Result<(), CarrierError> {
        self.owner_fence()?;
        for binding in &mut self.carrier.corpse_item_bindings {
            if binding.ground_position.is_some() && !live.contains(&binding.item.item_instance_id) {
                binding.ground_position = None;
                binding.revision = binding.revision.saturating_add(1);
            }
        }
        Ok(())
    }

    /// MAP-ITEM-REF-1 Part B: the bound corpse whose [`ExactActorRef::corpse_identity`] is
    /// `identity`, as [`Self::visible_corpses`] shows it. Read-only.
    pub fn bound_corpse(&self, identity: [u8; 16]) -> Option<VisibleRuntimeCorpse> {
        let context = self.pinned_position_context();
        self.carrier
            .corpse_projections
            .iter()
            .filter(|projection| projection.position.context == context)
            .map(|projection| projection.occurrence.actor)
            .filter(|actor| actor.corpse_identity() == identity)
            .find_map(|actor| {
                self.carrier
                    .corpse_item_bindings
                    .iter()
                    .filter(|binding| binding.actor == actor)
                    .find_map(|binding| {
                        Some(VisibleRuntimeCorpse {
                            identity,
                            position: binding.ground_position?,
                            revision: binding.revision,
                            item: binding.item.clone(),
                        })
                    })
            })
    }
}
