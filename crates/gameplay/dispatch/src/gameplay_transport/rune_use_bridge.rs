//! Gated legacy USE adapter: current carried custody selects the existing Rune caster.
//! Child modules compose native replay and current Item revision resolution;
//! the spell executor, payment and retained-batch cache remain with their owners.

#[path = "rune_use_bridge/from_memory.rs"]
mod from_memory;
#[path = "rune_use_bridge/replay.rs"]
mod replay;
#[path = "rune_use_bridge/revision.rs"]
mod revision;
pub use from_memory::CarriedRuneSource;
pub(super) use from_memory::dispatch as dispatch_from_memory;
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "rune_use_bridge/source_positions_tests.rs"]
mod source_positions_tests;

use super::ComposedFreshAdmission;
use super::actor_spell::NativeCastDispatch;
use super::capabilities::SelectedCapabilities;
use super::connection::{FreshAdmissionAuthority, UseCommand, UseOutcome};
use super::item_view::{ItemKey, SessionItemView};
use super::world_spatial::SessionVisibility;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef};
use crate::spell::SpellDefinition;
use oteryn_gameplay_spell_rules::dispatch_plans::rune_use::{
    player_support_rune, selects_player_for_damage,
};
#[cfg(test)]
use oteryn_protocol_oteryn::actor_spell::SpellTargetPosition;
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellCastIntent, SpellTarget};
use oteryn_protocol_oteryn::actor_spell_item_v2::ItemSpellCastIntent;
#[cfg(test)]
use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_protocol_oteryn::world_object::encode_item_use_intent;
use oteryn_protocol_oteryn::world_object::{
    CAPABILITY_RUNE_USE_V1, UseDisposition, UseIntent, UseTarget,
};
#[cfg(test)]
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::num::NonZeroU32;

use oteryn_gameplay_dispatch_combat::gameplay_transport::rune_use_bridge::{
    RuneTargetRefusal, backpack_failure, caster_refusal, inventory_failure, is_plain,
    needs_field_runes, outcome, rune_of, target,
};
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::rune_use_bridge::{
    read_while_busy, spell_disposition,
};
pub use oteryn_gameplay_dispatch_core::gameplay_transport::rune_use_bridge::LegacyRuneUse;

// Deterministic cancellation points on the real native writer. No alternate
// payment/installation implementation exists in the fixture.
#[cfg(test)]
pub(super) mod test_faults {
    use std::cell::{Cell, RefCell};
    use std::sync::Arc;
    use tokio::sync::Notify;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(in crate::gameplay_transport) enum Read {
        Group,
        Corpse,
        Reconnect,
        Tile,
        Rune,
        Caster,
        Expert,
        ItemsBusy,
    }

    #[derive(Default)]
    pub(in crate::gameplay_transport) struct ReadPause {
        pub reached: Notify,
        pub resume: Notify,
    }

    thread_local! {
        static READ_PAUSE: RefCell<Option<(Read, Arc<ReadPause>)>> = const { RefCell::new(None) };
    }

    pub(in crate::gameplay_transport) fn pause_after(read: Read) -> Arc<ReadPause> {
        let pause = Arc::new(ReadPause::default());
        READ_PAUSE.set(Some((read, Arc::clone(&pause))));
        pause
    }

    pub(in crate::gameplay_transport) async fn after_read(read: Read) {
        let pause = READ_PAUSE.with_borrow_mut(|slot| {
            if slot.as_ref().is_some_and(|(wanted, _)| *wanted == read) {
                slot.take().map(|(_, pause)| pause)
            } else {
                None
            }
        });
        if let Some(pause) = pause {
            pause.reached.notify_one();
            pause.resume.notified().await;
        }
    }

    thread_local! {
        static TILE_READS: Cell<(u32, u32)> = const { Cell::new((0, 0)) };
    }

    thread_local! {
        static GUARDED_TILE_SQL: Cell<u32> = const { Cell::new(0) };
    }

    /// Counts a tile a cast read from the database while it held the Channel guards.
    pub(in crate::gameplay_transport) fn count_guarded_tile_sql() {
        GUARDED_TILE_SQL.set(GUARDED_TILE_SQL.get() + 1);
    }

