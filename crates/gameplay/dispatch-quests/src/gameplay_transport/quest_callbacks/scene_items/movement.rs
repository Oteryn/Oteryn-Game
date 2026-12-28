//! Movement ingress for authored Ground scenes.

use crate::content::ReferenceItemField;
use crate::durability::DurabilityError;
use crate::durability::item_loop_move::SourceSceneReceipt;
use crate::durability::quest_world_callback::QuestWorldContext;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::MovementPositionSnapshot;
use crate::foundation::{CommandRef, ExactActorRef};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::gameplay_transport::quest_callbacks::hex;
use crate::gameplay_transport::quest_callbacks::scene_items::PreparedSceneItems;
use crate::map::boot::BundleMap;
use crate::map::view::{EntrySource, MapFacts, compose_tile};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseCommand;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::NativeItemWeights;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;
use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::underwater_drown::underwater;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::scene_items::SceneReceiptIntent;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::scene_items::movement::GroundSceneArrival;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::{local, tile};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::{matches, native};
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, GroundScene};
use oteryn_protocol_oteryn::world_map::MapDefinition;
use sha2::{Digest, Sha256};

#[derive(Clone, Copy)]
pub struct DownItem {
    pub key: Option<ItemKey>,
    pub appearance: u16,
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// True when a committed arrival can never be published: the session no
    /// longer holds the actor, the actor left the entry tile, or it died.
    pub async fn ground_arrival_lost(&self, arrival: GroundSceneArrival) -> bool {
        let runtime = self.runtime.lock().await;
        let states = self.states.spell_states.lock().await;
        runtime
            .bound_attacker_lease(arrival.actor, arrival.session)
            .is_err()
            || runtime.read_actor_position(arrival.actor) != Ok(arrival.entered)
            || states.is_dead(arrival.actor)
    }

