use super::super::item_ref_admission::{NativeItemWeights, definition_ref, pinned_index};
use super::super::world_spatial::VisibleKind;
use super::*;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::durability::{DurabilityError, spell_item_transaction as item_tx};

use oteryn_protocol_oteryn::world_spatial::StepDirection;

pub(super) struct TradeRead {
    pub(super) binding: ChannelRuntimeAssignmentBinding,
    pub(super) digest: [u8; 32],
    positions: [crate::foundation::MovementPositionSnapshot; 2],
    objects_revision: u64,
    sight: crate::durability::native_world_read::TradeSightRead,
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn trade_open(
        &self,
        admitted: AdmittedSession,
    ) -> Option<()> {
        let actor = admitted.runtime_actor?;
        let command_id = admitted.continuity.next_command_id;
        let name = match super::super::connection::join_recovery::join_name(actor) {
            Some(name) => name.as_str().ok()?.to_owned(),
            None => {
                let budget =
                    crate::gameplay_transport::AdmissionRetryBudget::for_foreground_command(
                        self.root,
                    )
                    .inspect_err(|error| {
                        super::super::operator_event(&format!(
                            "event=join_prepare_failed phase=trade_holder error={error:?} command_id={command_id}",
                        ));
                    })
                    .ok()?;
                Box::pin(self.chat_speaker_name_with_budget(admitted.game_session_id, &budget))
                    .await
                    .inspect_err(|error| {
                        super::super::operator_event(&format!(
                            "event=join_prepare_failed phase=trade_character error={error:?} command_id={command_id}",
                        ));
                    })
                    .ok()?
                    .0
            }
        };
        let (runtime, states) = self.runtime_with_spell_states().await;
        runtime
            .player_control_facts(actor, admitted.game_session_id)
            .inspect_err(|error| {
                super::super::operator_event(&format!(
                    "event=join_prepare_failed phase=trade_actor error={error:?} command_id={command_id}",
                ));
            })
            .ok()?;
        if !states.current_cooldown_transport(
            actor, admitted.game_session_id, admitted.continuity.connection_generation,
        ) {
            return None;
        }
        let mut book = self.states.player_trades.0.lock().ok()?;
        if book.live.get(&admitted.game_session_id).is_some_and(|old|
            old.admitted.continuity.connection_generation > admitted.continuity.connection_generation
        ) {
            return None;
        }
        if let Some(old) = book.live.get(&admitted.game_session_id)
            && old.admitted.continuity.connection_generation
                != admitted.continuity.connection_generation
            && let Some(record) = book.record(admitted.game_session_id)
            && record.request.is_none()
        {
            book.close(&record, ResultCode::Cancelled)?;
        }
        let live = book.live.entry(admitted.game_session_id).or_insert(Live {
            admitted,
            actor,
            name: name.clone(),
            revision: 1,
            state: State::default(),
            inventory_changed: false,
            rate: Rate::default(),
        });
        live.admitted = admitted;
        live.actor = actor;
        live.name = name;
        Some(())
    }

    pub(in crate::gameplay_transport) fn trade_snapshot(
        &self,
        admitted: AdmittedSession,
    ) -> Option<(u64, State, bool)> {
        let book = self.states.player_trades.0.lock().ok()?;
        let live = book.live.get(&admitted.game_session_id)?;
        (live.admitted.continuity.connection_generation == admitted.continuity.connection_generation)
            .then(|| (live.revision, live.state.clone(), live.inventory_changed))
    }

    pub(super) async fn trade_fences(
        &self,
        lives: &[Live; 2],
    ) -> Result<[CurrentCharacterItemFence; 2], CheckError> {
        let mut fences = Vec::new();
        for live in lives {
            let current = super::super::FreshAdmissionStore::from_root(self.root.clone())
                .current_session_at(live.admitted.game_session_id)
                .await
                .map_err(CheckError::from)?
                .0;
            if current.session_state() != super::super::GameSessionState::Active {
                return Err(ResultCode::Stale.into());
            }
            let fence = super::super::item_fence_of(current).ok_or(ResultCode::Rejected)?;
            if Some(fence) != live.admitted.item_fence {
                return Err(ResultCode::Stale.into());
            }
            fences.push(fence);
        }
        fences.try_into().map_err(|_| ResultCode::Rejected.into())
    }

