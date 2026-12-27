//! A carried item used on a creature or an object of a boss fight. The fight checks its row's
//! rules and keeps the place of the use; the item is then taken by the durable owner with no
//! runtime lock held, and only a taken item runs the rules. An item that the player keeps
//! runs them at once. A use whose durable answer got lost is settled from its receipt.

use crate::durability::DurabilityError;
use crate::durability::consume_transform::{
    ConsumeTransformFences, ConsumeTransformRequest, ENCOUNTER_ITEM_RECIPE,
};
use crate::foundation::{
    ChannelRuntimeV1, CommandId, CommandRef, ExactActorRef, GameSessionId, MovementLocalPosition,
};
use crate::gameplay_transport::encounter_phases::open_rooms::{OpenStart, open_room};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::view;
use crate::map::view::MapEntryKey;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{UseCommand, UseOutcome};
use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::boss_room::{
    Aim, ItemAnswer, ItemOffer,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::stage::base_vocation;
use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::{
    PaidEffect, PaidUse, Registry,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::NativeItemWeights;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::matches;
use oteryn_gameplay_dispatch_core::gameplay_transport::world_map::{
    MapHandleTarget, MapViewSource, resolve_map_handle, resolve_map_target,
};
use oteryn_gameplay_quests::quest::world_callbacks;
use oteryn_gameplay_quests::quest::world_callbacks::boss_room::{BossBegin, BossWhen, interned};
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Position};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, encode_item_use_intent,
};

/// So many lost uses are read in one pass; the next pass goes on with the rest.
pub const LOST_USES_PER_PASS: usize = 16;