    pub(in crate::gameplay_transport) fn take_guarded_tile_sql() -> u32 {
        GUARDED_TILE_SQL.replace(0)
    }

    /// Counts a cast's guarded tile read: answered from its prefetch, or missing from it.
    pub(in crate::gameplay_transport) fn count_tile_read(prefetched: bool) {
        let (served, in_place) = TILE_READS.get();
        TILE_READS.set(if prefetched {
            (served + 1, in_place)
        } else {
            (served, in_place + 1)
        });
    }

    /// The counts since the last call: prefetched, missing.
    pub(in crate::gameplay_transport) fn take_tile_reads() -> (u32, u32) {
        TILE_READS.replace((0, 0))
    }

    thread_local! {
        static PAIR_READS: Cell<(u32, u32)> = const { Cell::new((0, 0)) };
    }

    /// Counts a cast's PvP check of one player: answered from its prefetch, or read in place.
    pub(in crate::gameplay_transport) fn count_pair_read(prefetched: bool) {
        let (served, in_place) = PAIR_READS.get();
        PAIR_READS.set(if prefetched {
            (served + 1, in_place)
        } else {
            (served, in_place + 1)
        });
    }

    /// The counts since the last call: prefetched, in place.
    pub(in crate::gameplay_transport) fn take_pair_reads() -> (u32, u32) {
        PAIR_READS.replace((0, 0))
    }

    /// Pauses the first two rune Item reads (revision lookup, cast reservation).
    pub(in crate::gameplay_transport) type ReadBarrier = (
        std::sync::atomic::AtomicUsize,
        tokio::sync::Notify,
        tokio::sync::Notify,
    );
    tokio::task_local! {
        pub(in crate::gameplay_transport) static RUNE_READ_BARRIER: Arc<ReadBarrier>;
    }