    pub(super) fn capture_trade_pair(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &crate::gameplay_transport::actor_spell::ChannelSpellStates,
        lives: &[Live; 2],
    ) -> Result<[crate::foundation::MovementPositionSnapshot; 2], CheckError> {
        if lives
            .iter()
            .any(|live| self.source_boss_publishing(live.admitted.game_session_id))
        {
            return Err(ResultCode::PartnerBusy.into());
        }
        for live in lives {
            let facts = runtime
                .player_control_facts(live.actor, live.admitted.game_session_id)
                .map_err(|_| ResultCode::Stale)?;
            if facts.control_loss.is_some()
                || states.is_dead(live.actor)
                || states.has_pending_spell_commit(live.actor, live.admitted.game_session_id)
            {
                return Err(ResultCode::Stale.into());
            }
        }
        let binding = runtime.binding();
        if !binding.matches_committed_assignment(
            binding.world_id(),
            binding.channel_id().ok_or(ResultCode::Rejected)?,
            self.holder.fact().node_id(),
            self.holder.fact().registration_revision(),
            binding.scope_generation().get(),
            binding.source_revision(),
            &format!("runtime-scope-assignment:{}", binding.source_revision()),
        ) {
            return Err(ResultCode::Rejected.into());
        }
        runtime.owner_fence().map_err(|_| ResultCode::Rejected)?;
        let positions = lives
            .each_ref()
            .map(|l| runtime.read_actor_position(l.actor));
        let [Ok(a), Ok(b)] = positions else {
            return Err(ResultCode::Stale.into());
        };
        let [from, to] = [a.position(), b.position()];
        if from.floor != to.floor || from.x.abs_diff(to.x).max(from.y.abs_diff(to.y)) > 2 {
            return Err(ResultCode::TooFar.into());
        }
        if lives[0].actor == lives[1].actor
            || lives[0].admitted.controller.is_none()
            || lives[0].admitted.controller.map(|c| c.account_id)
                == lives[1].admitted.controller.map(|c| c.account_id)
        {
            return Err(ResultCode::Rejected.into());
        }
        // Use the same bounded interest selection as domain 1, including its 256-result cut.
        let visible = runtime.visible_entities();
        let entities = visible
            .players
            .iter()
            .map(|e| (VisibleKind::Player, e))
            .chain(visible.creatures.iter().map(|e| (VisibleKind::Creature, e)))
            .chain(visible.npcs.iter().map(|e| (VisibleKind::Npc, e)))
            .map(|(kind, e)| super::super::world_spatial::ChannelEntity {
 source_icons: oteryn_protocol_oteryn::world_spatial_entities::NativeCreatureIcons::default(),
                motion: None,
                display_name: None,
                health_percent: 100,
                direction: match runtime
                    .read_actor_position(e.actor)
                    .ok()
                    .and_then(|at| at.facing())
                {
                    Some(crate::foundation::MovementFacing::North) => StepDirection::North,
                    Some(crate::foundation::MovementFacing::East) => StepDirection::East,
                    Some(crate::foundation::MovementFacing::West) => StepDirection::West,
                    Some(crate::foundation::MovementFacing::South) | None => StepDirection::South,
                },
                kind,
                identity: e.actor.placement_identity(),
                generation: e.generation,
                position: super::super::world_spatial::ActorPosition {
                    x: e.position.x,
                    y: e.position.y,
                    floor: e.position.floor,
                },
                revision: e.revision,
            })
            .chain(super::super::item_ref_admission::visible_corpses(
                runtime,
                self.active_generation,
            ))
            .collect::<Vec<_>>();
        for side in 0..2 {
            let channel = super::super::world_spatial::ChannelEntities {
                observer: lives[side].actor.placement_identity(),
                content_generation: runtime.content_pin().client_artifact_digest(),
                entities: entities.clone(),
                lights: Default::default(),
                observed_at_ms: self.owner_now().get() / 1000,
            };
            let mut view = super::super::world_spatial::SessionVisibility::default();
            view.snapshot(&channel, &mut |_| Ok(()))
                .map_err(|_| ResultCode::Rejected)?;
            if !view.shows(entity(lives[1 - side].actor)) {
                return Err(ResultCode::Rejected.into());
            }
        }
        Ok([a, b])
    }

    pub(super) async fn capture_trade_read(
        &self,
        runtime: &ChannelRuntimeV1,
        lives: &[Live; 2],
    ) -> Result<TradeRead, CheckError> {
        pinned_index(runtime, self.active_generation).ok_or(ResultCode::Rejected)?;
        let room = self.rooms().gate_attack_target().ok_or(ResultCode::Rejected)?;
        let states = self.states.spell_states.lock().await;
        let positions = self.capture_trade_pair(runtime, &states, lives)?;
        let objects = self.door.lock().await;
        let sight = crate::durability::native_world_read::TradeSightRead::prepare(
            room, runtime, &*objects, positions[0].position(), positions[1].position(),
        ).map_err(|_| ResultCode::TooFar)?;
        Ok(TradeRead {
            binding: runtime.binding(),
            digest: runtime.content_pin().server_artifact_digest(),
            positions,
            objects_revision: objects.revision(),
            sight,
        })
    }

