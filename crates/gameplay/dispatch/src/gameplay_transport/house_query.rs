//! The house queries of `oteryn-gameplay-dispatch-house`, and the owners that its features need.
use super::AdmissionRetryBudget;
use super::ComposedFreshAdmission;
use super::actor_spell::ChannelSpellStates;
use super::chat_intent::ChatRuntime;
use super::connection::AdmittedSession;
use super::connection::{FreshAdmissionAuthority, UseCommand, UseOutcome};
use super::item_view::ItemKey;
use super::session_ingress::{ItemMutationReceipt, SessionCommands, UseReceipt};
use super::use_receipt_recovery::HouseGuildCommandReceipt;
use crate::content::NativeEntryMovementCells;
use crate::domain::premium::PremiumGate;
use crate::durability::DurabilityError;
use crate::durability::character_last_position::FinalLastPosition;
use crate::durability::command_replay::CommandReceipt;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{
    ChannelRuntimeV1, CommandRef, ExactActorRef, GameSessionId, RuntimeScopeRefV1,
};
use crate::map::boot::BundleMap;
use crate::map::overlay::TilePos;
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::Hosted;
use oteryn_gameplay_dispatch_house::gameplay_transport::house_query::host::{
    HouseCommands, HouseHost, HouseOwner,
};
use oteryn_protocol_oteryn::house::{self as wire, HouseDisposition as D};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_simulation_determinism::SemanticTimeMicros;
use std::future::Future;
use std::ops::DerefMut;

#[path = "house_query/host.rs"]
pub(super) mod host;

pub(super) use oteryn_gameplay_dispatch_house::gameplay_transport::house_query::*;

pub(super) async fn dispatch(
    authority: &impl FreshAdmissionAuthority,
    actor: ExactActorRef,
    command: UseCommand,
    body: &[u8],
    include_kind: bool,
    auction_order: bool,
    include_guild_selectors: bool,
) -> Option<Vec<u8>> {
    let Ok(query) = wire::decode_house_query(body) else {
        return Some(wire::encode_house_result(D::Rejected, 0));
    };
    if (auction_order && query.acl.is_some()) || (query.acl_rules && !include_guild_selectors) {
        return Some(wire::encode_house_result(D::Rejected, 0));
    }
    authority
        .house_query(
            actor,
            command,
            query,
            include_kind,
            auction_order,
            include_guild_selectors,
        )
        .await
}

impl<'a, 'f, 's> ComposedFreshAdmission<'a, 'f, 's> {
    pub(super) fn house(&self) -> HouseOwner<'_, 'a, 'f, 's, Self> {
        HouseOwner(Hosted {
            owners: self,
            host: self,
        })
    }
}

// A method that calls one of the same name calls the inherent one.
impl HouseCommands for SessionCommands {
    fn pending(&self, command: CommandRef) -> bool {
        SessionCommands::pending(self, command)
    }

    fn mark_bed_use(&self, command: CommandRef) {
        SessionCommands::mark_bed_use(self, command);
    }

    fn pending_bed_use(&self, lost: &AdmittedSession) -> Option<CommandRef> {
        SessionCommands::pending_bed_use(self, lost)
    }

    fn complete_item_use(&self, command: CommandRef, disposition: UseDisposition) -> Option<()> {
        SessionCommands::complete_item_use(self, command, disposition)
    }

    fn remember_use_wire(&self, command: CommandRef, wire: &[u8]) -> Option<()> {
        SessionCommands::remember_use_wire(self, command, wire)
    }

    fn bind_use_receipt(
        &self,
        command: CommandRef,
        wire: &[u8],
        receipt: UseReceipt,
    ) -> Option<()> {
        SessionCommands::bind_use_receipt(self, command, wire, receipt)
    }

    fn set_use_receipt(&self, command: CommandRef, receipt: Option<UseReceipt>) {
        SessionCommands::set_use_receipt(self, command, receipt);
    }

    fn wait_for_use_receipt(&self, command: CommandRef) {
        SessionCommands::wait_for_use_receipt(self, command);
    }
}

