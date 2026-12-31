//! ITEM-USE-1c (ITEM-USE-0 §5, §6): the Channel owner's use of food and potions from the main
//! backpack tree or from equipment through a definition hotkey. PREPARE checks the requirements,
//! the gate (one use in flight, `ITEMUSE0-RL-01`, the cooldowns) and `FULL` in the owner lane
//! and starts the cooldown. Only a known commit of the one-item DUR-03 transaction applies the effect.

mod arbaziloth_rod;
#[path = "drome_cube_use.rs"]
pub(super) mod drome_cube;
pub(super) mod from_memory;
#[path = "item_use_gourmet.rs"]
pub(super) mod gourmet;
pub(super) mod premium_scroll;
mod rotten_essence;
mod soul_war_source;
#[path = "item_use_temple_scroll.rs"]
pub(super) mod temple_scroll;

use std::num::{NonZeroU32, NonZeroU64};
use std::sync::Arc;
#[cfg(test)]
use std::time::Duration;

use oteryn_gameplay_items::hotkey_search::HotkeyRefusal;
#[cfg(test)]
use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};

#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::RetainedConsumable;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::record;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::{
    ConsumableReceipt, DrinkEffect, Effect,
};

use super::ComposedFreshAdmission;
use super::actor_spell::ChannelSpellStates;
use super::connection::{UseCommand, UseOutcome};
use super::item_view::ItemKey;
#[cfg(test)]
use crate::content::ReferenceBaseVocation;
use crate::content::native_gameplay::{ItemProfileRecord, NativeGameplayState};
use crate::content::{ActiveGeneration, ReferenceItemField, ReferenceItemTarget};
#[cfg(test)]
use crate::content::{
    ReferenceItemConsumption, ReferenceItemUseRequirements, ReferencePotionRestore,
    ReferenceRestoreResource,
};
use crate::durability::character_authority::SERVER_BUILD_ID;
use crate::durability::item_mint::TypedDefinitionRef;
#[cfg(test)]
use crate::durability::item_transfer::BackpackEntry;
use crate::durability::item_transfer::{CurrentCharacterItemFence, InventoryItem};
use crate::durability::item_use::{
    ItemUseError, ItemUseFlaskPlan, ItemUseInventory, ItemUseKind, ItemUseRequest,
};
#[cfg(test)]
use crate::foundation::DamageSchedule;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use crate::interaction_chest_use::entry_chest;
#[cfg(test)]
use crate::spell::Vocation;
use crate::spell::actor_conditions::eat_food;
#[cfg(test)]
use crate::spell::cast::CharacterCastFacts;
use oteryn_protocol_oteryn::world_object::UseDisposition;