    pub(super) async fn read_trade_sight(
        &self,
        captured: &TradeRead,
        fence: &CurrentCharacterItemFence,
        command: CommandRef,
    ) -> Result<(), CheckError> {
        let room = self.rooms().gate_attack_target().ok_or(ResultCode::Rejected)?;
        if !captured.sight.read(self.root, self.character, self.holder, room, fence, command)
            .await.map_err(CheckError::from)?
        {
            return Err(ResultCode::TooFar.into());
        }
        Ok(())
    }

    pub(super) async fn validate_trade_read(
        &self,
        runtime: &ChannelRuntimeV1,
        lives: &[Live; 2],
        captured: &TradeRead,
    ) -> Result<(), CheckError> {
        let states = self.states.spell_states.lock().await;
        let objects = self.door.lock().await;
        if runtime.binding() != captured.binding
            || runtime.content_pin().server_artifact_digest() != captured.digest
            || self.capture_trade_pair(runtime, &states, lives)? != captured.positions
            || objects.revision() != captured.objects_revision
        {
            return Err(ResultCode::Stale.into());
        }
        Ok(())
    }

    pub(super) async fn trade_pair(
        &self,
        permit: &SpellLanePermit,
        runtime: &ChannelRuntimeV1,
        lives: &[Live; 2],
        command: CommandRef,
    ) -> Result<(), CheckError> {
        let [a, b] = {
            let states = self.states.spell_states.lock().await;
            self.capture_trade_pair(runtime, &states, lives)?
                .map(|position| position.position())
        };
        let fences = self.trade_fences(lives).await?;
        for fence in fences {
            if fence.runtime_scope != runtime.binding().runtime_scope()
                || fence.scope_ownership_generation != runtime.binding().scope_generation()
            {
                return Err(ResultCode::Stale.into());
            }
        }
        let digest = runtime.content_pin().server_artifact_digest();
        pinned_index(runtime, self.active_generation).ok_or(ResultCode::Rejected)?;
        let room = self
            .rooms()
            .gate_attack_target()
            .ok_or(ResultCode::Rejected)?;
        let objects = self.door.lock().await;
        let mut context = (self, permit, runtime, &*objects, room);
        let sight = (match self.root.checkout_semantic_pass().checkout_outcome() { crate::durability::CheckoutOutcome::Acquired(pass) => Ok(pass), crate::durability::CheckoutOutcome::Busy(busy) => { crate::gameplay_transport::flag_busy(busy); Err(crate::durability::DurabilityError::RootNotReady) }, crate::durability::CheckoutOutcome::Failed(error) => Err(error), })
            .map_err(CheckError::from)?
            .run_with_context(&mut context, move |holder, deadline, ctx| {
                Box::pin(async move {
                    let (owner, permit, runtime, objects, room) = ctx;
                    let mut tx = item_tx::begin_spell_owner_transaction(holder, deadline).await?;
                    let side =
                        usize::from(command.game_session_id() == lives[1].admitted.game_session_id);
                    let authority = item_tx::assert_spell_item_authority_in_transaction(
                        &mut tx,
                        permit,
                        owner.root,
                        owner.character,
                        owner.holder,
                        &fences[side],
                        command,
                        digest,
                    )
                    .await
                    .map_err(|_| DurabilityError::Unavailable)?;
                    let from = crate::spell::chain::TilePosition {
                        x: a.x,
                        y: a.y,
                        floor: a.floor,
                    };
                    let to = crate::spell::chain::TilePosition {
                        x: b.x,
                        y: b.y,
                        floor: b.floor,
                    };
                    // Occupied endpoints still need a qualified current map read, including
                    // the same-cell case whose endpoint-exclusive sight path is empty.
                    for p in [from, to] {
                        let flags = super::super::actor_spell::native_combat_cast::read_tile(
                            &mut tx, &authority, room, runtime, objects, p,
                        )
                        .await
                        .map_err(|_| DurabilityError::Unavailable)?;
                        if !flags.present {
                            return Ok(false);
                        }
                    }
                    for (p, exempt) in
                        super::super::actor_spell::native_combat_cast::sight_steps(from, to)
                            .map_err(|_| DurabilityError::Unavailable)?
                    {
                        let flags = super::super::actor_spell::native_combat_cast::read_tile(
                            &mut tx, &authority, room, runtime, objects, p,
                        )
                        .await
                        .map_err(|_| DurabilityError::Unavailable)?;
                        if !flags.present || (!exempt && flags.projectile) {
                            return Ok(false);
                        }
                    }
                    Ok(true)
                })
            })
            .await
            .map_err(CheckError::from)?;
        if !sight {
            return Err(ResultCode::TooFar.into());
        }
        Ok(())
    }

