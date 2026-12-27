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
use crate::domain::CharacterId;
use crate::domain::premium::PremiumGate;
use crate::durability::DurabilityError;
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::character_last_position::FinalLastPosition;
use crate::durability::character_last_position::LastPositionRecord;
use crate::durability::character_progression::{
    CharacterProgressionError, CurrentCharacterGameplayFence,
};
use crate::durability::command_replay::CommandReceipt;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::prey::PreyCatalogue;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::durability::{CheckoutResult, DurabilityRoot};
use crate::foundation::fresh_admission_durability::FreshAdmissionCommitRequestV1;
use crate::foundation::{
    ChannelRuntimeV1, CommandRef, ExactActorRef, GameSessionId, RuntimeScopeRefV1,
};
use crate::map::boot::BundleMap;
use crate::map::overlay::TilePos;
use crate::spell::Vocation;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmissionRefusal;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::join_recovery::UnpublishedJoin;
use oteryn_gameplay_dispatch_core::gameplay_transport::equipment_move::equipment_effects_owner::AdmissionEffects;
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::Hosted;
use oteryn_gameplay_dispatch_core::gameplay_transport::last_position::AdmissionPosition;
use oteryn_gameplay_dispatch_core::gameplay_transport::list_end::Leaving;
use oteryn_gameplay_dispatch_core::gameplay_transport::spell_character_facts::CastFactsLoad;
use oteryn_gameplay_dispatch_core::gameplay_transport::timed_item_clock::ClockCheckpointError;
use oteryn_gameplay_dispatch_house::gameplay_transport::house_query::host::{
    HouseHost, HouseOwner,
};
use oteryn_gameplay_dispatch_house::gameplay_transport::house_transfer::admission::source::HouseSourceViews;
use oteryn_gameplay_domain::domain::hireling::food::GourmetConditions;
use oteryn_protocol_oteryn::house::{self as wire, HouseDisposition as D};
use oteryn_protocol_oteryn::prey;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_simulation_determinism::SemanticTimeMicros;
use std::future::Future;
use std::ops::DerefMut;
use std::time::Duration;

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
        crate::gameplay_transport::AdmissionOwners::background_start(&self.owners, lane, len)
    }

    fn background_unit<F: Future>(
        &self,
        lane: &'static str,
        next: usize,
        future: F,
    ) -> impl Future<Output = F::Output> {
        crate::gameplay_transport::AdmissionOwners::background_unit(
            &self.owners,
            lane,
            next,
            future,
        )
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
        self.owners.runtime_with_spell_states().await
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

    async fn finish_channel_entry(
        &self,
        source: AdmittedSession,
        request: &FreshAdmissionCommitRequestV1,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        ComposedFreshAdmission::finish_channel_entry(self, source, request).await
    }

    fn prey_catalogue(&self) -> Option<PreyCatalogue> {
        ComposedFreshAdmission::prey_catalogue(self)
    }

    async fn read_house_admission_prey(
        &self,
        admitted: &AdmittedSession,
    ) -> Result<Option<(prey::Reply, [bool; 3])>, CharacterProgressionError> {
        ComposedFreshAdmission::read_house_admission_prey(self, admitted).await
    }

    async fn read_tutorial_admission_position(
        &self,
        fence: CurrentCharacterGameplayFence,
    ) -> Result<AdmissionPosition, ()> {
        ComposedFreshAdmission::read_tutorial_admission_position(self, fence).await
    }

    async fn reconcile_interrupted_resume(
        &self,
        pending: &UnpublishedJoin,
    ) -> Result<AdmittedSession, ()> {
        ComposedFreshAdmission::reconcile_interrupted_resume(self, pending).await
    }

    async fn release_refused_house_placement(
        &self,
        source: AdmittedSession,
        inactive: AdmittedSession,
        actor: ExactActorRef,
        fence: CurrentCharacterItemFence,
    ) -> Result<AdmittedSession, ()> {
        ComposedFreshAdmission::release_refused_house_placement(
            self, source, inactive, actor, fence,
        )
        .await
    }

    async fn resume_pending_player_death_items(
        &self,
        permit: &SpellLanePermit,
        fence: CurrentCharacterGameplayFence,
    ) -> Result<(), CharacterProgressionError> {
        ComposedFreshAdmission::resume_pending_player_death_items(self, permit, fence).await
    }

    async fn admission_wheel_vital_bonuses(
        &self,
        character: CharacterId,
        account: Option<[u8; 16]>,
        vocation: &str,
        level: u32,
    ) -> Option<(u32, u32)> {
        ComposedFreshAdmission::admission_wheel_vital_bonuses(
            self, character, account, vocation, level,
        )
        .await
    }

    async fn admit_quest_session(&self, admitted: &AdmittedSession) {
        ComposedFreshAdmission::admit_quest_session(self, admitted).await;
    }

    async fn checkpoint_equipment_clock(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
    ) -> Result<(), ClockCheckpointError> {
        ComposedFreshAdmission::checkpoint_equipment_clock(self, actor, session, force).await
    }

    async fn ensure_source_map_initialized(&self) -> bool {
        ComposedFreshAdmission::ensure_source_map_initialized(self).await
    }

    async fn fresh_house_selection(
        &self,
        supported: &[u32],
    ) -> Option<oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::SelectedCapabilities>
    {
        ComposedFreshAdmission::fresh_house_selection(self, supported).await
    }

    async fn install_admission_suppressions(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        effects: Option<AdmissionEffects>,
    ) -> Option<()> {
        ComposedFreshAdmission::install_admission_suppressions(
            self, runtime, actor, session, effects,
        )
        .await
    }

    async fn leave_list(
        &self,
        fences: impl IntoIterator<Item = CurrentCharacterItemFence>,
        wait: Duration,
    ) -> Option<Leaving<'_>> {
        ComposedFreshAdmission::leave_list(self, fences, wait).await
    }

    async fn load_character_cast_facts(
        &self,
        root: &DurabilityRoot,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        character_id: CharacterId,
    ) -> CastFactsLoad {
        oteryn_gameplay_dispatch_combat::gameplay_transport::spell_character_facts::load_character_cast_facts(root, authority, character_id).await
    }

    fn monk_values_of(&self, vocation: Vocation, stored: (u8, u64)) -> (u8, u64) {
        crate::gameplay_transport::monk_save::monk_values_of(vocation, stored)
    }

    async fn prepare_house_source(
        &self,
        source: AdmittedSession,
    ) -> Result<HouseSourceViews, AdmissionRefusal> {
        ComposedFreshAdmission::prepare_house_source(self, source).await
    }

    async fn prepare_house_transfer_checkpoints(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Result<bool, DurabilityError> {
        ComposedFreshAdmission::prepare_house_transfer_checkpoints(self, actor, session).await
    }

    async fn read_admission_effects(
        &self,
        session: GameSessionId,
    ) -> Result<Option<AdmissionEffects>, ()> {
        ComposedFreshAdmission::read_admission_effects(self, session).await
    }

    async fn recover_at_login(&self, admitted: AdmittedSession) {
        crate::gameplay_transport::store::recover_at_login(self, admitted).await;
    }

    async fn refresh(&self, actor: ExactActorRef, command: UseCommand) -> Option<bool> {
        crate::gameplay_transport::hireling::refresh(self, actor, command).await
    }

    async fn refresh_house_account(
        &self,
        account: &str,
        until: tokio::time::Instant,
    ) -> Result<
        (),
        oteryn_gameplay_dispatch_core::gameplay_transport::fresh_evidence::EvidenceUnavailable,
    > {
        ComposedFreshAdmission::refresh_house_account(self, account, until).await
    }

    async fn refresh_house_recovery(
        &self,
        account: &str,
        key: &str,
    ) -> Result<
        (),
        oteryn_gameplay_dispatch_core::gameplay_transport::fresh_evidence::EvidenceUnavailable,
    > {
        ComposedFreshAdmission::refresh_house_recovery(self, account, key).await
    }

    fn remember(
        &self,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        saved: GourmetConditions,
        now_us: u64,
    ) {
        oteryn_gameplay_dispatch_items::gameplay_transport::item_use::gourmet::remember(
            states, actor, session, saved, now_us,
        );
    }

    async fn resolve(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        crate::gameplay_transport::item_use::gourmet::pending::resolve(self, actor, session).await
    }

    async fn resolve_pending_lamp(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        crate::gameplay_transport::hireling::resolve_pending_lamp(self, actor, session).await
    }

    async fn restore_house(
        &self,
        budget: &AdmissionRetryBudget<'_>,
        admitted: &AdmittedSession,
        saved: &LastPositionRecord,
        fresh: bool,
    ) -> Option<()> {
        crate::gameplay_transport::item_use::gourmet::recovery::restore_house(
            self, budget, admitted, saved, fresh,
        )
        .await
    }

    async fn retained_house_selection(
        &self,
        retained: &[u32],
    ) -> Option<oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::SelectedCapabilities>
    {
        ComposedFreshAdmission::retained_house_selection(self, retained).await
    }

    fn try_spell_lane_permit(
        &self,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = CheckoutResult<SpellLanePermit>> + Send + '_>,
    > {
        ComposedFreshAdmission::try_spell_lane_permit(self)
    }
}

/// What the House transfers ask of the evidence source and of the wire selection.
impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn refresh_house_account(
        &self,
        account: &str,
        until: tokio::time::Instant,
    ) -> Result<
        (),
        oteryn_gameplay_dispatch_core::gameplay_transport::fresh_evidence::EvidenceUnavailable,
    > {
        self.evidence
            .refresh_account_until(self.root, self.holder, account, until)
            .await
    }

    pub(super) async fn refresh_house_recovery(
        &self,
        account: &str,
        key: &str,
    ) -> Result<
        (),
        oteryn_gameplay_dispatch_core::gameplay_transport::fresh_evidence::EvidenceUnavailable,
    > {
        self.evidence
            .refresh_recovery(self.root, self.holder, account, key)
            .await
    }

    pub(super) async fn retained_house_selection(
        &self,
        retained: &[u32],
    ) -> Option<oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::SelectedCapabilities>
    {
        host::retained_fresh_capability_selection(self, retained).await
    }

    pub(super) async fn fresh_house_selection(
        &self,
        supported: &[u32],
    ) -> Option<oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::SelectedCapabilities>
    {
        host::fresh_capability_selection(self, supported).await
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
