//! What a quest script knows about its player's items, the feigned death, items that a player
//! uses on nothing, and the scripts after a credit.

use crate::durability::item_transfer::InventoryItem;
use crate::durability::item_use::ItemUseInventory;
use crate::foundation::CommandId;
use crate::foundation::{ChannelRuntimeV1, CommandRef, ExactActorRef, GameSessionId};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::gameplay_transport::mount_taming::quest_objects::matches_source;
use crate::gameplay_transport::quest_callbacks::script_actors::worn_keys;
use crate::gameplay_transport::quest_callbacks::scripts::{BossWaits, Guards, place_of};
use crate::map::boot::BundleMap;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{UseCommand, UseOutcome};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::scripts::Turn;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::tile;
use oteryn_gameplay_quests::quest::quest_scripts::Script;
use oteryn_gameplay_quests::quest::world_callbacks::HarmElement;
use oteryn_gameplay_quests::quest::{quest_scripts, reward_callbacks};
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent};
use std::collections::BTreeSet;
use std::sync::Arc;

/// Every item of the player, first in the bags and then on the body.
pub fn held(inventory: &ItemUseInventory) -> impl Iterator<Item = &InventoryItem> {
    inventory
        .backpack
        .iter()
        .flat_map(|bag| bag.entries.iter().map(|entry| &entry.item))
        .chain(inventory.nested.iter().map(|(_, entry)| &entry.item))
        .chain(&inventory.equipment)
}