#[path = "condition_potions.rs"]
pub(super) mod condition_potions;
pub(super) use condition_potions::utterance as condition_potion_utterance;

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::ITEMUSE0_RL_01_USES_PER_SECOND;
#[cfg(test)]
pub use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::ItemUseGates;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::CooldownClass;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::ITEMUSE0_RL_04_AMBIGUOUS_MS;
#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::ItemUseGate;
use oteryn_gameplay_dispatch_items::gameplay_transport::item_use::{
    UseSource, apply_effect, flask_plan, requirements_met, unix_ms,
};
#[cfg(test)]
use oteryn_gameplay_dispatch_items::gameplay_transport::item_use::{
    FAIL_NEXT_CONSUMABLE_LOOKUP, STALL_NEXT_CONSUMABLE_ACK, drink_restore, fluid_map_target_in_range,
    fluid_source_subtype,
};
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_items::gameplay_transport::item_use::{interrupt_next_promotion_scroll_commit, lose_next_promotion_scroll_ack};
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::item_use::LOSE_STAMINA_ACK;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn retain_consumable(
        &self,
        command: UseCommand,
        fence: CurrentCharacterItemFence,
        receipt: ConsumableReceipt,
    ) {
        self.items().retain_consumable(command, fence, receipt);
    }

    pub(super) fn reward_use_unresolved(
        &self,
        error: &crate::durability::reward_claim_mint::RewardClaimMintError,
    ) -> bool {
        self.items().reward_use_unresolved(error)
    }

    pub(super) fn complete_consumable(&self, command: UseCommand, disposition: UseDisposition) {
        self.items().complete_consumable(command, disposition);
    }

    pub(super) async fn recover_consumable(
        &self,
        actor: Option<ExactActorRef>,
        command: UseCommand,
        wire: &[u8],
        receipt: &ConsumableReceipt,
    ) -> Option<()> {
        self.items()
            .recover_consumable(actor, command, wire, receipt)
            .await
    }

    pub(super) fn finish_resumed_drink(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
    ) {
        self.items()
            .finish_resumed_drink(runtime, states, actor, session);
    }

    fn apply_drink_effect(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        command: UseCommand,
        definition: &TypedDefinitionRef,
        effect: DrinkEffect,
    ) {
        self.items()
            .apply_drink_effect(runtime, states, actor, command, definition, effect);
    }

    pub(super) fn owner_ms(&self) -> u64 {
        self.items().owner_ms()
    }

    /// One `USE` of the carried-tree entry `item` under capability 15.
    pub(super) async fn use_backpack_item(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        item: ItemKey,
    ) -> UseOutcome {
        self.use_carried_item(actor, command, UseSource::Handle(item), None)
            .await
    }

    /// BAGS-0 §8: field 5 searches closed bags as well as equipment and open containers.
    pub(super) async fn use_item_definition(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        definition: NonZeroU32,
    ) -> UseOutcome {
        self.use_carried_item(actor, command, UseSource::Definition(definition), None)
            .await
    }

    /// Let the carried essence owner select its recipe before a House decoration
    /// handler applies its single-instance source requirements.
    pub(super) async fn use_rotten_essence_item(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        item: ItemKey,
    ) -> Option<UseOutcome> {
        self.items()
            .use_rotten_essence_item(actor, command, item)
            .await
    }

    pub(super) async fn complete_carried_use(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        item: ItemKey,
        handle: Option<NonZeroU64>,
    ) -> Option<UseOutcome> {
        if let Some(outcome) = self.use_coin(actor, command, item, false).await {
            return outcome;
        }
        if let Some(outcome) = self.use_reward_bag(actor, command, item).await {
            return outcome;
        }
        if let Some(outcome) = self.use_lottery_ticket(actor, command, item).await {
            return outcome;
        }
        if let Some(outcome) = self.try_moonsnow_fiddle(actor, command, item).await {
            return Some(outcome);
        }
        if let Some(outcome) = self.use_converter_item(actor, command, item).await {
            return outcome;
        }
        if let Some(outcome) = self.use_timed_item(actor, command, item).await {
            return outcome;
        }
        Some(
            self.use_carried_item(actor, command, UseSource::Handle(item), handle)
                .await,
        )
    }

    pub(super) async fn replay_stamina_handle(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        handle: NonZeroU64,
    ) -> Result<Option<UseOutcome>, ()> {
        self.items()
            .replay_stamina_handle(actor, command, handle)
            .await
    }

    async fn use_carried_item(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        source: UseSource,
        handle: Option<NonZeroU64>,
    ) -> UseOutcome {
        self.items()
            .use_carried_item(actor, command, source, handle)
            .await
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn pour_fluid(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        source: ItemKey,
        target: ItemKey,
    ) -> Option<UseOutcome> {
        self.items()
            .pour_fluid(actor, command, source, target)
            .await
    }

    pub(super) async fn use_fluid_map(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        source: ItemKey,
        target: oteryn_protocol_oteryn::world_object::WorldObjectTarget,
    ) -> Option<UseOutcome> {
        self.items()
            .use_fluid_map(actor, command, source, target)
            .await
    }

    pub(super) async fn settle_pending_stamina_extension(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        self.items()
            .settle_pending_stamina_extension(actor, session)
            .await
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod fluid_map_tests {
    use super::*;

    #[test]
    fn consumable_commit_uncertainty_includes_holder_return_failure() {
        use crate::durability::DurabilityError;

        for error in [
            DurabilityError::CommitOutcomeUnknown,
            DurabilityError::RootPassDeadlineExceeded,
            DurabilityError::RootTaskFailed,
            DurabilityError::InvalidStoredState,
        ] {
            assert!(drome_cube::item_use_commit_unknown(
                &ItemUseError::Unavailable(error)
            ));
        }
        for error in [
            DurabilityError::Unavailable,
            DurabilityError::CommitRejected,
            DurabilityError::CommitTransactionTimeout,
        ] {
            assert!(!drome_cube::item_use_commit_unknown(
                &ItemUseError::Unavailable(error)
            ));
        }
    }

    #[test]
    fn srv9b_native_fluid_namespace_matches_shop_craft_and_drinking() {
        assert!(drink_restore(7).is_none(), "oil cannot restore mana");
        assert!(matches!(
            drink_restore(10),
            Some(ReferencePotionRestore {
                resource: ReferenceRestoreResource::Mana,
                min: 50,
                max: 150,
            })
        ));
        assert!(matches!(
            drink_restore(11),
            Some(ReferencePotionRestore {
                resource: ReferenceRestoreResource::Health,
                min: 60,
                max: 60,
            })
        ));
        for (source, subtype) in [
            (2098, 6),
            (2522, 12),
            (2521, 2),
            (391, 4),
            (4848, 13),
            (2520, 3),
        ] {
            assert_eq!(fluid_source_subtype(source), Some(subtype));
        }
    }

    #[test]
    fn fluid_map_use_refuses_distant_and_other_floor_targets() {
        assert!(fluid_map_target_in_range(10, 10, 7, 10, 10, 7));
        assert!(!fluid_map_target_in_range(10, 10, 7, 12, 10, 7));
        assert!(!fluid_map_target_in_range(10, 10, 7, 10, 10, 8));
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// A plain food or potion directly in the main backpack has its own writer and
    /// custody check, so no unrelated event, quest or cosmetic receipt is read first.
    pub(super) async fn use_backpack_consumable_impl(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        item: ItemKey,
        definition: NonZeroU32,
        handle: NonZeroU64,
    ) -> Option<UseOutcome> {
        self.items()
            .use_backpack_consumable_impl(actor, command, item, definition, handle)
            .await
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::content::ReferenceUseEnforcementMode;

    fn limit(id: &str) -> u64 {
        let registry: serde_json::Value =
            serde_json::from_str(oteryn_protocol_oteryn::RESOURCE_LIMITS_REGISTRY_JSON)
                .expect("registry");
        let entries = registry["entries"].as_array().expect("entries");
        let entry = entries.iter().find(|entry| entry["id"] == id).expect(id);
        entry["hard_maximum"].as_u64().expect("hard maximum")
    }

    #[test]
    fn drinking_restores_only_mana_and_life_fluid() {
        let restore = |fluid| drink_restore(fluid).map(|r| (r.resource, r.min, r.max));
        for fluid in 0..=20 {
            let expected = match fluid {
                10 => Some((ReferenceRestoreResource::Mana, 50, 150)),
                11 => Some((ReferenceRestoreResource::Health, 60, 60)),
                _ => None,
            };
            assert_eq!(restore(fluid), expected, "modern fluid subtype {fluid}");
        }
        let mut gate = ItemUseGate::default();
        assert_eq!(gate.start_drink(10), Ok(()));
        assert_eq!(gate.start_drink(11), Err(UseDisposition::Exhausted));
        gate.settle(1, UseDisposition::Committed, &[]);
        assert_eq!(gate.start_drink(12), Ok(()));
    }

    #[test]
    fn the_limits_match_their_registered_rows() {
        assert_eq!(
            limit("ITEMUSE0-RL-01"),
            ITEMUSE0_RL_01_USES_PER_SECOND as u64
        );
        assert_eq!(limit("ITEMUSE0-RL-04"), ITEMUSE0_RL_04_AMBIGUOUS_MS);
        assert_eq!(
            limit("BAGS0-RL-07"),
            oteryn_gameplay_items::hotkey_search::HOTKEY_ITEMS_MAX as u64
        );
    }

    #[test]
    fn rl_01_admits_five_uses_per_second_and_the_sixth_is_exhausted() {
        let mut gate = ItemUseGate::default();
        for command in 1..=5 {
            assert_eq!(gate.admit(command, 100 + command), Ok(()));
        }
        assert_eq!(gate.admit(6, 999), Err(UseDisposition::Exhausted));
        assert_eq!(gate.admit(7, 1_100), Err(UseDisposition::Exhausted));
        assert_eq!(gate.admit(8, 1_101), Ok(()));
    }

    #[test]
    fn cooldowns_start_at_prepare_and_survive_a_failed_commit() {
        let mut gate = ItemUseGate::default();
        assert_eq!(gate.start(ItemUseKind::Potion, 0), Ok(()));
        gate.settle(1, UseDisposition::StaleState, &[]);
        assert_eq!(
            gate.start(ItemUseKind::Potion, 999),
            Err(UseDisposition::Exhausted)
        );
        // Food has its own cooldown.
        assert_eq!(gate.start(ItemUseKind::Food, 999), Ok(()));
        gate.settle(2, UseDisposition::Committed, &[]);
        assert_eq!(
            gate.start(ItemUseKind::Food, 1_198),
            Err(UseDisposition::Exhausted)
        );
        assert_eq!(gate.start(ItemUseKind::Potion, 1_000), Ok(()));
        gate.settle(3, UseDisposition::Committed, &[]);
        assert_eq!(gate.start(ItemUseKind::Food, 1_199), Ok(()));
    }

    #[test]
    fn house_handoff_keeps_use_deadlines_and_rate_but_not_the_old_command_memo() {
        let (_, actor, source) = super::super::actor_spell::tests::runtime_with_player(144);
        let destination =
            GameSessionId::decode(&[0, 0, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 199])
                .expect("destination");
        let mut gate = ItemUseGate::default();
        assert_eq!(gate.admit(7, 10), Ok(()));
        assert_eq!(gate.start(ItemUseKind::Potion, 10), Ok(()));
        gate.settle(7, UseDisposition::Committed, &[]);
        let mut gates = ItemUseGates(vec![(actor, source, gate)]);
        assert!(gates.house_transfer_ready(actor, source, destination));
        gates.move_house(actor, source, destination);
        assert_eq!(gates.0[0].1, destination);
        let gate = &mut gates.0[0].2;
        // A real new GameSession may reuse command7, but cannot escape the
        // original source's cooldown or per-actor rate window.
        assert_eq!(gate.admit(7, 20), Ok(()));
        assert_eq!(
            gate.start(ItemUseKind::Potion, 20),
            Err(UseDisposition::Exhausted)
        );
        for command in 8..=10 {
            assert_eq!(gate.admit(command, 20), Ok(()));
        }
        assert_eq!(gate.admit(11, 20), Err(UseDisposition::Exhausted));
        assert_eq!(
            gate.start(ItemUseKind::Potion, 1_009),
            Err(UseDisposition::Exhausted)
        );
        assert_eq!(gate.start(ItemUseKind::Potion, 1_010), Ok(()));
        assert!(
            !gates.house_transfer_ready(actor, destination, source),
            "an unresolved physical use cannot change its original authority"
        );
    }

    #[test]
    fn one_use_is_in_flight_and_an_ambiguous_commit_holds_it_for_rl_04() {
        let mut gate = ItemUseGate::default();
        assert_eq!(gate.admit(1, 0), Ok(()));
        assert_eq!(gate.start(ItemUseKind::Food, 0), Ok(()));
        assert_eq!(
            gate.start(ItemUseKind::Potion, 0),
            Err(UseDisposition::Exhausted)
        );
        assert_eq!(gate.admit(2, 10), Err(UseDisposition::Exhausted));
        gate.settle(1, UseDisposition::Rejected, &[[7; 16]]);
        assert_eq!(gate.unspendable, vec![[7; 16]]);
        assert_eq!(
            gate.admit(3, ITEMUSE0_RL_04_AMBIGUOUS_MS - 1),
            Err(UseDisposition::Exhausted)
        );
        assert_eq!(gate.admit(4, ITEMUSE0_RL_04_AMBIGUOUS_MS), Ok(()));
        assert_eq!(gate.in_flight_since_ms, None);
        // A replay of the last decided command returns its result.
        assert_eq!(gate.admit(1, 5_000), Err(UseDisposition::Rejected));
    }

    fn facts(vocation: Vocation, level: u32) -> CharacterCastFacts {
        CharacterCastFacts {
            vocation,
            level,
            magic_level: 0,
            max_health: 150,
            max_mana: 50,
            max_soul: 100,
        }
    }

    #[test]
    fn requirements_enforce_what_content_knows() {
        let potion = ReferenceItemField::Known(ReferenceItemUseRequirements {
            min_level: ReferenceItemField::Known(50),
            min_magic_level: ReferenceItemField::Unknown,
            vocations: ReferenceItemField::Known(vec![
                ReferenceBaseVocation::Druid,
                ReferenceBaseVocation::Sorcerer,
            ]),
            enforcement_mode: ReferenceUseEnforcementMode::OnUse,
        });
        assert!(requirements_met(&potion, facts(Vocation::ElderDruid, 50)));
        assert!(!requirements_met(
            &potion,
            facts(Vocation::MasterSorcerer, 49)
        ));
        assert!(!requirements_met(&potion, facts(Vocation::EliteKnight, 80)));
        assert!(requirements_met(
            &ReferenceItemField::Unknown,
            facts(Vocation::Monk, 1)
        ));
        assert!(!requirements_met(
            &ReferenceItemField::Conflict,
            facts(Vocation::Monk, 1)
        ));
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "item_use_crystal_parity_tests.rs"]
mod crystal_parity_tests;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "item_use_healing_parity_tests.rs"]
mod healing_parity_tests;

#[cfg(test)]
#[allow(clippy::expect_used)]
pub(super) mod item_use_postgres_tests;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod action_bar_cooldown_tests {
    use super::*;
    #[test]
    fn action_bar_read_preserves_prepare_in_flight_rate_and_expiry() -> Result<(), &'static str> {
        let (runtime, actor, session) =
            crate::gameplay_transport::actor_spell::tests::runtime_with_player(0x7b);
        let mut gates = ItemUseGates::default();
        {
            let gate = gates.gate(&runtime, actor, session).ok_or("gate")?;
            gate.admit(1, 0).map_err(|_| "admit")?;
            gate.start(ItemUseKind::Potion, 0).map_err(|_| "prepare")?;
        }
        assert_eq!(
            gates.cooldown_remaining(&runtime, actor, session, CooldownClass::Other, 500),
            Some(1500)
        );
        gates.gate(&runtime, actor, session).ok_or("gate")?.settle(
            1,
            UseDisposition::Committed,
            &[],
        );
        assert_eq!(
            gates.cooldown_remaining(&runtime, actor, session, CooldownClass::Potion, 500),
            Some(500)
        );
        for command in 2..=5 {
            gates
                .gate(&runtime, actor, session)
                .ok_or("gate")?
                .admit(command, 100 + command)
                .map_err(|_| "rate")?;
        }
        assert_eq!(
            gates.cooldown_remaining(&runtime, actor, session, CooldownClass::Food, 105),
            Some(895)
        );
        assert_eq!(
            gates.cooldown_remaining(&runtime, actor, session, CooldownClass::Other, 1105),
            Some(0)
        );
        Ok(())
    }

    #[test]
    fn every_spoken_food_is_a_food_of_the_active_content() -> Result<(), Box<dyn std::error::Error>>
    {
        use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::facts::FOODS;
        use oteryn_gameplay_items::food_words::{food_words, spoken_foods};
        let world = crate::content::native_gameplay_test_world_id()?;
        let (controller, _) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
        let native = controller
            .active()
            .and_then(|active| active.native_gameplay())
            .ok_or("active native gameplay")?;
        for id in spoken_foods() {
            let key = format!("oteryn:item.tibia.i{id}");
            if let Some(units) = FOODS.units.get(&key) {
                let speech = if *units == 0 {
                    &FOODS.empty_speech
                } else {
                    &FOODS.speech
                };
                assert_eq!(food_words(&key), Some(speech.as_str()), "{key}");
                continue;
            }
            let item = native.item_policy(&key, "definition-r1").ok_or(key)?;
            assert!(
                matches!(
                    &item.record().semantics.consumption,
                    ReferenceItemField::Known(ReferenceItemConsumption::Food(food))
                        if food.regeneration_seconds > 0
                ),
                "{id}"
            );
        }
        Ok(())
    }

    #[test]
    fn a_staff_ghost_eats_without_a_public_cue() -> Result<(), Box<dyn std::error::Error>> {
        use crate::gameplay_transport::actor_spell::{ChannelSpellStates, tests as player};
        use oteryn_gameplay_dispatch_core::gameplay_transport::chat_intent::ChatRuntime;
        use oteryn_gameplay_dispatch_items::gameplay_transport::item_use::cues;
        let now = oteryn_simulation_determinism::SemanticTimeMicros::from_micros(1);
        let (mut runtime, actor, session) = player::runtime_with_player(86);
        let at = crate::foundation::MovementLocalPosition {
            x: 1,
            y: 1,
            floor: 7,
        };
        runtime
            .initialize_movement_test_position(actor, at)
            .map_err(|error| format!("{error:?}"))?;
        let mut states = ChannelSpellStates::default();
        states
            .initialize(&runtime, actor, session, player::FACTS, (0, 0), now)
            .ok_or("vitals")?;
        let chat = ChatRuntime::default();
        chat.admit(session, "Eater", now);
        for (ghost, lines) in [(true, 0), (false, 1)] {
            runtime
                .set_staff_visibility(actor, session, ghost, false)
                .map_err(|error| format!("{error:?}"))?;
            cues::publish_drink(&chat, &runtime, &mut states, actor, session, 0);
            assert_eq!(chat.drain(session).len(), lines, "ghost {ghost}");
        }
        Ok(())
    }
}