impl HouseHost for ComposedFreshAdmission<'_, '_, '_> {
    type Commands = SessionCommands;

    fn commands(&self) -> &Self::Commands {
        &self.states.command_ingress
    }

    fn chat(&self) -> &ChatRuntime {
        &self.states.chat
    }

    fn spell_states(&self) -> &tokio::sync::Mutex<ChannelSpellStates> {
        &self.states.spell_states
    }

    fn admit_world_action(&self, actor: ExactActorRef) -> bool {
        self.states
            .world_gate
            .lock()
            .is_ok_and(|mut gate| gate.admit(actor, self.clock_origin.elapsed()))
    }

    fn admit_world_use_with(&self, actor: ExactActorRef) -> bool {
        self.states
            .world_gate
            .lock()
            .is_ok_and(|mut gate| gate.admit_use_with(actor, self.clock_origin.elapsed()))
    }

    fn bed_reserved(&self, scope: RuntimeScopeRefV1, head: TilePos) -> bool {
        self.states.server_modals.bed_reserved(scope, head)
    }

    fn permits_nonconsuming_use(
        &self,
        session: GameSessionId,
        fence: CurrentCharacterItemFence,
        item: [u8; 16],
    ) -> bool {
        self.states
            .player_trades
            .permits_nonconsuming_use(session, fence, item)
    }

    fn background_start(&self, lane: &'static str, len: usize) -> usize {
        ComposedFreshAdmission::background_start(self, lane, len)
    }

    fn background_unit<F: Future>(
        &self,
        lane: &'static str,
        next: usize,
        future: F,
    ) -> impl Future<Output = F::Output> {
        ComposedFreshAdmission::background_unit(self, lane, next, future)
    }

    async fn recall_lost_houses(&self, budget: &AdmissionRetryBudget<'_>) -> Option<()> {
        super::hireling::recall_lost_houses(self, budget).await
    }

    fn session_account(&self, session: GameSessionId) -> Option<[u8; 16]> {
        ComposedFreshAdmission::session_account(self, session)
    }

    async fn session_premium_gate(&self, session: GameSessionId) -> PremiumGate {
        ComposedFreshAdmission::session_premium_gate(self, session).await
    }

    async fn final_last_position(
        &self,
        session: GameSessionId,
        actor: ExactActorRef,
    ) -> Option<FinalLastPosition> {
        ComposedFreshAdmission::final_last_position(self, session, actor).await
    }

    fn guild_fence_current(
        &self,
        runtime: &ChannelRuntimeV1,
        admitted: AdmittedSession,
        fence: CurrentCharacterItemFence,
    ) -> bool {
        super::guild_intent::guild_fence_current(runtime, admitted, fence)
    }

    async fn spell_lane_permit(&self) -> Result<SpellLanePermit, DurabilityError> {
        ComposedFreshAdmission::spell_lane_permit(self).await
    }

    async fn queued_spell_lane(&self) -> Result<SpellLanePermit, DurabilityError> {
        ComposedFreshAdmission::queued_spell_lane(self).await
    }

    async fn optional_spell_lane_permit(&self) -> Option<SpellLanePermit> {
        ComposedFreshAdmission::optional_spell_lane_permit(self).await
    }

    async fn runtime_with_spell_states(
        &self,
    ) -> (
        impl DerefMut<Target = ChannelRuntimeV1>,
        tokio::sync::MutexGuard<'_, ChannelSpellStates>,
    ) {
        ComposedFreshAdmission::runtime_with_spell_states(self).await
    }

    fn owner_now(&self) -> SemanticTimeMicros {
        ComposedFreshAdmission::owner_now(self)
    }

    fn bundle_map(&self) -> Option<&BundleMap> {
        ComposedFreshAdmission::bundle_map(self)
    }

    fn movement_cells(&self) -> &NativeEntryMovementCells {
        ComposedFreshAdmission::movement_cells(self)
    }

    fn original_wire(&self, reference: CommandRef, command_type: u32) -> Option<Vec<u8>> {
        super::connection::original_wire(reference, command_type)
    }

    async fn probe_owner_receipt(
        &self,
        reference: CommandRef,
        command_type: u32,
        payload: &[u8],
        fence: CurrentCharacterItemFence,
    ) -> Result<Option<CommandReceipt>, DurabilityError> {
        ComposedFreshAdmission::probe_owner_receipt(self, reference, command_type, payload, fence)
            .await
    }

    fn bind_use_receipt_owner(&self, command: UseCommand, receipt: Option<UseReceipt>) -> bool {
        ComposedFreshAdmission::bind_use_receipt_owner(self, command, receipt)
    }

    fn mark_use_receipt(&self, command: UseCommand, receipt: Option<UseReceipt>) {
        ComposedFreshAdmission::mark_use_receipt(self, command, receipt);
    }

    fn mark_item_mutation(&self, command: CommandRef, receipt: ItemMutationReceipt) {
        ComposedFreshAdmission::mark_item_mutation(self, command, receipt);
    }

    fn retain_house_guild_command(
        &self,
        command: CommandRef,
        fence: CurrentCharacterItemFence,
        request: HouseGuildCommandReceipt,
    ) {
        ComposedFreshAdmission::retain_house_guild_command(self, command, fence, request);
    }

    fn complete_consumable(&self, command: UseCommand, disposition: UseDisposition) {
        ComposedFreshAdmission::complete_consumable(self, command, disposition);
    }

    fn publish_watch_time(&self, command: UseCommand) -> Result<(), ()> {
        ComposedFreshAdmission::publish_watch_time(self, command)
    }

    async fn use_rotten_essence_item(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        item: ItemKey,
    ) -> Option<UseOutcome> {
        ComposedFreshAdmission::use_rotten_essence_item(self, actor, command, item).await
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn query_houses(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        query: wire::HouseQuery,
        include_kind: bool,
        auction_order: bool,
        include_guild_selectors: bool,
    ) -> Option<Vec<u8>> {
        self.house()
            .query_houses(
                actor,
                command,
                query,
                include_kind,
                auction_order,
                include_guild_selectors,
            )
            .await
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;

    #[test]
    fn house_query_dispatch_preserves_metadata_opt_in()
    -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
                use super::super::connection::{
                    AdmissionRefusal, AdmittedSession, FreshAdmissionAttempt,
                };
                struct Authority(std::cell::Cell<bool>);
                impl FreshAdmissionAuthority for Authority {
                    async fn admit(
                        &self,
                        _: FreshAdmissionAttempt<'_>,
                    ) -> Result<AdmittedSession, AdmissionRefusal> {
                        Err(AdmissionRefusal::Unavailable)
                    }
                    async fn house_query(
                        &self,
                        _: ExactActorRef,
                        _: UseCommand,
                        query: wire::HouseQuery,
                        _: bool,
                        _: bool,
                        _: bool,
                    ) -> Option<Vec<u8>> {
                        self.0.set(query.details);
                        let record = catalogue()?.iter().find(|h| h.town.key == query.town)?;
                        let row = wire::HouseSummary {
                            details: query
                                .details
                                .then(|| details(&record.identity.key))
                                .flatten(),
                            house: record.identity.key.clone(),
                            kind: wire::HouseKind::PrivateHouse,
                            state: 1,
                            rent: record.rent_gold,
                            revision: 1,
                            acl_revision: 1,
                            owned: false,
                            move_out_ms: None,
                            price: 0,
                            ends_ms: None,
                            own_maximum: None,
                        };
                        wire::encode_house_page(&[row], None, false).ok()
                    }
                }
                let runtime = tokio::runtime::Builder::new_current_thread().build()?;
                runtime.block_on(async {
                    use crate::foundation::{ChannelId, GameSessionId, WorldId};
                    let mut id = [1; 16];
                    id[6] = 0x70;
                    id[8] = 0x80;
                    let actor = ExactActorRef::transport_fixture(
                        WorldId::decode(&id).map_err(|e| format!("{e:?}"))?,
                        ChannelId::decode(&id).map_err(|e| format!("{e:?}"))?,
                    );
                    let command = UseCommand {
                        game_session_id: GameSessionId::decode(&id)
                            .map_err(|e| format!("{e:?}"))?,
                        command_id: 1,
                        item_fence: None,
                    };
                    let mut query = vec![10, 16];
                    query.extend(id);
                    let town = b"oteryn:content.area.city.thais";
                    query.extend([18, town.len() as u8]);
                    query.extend(town);
                    let authority = Authority(std::cell::Cell::new(false));
                    let legacy = dispatch(&authority, actor, command, &query, false, false, false)
                        .await
                        .ok_or("missing legacy reply")?;
                    assert!(!authority.0.get());
                    query.extend([32, 1]);
                    let detailed =
                        dispatch(&authority, actor, command, &query, false, false, false)
                            .await
                            .ok_or("missing detailed reply")?;
                    assert!(authority.0.get());
                    assert!(detailed.len() > legacy.len());
                    query.extend([32, 1]);
                    assert_eq!(
                        dispatch(&authority, actor, command, &query, false, false, false).await,
                        Some(wire::encode_house_result(D::Rejected, 0))
                    );
                    Ok(())
                })
            })?
            .join()
            .map_err(|_| "house query test thread panicked")?
    }
}