/// What the player points at, and the items that a fight takes there.
pub struct Pointed<'a> {
    pub aim: Aim,
    pub wanted: Vec<&'static str>,
    /// The open fight that the first such item starts.
    pub start: Option<&'a Callback>,
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    #[allow(clippy::result_unit_err)]
    pub async fn use_fight_item(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        (selected, target): (Option<ItemKey>, Option<ItemKey>),
    ) -> Result<Option<UseOutcome>, ()> {
        let (Some(item_fence), Some(native)) = (
            command.item_fence,
            self.active_generation
                .and_then(|active| active.native_gameplay()),
        ) else {
            return Ok(None);
        };
        let player = (actor, command.game_session_id);
        // Most uses end here, after one look into memory.
        let pointed = match (intent.use_with, &intent.use_with_map_item) {
            (Some(creature), _) => {
                let runtime = self.runtime.lock().await;
                let states = self.states.spell_states.lock().await;
                states
                    .encounter_phases
                    .wanted_items(&runtime, player, creature)
                    .map(|(creature, wanted)| Pointed {
                        aim: Aim::Creature(creature),
                        wanted,
                        start: None,
                    })
            }
            (None, Some(object)) => {
                let mut runtime = self.runtime.lock().await;
                self.object_aim(&mut runtime, actor, object, target)
                    .and_then(|(at, object)| self.object_rules(at, object))
            }
            (None, None) => None,
        };
        let Some(Pointed { aim, wanted, start }) = pointed else {
            return Ok(None);
        };
        let index = native.item_index().ok_or(())?;
        // A use by definition names a kind; one that no rule wants is an ordinary use.
        let wanted: Vec<_> = match intent.target {
            UseTarget::ItemByDefinition(kind) => wanted
                .into_iter()
                .filter(|item| index.definition_ref("Item", item, "definition-r1") == Some(kind))
                .collect(),
            UseTarget::Item(_) => wanted,
            _ => return Ok(None),
        };
        if wanted.is_empty() {
            return Ok(None);
        }
        let wire = encode_item_use_intent(intent).map_err(|_| ())?;
        let cause = CommandRef::new(
            command.game_session_id,
            CommandId::new(command.command_id).map_err(|_| ())?,
        );
        let answer = |disposition| {
            Ok(Some(UseOutcome {
                disposition,
                ..UseOutcome::rejected()
            }))
        };
        let Some(permit) = self.host.optional_spell_lane_permit().await else {
            return answer(UseDisposition::Rejected);
        };
        let inventory = self
            .root
            .read_item_use_inventory(self.character, self.holder, item_fence)
            .await
            .map_err(|_| ())?;
        let source = inventory
            .backpack
            .iter()
            .flat_map(|container| &container.entries)
            .chain(inventory.nested.iter().map(|(_, entry)| entry))
            .map(|entry| &entry.item)
            .find_map(|item| {
                let instance = item.item_instance_id;
                if matches!(intent.target, UseTarget::Item(_))
                    && selected != Some(ItemKey::Instance(instance))
                {
                    return None;
                }
                wanted
                    .iter()
                    .copied()
                    .find(|key| *key == item.definition.production_key)
                    .map(|key| (instance, key))
            });
        let Some((source, item)) = source else {
            // A repeated command whose item is already spent settles from its receipt.
            let receipt = self
                .root
                .read_consume_transform_receipt(self.character, item_fence, cause, wire)
                .await
                .map_err(|_| ())?;
            return match receipt {
                Some(receipt) if receipt.recipe.as_deref() == Some(ENCOUNTER_ITEM_RECIPE) => {
                    self.settle_fight_item(cause, true).await;
                    answer(UseDisposition::Committed)
                }
                _ => Ok(None),
            };
        };
        if !self
            .states
            .player_trades
            .physical(command.game_session_id, Some(source))
        {
            return answer(UseDisposition::Rejected);
        }
        let (offered, writer) = {
            let mut runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            let to = match aim {
                Aim::Creature(creature) => runtime
                    .read_actor_position(creature)
                    .ok()
                    .map(|at| at.position()),
                Aim::Object(at, _) => Some(MovementLocalPosition {
                    x: i32::from(at.x),
                    y: i32::from(at.y),
                    floor: -i16::from(at.floor),
                }),
            };
            let (Ok(from), Some(to)) = (runtime.read_actor_position(actor), to) else {
                return answer(UseDisposition::NoTarget);
            };
            let from = from.position();
            if states.is_dead(actor) {
                return answer(UseDisposition::Rejected);
            }
            if from.floor != to.floor || from.x.abs_diff(to.x) > 1 || from.y.abs_diff(to.y) > 1 {
                return answer(UseDisposition::TooFar);
            }
            let vocation = states
                .get(&runtime, actor, command.game_session_id)
                .and_then(|state| base_vocation(state.character_facts().vocation));
            let now_us = self.owner_now().get();
            let offer = ItemOffer {
                player,
                aim,
                item,
                vocation,
                command: cause,
                now_us,
            };
            let offered = match (Registry::offer_item(&states, &runtime, &offer), start) {
                (None, Some(callback)) => {
                    let start = OpenStart {
                        callback,
                        starter: Some(player),
                        death: None,
                        at: None,
                        now_us,
                    };
                    if self
                        .start_open_fight(&mut runtime, &states, self.movement_cells(), &start)
                        .is_err()
                    {
                        return answer(UseDisposition::Rejected);
                    }
                    Registry::offer_item(&states, &runtime, &offer)
                }
                (offered, _) => offered,
            };
            let writer = (offered == Some(ItemAnswer::Claimed)).then(|| {
                let uses = &states.encounter_phases.paid_uses;
                let writer = uses.open(cause, &wire, item_fence, PaidEffect::Fight);
                if writer.is_none() && !uses.holds(cause) {
                    states.encounter_phases.settle_item(cause, false);
                }
                writer
            });
            (offered, writer.flatten())
        };
        match offered {
            None => return Ok(None),
            Some(ItemAnswer::Refused(text)) => {
                if let Some(text) = text {
                    self.states
                        .chat
                        .push_quest_feedback(command.game_session_id, text);
                }
                return answer(UseDisposition::Rejected);
            }
            Some(ItemAnswer::Kept) => return answer(UseDisposition::Committed),
            Some(ItemAnswer::Claimed) => {}
        }
        let Some(writer) = writer else {
            return answer(UseDisposition::Rejected);
        };
        let weights = NativeItemWeights(native).for_admission(&self.0);
        let write = self.root.use_encounter_item(
            ConsumeTransformFences {
                permit: &permit,
                recovery: self.character,
                node: self.holder,
                item: item_fence,
            },
            ConsumeTransformRequest {
                command: cause,
                source,
                target: None,
                intent: wire,
            },
            item,
            native,
            &weights,
        );
        #[cfg(any(test, feature = "test-support"))]
        let write =
            oteryn_gameplay_dispatch_core::gameplay_transport::command_write::test_use_writer(
                write,
            );
        match write.await {
            Ok(Some(result)) if result.disposition == UseDisposition::Committed => {
                // An old receipt without an open use belongs to an effect that already ran.
                let taken = result.fresh || writer.repeated;
                self.settle_fight_item(cause, taken).await;
                answer(result.disposition)
            }
            // An earlier attempt of this command may still have taken the item.
            Ok(result) if writer.repeated => {
                answer(result.map_or(UseDisposition::Rejected, |result| result.disposition))
            }
            Ok(result) => {
                self.settle_fight_item(cause, false).await;
                answer(result.map_or(UseDisposition::Rejected, |result| result.disposition))
            }
            // Only a pass that never started proves that the item is still there. After any
            // other error the use stays open until its receipt is read.
            Err(error) => {
                if error.is_holder_unavailable() && !writer.repeated {
                    self.settle_fight_item(cause, false).await;
                }
                Err(())
            }
        }
    }

    /// The tile and the present look of a map object that this player points at.
    pub fn object_aim(
        &self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        object: &MapUseTarget,
        target: Option<ItemKey>,
    ) -> Option<(Position, u16)> {
        let at = oteryn_gameplay_dispatch_core::gameplay_transport::bundle_map_position::bundle_map_position(
            runtime,
            self.effective_movement_cells(),
            actor,
        )?;
        let facts = at.map.facts.pinned();
        let map = MapViewSource {
            overlay: &at.map.overlay,
            facts: &facts,
            content_generation: at.content_generation,
            reset_epoch: self.reset_epoch,
        };
        let (place, placement) = match object {
            MapUseTarget::Object(object) => {
                let found = resolve_map_target(&map, object, |_| None::<()>).ok()?;
                (found.pos, found.placement_key)
            }
            MapUseTarget::Item(_) => match resolve_map_handle(&map, target?).ok()? {
                MapHandleTarget::Base {
                    pos, placement_key, ..
                } => (pos, placement_key),
                _ => return None,
            },
        };
        let tile = view::compose_tile(&at.map.overlay, &facts, place).ok()??;
        let entry = tile
            .entries
            .iter()
            .find(|entry| entry.source.key() == MapEntryKey::Base(placement))?;
        let at = Position {
            x: place.x,
            y: place.y,
            floor: place.floor,
        };
        Some((at, entry.facts.appearance_id))
    }

    /// The rows whose rules wait for an item on this object.
    pub fn object_rules(&self, at: Position, object: u16) -> Option<Pointed<'_>> {
        let mut pointed = Pointed {
            aim: Aim::Object(at, object),
            wanted: Vec::new(),
            start: None,
        };
        for callback in self.host.callback_content() {
            let Some(world_callbacks::Encounter {
                phase: Some(world_callbacks::EncounterPhase::BossRoom(room)),
                ..
            }) = &callback.effects.encounter
            else {
                continue;
            };
            let Some(fight) = room.current() else {
                continue;
            };
            for rule in &fight.rules {
                if let BossWhen::UsedAt {
                    positions,
                    object: wanted,
                    item,
                    ..
                } = &rule.when
                    && *wanted == object
                    && positions.contains(&at)
                {
                    pointed.wanted.push(interned(item));
                    if open_room(callback).is_some_and(|(_, room)| room.begins == BossBegin::Tool) {
                        pointed.start = Some(callback);
                    }
                }
            }
        }
        (!pointed.wanted.is_empty()).then_some(pointed)
    }

    /// Finish the uses whose durable answer got lost and that nobody repeats. The receipt of
    /// the item owner says whether the item is gone, also after the player left: then the
    /// effect still runs, once. A busy database keeps the uses open for the next pass.
    pub async fn settle_lost_uses(&self) {
        let lost = {
            let states = self.states.spell_states.lock().await;
            states.encounter_phases.paid_uses.lost(LOST_USES_PER_PASS)
        };
        self.settle_uses(lost).await;
    }

    /// The open uses of one session, before it ends or its player moves to another owner.
    /// `false`: one of them is still open.
    pub async fn settle_lost_uses_of(&self, session: GameSessionId) -> bool {
        let lost = {
            let states = self.states.spell_states.lock().await;
            states.encounter_phases.paid_uses.lost_of(session)
        };
        self.settle_uses(lost).await;
        let states = self.states.spell_states.lock().await;
        !states.encounter_phases.paid_uses.owes(session)
    }

    pub async fn settle_uses(&self, lost: Vec<PaidUse>) {
        for lost in lost {
            // Each receipt has its own turn: on a slow store the turn of the caller may end
            // before the first one is read, in every pass again.
            let receipt = self
                .root
                .with_own_background_operation(self.root.read_consume_transform_receipt(
                    self.character,
                    lost.fence,
                    lost.command,
                    lost.wire.clone(),
                ))
                .await;
            let taken = match receipt {
                Ok(receipt) => receipt.is_some_and(|receipt| match lost.effect {
                    PaidEffect::Fight => receipt.recipe.as_deref() == Some(ENCOUNTER_ITEM_RECIPE),
                    PaidEffect::Cannon(_) => receipt.effects.get("cannon").is_some(),
                }),
                // The command took something else, so this use took nothing.
                Err(DurabilityError::InvalidStoredState) => false,
                Err(_) => {
                    let states = self.states.spell_states.lock().await;
                    states.encounter_phases.paid_uses.defer(lost.command);
                    return;
                }
            };
            match lost.effect {
                PaidEffect::Fight => self.settle_lost_fight_use(&lost, taken).await,
                PaidEffect::Cannon(cannon) => self.settle_lost_load(&lost, cannon, taken).await,
            }
        }
    }

    pub async fn settle_lost_fight_use(&self, lost: &PaidUse, taken: bool) {
        let states = self.states.spell_states.lock().await;
        // A repeated command that took the use over settles it, unless the item is gone.
        if taken || states.encounter_phases.paid_uses.is_lost(lost) {
            states.encounter_phases.settle_item(lost.command, taken);
            states.encounter_phases.paid_uses.close(lost.command);
        }
    }

    pub async fn settle_fight_item(&self, command: CommandRef, taken: bool) {
        let states = self.states.spell_states.lock().await;
        states.encounter_phases.settle_item(command, taken);
        states.encounter_phases.paid_uses.close(command);
    }
}