    pub async fn publish_ground_scene_arrival(
        &self,
        map: &BundleMap,
        permit: &SpellLanePermit,
        arrival: GroundSceneArrival,
    ) -> Option<MovementPositionSnapshot> {
        let GroundSceneArrival {
            actor,
            session,
            fence,
            entered,
            frame,
            destination,
            scripted_teleport,
            effect,
            optional_pvp,
        } = arrival;
        let mut runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        if runtime.owner_fence().is_err()
            || runtime.encounter_owner_scope()
                != (fence.runtime_scope, fence.scope_ownership_generation)
            || runtime.content_pin().frame_binding_digest() != frame
            || permit.check_scope(fence.runtime_scope).is_err()
            || !runtime
                .bound_attacker_lease(actor, session)
                .is_ok_and(|lease| {
                    lease.character_id().as_bytes() == fence.character_id.as_bytes()
                        && lease.generation() == fence.character_lease_generation
                })
        {
            return None;
        }
        let before = runtime.read_actor_position(actor).ok()?;
        if before.position() == local(destination) {
            return Some(before);
        }
        if before != entered
            || !runtime
                .player_control_facts(actor, session)
                .is_ok_and(|facts| facts.control_loss.is_none())
            || states.is_dead(actor)
            || !states.spell_idle(&runtime, actor, session)
            || !self.states.player_trades.physical(session, None)
        {
            return None;
        }
        let blocked =
            oteryn_gameplay_dispatch_core::gameplay_transport::pvp_live::locks::pz_blocked(
                &states,
                actor,
                session,
                self.owner_now(),
            );
        let doors = crate::map::floor::BundleDoors(&map.facts);
        let proof = crate::map::floor::prepare_scripted_quest_teleport_facing(
            &runtime,
            self.movement_cells(),
            actor,
            session,
            before,
            local(destination),
            blocked,
            &doors,
            None,
            scripted_teleport,
        )
        .ok()?;
        let after = runtime.commit_source_step(proof).ok()?;
        let now = self.owner_now().get();
        states.stage_special_movement_step(
            &runtime,
            map,
            actor,
            session,
            now,
            Some(before.position()),
            after.position(),
            optional_pvp,
        );
        states.stage_underwater_step(
            &runtime,
            actor,
            session,
            now,
            underwater(map, before.position()),
            underwater(map, after.position()),
        );
        if let Some(effect) = effect {
            map.facts.emit_movement_effect(tile(destination), effect);
        }
        Some(after)
    }
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    #[allow(
        clippy::too_many_arguments,
        reason = "binds the movement, callback placement and Ground mutation to one Channel lane"
    )]
    pub async fn step_ground_scene(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        command: CommandRef,
        entered: MovementPositionSnapshot,
        map: &BundleMap,
        callback: &Callback,
        key: u64,
    ) -> Option<MovementPositionSnapshot> {
        let session = command.game_session_id();
        if !self
            .reconcile_parked_scene_items(self.scene_receipt_key(map, key), Some(permit))
            .await
        {
            return None;
        }
        let scene = callback.effects.ground_scene.as_ref()?;
        let source = callback.selector.native.as_ref()?;
        let native_state = self.active_generation?.native_gameplay()?;
        let optional_pvp = match self
            .host
            .special_movement_policy(permit, actor, session)
            .await
        {
            Ok(policy) => policy,
            Err(busy) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::flag_busy(busy);
                return None;
            }
        };
        let closed = crate::map::floor::BundleDoors(&map.facts);
        let (index, context, teleport) = {
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            if runtime.read_actor_position(actor) != Ok(entered)
                || native(entered.position()) != Some(tile(source.position))
                || permit
                    .check_scope(runtime.binding().runtime_scope())
                    .is_err()
                || !runtime
                    .player_control_facts(actor, session)
                    .is_ok_and(|facts| facts.control_loss.is_none())
                || states.is_dead(actor)
                || !states.spell_idle(&runtime, actor, session)
                || !self.states.player_trades.physical(session, None)
                || !matches(map, callback, key)
            {
                return None;
            }
            let teleport = if let Some(to) = callback.teleport {
                let blocked =
                    oteryn_gameplay_dispatch_core::gameplay_transport::pvp_live::locks::pz_blocked(
                        &states,
                        actor,
                        session,
                        self.owner_now(),
                    );
                Some(
                    crate::map::floor::prepare_scripted_quest_teleport_facing(
                        &runtime,
                        self.movement_cells(),
                        actor,
                        session,
                        entered,
                        local(to),
                        blocked,
                        &closed,
                        None,
                        callback.effects.scripted_teleport,
                    )
                    .ok()?,
                )
            } else {
                None
            };
            (
                oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::pinned_index(
                    &runtime,
                    self.active_generation,
                )?,
                QuestWorldContext {
                    map_revision: crate::map::overlay::map_revision(map.overlay.base()),
                    content_revision: format!(
                        "sha256:{}",
                        hex(&runtime.content_pin().server_artifact_digest())
                    ),
                    placement_context: runtime.content_pin().frame_binding_digest().to_vec(),
                    reset_epoch: self.reset_epoch,
                    actor_placement: actor.placement_identity(),
                    movement_revision: entered.revision(),
                    party: Vec::new(),
                },
                teleport,
            )
        };
        let ground = self
            .host
            .loop_ground(map.overlay.base(), Some(index))
            .await?;
        let facts = ground.facts(&map.facts);
        let observe = |position| {
            let at = tile(position);
            if map.facts.house_tile(at) || map.facts.phase_tile(at).ok()?.is_some() {
                return None;
            }
            let composed = compose_tile(ground.overlay(), &facts, at).ok()??;
            let mut items = Vec::new();
            for entry in composed.entries {
                if entry.facts.terrain_kind.is_some()
                    || matches!(entry.source, EntrySource::Base { ordinal: 0, .. })
                {
                    continue;
                }
                let policy = if let MapDefinition::Item(reference) = entry.facts.definition {
                    index
                        .definition_at(reference)
                        .and_then(|(key, revision)| native_state.item_policy(key, revision))
                } else {
                    None
                };
                if policy
                    .is_some_and(|policy| policy.record().attributes.always_on_top == Some(true))
                {
                    continue;
                }
                let movable = !entry.facts.bound
                    && policy.is_some_and(|policy| {
                        matches!(&policy.record().semantics.physical,
                        ReferenceItemField::Known(physical)
                            if physical.movable == ReferenceItemField::Known(true))
                    });
                let key = match entry.source {
                    EntrySource::Base { placement_key, .. } if movable => {
                        if self
                            .states
                            .loop_ground
                            .pending_origin(placement_key)?
                            .is_some()
                        {
                            return None;
                        }
                        Some(ItemKey::MapBase {
                            bundle_digest: map.overlay.base().digest(),
                            placement_key,
                            reset_epoch: self.reset_epoch,
                        })
                    }
                    EntrySource::Ground(id) if movable => Some(ItemKey::Instance(id)),
                    _ => None,
                };
                items.push(DownItem {
                    key,
                    appearance: entry.facts.appearance_id,
                });
            }
            Some(items)
        };
        let items: Vec<_> = match scene {
            GroundScene::Rotate { cells } => {
                GroundScene::rotation_moves(cells, |from| {
                    // Crystal inserts new down-items at the front of its vector
                    // and the script selects the final down-item in that vector.
                    // The rendered Channel stack is ordered bottom first.
                    Ok::<_, ()>(observe(from).ok_or(())?.into_iter().next())
                })
                .ok()?
                .into_iter()
                .filter_map(|(from, to, item)| Some((item.key?, tile(from), tile(to))))
                .collect()
            }
            GroundScene::Solve { groups } => {
                let mut board = std::collections::BTreeMap::new();
                for cell in groups.iter().flat_map(|group| &group.cells) {
                    let items = observe(*cell)?;
                    let [item] = items.as_slice() else {
                        return None;
                    };
                    board.insert(*cell, (item.appearance, item.key?));
                }
                if !GroundScene::solved(groups, |cell| board.get(&cell).map(|item| item.0)) {
                    return None;
                }
                let mut sources: Vec<_> = board.keys().copied().collect();
                let destinations = sources.clone();
                sources.sort_by_cached_key(|cell| {
                    Sha256::new()
                        .chain_update(b"oteryn:quest-ground-scene-shuffle:v1")
                        .chain_update(command.command_id().get().to_be_bytes())
                        .chain_update(cell.x.to_be_bytes())
                        .chain_update(cell.y.to_be_bytes())
                        .finalize()
                });
                if sources
                    .iter()
                    .zip(&destinations)
                    .all(|(from, to)| board[from].0 == board[to].0)
                {
                    let first = sources.first()?;
                    let other = sources
                        .iter()
                        .position(|cell| board[cell].0 != board[first].0)?;
                    sources.swap(0, other);
                }
                // Every move is one custody write in a single bounded pass. An item
                // whose tile already shows the shuffled appearance stays there.
                let moves: Vec<_> = sources
                    .iter()
                    .map(|from| board[from].0)
                    .zip(destinations)
                    .filter(|(wanted, to)| *wanted != board[to].0)
                    .collect();
                let mut free = std::collections::BTreeMap::<_, Vec<_>>::new();
                for (_, cell) in &moves {
                    free.entry(board[cell].0).or_default().push(*cell);
                }
                moves
                    .into_iter()
                    .map(|(wanted, to)| {
                        let from = free.get_mut(&wanted)?.pop()?;
                        Some((board[&from].1, tile(from), tile(to)))
                    })
                    .collect::<Option<_>>()?
            }
        };
        if !items.is_empty() {
            let fence = self.current_quest_fence(session).await.ok()??;
            if !matches!(
                self.root
                    .check_character_world_callback(
                        self.character,
                        self.holder,
                        fence,
                        &callback.key,
                        std::sync::Arc::clone(self.quest_catalogue.as_ref()?),
                        permit,
                        context.clone(),
                        Some(native_state),
                    )
                    .await,
                Ok(true)
            ) {
                return None;
            }
            let prepared = self
                .host
                .prepare_scene_item_batch(
                    map,
                    native_state,
                    index,
                    UseCommand {
                        game_session_id: session,
                        command_id: command.command_id().get(),
                        item_fence: Some(fence.item_fence()),
                    },
                    key,
                    fence.item_fence(),
                    &context,
                    items
                        .into_iter()
                        .map(|(item, from, to)| (item, from, to, None))
                        .collect(),
                    false,
                    true,
                )
                .await
                .ok()?;
            let frame = {
                let runtime = self.runtime.lock().await;
                if runtime.read_actor_position(actor) != Ok(entered)
                    || !runtime
                        .player_control_facts(actor, session)
                        .is_ok_and(|facts| facts.control_loss.is_none())
                    || !matches(map, callback, key)
                    || !self
                        .states
                        .loop_ground
                        .current_for(&runtime, map.overlay.base())
                        .is_some_and(|current| std::sync::Arc::ptr_eq(&current, &ground))
                {
                    return None;
                }
                runtime.content_pin().frame_binding_digest()
            };
            let arrival = callback.teleport.map(|destination| GroundSceneArrival {
                actor,
                session,
                fence,
                entered,
                frame,
                destination,
                scripted_teleport: callback.effects.scripted_teleport,
                effect: callback.effects.teleport_effect,
                optional_pvp,
            });
            if let Some(snapshot) = self
                .commit_ground_scene_items(permit, map, key, prepared, arrival)
                .await
                .ok()?
            {
                return Some(snapshot);
            }
        }
        let mut runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        if runtime.read_actor_position(actor) != Ok(entered)
            || !runtime
                .player_control_facts(actor, session)
                .is_ok_and(|facts| facts.control_loss.is_none())
        {
            return None;
        }
        let Some(proof) = teleport else {
            return Some(entered);
        };
        let snapshot = runtime.commit_source_step(proof).ok()?;
        states.stage_special_movement_step(
            &runtime,
            map,
            actor,
            session,
            self.owner_now().get(),
            Some(entered.position()),
            snapshot.position(),
            optional_pvp,
        );
        states.stage_underwater_step(
            &runtime,
            actor,
            session,
            self.owner_now().get(),
            underwater(map, entered.position()),
            underwater(map, snapshot.position()),
        );
        if let Some(effect) = callback.effects.teleport_effect
            && let Some(at) = native(snapshot.position())
        {
            map.facts.emit_movement_effect(at, effect);
        }
        Some(snapshot)
    }

    #[allow(clippy::result_unit_err)]
    pub async fn commit_ground_scene_items(
        &self,
        permit: &SpellLanePermit,
        map: &BundleMap,
        key: u64,
        prepared: PreparedSceneItems,
        arrival: Option<GroundSceneArrival>,
    ) -> Result<Option<MovementPositionSnapshot>, ()> {
        let Some(native) = self
            .active_generation
            .and_then(|generation| generation.native_gameplay())
        else {
            return Err(());
        };
        let Some(last) = prepared.moves.last() else {
            return Err(());
        };
        let intent = SceneReceiptIntent {
            character: prepared.fence.character_id,
            original_use: None,
            command: last.command,
            request: last.request.clone(),

            ground_arrival: arrival,
            opening: None,
        };
        let Ok(Some(mut attempt)) = self
            .states
            .quest_callbacks
            .scene_item_receipts
            .claim(self.scene_receipt_key(map, key), Some(intent))
        else {
            return Err(());
        };
        let cache = oteryn_gameplay_dispatch_core::gameplay_transport::loop_move::GroundChange(
            Some(&self.states.loop_ground),
        );
        // A board move can land on the cell of another map item, so every map item
        // becomes a Ground item before the first move. Those passes are resumable;
        // the moves stay one pass, because half a shuffle is another board.
        let minted = self
            .root
            .materialize_source_scene_items(
                permit,
                self.character,
                self.holder,
                prepared.fence,
                prepared.moves,
            )
            .await;
        let Ok(Ok(moves)) = minted else {
            // No move was sent, so the receipt has nothing to resolve.
            attempt.settled = true;
            return Err(());
        };
        let result = self
            .root
            .commit_source_scene_item_moves(
                permit,
                self.character,
                self.holder,
                prepared.fence,
                &NativeItemWeights(native).with_wheel(self.premium_coordinator),
                moves,
            )
            .await;
        drop(cache);
        match result {
            Ok(Ok(())) => {}
            Err(DurabilityError::CommitOutcomeUnknown) => {
                match self.read_scene_item_receipt(&attempt.intent).await {
                    Ok(SourceSceneReceipt::Committed) => {}
                    Ok(SourceSceneReceipt::Absent) => {
                        attempt.settled = true;
                        return Err(());
                    }
                    _ => return Err(()),
                }
            }
            _ => {
                attempt.settled = true;
                return Err(());
            }
        };
        let snapshot = match arrival {
            Some(arrival) => Some(
                self.publish_ground_scene_arrival(map, permit, arrival)
                    .await
                    .ok_or(())?,
            ),
            None => None,
        };
        attempt.settled = true;
        for (item, destination) in prepared.destinations {
            self.states
                .browse_fields
                .committed_move(item, Some(destination));
        }
        Ok(snapshot)
    }
}
