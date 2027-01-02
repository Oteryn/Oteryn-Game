//! Mirror of `gameplay_transport::boss_encounter` in `oteryn-gameplay-dispatch`.

use crate::durability::{DurabilityError, character_progression::CharacterProgressionError};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmittedSession;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::boss_reward_contribution::slot_bonus_rolls;
use oteryn_protocol_oteryn::boss_encounter as wire;
pub mod catalogue;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub async fn bosstiary_slots_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        payload: &[u8],
    ) -> oteryn_gameplay_dispatch_core::gameplay_transport::guild_intent::GuildReply {
        use oteryn_gameplay_dispatch_core::gameplay_transport::guild_intent::GuildReply;
        use oteryn_protocol_oteryn::bosstiary_slots::BossSlotRequest;
        if id == 0
            || !admitted
                .continuity
                .selected_capabilities
                .contains(wire::CAPABILITY_BOSS_ENCOUNTER_V1)
        {
            return GuildReply::Rejected;
        }
        let (Some(actor), Some(expected), Some(request)) = (
            admitted.runtime_actor,
            admitted.item_fence,
            BossSlotRequest::decode(payload),
        ) else {
            return GuildReply::Rejected;
        };
        let retry =
            oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_command(
                self.root,
            );
        let fence = match retry
            .retry_command_guard(async || {
                oteryn_gameplay_dispatch_core::gameplay_transport::character_gameplay_fence::current_once(self, admitted.game_session_id, false)
                    .await
            })
            .await
        {
            Ok(Some(fence)) => fence,
            Ok(None) => return GuildReply::Rejected,
            Err(_) => return GuildReply::Unavailable,
        };
        if expected != fence.item_fence()
            || expected.game_session_id != admitted.game_session_id
            || expected.connection_generation.get() != admitted.continuity.connection_generation
        {
            return GuildReply::Rejected;
        }
        let derive = |tag: &[u8]| {
            oteryn_gameplay_dispatch_core::gameplay_transport::npc_trade_command::derived(
                tag,
                admitted.game_session_id,
                id,
            )
        };
        let action = match &request {
            BossSlotRequest::Detailed(inner) => inner.as_ref(),
            plain => plain,
        };
        let querying = matches!(action, BossSlotRequest::Query);
        let removing = matches!(action, BossSlotRequest::Remove { .. });
        let backpack = if removing {
            match self
                .root
                .read_character_backpack(self.character, fence.character_id)
                .await
            {
                Ok(backpack) => backpack,
                Err(_) => return GuildReply::Unavailable,
            }
        } else {
            None
        };
        let fee = {
            let runtime = self.runtime.lock().await;
            let binding = runtime.binding();
            if admitted.world_id != binding.world_id()
                || fence.runtime_scope != binding.runtime_scope()
                || fence.scope_ownership_generation != binding.scope_generation()
                || runtime.owner_fence().is_err()
                || !runtime
                    .player_control_facts(actor, admitted.game_session_id)
                    .is_ok_and(|p| p.control_loss.is_none())
            {
                return GuildReply::Rejected;
            }
            if removing {
                oteryn_gameplay_dispatch_core::gameplay_transport::charm_progression::fee_change(
                    self,
                    &runtime,
                    backpack.as_ref(),
                    [derive(b"boss-slot:change:0"), derive(b"boss-slot:change:1")],
                )
                .map(|change| crate::durability::charm_state::CharmRemoveFee {
                    transaction_id: derive(b"boss-slot:fee"),
                    event_id: derive(b"boss-slot:event"),
                    occurred_at_unix_ms: oteryn_gameplay_dispatch_core::gameplay_transport::npc_trade_command::unix_ms_now(),
                    change,
                })
            } else {
                None
            }
        };
        let Some(catalogue) =
            oteryn_gameplay_dispatch_core::gameplay_transport::charm_progression::canonical_bosses(
            )
        else {
            return GuildReply::Unavailable;
        };
        let mut revision_slot = None;
        let mut fence = fence;
        if !querying {
            let mut slot = self.revision_sequencer.acquire(fence.character_id).await;
            let revision = if removing {
                slot.write_cursor(self.root, self.character).await
            } else {
                slot.cursor(self.root, self.character).await
            };
            let Ok(revision) = revision else {
                return GuildReply::Unavailable;
            };
            fence.expected_character_revision = revision;
            revision_slot = Some(slot);
        }
        let occurrence = derive(b"boss-slot:occurrence");
        let execute = |request, fee| {
            self.root.bosstiary_slots(
                self.character,
                self.holder,
                fence,
                occurrence,
                request,
                catalogue.to_vec(),
                fee,
            )
        };
        let result = if querying {
            match retry
                .retry_command_guard(async || match execute(request.clone(), None).await {
                    Err(CharacterProgressionError::Unavailable(error)) => Err(error),
                    result => Ok(result),
                })
                .await
            {
                Ok(result) => result,
                Err(_) => return GuildReply::Unavailable,
            }
        } else {
            execute(request, fee).await
        };
        drop(revision_slot);
        match result {
            Err(CharacterProgressionError::Unavailable(
                DurabilityError::CommitOutcomeUnknown | DurabilityError::RootPassDeadlineExceeded,
            )) => {
                use crate::durability::command_receipt::{LostCommandReply, ReplyReceipt};
                let Ok(command) = crate::foundation::CommandId::new(id) else {
                    return GuildReply::Unavailable;
                };
                match retry
                    .retry_command_guard(async || {
                        self.root
                            .read_current_command_reply(
                                expected,
                                command,
                                ReplyReceipt::BossSlot(occurrence),
                            )
                            .await
                    })
                    .await
                {
                    Ok(LostCommandReply::Stored { payload, .. }) => GuildReply::Payload(payload),
                    Ok(LostCommandReply::Absent) => GuildReply::Rejected,
                    _ => GuildReply::Unavailable,
                }
            }
            Ok(mut reply) => {
                if payload == [4, 0]
                    && let Some(details) = &mut reply.details
                {
                    use crate::domain::bosstiary::{
                        BOOSTED_EQUIPMENT_BONUS, kill_credit, next_loot_bonus,
                    };
                    details.progress =
                        Some(oteryn_protocol_oteryn::bosstiary_slots::SlotProgress {
                            next: next_loot_bonus(details.base_bonus),
                            boosted_loot: BOOSTED_EQUIPMENT_BONUS,
                            kill_multiplier: kill_credit(true),
                        });
                }
                reply
                    .encode()
                    .map_or(GuildReply::Unavailable, GuildReply::Payload)
            }
            Err(_) => GuildReply::Rejected,
        }
    }
}