pub fn carried_keys(inventory: &ItemUseInventory) -> Arc<BTreeSet<String>> {
    Arc::new(
        held(inventory)
            .map(|item| item.definition.production_key.clone())
            .collect(),
    )
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// The keys of what the player wears now, when the Channel knows it.
    pub fn worn_now(&self, session: GameSessionId) -> Option<Arc<[String]>> {
        worn_keys(&self.states.owner_copies, session)
    }

    /// Reads the Premium time before the Channel guards are taken, and only for a script that
    /// asks. A Premium that cannot be proved now counts as none.
    pub async fn with_premium(&self, mut turn: Turn, scripts: &[&'static Script]) -> Turn {
        if let Some(session) = turn.session
            && scripts.iter().any(|script| script.asks_premium())
        {
            let gate = self.host.session_premium_gate(session).await;
            turn.premium = Some(gate.premium_current());
        }
        turn
    }

    /// Reads the bags, and the Premium time, before the Channel guards are taken, and only for a
    /// script that asks. A read of the bags that fails leaves the check unanswered, so its
    /// condition fails.
    pub async fn with_carried(&self, turn: Turn, scripts: &[&'static Script]) -> Turn {
        let mut turn = self.with_premium(turn, scripts).await;
        if !scripts.iter().any(|script| script.asks_carried()) {
            return turn;
        }
        turn.carried = None;
        if let Some(session) = turn.session
            && let Ok(Some(fence)) = self.current_quest_fence_durable(session).await
            && let Ok(inventory) = self.use_inventory(fence.item_fence()).await
        {
            turn.carried = Some(carried_keys(&inventory));
        }
        turn
    }

    /// The written death of a quest that kills nobody: see `feign_death` of the rows.
    pub fn feign_death(
        &self,
        (runtime, states): Guards<'_, '_>,
        map: &BundleMap,
        (actor, session): (ExactActorRef, GameSessionId),
        (body, for_ms): (u16, u32),
    ) {
        let now = self.owner_now().get();
        if !self.lay_down(runtime, states, (actor, session), body, now) {
            oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(
                "event=quest_script_death_refused reason=look",
            );
        }
        let health = states
            .get(runtime, actor, session)
            .map_or(0, |state| state.vitals().health);
        if health > 1 {
            // Every condition is gone, so no shield takes a part of this.
            let last = HarmElement::Physical;
            oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::vitals::take_life(
                states,
                runtime,
                (actor, session),
                last,
                health - 1,
                now,
            );
        }
        if let Some(at) = place_of(runtime, actor) {
            let until = now.saturating_add(u64::from(for_ms) * 1_000);
            map.facts.create_timed_movement_item(tile(at), body, until);
        }
        states.owner_wake.notify_one();
    }

    /// Gives one player another look for so many milliseconds, or ends the temporary look.
    pub fn disguise(
        &self,
        (runtime, states): (&ChannelRuntimeV1, &mut ChannelSpellStates),
        (actor, session): (ExactActorRef, GameSessionId),
        look: Option<(u16, u32)>,
    ) {
        use crate::spell::actor_conditions::stage_item_costume;
        use crate::spell::actor_conditions::stage_outfit_end;
        if states.is_dead(actor) {
            return;
        }
        let now_ms = self.owner_now().get() / 1_000;
        let next = states
            .get(runtime, actor, session)
            .and_then(|state| match look {
                Some((look, for_ms)) => stage_item_costume(state, look.into(), for_ms, now_ms).ok(),
                None => stage_outfit_end(state).ok().flatten(),
            });
        if let Some(next) = next
            && states.commit(runtime, actor, session, next)
        {
            states.owner_wake.notify_one();
        }
    }

    /// The scripts of a tool that missed, at once and under the guards of its use.
    pub fn run_missed_scripts(
        &self,
        (runtime, states): Guards<'_, '_>,
        map: &BundleMap,
        (turn, callback): (&Turn, &str),
    ) {
        let waits = BossWaits::new();
        for script in quest_scripts::after_miss(callback) {
            if self.admits(map, (&mut *runtime, &mut *states), turn, script, &waits) {
                self.start_script((&mut *runtime, &mut *states), map, script, turn.clone());
            }
        }
    }

    /// Ends every condition and gives the player the look of the body. Without a look for this
    /// item the conditions still end.
    pub fn lay_down(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        (actor, session): (ExactActorRef, GameSessionId),
        body: u16,
        now_us: u64,
    ) -> bool {
        let Some(current) = states.get(runtime, actor, session) else {
            return false;
        };
        let mut next = current.clone();
        let mut conditions = current.owned_conditions().clone();
        conditions.clear_on_death();
        let looks = self.look_of_body(&mut conditions, body, now_us);
        if next
            .apply_batch_conditions(current.owned_conditions(), &conditions)
            .is_err()
            || next.advance_batch_revision().is_err()
        {
            return false;
        }
        states.commit(runtime, actor, session, next) && looks
    }

    pub fn look_of_body(
        &self,
        conditions: &mut oteryn_gameplay_foundation::foundation::condition::ConditionStore<String>,
        body: u16,
        now_us: u64,
    ) -> bool {
        let Some(native) = self
            .active_generation
            .and_then(crate::content::ActiveGeneration::native_gameplay)
        else {
            return false;
        };
        let appearance = format!("oteryn:item.tibia.i{body}");
        let known = native
            .spell_appearances()
            .and_then(|appearances| appearances.for_item(&appearance, "definition-r1"))
            .is_some();
        if !known {
            return false;
        }
        let key = format!("oteryn:condition.quest-script-body-{body}");
        let Some(definition) = crate::foundation::ConditionDefinition::new_permanent_item_outfit(
            &key, 1,
        )
        .and_then(|definition| {
            definition.with_item_appearance(&appearance, "definition-r1", native.source_digest())
        }) else {
            return false;
        };
        let decision =
            oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes(native.source_digest());
        let facts = crate::foundation::ApplicationFacts {
            now: now_us,
            base_speed: 1,
            mana_shield_capacity: 0,
            target_reentry_protected: false,
            source_reentry_protected: false,
            target_is_player: true,
            decision_root: &decision,
            occurrence: oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes([0; 16]),
        };
        conditions
            .apply(
                &definition,
                None,
                crate::foundation::ConditionSourceKind::SelfUse,
                &[],
                &facts,
            )
            .is_ok()
    }

    /// One line for each callback or reward row that a script names and that nothing provides,
    /// once for each Channel. The rows may still be on their way, so the Channel starts.
    pub fn report_missing_rows(&self) {
        let first = self
            .states
            .quest_callbacks
            .scripts
            .lock()
            .is_ok_and(|mut scripts| !std::mem::replace(&mut scripts.rows_checked, true));
        if !first {
            return;
        }
        let mut known: BTreeSet<&str> = self
            .host
            .callback_content()
            .iter()
            .map(|callback| callback.key.as_str())
            .collect();
        let rewards = self
            .quest_catalogue
            .as_deref()
            .and_then(|catalogue| reward_callbacks::resolved_callbacks(catalogue).ok());
        known.extend(rewards.into_iter().flatten().map(|row| row.key.as_str()));
        for missing in quest_scripts::missing_rows(|key| known.contains(key)) {
            oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                "event=quest_script_key_missing file={} script={} key={}",
                missing.file, missing.script, missing.row
            ));
        }
    }
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// A carried or worn item that a player uses on nothing. Nothing when no script knows it.
    pub async fn use_item_script(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<[u8; 16]>,
        inventory: &ItemUseInventory,
    ) -> Option<UseOutcome> {
        let rows = quest_scripts::of_uses();
        if rows.is_empty() {
            return None;
        }
        let index = self
            .active_generation
            .and_then(crate::content::ActiveGeneration::native_gameplay)
            .and_then(|native| native.item_index());
        let (item, script) = held(inventory)
            .filter(|item| {
                let definition = index.and_then(|index| {
                    index.definition_ref(
                        &item.definition.family,
                        &item.definition.production_key,
                        &item.definition.revision_ref,
                    )
                });
                matches_source(&intent.target, source, item.item_instance_id, definition)
            })
            .find_map(|item| {
                rows.iter()
                    .find(|(on, _)| on.items.contains(&item.definition.production_key))
                    .map(|(_, script)| (item, *script))
            })?;
        let map = self.bundle_map()?;
        let session = command.game_session_id;
        let command = CommandRef::new(session, CommandId::new(command.command_id).ok()?);
        let at = place_of(&*self.runtime.lock().await, actor)?;
        let mut turn = Turn::of_player(actor, command, at);
        turn.carried = script.asks_carried().then(|| carried_keys(inventory));
        let turn = self.with_premium(turn, &[script]).await;
        let waits = self.boss_waits(&turn, &[script]).await;
        let restore_boots = item.definition.production_key
            == crate::durability::worn_item_exchange::HOMECOMING_SPENT
            && inventory
                .equipment
                .iter()
                .any(|worn| worn.item_instance_id == item.item_instance_id);
        let (mut runtime, mut states) = self.lock_callback_guards().await;
        if states.is_dead(actor)
            || !states.spell_idle(&runtime, actor, session)
            || (!restore_boots
                && !self.admits(map, (&mut runtime, &mut states), &turn, script, &waits))
        {
            return Some(UseOutcome::rejected());
        }
        if restore_boots {
            self.owe_items(
                &turn,
                (actor, session),
                oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::script_debts::Debt::RestoreHomecoming(item.item_instance_id),
                (0, 0),
            );
            states.owner_wake.notify_one();
        } else {
            self.start_script((&mut runtime, &mut states), map, script, turn);
        }
        Some(UseOutcome {
            disposition: UseDisposition::Committed,
            ..UseOutcome::rejected()
        })
    }

    /// The scripts that follow a visit to this banker, once the bank has committed.
    pub async fn run_bank_scripts(
        &self,
        (npc, balance): (&str, quest_scripts::BalanceMove),
        actor: ExactActorRef,
        command: CommandRef,
    ) {
        let scripts = quest_scripts::after_bank(npc, balance);
        self.run_own_scripts((actor, command.game_session_id()), command, &scripts)
            .await;
    }

    /// The scripts that follow a write for this player, under the player's own command.
    pub async fn run_own_scripts(
        &self,
        (actor, session): (ExactActorRef, GameSessionId),
        command: CommandRef,
        scripts: &[&'static Script],
    ) {
        let Some(map) = self.bundle_map().filter(|_| !scripts.is_empty()) else {
            return;
        };
        self.refresh_quest_session(session, false).await;
        self.run_own_scripts_with_copy(map, (actor, session), command, scripts)
            .await;
    }

    pub(super) async fn run_own_scripts_with_copy(
        &self,
        map: &BundleMap,
        (actor, session): (ExactActorRef, GameSessionId),
        command: CommandRef,
        scripts: &[&'static Script],
    ) {
        let (mut runtime, mut states) = self.lock_callback_guards().await;
        let own = CommandRef::new(session, command.command_id());
        for script in scripts {
            let Some(at) = place_of(&runtime, actor) else {
                return;
            };
            let turn = Turn::of_player(actor, own, at);
            let waits = BossWaits::new();
            if self.admits(map, (&mut runtime, &mut states), &turn, script, &waits) {
                self.start_script((&mut runtime, &mut states), map, script, turn);
            }
        }
    }
}
