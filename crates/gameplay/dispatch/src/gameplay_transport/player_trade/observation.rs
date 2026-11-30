use super::super::item_ref_admission::{NativeItemWeights, definition_ref, pinned_index};
use super::super::world_spatial::VisibleKind;
use super::*;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::durability::{DurabilityError, native_world_read::PreparedProjectileTileRead};
use crate::foundation::MovementLocalPosition;

#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static TRADE_READ_PAUSE:
        std::cell::RefCell<Option<std::sync::Arc<[tokio::sync::Notify; 2]>>>;
}

#[derive(PartialEq, Eq)]
pub(super) struct TradeGeometry {
    pub binding: ChannelRuntimeAssignmentBinding,
    pub digest: [u8; 32],
    activation: u64,
    pub positions: [MovementLocalPosition; 2],
    pub tiles: Vec<(PreparedProjectileTileRead, bool)>,
}

pub(super) struct TradeRead {
    pub geometry: TradeGeometry,
    pub lane_sequence: u64,
}

use oteryn_protocol_oteryn::world_spatial::StepDirection;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn trade_open(
        &self,
        admitted: AdmittedSession,
    ) -> Option<()> {
        let actor = admitted.runtime_actor?;
        let name = self.chat_speaker_name(admitted.game_session_id).await?.0;
        let runtime = self.runtime.lock().await;
        runtime.owner_fence().ok()?;
        if runtime.player_control_facts(actor, admitted.game_session_id)
            .ok()?.control_loss.is_some()
        {
            return None;
        }
        let mut book = self.states.player_trades.0.lock().ok()?;
        if book.live.get(&admitted.game_session_id).is_some_and(|live| {
            live.admitted.continuity.connection_generation > admitted.continuity.connection_generation
        }) {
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

    fn trade_pair_local(
        &self,
        runtime: &ChannelRuntimeV1,
        lives: &[Live; 2],
    ) -> Result<[crate::foundation::MovementLocalPosition; 2], CheckError> {
        let states = self.states.spell_states.try_lock().map_err(|_| CheckError::Changed)?;
        for live in lives {
            let facts = runtime
                .player_control_facts(live.actor, live.admitted.game_session_id)
                .map_err(|_| ResultCode::Stale)?;
            if facts.control_loss.is_some() || states.is_dead(live.actor) {
                return Err(ResultCode::Stale.into());
            }
            if states.has_pending_spell_commit(live.actor, live.admitted.game_session_id) {
                return Err(CheckError::Changed);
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

    fn prepare_trade_sight(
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

    pub(super) fn trade_geometry(
        &self,
        runtime: &ChannelRuntimeV1,
        lives: &[Live; 2],
    ) -> Result<TradeGeometry, CheckError> {
        let positions = self.trade_pair_local(runtime, lives)?;
        let room = self.rooms().gate_attack_target().ok_or(ResultCode::Rejected)?;
        let objects = self.door.try_lock().map_err(|_| CheckError::Changed)?;
        Ok(TradeGeometry {
            binding: runtime.binding(),
            digest: runtime.content_pin().server_artifact_digest(),
            activation: runtime.content_pin().activation_sequence(),
            positions,
            tiles: self.prepare_trade_sight(room, runtime, &objects, positions)?,
        })
    }

    pub(super) async fn trade_read(
        &self,
        lives: &[Live; 2],
        record: Option<&Record>,
    ) -> Result<TradeRead, CheckError> {
        let runtime = self.runtime.lock().await;
        self.prepare_trade_read(&runtime, lives, record)
    }

    pub(super) fn prepare_trade_read(
        &self,
        runtime: &ChannelRuntimeV1,
        lives: &[Live; 2],
        record: Option<&Record>,
    ) -> Result<TradeRead, CheckError> {
        if record.is_some_and(|record| record.binding != runtime.binding()
            || record.digest != runtime.content_pin().server_artifact_digest())
        {
            return Err(ResultCode::Stale.into());
        }
        if lives.iter().any(|live| live.admitted.item_fence.is_none()) {
            return Err(CheckError::Changed);
        }
        Ok(TradeRead {
            lane_sequence: self.spell_lane.idle_sequence().ok_or(CheckError::Changed)?,
            geometry: self.trade_geometry(runtime, lives)?,
        })
    }

    pub(super) async fn read_trade_sight(
        &self,
        read: &TradeRead,
        lives: &[Live; 2],
    ) -> Result<[CurrentCharacterItemFence; 2], CheckError> {
        let [Some(a), Some(b)] = lives.each_ref().map(|live| live.admitted.item_fence) else {
            return Err(ResultCode::Stale.into());
        };
        let fences = [a, b];
        let room = self.rooms().gate_attack_target().ok_or(ResultCode::Rejected)?;
        match self.root.observe_trade_sight(self.character, self.holder, fences, room, &read.geometry.tiles).await? {
            Some(true) => Ok(fences),
            Some(false) => Err(ResultCode::TooFar.into()),
            None => Err(ResultCode::Stale.into()),
        }
    }

    pub(super) async fn finish_trade_read(
        &self,
        read: &TradeRead,
        lives: &[Live; 2],
    ) -> Result<(SpellLanePermit, tokio::sync::MutexGuard<'_, ChannelRuntimeV1>), CheckError> {
        #[cfg(test)]
        if let Some(pause) = TRADE_READ_PAUSE.try_with(|pause| pause.borrow_mut().take()).ok().flatten() {
            pause[0].notify_one();
            pause[1].notified().await;
        }
        let runtime = self.runtime.lock().await;
        let permit = self.prove_trade_read(&runtime, read, lives)?;
        Ok((permit, runtime))
    }

    // The lane covers custody and projectile writers, including an intervening wall cast
    // by a third party. Hold it only through this proof and synchronous publication.
    // Callers also compare the trade record and admitted sessions under the book lock.
    pub(super) fn prove_trade_read(
        &self,
        runtime: &ChannelRuntimeV1,
        read: &TradeRead,
        lives: &[Live; 2],
    ) -> Result<SpellLanePermit, CheckError> {
        let permit = self.spell_lane.try_observe(read.lane_sequence).ok_or(CheckError::Changed)?;
        if !self.trade_geometry(runtime, lives).is_ok_and(|current| current == read.geometry) {
            return Err(CheckError::Changed);
        }
        Ok(permit)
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
