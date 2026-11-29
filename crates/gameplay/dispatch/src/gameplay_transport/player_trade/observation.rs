use super::super::item_ref_admission::{NativeItemWeights, definition_ref, pinned_index};
use super::super::world_spatial::VisibleKind;
use super::*;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::durability::{DurabilityError, spell_item_transaction as item_tx};

use oteryn_protocol_oteryn::world_spatial::StepDirection;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn trade_open(
        &self,
        admitted: AdmittedSession,
    ) -> Option<()> {
        let actor = admitted.runtime_actor?;
        let name = self.chat_speaker_name(admitted.game_session_id).await?.0;
        let runtime = self.runtime.lock().await;
        runtime
            .player_control_facts(actor, admitted.game_session_id)
            .ok()?;
        let mut book = self.states.player_trades.0.lock().ok()?;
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

    pub(super) async fn trade_pair_local(
        &self,
        runtime: &ChannelRuntimeV1,
        lives: &[Live; 2],
    ) -> Result<[crate::foundation::MovementLocalPosition; 2], CheckError> {
        let states = self.states.spell_states.lock().await;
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
        drop(states);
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
            .map(|l| runtime.read_actor_position(l.actor).map(|p| p.position()));
        let [Ok(a), Ok(b)] = positions else {
            return Err(ResultCode::Stale.into());
        };
        if a.floor != b.floor || a.x.abs_diff(b.x).max(a.y.abs_diff(b.y)) > 2 {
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
        pinned_index(runtime, self.active_generation).ok_or(ResultCode::Rejected)?;
        Ok([a, b])
    }

    pub(super) fn prepare_trade_sight(
        &self,
        room: &crate::content::QualifiedNativeEntryRoom,
        runtime: &ChannelRuntimeV1,
        objects: &crate::world_runtime::LocalObjectRuntime,
        [a, b]: [crate::foundation::MovementLocalPosition; 2],
    ) -> Result<
        Vec<(
            crate::durability::native_world_read::PreparedProjectileTileRead,
            bool,
        )>,
        CheckError,
    > {
        use crate::durability::native_world_read::PreparedProjectileTileRead;
        let between = crate::spell::world_execution::source_sight_steps(a, b)
            .map_err(|_| ResultCode::Rejected)?;
        // The occupied endpoints still require a qualified tile read.
        [(a, true), (b, true)]
            .into_iter()
            .chain(between)
            .map(|(position, exempt)| {
                let tile = PreparedProjectileTileRead::prepare(room, runtime, objects, position)
                    .map_err(|_| CheckError::from(DurabilityError::Unavailable))?;
                Ok((tile, exempt))
            })
            .collect()
    }

    pub(super) async fn trade_pair(
        &self,
        permit: &SpellLanePermit,
        runtime: &ChannelRuntimeV1,
        lives: &[Live; 2],
        command: CommandRef,
    ) -> Result<(), CheckError> {
        let positions = self.trade_pair_local(runtime, lives).await?;
        let fences = self.trade_fences(lives).await?;
        self.check_trade_scope(runtime.binding(), fences)?;
        let room = self
            .rooms()
            .gate_attack_target()
            .ok_or(ResultCode::Rejected)?;
        let objects = self.door.lock().await;
        let tiles = self.prepare_trade_sight(room, runtime, &objects, positions)?;
        let digest = runtime.content_pin().server_artifact_digest();
        self.read_trade_sight(permit, room, &tiles, fences, command, digest)
            .await
    }

    pub(super) fn check_trade_scope(
        &self,
        binding: ChannelRuntimeAssignmentBinding,
        fences: [CurrentCharacterItemFence; 2],
    ) -> Result<(), CheckError> {
        if fences.iter().any(|fence| {
            fence.runtime_scope != binding.runtime_scope()
                || fence.scope_ownership_generation != binding.scope_generation()
        }) {
            return Err(ResultCode::Stale.into());
        }
        Ok(())
    }

    pub(super) async fn read_trade_sight(
        &self,
        permit: &SpellLanePermit,
        room: &crate::content::QualifiedNativeEntryRoom,
        tiles: &[(
            crate::durability::native_world_read::PreparedProjectileTileRead,
            bool,
        )],
        fences: [CurrentCharacterItemFence; 2],
        command: CommandRef,
        digest: [u8; 32],
    ) -> Result<(), CheckError> {
        let fence = fences
            .into_iter()
            .find(|fence| fence.game_session_id == command.game_session_id())
            .ok_or(ResultCode::Stale)?;
        let mut context = (self, permit, room, tiles);
        let sight = self
            .root
            .try_issue_semantic_pass()
            .map_err(CheckError::from)?
            .run_with_context(&mut context, move |holder, deadline, ctx| {
                Box::pin(async move {
                    let (owner, permit, room, tiles) = ctx;
                    let mut tx = item_tx::begin_spell_owner_transaction(holder, deadline).await?;
                    let authority = item_tx::assert_spell_item_authority_in_transaction(
                        &mut tx,
                        permit,
                        owner.root,
                        owner.character,
                        owner.holder,
                        &fence,
                        command,
                        digest,
                    )
                    .await
                    .map_err(|_| DurabilityError::Unavailable)?;
                    for (tile, exempt) in *tiles {
                        let blocked = tile
                            .read(&mut tx, &authority, room)
                            .await
                            .map_err(|_| DurabilityError::Unavailable)?;
                        if !blocked.is_some_and(|blocked| *exempt || !blocked) {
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