/// Crystal data/libs/functions/monster.lua:219-221 equipment bonus rerolls; the existing partition
/// excludes unique entries, currency, consumables and creature products (W13/W22a).
pub fn apply_slot_loot_bonus(
    table: &mut oteryn_gameplay_items::loot_plan::LootTableDefinition,
    percent: u16,
    death: [u8; 16],
    equipment: impl Fn(&str) -> bool,
) {
    if percent == 0
        || table.algorithm != crate::combat::LootSelectionAlgorithm::IndependentBernoulliPpm
    {
        return;
    }
    let extra = slot_bonus_rolls(percent, death, &[]);
    if extra == 0 {
        return;
    }
    let boosted_entries = oteryn_gameplay_items::loot_plan::partition_daily_boss_bonus_entries(
        &mut table.entries,
        equipment,
    );
    table.algorithm = crate::combat::LootSelectionAlgorithm::DailyBoosted {
        extra_rolls: extra,
        boosted_entries,
    };
}
impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub async fn boss_cooldowns_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        kind: u32,
        payload: &[u8],
    ) -> oteryn_gameplay_dispatch_core::gameplay_transport::guild_intent::GuildReply {
        use oteryn_gameplay_dispatch_core::gameplay_transport::guild_intent::GuildReply;
        if kind == oteryn_protocol_oteryn::bosstiary_slots::COMMAND_TYPE_BOSSTIARY_SLOTS {
            return self.bosstiary_slots_wire(admitted, id, payload).await;
        }
        let (Some(actor), Some(fence)) = (admitted.runtime_actor, admitted.item_fence) else {
            return GuildReply::Rejected;
        };
        let catalogue_query = if kind == wire::COMMAND_TYPE_BOSS_COOLDOWNS {
            wire::catalogue::Query::decode(payload)
        } else {
            None
        };
        let mut catalogue_page = None;
        if id == 0
            || !matches!(
                kind,
                wire::COMMAND_TYPE_BOSS_COOLDOWNS
                    | wire::COMMAND_TYPE_BOSS_REWARD_OPEN
            )
            || !admitted
                .continuity
                .selected_capabilities
                .contains(wire::CAPABILITY_BOSS_ENCOUNTER_V1)
            || (kind == wire::COMMAND_TYPE_BOSS_COOLDOWNS
                && catalogue_query.is_none() && wire::decode_cooldown_query(payload).is_err())
            || (kind == wire::COMMAND_TYPE_BOSS_REWARD_OPEN
                && (wire::decode_reward_chest_query(payload).is_err()
                    || (!payload.is_empty()
                        && (!admitted.continuity.selected_capabilities.contains(
                                oteryn_protocol_oteryn::boss_rewards::CAPABILITY_BOSS_REWARDS_V1)
                            || !self.host.offered_capability_set().iter().any(|capability|
                                capability.id == oteryn_protocol_oteryn::boss_rewards::CAPABILITY_BOSS_REWARDS_V1)))))
            || fence.game_session_id != admitted.game_session_id
            || fence.connection_generation.get() != admitted.continuity.connection_generation
        {
            return GuildReply::Rejected;
        }
        {
            let runtime = self.runtime.lock().await;
            let binding = runtime.binding();
            // The admitted Channel id is retained origin metadata after an activity
            // handoff. The current exact tagged scope is carried by the item fence.
            if admitted.world_id != binding.world_id()
                || fence.runtime_scope != binding.runtime_scope()
                || fence.scope_ownership_generation != binding.scope_generation()
                || runtime.owner_fence().is_err()
                || !runtime
                    .player_control_facts(actor, admitted.game_session_id)
                    .is_ok_and(|f| f.control_loss.is_none())
            {
                return GuildReply::Rejected;
            }
            if let Some(query) = &catalogue_query {
                catalogue_page = crate::gameplay_transport::boss_encounter::catalogue::project(
                    self, query, &runtime,
                );
                if catalogue_page.is_none() {
                    return GuildReply::Rejected;
                }
            }
        }
        // A plain read issues nothing, so a busy holder is asked again for a bounded time.
        let budget =
            oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_command(
                self.root,
            );
        let result = if let Some(page) = catalogue_page {
            budget
                .retry_durability("boss_catalogue", || {
                    self.root.read_boss_catalogue_page(
                        self.character,
                        self.holder,
                        fence,
                        page.clone(),
                    )
                })
                .await
        } else if kind == wire::COMMAND_TYPE_BOSS_REWARD_OPEN {
            budget
                .retry_durability("boss_reward_chest", || {
                    self.root.read_boss_reward_chest_page(
                        self.character,
                        self.holder,
                        fence,
                        payload,
                    )
                })
                .await
        } else {
            budget
                .retry_durability("boss_cooldowns", || {
                    self.root
                        .read_boss_cooldown_list(self.character, self.holder, fence, payload)
                })
                .await
        };
        match result {
            Ok(Some(bytes)) => GuildReply::Payload(bytes),
            Ok(None) => GuildReply::Rejected,
            Err(_) => GuildReply::Unavailable,
        }
    }
}