    pub(super) fn trade_lives(&self, record: &Record) -> Option<[Live; 2]> {
        let book = self.states.player_trades.0.lock().ok()?;
        Some([
            book.live.get(&record.sessions[0])?.clone(),
            book.live.get(&record.sessions[1])?.clone(),
        ])
    }
    pub(super) async fn trade_unchanged(
        &self,
        record: &Record,
        fences: [CurrentCharacterItemFence; 2],
    ) -> Result<(), CheckError> {
        for (side, fence) in fences.iter().enumerate() {
            let current = self
                .root
                .read_character_backpack(self.character, fence.character_id)
                .await
                .map_err(|error| match error {
                    crate::durability::item_transfer::ItemTransferError::Unavailable(error) => {
                        CheckError::from(error)
                    }
                    _ => ResultCode::Rejected.into(),
                })?;
            if current != record.backpacks[side] {
                return Err(ResultCode::Stale.into());
            }
        }
        Ok(())
    }
    pub(super) fn trade_contents(
        &self,
        runtime: &ChannelRuntimeV1,
        root: &TradeLeaf,
    ) -> Result<Vec<wire::ContentsItem>, CheckError> {
        use crate::content::ReferenceItemField::Known;
        let native = self
            .active_generation
            .and_then(|g| g.native_gameplay())
            .ok_or(ResultCode::Rejected)?;
        let mut tree = Vec::new();
        for (index, leaf) in std::iter::once(root).chain(root.contents()).enumerate() {
            let (definition, _) = leaf
                .definition_and_quantity()
                .map_err(|_| ResultCode::Rejected)?;
            let policy = native
                .item_policy(&definition.production_key, &definition.revision_ref)
                .ok_or(ResultCode::NotTradeable)?;
            let Known(presentation) = &policy.record().semantics.presentation else {
                return Err(ResultCode::NotTradeable.into());
            };
            let Known(name) = &presentation.name else {
                return Err(ResultCode::NotTradeable.into());
            };
            tree.push(wire::ContentsItem {
                item: self.trade_projection(runtime, leaf)?,
                parent: if index == 0 {
                    None
                } else {
                    root.parent_index(index - 1)
                        .map_err(|_| ResultCode::Rejected)?
                },
                name: name.clone(),
            });
        }
        Ok(tree)
    }
    pub(super) fn trade_projection(
        &self,
        runtime: &ChannelRuntimeV1,
        leaf: &TradeLeaf,
    ) -> Result<wire::Offer, CheckError> {
        let (definition, count) = leaf
            .definition_and_quantity()
            .map_err(|_| ResultCode::Rejected)?;
        let index = pinned_index(runtime, self.active_generation).ok_or(ResultCode::Rejected)?;
        let native = self
            .active_generation
            .and_then(|g| g.native_gameplay())
            .ok_or_else(|| {
                CheckError::Caused(CommandOutcome::rejected("native_gameplay_missing"))
            })?;
        let Some((tradeable, pickupable)) =
            NativeItemWeights(native).player_trade_flags(&definition)
        else {
            return Err(ResultCode::NotTradeable.into());
        };
        let facts = crate::durability::item_loop_move::ItemLoopContent::loop_facts(
            &NativeItemWeights(native),
            &definition,
        )
        .ok_or(ResultCode::NotTradeable)?;
        if !crate::durability::item_transfer::stack_maximum(facts.stack)
            .is_ok_and(|(maximum, _)| (1..=maximum).contains(&count))
        {
            return Err(ResultCode::NotTradeable.into());
        }
        oteryn_gameplay_economy::player_trade::LeafFacts {
            direct_backpack_entry: true,
            is_main_backpack: false,
            has_contents: false,
            pickupable,
            tradeable,
            quantity: count,
        }
        .check()
        .map_err(CheckError::from)?;
        let reference = definition_ref(index, &definition).ok_or(ResultCode::NotTradeable)?;
        let mut offer = leaf.project_offer(reference.get()).map_err(|_| ResultCode::Rejected)?;
        if self.active_generation.is_some_and(|generation|
            generation.identity().client_artifact_digest() == runtime.content_pin().client_artifact_digest()
        ) {
            offer.appearance_id = super::super::item_ref_admission::native_item_appearance(
                native, &definition.production_key, &definition.revision_ref,
            );
        }
        Ok(offer)
    }
}