    pub(in crate::gameplay_transport) async fn pause_rune_read() {
        if let Ok(barrier) = RUNE_READ_BARRIER.try_with(Arc::clone)
            && barrier.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 2
        {
            barrier.1.notify_one();
            barrier.2.notified().await;
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    pub(in crate::gameplay_transport) enum Point {
        BeforeCommit,
        AfterCommit,
    }
    thread_local! {
        static STOP: Cell<Option<Point>> = const { Cell::new(None) };
    }
    pub(in crate::gameplay_transport) fn arm(point: Point) {
        STOP.set(Some(point));
    }
    pub(in crate::gameplay_transport) fn take(point: Point) -> bool {
        if STOP.get() == Some(point) {
            STOP.set(None);
            true
        } else {
            false
        }
    }
}

pub(super) async fn routes(
    authority: &impl FreshAdmissionAuthority,
    intent: &UseIntent,
    selected: &SelectedCapabilities,
    items: Option<&SessionItemView>,
    containers: Option<&super::container_view::ContainerViewState>,
) -> bool {
    if !selected.contains(CAPABILITY_RUNE_USE_V1) || intent.use_with_map_item.is_some() {
        return false;
    }
    // A targeted use goes to the authority, which refuses a missing or non-rune source.
    if intent.use_with.is_some() || intent.use_with_position.is_some() {
        return matches!(
            intent.target,
            UseTarget::Item(_) | UseTarget::ItemByDefinition(_)
        );
    }
    // A plain use reaches the bridge only for a rune source, so other carried uses keep
    // their own routes.
    let definition = match intent.target {
        UseTarget::Item(handle) => items.and_then(|items| {
            let key = items.resolve(handle)?;
            items
                .projected_definition(key)
                .or_else(|| containers?.projected_definition(key))
        }),
        _ => None,
    };
    match definition {
        Some(definition) => authority.is_rune_use_source(definition).await,
        None => false,
    }
}

pub(super) async fn dispatch<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    command: UseCommand,
    intent: UseIntent,
    view: Option<&SessionItemView>,
    visibility: Option<&SessionVisibility>,
    selected: &SelectedCapabilities,
) -> Option<UseOutcome> {
    let key = match intent.target {
        UseTarget::Item(handle) => view.and_then(|v| {
            v.resolve(handle).filter(|key| {
                intent.use_with.is_some()
                    || intent.use_with_position.is_some()
                    || v.is_backpack_entry(key)
            })
        }),
        _ => None,
    };
    let visible = shown(&intent, visibility);
    authority
        .use_rune(
            actor,
            command,
            intent,
            key,
            visible,
            selected.contains(oteryn_protocol_oteryn::world_object::CAPABILITY_FIELD_RUNES_V1),
        )
        .await
}

/// The player only aims at a creature that it was shown.
fn shown(intent: &UseIntent, visibility: Option<&SessionVisibility>) -> bool {
    intent
        .use_with
        .is_none_or(|entity| visibility.is_some_and(|v| v.shows(entity)))
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Source targets retain their wire coordinates for replay and enter the
    /// physical frame in [`target`]. Other Bundles retain legacy receipt binding.
    fn with_runtime_floor(&self, mut intent: UseIntent) -> UseIntent {
        if !self
            .effective_rooms()
            .gate_wire_position()
            .is_some_and(|room| room.pinned_activity_source_room().is_some())
            && let Some(position) = &mut intent.use_with_position
        {
            position.floor = self.runtime_floor(position.floor);
        }
        intent
    }

    /// The number of a rune spell on the wire.
    fn rune_index(&self, spell: &SpellDefinition) -> Option<NonZeroU32> {
        self.spells
            .spells
            .iter()
            .position(|s| s.key == spell.key)
            .and_then(|i| u32::try_from(i).ok()?.checked_add(1))
            .and_then(NonZeroU32::new)
    }

    fn rune_target(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &super::actor_spell::ChannelSpellStates,
        actor: ExactActorRef,
        spell: &SpellDefinition,
        intent: UseIntent,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    ) -> Result<(SpellTarget, LegacyRuneUse), RuneTargetRefusal> {
        let frame = self
            .wire_position_frame(runtime)
            .ok_or(UseDisposition::Rejected)?;
        let now = self.owner_now();
        let staff_access = self.states.staff_world.group(actor) >= 4;
        target(runtime, actor, spell, intent, fence, frame, |target| {
            !states.player_hidden_from(runtime, actor, target, now)
                && (target == actor
                    || staff_access
                    || (!runtime
                        .actor_staff_visibility(target)
                        .is_ok_and(|flags| flags.0)
                        && states.native_actor_invisible(runtime, target, None, now) != Some(true)))
        })
    }

    pub(in crate::gameplay_transport) fn reprove_player_rune_tile(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &super::actor_spell::ChannelSpellStates,
        actor: ExactActorRef,
        spell: &SpellDefinition,
        legacy: &LegacyRuneUse,
    ) -> Result<(), UseDisposition> {
        if legacy.original.use_with.is_none()
            && legacy.original.use_with_position.is_some()
            && (selects_player_for_damage(spell) || player_support_rune(spell))
        {
            if !states.current_cooldown_transport(
                actor,
                legacy.fence.game_session_id,
                legacy.fence.connection_generation.get(),
            ) {
                return Err(UseDisposition::Rejected);
            }
            let (_, current) = self
                .rune_target(
                    runtime,
                    states,
                    actor,
                    spell,
                    legacy.original.clone(),
                    legacy.fence,
                )
                .map_err(|refusal| refusal.disposition)?;
            if current.creature != legacy.creature {
                return Err(UseDisposition::TargetIllegal);
            }
        }
        Ok(())
    }

    pub(super) async fn use_legacy_rune(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: UseIntent,
        key: Option<ItemKey>,
        visible: bool,
        field_runes: bool,
    ) -> Option<UseOutcome> {
        let command_id = command.command_id;
        // The wire answer names no reason, so the log does.
        let refused = move |reason: &'static str| {
            super::command_refused(command_id, reason);
            Some(UseOutcome::rejected())
        };
        let intent = self.with_runtime_floor(intent);
        let sessions =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(self.root.clone());
        let Some((current, _)) = read_while_busy(self.root, Some, async || {
            sessions.current_session_at(command.game_session_id).await
        })
        .await
        else {
            return refused("rune_session_unread");
        };
        if current.session_state() != crate::foundation::GameSessionState::Active
            || super::item_fence_of(current) != command.item_fence
            || command.item_fence.is_none()
        {
            return refused("rune_session_moved");
        }
        match self.replay_legacy_rune(actor, command, &intent).await {
            NativeCastDispatch::Outcome(cast) => {
                if cast.disposition == SpellCastDisposition::Rejected {
                    return refused("rune_replay");
                }
                return Some(outcome(spell_disposition(cast.disposition)));
            }
            NativeCastDispatch::RuneRefused(reason) => return Some(outcome(reason)),
            NativeCastDispatch::Pending => return None,
            NativeCastDispatch::NotApplicable => (),
        }
        // A retained original is resolved before current handles, custody or target reads.
        let retained = {
            let states = self.states.spell_states.lock().await;
            states
                .pending_native
                .iter()
                .find(|p| p.is_for(actor, command.game_session_id))
                .map(|p| (p.command.command_id().get(), p.intent.clone()))
        };
        let (rune, legacy) = if let Some((id, (_, rune, _, legacy))) = retained {
            let (Some(rune), Some(legacy)) = (rune, legacy) else {
                return None;
            };
            if id != command.command_id || legacy.original != intent {
                return None;
            }
            (rune, legacy)
        } else {
            let Some(fence) = command.item_fence else {
                return refused("rune_item_fence");
            };
            let Some(native) = self.active_generation.and_then(|a| a.native_gameplay()) else {
                return refused("rune_content");
            };
            let plain_use = is_plain(&intent);
            let (instance, entry) = if plain_use {
                let Some(ItemKey::Instance(instance)) = key else {
                    return Some(outcome(UseDisposition::StaleState));
                };
                let backpack = read_while_busy(self.root, backpack_failure, async || {
                    self.root
                        .read_character_backpack(self.character, fence.character_id)
                        .await
                })
                .await;
                let Some(Some(backpack)) = backpack else {
                    return refused("rune_backpack_unread");
                };
                let entry = backpack
                    .entries
                    .iter()
                    .find(|entry| entry.item.item_instance_id == instance);
                (instance, entry.map(|entry| entry.item.definition.clone()))
            } else {
                let inventory = read_while_busy(self.root, inventory_failure, async || {
                    self.root
                        .read_item_use_inventory(self.character, self.holder, fence)
                        .await
                })
                .await;
                let Some(inventory) = inventory else {
                    return refused("rune_inventory_unread");
                };
                let instance = match (&intent.target, key) {
                    (UseTarget::Item(_), Some(ItemKey::Instance(instance))) => instance,
                    (UseTarget::ItemByDefinition(reference), None) => {
                        let runtime = self.runtime.lock().await;
                        let Some((key, revision)) = super::item_ref_admission::pinned_index(
                            &runtime,
                            self.active_generation,
                        )
                        .and_then(|index| index.definition_at(*reference)) else {
                            return Some(outcome(UseDisposition::StaleState));
                        };
                        let definition = crate::durability::item_mint::TypedDefinitionRef {
                            family: "Item".into(),
                            production_key: key.into(),
                            revision_ref: revision.into(),
                        };
                        let states = self.states.spell_states.lock().await;
                        let reserved = states
                            .item_uses
                            .reserved_sources(actor, command.game_session_id);
                        let Ok(instance) = inventory.first_unreserved(&definition, reserved) else {
                            return Some(outcome(UseDisposition::NothingToUse));
                        };
                        instance
                    }
                    _ => return Some(outcome(UseDisposition::StaleState)),
                };
                if !self
                    .states
                    .player_trades
                    .physical(command.game_session_id, Some(instance))
                {
                    return refused("rune_player_trade");
                }
                let entry = inventory
                    .backpack
                    .iter()
                    .flat_map(|bag| &bag.entries)
                    .chain(inventory.nested.iter().map(|(_, entry)| entry))
                    .map(|entry| &entry.item)
                    .chain(&inventory.equipment)
                    .find(|item| item.item_instance_id == instance);
                (instance, entry.map(|item| item.definition.clone()))
            };
            // The original instance can still be named by the connection when its coin stack
            // has already been consumed. Check the receipt before refusing the absent entry.
            if plain_use
                && entry.is_none()
                && let Some(outcome) = self
                    .use_coin(actor, command, ItemKey::Instance(instance), true)
                    .await
            {
                return outcome;
            }
            let Some(entry) = entry else {
                return Some(outcome(UseDisposition::StaleState));
            };
            let Some(spell) = rune_of(self.spells, native, &entry, plain_use) else {
                if plain_use {
                    // The rune offer extends USE. A plain non-rune use still
                    // reaches the ordinary fenced item owners.
                    let outcome = tokio::time::timeout(
                        std::time::Duration::from_secs(10),
                        self.use_item_completion(actor, command, ItemKey::Instance(instance)),
                    )
                    .await
                    .ok()
                    .flatten()?;
                    if self.item_use_pending(actor, command.game_session_id).await {
                        return None;
                    }
                    return Some(outcome);
                }
                return Some(outcome(UseDisposition::NothingToUse));
            };
            if !field_runes && needs_field_runes(spell) {
                return refused("rune_field_capability");
            }
            let index = self.rune_index(spell)?;
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            let Some(state) = states.get(&runtime, actor, command.game_session_id) else {
                return refused("rune_caster_state");
            };
            if super::item_ref_admission::pinned_index(&runtime, self.active_generation).is_none() {
                return refused("rune_item_index");
            }
            if let Some(refused) = caster_refusal(
                &runtime,
                actor,
                command.game_session_id,
                state,
                spell,
                self.owner_now(),
            ) {
                return Some(outcome(refused));
            }
            if !visible {
                return Some(outcome(UseDisposition::TargetIllegal));
            }
            let (mapped, legacy) =
                match self.rune_target(&runtime, &states, actor, spell, intent, fence) {
                    Ok(value) => value,
                    Err(refusal) => {
                        if refusal.disposition == UseDisposition::Rejected {
                            return refused("rune_target_unread");
                        }
                        return Some(UseOutcome {
                            refusal_detail: refusal.detail,
                            ..outcome(refusal.disposition)
                        });
                    }
                };
            (
                ItemSpellCastIntent {
                    intent: SpellCastIntent {
                        spell: index,
                        target: mapped,
                        aim_at_target: false,
                    },
                    rune_item_instance: instance,
                    expected_state_revision: 0,
                    target_item: None,
                },
                legacy,
            )
        };
        if !self.ensure_source_map_initialized().await {
            let native = self.active_generation.and_then(|a| a.native_gameplay())?;
            let id = crate::foundation::CommandId::new(command.command_id).ok()?;
            let reference = crate::foundation::CommandRef::new(command.game_session_id, id);
            return match self
                .refuse_unstarted_native_cast("rune_source_map", actor, reference, native)
                .await
            {
                NativeCastDispatch::Outcome(cast) => {
                    // The proof above shows that nothing was issued, so the command may repeat.
                    if let Some(busy) = crate::durability::checkout_refusal_ended_attempt(true) {
                        super::flag_busy(busy);
                    }
                    Some(outcome(spell_disposition(cast.disposition)))
                }
                _ => None,
            };
        }
        // Like a spoken cast, the rune waits for a busy holder before its access is decided.
        let access_budget = super::AdmissionRetryBudget::for_command(self.root);
        let access = self
            .refresh_and_apply_spell_access_with_budget(
                actor,
                command.game_session_id,
                Some(&access_budget),
            )
            .await;
        drop(access_budget);
        match self
            .cast_rune_item(
                actor,
                command.game_session_id,
                command.command_id,
                &rune,
                legacy,
                &access,
            )
            .await
        {
            NativeCastDispatch::Pending => None,
            NativeCastDispatch::RuneRefused(disposition) => Some(outcome(disposition)),
            NativeCastDispatch::NotApplicable => Some(outcome(UseDisposition::NothingToUse)),
            NativeCastDispatch::Outcome(cast) => {
                if cast.disposition == SpellCastDisposition::Cast {
                    self.states.note_rune_cast(command.game_session_id);
                }
                let disposition = spell_disposition(cast.disposition);
                Some(outcome(disposition))
            }
        }
    }
}
