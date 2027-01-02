//! Production delegation to the existing mechanic owners.

use crate::gameplay_transport::connection::{
    AchievementNoticeObservation, ActivityScopeProjection, LookReply, SelectedCapabilities,
    UseCommand,
};
use crate::gameplay_transport::item_view::ItemKey;
use crate::gameplay_transport::*;
use oteryn_gameplay_dispatch_npc::gameplay_transport::npc_command::UnissuedTalkRefusal as _;
use oteryn_protocol_oteryn::{attack::AttackIntentDisposition, refusal_detail::RefusalDetail};

impl FreshAdmissionAuthority for ComposedFreshAdmission<'_, '_, '_> {
    async fn reconcile_jail(&self, admitted: AdmittedSession, joining: bool) -> bool {
        self.sync_jail(admitted, joining).await
    }

    async fn command_controller_current(&self, admitted: AdmittedSession) -> bool {
        if !super::command_binding_matches(admitted) {
            return false;
        }
        let Some(actor) = admitted.runtime_actor else {
            return false;
        };
        let session = admitted.game_session_id;
        let runtime = self.runtime.lock().await;
        let binding = runtime.binding();
        if binding.runtime_scope() != actor.runtime_scope()
            || binding
                .channel_id()
                .is_some_and(|id| id != admitted.channel_id)
            || runtime.owner_fence().is_err()
        {
            return false;
        }
        let current = match admitted.item_fence {
            Some(fence) if fence.runtime_scope != binding.runtime_scope() => {
                runtime
                    .house_actor_state(actor, session)
                    .is_ok_and(|state| {
                        state.scope == fence.runtime_scope
                            && state.generation == fence.scope_ownership_generation
                            && state.lease.character_id().as_bytes()
                                == fence.character_id.as_bytes()
                            && state.lease.generation() == fence.character_lease_generation
                    })
                    && runtime
                        .house_player_control_facts(actor, session)
                        .is_ok_and(|facts| facts.control_loss.is_none())
            }
            _ => runtime
                .player_control_facts(actor, session)
                .is_ok_and(|facts| facts.control_loss.is_none()),
        };
        current
            && self
                .states
                .spell_states
                .lock()
                .await
                .current_cooldown_transport(
                    actor,
                    session,
                    admitted.continuity.connection_generation,
                )
    }

    async fn replay_or_fence(
        &self,
        admitted: AdmittedSession,
        command: oteryn_protocol_oteryn::ClientCommandView<'_>,
    ) -> Result<
        Option<crate::durability::command_replay::CommandReceipt>,
        crate::durability::DurabilityError,
    > {
        use crate::durability::command_replay::{CommandReceipt, ReceiptKey};
        // A current fence is required to distinguish a miss from an unreadable receipt.
        let fence = admitted
            .item_fence
            .filter(|fence| fence.game_session_id == admitted.game_session_id)
            .ok_or(crate::durability::DurabilityError::Unavailable)?;
        // The routes of USE and of Quick Loot answer from memory first in a session with a list.
        // Before every owner that reads the database they look for the receipt themselves.
        if matches!(
            command.command_type,
            oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT
                | oteryn_protocol_oteryn::quick_loot::COMMAND_TYPE_QUICK_LOOT
                | oteryn_protocol_oteryn::quick_loot::COMMAND_TYPE_QUICK_LOOT_V2
                | oteryn_protocol_oteryn::quick_loot::COMMAND_TYPE_QUICK_LOOT_DESTINATIONS
                | oteryn_protocol_oteryn::quick_loot::COMMAND_TYPE_QUICK_LOOT_DISTRIBUTE
        ) && self.journal_of(&fence).is_some()
        {
            return Ok(None);
        }
        // The looks of the Stash, the loot list and the Forge store no receipt, so there is none
        // to find. A payload that does not decode still looks for one.
        let only_looks = {
            use oteryn_protocol_oteryn::{item_forge, stash};
            match command.command_type {
                stash::COMMAND_TYPE_STASH_INTENT => stash::decode_stash_query(command.payload)
                    .is_ok_and(|(intent, _)| intent.action == stash::StashAction::Browse),
                stash::COMMAND_TYPE_STASH_ROW_ACTION => {
                    stash::decode_stash_row_intent(command.payload)
                        .is_ok_and(|intent| !intent.action.changes_loot_list())
                }
                item_forge::COMMAND_TYPE_ITEM_FORGE => item_forge::Request::decode(command.payload)
                    .is_some_and(|request| {
                        request.operation == item_forge::Operation::QueryHistory
                    }),
                _ => false,
            }
        };
        if only_looks {
            return Ok(None);
        }
        let id = crate::foundation::CommandId::new(command.command_id)
            .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
        let reference = crate::foundation::CommandRef::new(admitted.game_session_id, id);
        if command.command_type == oteryn_protocol_oteryn::depot_search::COMMAND_TYPE_DEPOT_SEARCH {
            return depot_search::recover_retrieval(
                self.root,
                ReceiptKey {
                    command: reference,
                    command_type: command.command_type,
                    payload: command.payload,
                },
                fence,
            )
            .await
            .map(|payload| {
                payload.map(crate::durability::command_replay::CommandReceipt::Payload)
            });
        }
        let receipt = self
            .root
            .replay_or_fence(
                ReceiptKey {
                    command: reference,
                    command_type: command.command_type,
                    payload: command.payload,
                },
                fence,
            )
            .await?;
        if let Some(CommandReceipt::KooldownAid) = receipt
            && let Some(actor) = admitted.runtime_actor
            && self.pending_kooldown_aid(actor, reference).await
        {
            return Ok(None);
        }
        Ok(receipt)
    }

    async fn repair_pending_spells(&self, admitted: AdmittedSession) -> bool {
        let Some(_permit) = self.states.input_gate.enter().await else {
            return false;
        };
        self.repair_pending_spell_entry(admitted).await
    }

    async fn background_operation<F: Future>(&self, future: F) -> F::Output {
        self.root.with_background_operation(future).await
    }

    async fn client_bulletin(&self) -> Option<String> {
        self.states.bulletin_source.as_ref()?.load().await
    }
    async fn world_login_info(
        &self,
        world: [u8; 16],
    ) -> Option<oteryn_protocol_oteryn::daily_boost::login::WorldInfo> {
        self.read_world_login_information(world).await
    }
    fn step_wait_receipts(&self) -> bool {
        #[cfg(test)]
        if let Some(enabled) = self.test_step_wait_receipts {
            return enabled;
        }
        crate::gameplay_transport::world_spatial::step_wait_receipts_enabled()
    }

    fn drop_owner_copies(&self, session: GameSessionId) {
        self.end_stored_command(session);
        self.states.owner_copies.after_command(session);
    }

    async fn staff_refresh(&self, admitted: AdmittedSession) -> bool {
        self.refresh_staff(admitted).await
    }

    fn admission_durability_root(&self) -> Option<&crate::durability::DurabilityRoot> {
        Some(self.root)
    }

    fn item_move_holder_root(&self) -> Option<&crate::durability::DurabilityRoot> {
        Some(self.root)
    }

    #[cfg(test)]
    fn test_durability_root(&self) -> Option<&crate::durability::DurabilityRoot> {
        Some(self.root)
    }

    async fn observe_sounds(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        after: u64,
    ) -> Option<(
        u64,
        Vec<oteryn_protocol_oteryn::presentation::PresentationEvent>,
    )> {
        let mut runtime = self.runtime.lock().await;
        if runtime.house_actor_state(actor, session).is_ok() {
            let states = self.states.spell_states.try_lock().ok()?;
            return states.sounds.observe(&runtime, actor, session, after, true);
        }
        runtime.player_control_facts(actor, session).ok()?;
        let zone = crate::gameplay_transport::spell_presentation_publisher::ambient_sounds::zone(
            &mut runtime,
            self.movement_cells(),
            actor,
        );
        let minute = self.world_clock_utc_ms().and_then(|now| {
            crate::world_clock::WorldClockSource::new(
                crate::world_clock::DEFAULT_WORLD_CLOCK_EPOCH_UTC_MS,
            )
            .tibian_minute(now)
        });
        let mut states = self.states.spell_states.lock().await;
        let actor_spell::ChannelSpellStates {
            presentations,
            sounds,
            ..
        } = &mut *states;
        if let Some(owner) = presentations {
            sounds.capture(owner, &runtime).ok()?;
        }
        if after == u64::MAX {
            sounds.forget_ambient(session);
        } else if let Some(minute) = minute {
            sounds.ambient(&runtime, actor, session, zone, minute);
        }
        sounds.observe(&runtime, actor, session, after, true)
    }

    fn observe_movement_effects(
        &self,
        after: u64,
    ) -> Vec<(u64, crate::map::overlay::TilePos, u16)> {
        self.bundle_map()
            .map(|map| map.facts.movement_effects_since(after))
            .unwrap_or_else(|| self.source_volatile_effects(after))
    }
    async fn observe_current_actor_movement_effects(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        after: u64,
    ) -> Vec<(u64, crate::map::overlay::TilePos, u16)> {
        use sha2::Digest as _;
        let Some(map) = self.bundle_map() else {
            return Vec::new();
        };
        // Asked at every view refresh of every player: without an effect that this actor may
        // see, nothing is proven and nothing is read.
        if !map.facts.has_movement_effects_since(after) {
            return Vec::new();
        }
        {
            let runtime = self.runtime.lock().await;
            let seen = match runtime.house_actor_state(actor, session) {
                Ok(house) => {
                    map.facts
                        .scoped_movement_effects_since(house.scope, house.generation, after)
                }
                Err(_) => map.facts.movement_effects_since(after),
            };
            if seen.is_empty() {
                return Vec::new();
            }
        }
        let Ok(current) =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(self.root.clone())
                .observe_current_session(session)
                .await
        else {
            return Vec::new();
        };
        if current.session_state() != crate::foundation::GameSessionState::Active {
            return Vec::new();
        }
        let runtime = self.runtime.lock().await;
        let pin = runtime.content_pin();
        if runtime.owner_fence().is_err()
            || self
                .active_generation
                .and_then(|active| active.native_gameplay())
                .is_none_or(|native| native.source_digest() != pin.server_artifact_digest())
            || self.wire_position_frame(&runtime).is_none()
            || self.effective_movement_cells().scope().world_id != pin.world_id()
            || self.effective_movement_cells().scope().generation_digest
                != pin.server_artifact_digest()
            || <[u8; 32]>::from(sha2::Sha256::digest(
                self.effective_movement_cells()
                    .scope()
                    .map_revision
                    .as_str()
                    .as_bytes(),
            )) != pin.map_revision_digest()
        {
            return Vec::new();
        }
        let lease = current.current_character_lease();
        if let Ok(house) = runtime.house_actor_state(actor, session) {
            if house.scope != current.current_runtime_scope()
                || house.generation != current.current_scope_generation()
                || house.lease != lease
                || !runtime
                    .house_player_control_facts(actor, session)
                    .is_ok_and(|facts| facts.control_loss.is_none())
            {
                return Vec::new();
            }
            return map
                .facts
                .scoped_movement_effects_since(house.scope, house.generation, after);
        }
        if runtime.binding().runtime_scope() != current.current_runtime_scope()
            || runtime.binding().scope_generation() != current.current_scope_generation()
            || runtime.bound_attacker_lease(actor, session).ok() != Some(lease)
            || !runtime
                .player_control_facts(actor, session)
                .is_ok_and(|facts| facts.control_loss.is_none())
        {
            return Vec::new();
        }
        map.facts.movement_effects_since(after)
    }
    fn observe_movement_speech(&self, after: u64) -> Vec<(u64, crate::map::facts::MovementSpeech)> {
        self.bundle_map()
            .map(|map| map.facts.movement_speech_since(after))
            .unwrap_or_default()
    }
    fn observe_creature_visuals(
        &self,
        after: u64,
    ) -> Vec<(u64, crate::map::facts::CreatureVisualKind)> {
        self.bundle_map()
            .map(|map| map.facts.creature_visuals_since(after))
            .unwrap_or_default()
    }
    async fn resolve_native_scope(&self, admitted: AdmittedSession) -> Result<Option<Self>, ()> {
        self.resolve_runtime_view(admitted).await
    }
    async fn boss_activity_command(
        &self,
        admitted: AdmittedSession,
        id: u64,
        kind: u32,
        payload: &[u8],
    ) -> Option<(crate::foundation::CommandStatus, Vec<u8>)> {
        self.boss_activity_wire(admitted, id, kind, payload).await
    }
    fn deferred_appearance(
        &self,
        empty_outfit: bool,
        entities: &[super::WireEntityRef],
    ) -> Option<crate::gameplay_transport::appearance_change::observation::Observation> {
        use crate::domain::appearance::Sex;
        use oteryn_protocol_oteryn::appearance as wire;

        let (context, content) = self.appearance_context()?;
        let look = if empty_outfit {
            wire::Look::EmptyOutfit
        } else {
            let fallback = content.fallback(Sex::Female);
            wire::Look::Outfit {
                look_type: content.look_type(&fallback.outfit_key, Sex::Female)?,
                colours: fallback.colours,
                addons: fallback.addons,
            }
        };
        Some(
            crate::gameplay_transport::appearance_change::observation::Observation {
                catalogue: wire::Catalogue {
                    context,
                    root_revision: 1,
                    selected: None,
                    palette: content.palette().to_vec(),
                    outfits: Vec::new(),
                    mounts: Vec::new(),
                },
                content_revision: content.content_revision().to_owned(),
                bindings: entities
                    .iter()
                    .map(|&entity| wire::Binding {
                        context,
                        appearance_ref: 1,
                        entity,
                        root_revision: 1,
                        condition_revision: 0,
                        owner_time_us: 0,
                        look: look.clone(),
                        selection_revision: None,
                        forge_stacks: None,
                    })
                    .collect(),
                skipped: Vec::new(),
            },
        )
    }

    async fn settle_unpublished_join(
        &self,
        pending: &mut super::UnpublishedJoin,
        ended: AdmittedSession,
    ) -> Result<AdmittedSession, ()> {
        self.reconcile_unpublished_join(pending, ended).await
    }
    async fn settle_activity_connection(
        &self,
        admitted: AdmittedSession,
    ) -> Result<AdmittedSession, ()> {
        Box::pin(self.settle_boss_difficulty_start(admitted)).await?;
        let admitted = self.settle_native_activity_connection(admitted).await?;
        self.settle_native_return_connection(admitted).await
    }
    fn current_activity_connection(&self, admitted: AdmittedSession) -> AdmittedSession {
        self.activity_runtimes.current_connection(admitted)
    }
    fn remember_activity_connection(&self, admitted: AdmittedSession) -> bool {
        self.activity_runtimes.remember(admitted).is_ok()
    }
    async fn pending_activity_switch(
        &self,
        admitted: AdmittedSession,
    ) -> Result<Option<crate::gameplay_transport::activity_runtime::ActivityConnectionSwitch>, ()>
    {
        self.activity_runtimes.pending_switch(admitted)
    }
    fn finish_activity_switch(
        &self,
        source: AdmittedSession,
        destination: AdmittedSession,
    ) -> bool {
        self.activity_runtimes
            .finish_switch(source, destination)
            .is_ok()
    }
    fn finish_activity_connection_lineage(&self, admitted: AdmittedSession) {
        let _ = self.activity_runtimes.finish_connection_lineage(admitted);
    }
    async fn sleep_in_bed(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: oteryn_protocol_oteryn::bed::BedSleepIntent,
        target: ItemKey,
    ) -> Result<UseOutcome, crate::durability::DurabilityError> {
        self.production_bed_sleep(actor, command, intent, target)
            .await
    }
    async fn use_key_on_door(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        key: ItemKey,
        door: oteryn_protocol_oteryn::world_object::WorldObjectTarget,
    ) -> Option<UseOutcome> {
        self.use_bundle_key(actor, command, key, &door).await
    }
    async fn analyser_snapshot(&self, admitted: AdmittedSession) -> Option<bool> {
        ComposedFreshAdmission::analyser_snapshot(self, admitted).await
    }
    async fn analyser_next(&self, admitted: AdmittedSession) -> Option<Vec<u8>> {
        ComposedFreshAdmission::analyser_next(self, admitted).await
    }
    mechanic_composed_methods!();
    async fn activity_transfer_input(
        &self,
        admitted: AdmittedSession,
    ) -> Result<(), crate::durability::DurabilityError> {
        #[cfg(test)]
        transfer_guard_barrier(TransferGuard::Activity).await;
        self.note_activity_input(admitted).await
    }
    async fn reauthorize_retained_reply(
        &self,
        admitted: AdmittedSession,
        target: Option<[u8; 16]>,
        profile: bool,
        badges: &[oteryn_protocol_oteryn::cyclopedia_character::Badge],
    ) -> Result<bool, crate::durability::DurabilityError> {
        use crate::durability::{DurabilityError, character_authority::CharacterAuthorityError};
        let (Some(fence), Some(actor)) = (admitted.item_fence, admitted.runtime_actor) else {
            return Ok(false);
        };
        let target = match target
            .map(crate::domain::CharacterId::from_bytes)
            .transpose()
        {
            Ok(target) => target,
            Err(_) => return Ok(false),
        };
        if admitted.controller.is_none()
            || fence.game_session_id != admitted.game_session_id
            || fence.connection_generation.get() != admitted.continuity.connection_generation
            || self.observe_actor_position(actor).await.is_none()
        {
            return Ok(false);
        }
        match self
            .root
            .authorize_retained_reply(self.character, self.holder, fence, target, profile, badges)
            .await
        {
            Ok(allowed) => Ok(allowed),
            Err(CharacterAuthorityError::Unavailable(error)) => Err(error),
            Err(_) => Err(DurabilityError::Unavailable),
        }
    }
    async fn activity_scope_snapshot(
        &self,
        admitted: AdmittedSession,
    ) -> Result<ActivityScopeProjection, ()> {
        // An evicted House resident arrives behind a scope change that its snapshot repeats.
        if let Some(payload) = self.states.house_access.arrival(
            admitted.game_session_id,
            admitted.continuity.connection_generation,
        ) {
            return Ok(ActivityScopeProjection::Snapshot(payload));
        }
        self.project_activity_scope(admitted).await
    }

    async fn house_transfer_input(
        &self,
        admitted: AdmittedSession,
    ) -> Result<(), crate::durability::DurabilityError> {
        #[cfg(test)]
        transfer_guard_barrier(TransferGuard::House).await;
        self.note_house_input(admitted).await
    }
    async fn observe_house_map(
        &self,
        admitted: AdmittedSession,
        view: &mut world_map::SessionMapView,
        items: &mut item_view::SessionItemView,
    ) -> Option<Result<Option<world_map::MapUpdate>, world_map::MapViewError>> {
        self.observe_house_item_map(admitted, view, items).await
    }

    async fn house_scope_ack(
        &self,
        admitted: AdmittedSession,
    ) -> Result<Option<(u64, Vec<u8>)>, ()> {
        self.project_house_transfer(admitted).await
    }
    async fn house_transfer(
        &self,
        admitted: AdmittedSession,
        command: u64,
        body: &[u8],
    ) -> super::super::super::house_transfer::TransferResult {
        use crate::gameplay_transport::{ReceiptOutcome, ReceiptReadFailure, WriteState};
        match self.transfer_house(admitted, command, body).await {
            Some(reply) => ReceiptOutcome::Committed(reply),
            None => crate::gameplay_transport::current_write()
                .observe(WriteState::ReceiptReadFailed(
                    ReceiptReadFailure::Unavailable,
                ))
                .map(|()| (None, Vec::new())),
        }
    }
    fn channel_list(&self) -> Option<Vec<u8>> {
        Some(oteryn_protocol_oteryn::channel_list::encode_channel_list(
            self.world_id.as_bytes(),
            self.channel_id.as_bytes(),
            self.premium_only,
        ))
    }
    async fn observe_party_icons(
        &self,
        admitted: connection::AdmittedSession,
    ) -> Result<
        Vec<oteryn_protocol_oteryn::party_skull::PartyIcon>,
        crate::durability::DurabilityError,
    > {
        self.query_party_skull(admitted).await
    }

    fn party_icon_updates(
        &self,
        admitted: AdmittedSession,
    ) -> Option<tokio::sync::watch::Receiver<()>> {
        self.states
            .party_icon_updates
            .subscribe(*admitted.item_fence?.character_id.as_bytes())
    }

    async fn observe_party_icons_for_push(
        &self,
        admitted: AdmittedSession,
    ) -> Result<
        Vec<oteryn_protocol_oteryn::party_skull::PartyIcon>,
        crate::durability::DurabilityError,
    > {
        self.observe_party_skull_for_push(admitted).await
    }

    async fn observe_guild_emblems(
        &self,
        admitted: connection::AdmittedSession,
    ) -> Option<Vec<oteryn_protocol_oteryn::guild_emblem::GuildEmblem>> {
        self.observe_own_guild_emblems(admitted).await
    }

    async fn observe_inventory_capacity(
        &self,
        admitted: connection::AdmittedSession,
    ) -> Option<oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity> {
        self.observe_own_capacity(admitted).await
    }

    async fn observe_pvp_status(
        &self,
        admitted: connection::AdmittedSession,
    ) -> Result<oteryn_protocol_oteryn::party_skull::PvpStatus, crate::durability::DurabilityError>
    {
        self.observe_own_pvp(admitted).await
    }

    async fn party_command(
        &self,
        admitted: connection::AdmittedSession,
        command_id: u64,
        command_type: u32,
        payload: &[u8],
        view: &mut party_command::SessionPartyView,
    ) -> Option<Vec<u8>> {
        self.party_wire_command(admitted, command_id, command_type, payload, view)
            .await
    }

    async fn timed_item(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        payload: &[u8],
        target: Option<item_view::ItemKey>,
    ) -> Option<Vec<u8>> {
        self.timed_item_command(actor, command, payload, target)
            .await
    }

    fn session_commands(&self) -> Option<&session_ingress::SessionCommands> {
        Some(&self.states.command_ingress)
    }
    async fn quest_tracker_is_premium(&self, session: GameSessionId) -> bool {
        self.session_premium_gate(session).await.premium_current()
    }

    async fn load_quest_tracker(
        &self,
        admitted: connection::AdmittedSession,
        mission_tracking: bool,
    ) -> Option<Vec<crate::durability::quest_tracker::QuestTrackerEntry>> {
        let mut entries = self
            .quest_tracker_preference(admitted, mission_tracking, None)
            .await
            .ok()??;
        if mission_tracking
            && entries.len() > oteryn_protocol_oteryn::quest_log::MAX_FREE_TRACKED_MISSIONS
            && !self
                .quest_tracker_is_premium(admitted.game_session_id)
                .await
        {
            entries.truncate(oteryn_protocol_oteryn::quest_log::MAX_FREE_TRACKED_MISSIONS);
        }
        Some(entries)
    }

    async fn save_quest_tracker(
        &self,
        admitted: connection::AdmittedSession,
        mission_tracking: bool,
        selection: Vec<crate::durability::quest_tracker::QuestTrackerEntry>,
    ) -> Option<bool> {
        use crate::durability::DurabilityError;
        match self
            .quest_tracker_preference(admitted, mission_tracking, Some(selection))
            .await
        {
            Ok(saved) => Some(saved.is_some()),
            Err(
                DurabilityError::CommitOutcomeUnknown | DurabilityError::RootPassDeadlineExceeded,
            ) => None,
            Err(_) => Some(false),
        }
    }

    async fn observe_quest_log(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        since: Option<u64>,
    ) -> quest_log::QuestLogObservation {
        self.quest_log_observation(actor, session, since).await
    }

    fn world_weather(&self) -> Option<&crate::world_weather::WorldWeatherSource> {
        // WEATHER-1 (D1027 signed off, D1448): the shipped Oteryn-designed data, `None` (never
        // offered) when it is missing or invalid. The data is public and stateless: its binding
        // token is the content revision, so no per-World secret is read.
        crate::world_weather::shipped()
    }

    async fn prepare_chat(&self, session: GameSessionId) -> Result<(), AdmissionRefusal> {
        self.ensure_chat_open(session).await
    }

    async fn chat_admit(
        &self,
        _actor: ExactActorRef,
        session: GameSessionId,
    ) -> oteryn_protocol_oteryn::chat::ChatRoomSet {
        self.chat_open(session).await
    }

    fn chat_relay_wake(
        &self,
        session: GameSessionId,
    ) -> Option<std::sync::Arc<tokio::sync::Notify>> {
        self.states.chat.relay_wake(session)
    }

    async fn prepare_snapshot_chat(
        &self,
        actor: ExactActorRef,
        admitted: AdmittedSession,
        chat: bool,
        npc: bool,
    ) -> Result<oteryn_protocol_oteryn::chat::ChatRoomSet, AdmissionRefusal> {
        self.open_snapshot_chat(actor, admitted, chat, npc).await
    }

    async fn snapshot_player_trade(
        &self,
        admitted: AdmittedSession,
    ) -> Option<(u64, oteryn_protocol_oteryn::player_trade::State, bool)> {
        let _transport = self
            .await_current_join_transport(admitted.runtime_actor?, admitted)
            .await?;
        self.trade_snapshot(admitted)
    }

    async fn snapshot_player_trade_delivered(&self, admitted: AdmittedSession, revision: u64) {
        let Some(actor) = admitted.runtime_actor else {
            return;
        };
        let states = self.states.spell_states.lock().await;
        if states.current_cooldown_transport(
            actor,
            admitted.game_session_id,
            admitted.continuity.connection_generation,
        ) {
            self.trade_delivered(admitted.game_session_id, revision);
        }
    }

    async fn console_levels(
        &self,
        admitted: AdmittedSession,
        names: Vec<String>,
    ) -> Option<Vec<Option<u32>>> {
        if !admitted.continuity.selected_capabilities.contains(7)
            || !self.states.chat.knows(admitted.game_session_id)
        {
            return None;
        }
        let names = names
            .iter()
            .map(|name| crate::domain::character_name::CharacterName::parse(name))
            .collect::<Result<Vec<_>, _>>()
            .ok()?;
        match self
            .root
            .read_console_levels(self.character, *self.world_id.as_bytes(), names)
            .await
        {
            Ok(levels) => Some(levels),
            Err(error) => {
                if let CharacterAuthorityError::Unavailable(error) = &error
                    && let Some(busy) = checkout_outcome(error)
                {
                    // The client asks on its own: waiting here would hold the player's next frames.
                    park_command(busy);
                } else {
                    operator_event(&format!(
                        "event=chat_console_levels_refused error={error:?}"
                    ));
                }
                None
            }
        }
    }

    async fn chat_intent(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: oteryn_protocol_oteryn::chat::ChatIntent,
    ) -> oteryn_protocol_oteryn::chat::ChatIntentResult {
        self.complete_chat_intent(actor, session, command_id, &intent)
            .await
            .map_or(
                oteryn_protocol_oteryn::chat::ChatIntentResult {
                    disposition: oteryn_protocol_oteryn::chat::ChatDisposition::ChatUnavailable,
                    wait_seconds: 0,
                },
                |(result, _)| result,
            )
    }

    async fn chat_intent_completion(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: oteryn_protocol_oteryn::chat::ChatIntent,
    ) -> Option<(
        oteryn_protocol_oteryn::chat::ChatIntentResult,
        Option<actor_spell::SpellCastOutcome>,
    )> {
        self.complete_chat_intent(actor, session, command_id, &intent)
            .await
    }

    async fn public_chat_admit(
        &self,
        admitted: AdmittedSession,
        rooms: oteryn_protocol_oteryn::chat::ChatRoomSet,
    ) -> oteryn_protocol_oteryn::chat::ChatRoomSet {
        let Some(actor) = admitted.runtime_actor else {
            return oteryn_protocol_oteryn::chat::ChatRoomSet::default();
        };
        if self
            .await_current_join_transport(actor, admitted)
            .await
            .is_none()
        {
            return oteryn_protocol_oteryn::chat::ChatRoomSet::default();
        }
        ComposedFreshAdmission::public_chat_admit(self, admitted, rooms).await
    }

    async fn public_chat_preflight(
        &self,
        admitted: AdmittedSession,
        command_id: u64,
        intent: &oteryn_protocol_oteryn::chat::ChatIntent,
    ) -> Option<Option<oteryn_protocol_oteryn::chat::ChatIntentResult>> {
        ComposedFreshAdmission::public_chat_preflight(self, admitted, command_id, intent).await
    }

    async fn chat_private_admit_bound(&self, admitted: AdmittedSession, selected: bool) {
        let Some(actor) = admitted.runtime_actor else {
            return;
        };
        let current = self
            .await_current_join_transport(actor, admitted)
            .await
            .is_some();
        if current {
            self.private_channel_admit(admitted, selected).await;
        }
    }

    async fn chat_channel_list_bound(
        &self,
        admitted: AdmittedSession,
    ) -> Option<oteryn_protocol_oteryn::chat::private_channel::ChatChannelList> {
        if !self
            .states
            .chat
            .private_world
            .list_due(admitted.game_session_id)
        {
            return None;
        }
        // List metadata can be retried on the chat tick if the World lock is busy.
        self.root
            .with_periodic_lock_budget(self.private_channel_list(admitted))
            .await
    }

    async fn chat_channel_list_extended_bound(
        &self,
        admitted: AdmittedSession,
    ) -> (
        Option<(
            oteryn_protocol_oteryn::chat::private_channel::ChatChannelList,
            oteryn_protocol_oteryn::chat::private_channel_extended::ChannelListExtension,
        )>,
        Vec<oteryn_protocol_oteryn::chat::line_extended::ChannelNotice>,
    ) {
        if !self
            .states
            .chat
            .private_world
            .list_due(admitted.game_session_id)
        {
            return (None, Vec::new());
        }
        self.root
            .with_periodic_lock_budget(self.private_channel_list_extended(admitted))
            .await
    }

    async fn chat_private_echo(
        &self,
        admitted: AdmittedSession,
        recipient_name: String,
        text: String,
    ) {
        self.states
            .chat
            .push_private_echo(admitted.game_session_id, &recipient_name, &text);
    }

    async fn chat_private_echo_next(
        &self,
        admitted: AdmittedSession,
    ) -> Option<oteryn_protocol_oteryn::chat::line_extended::PrivateEcho> {
        self.states.chat.next_private_echo(admitted.game_session_id)
    }

    async fn chat_private_intent(
        &self,
        admitted: AdmittedSession,
        command_id: u64,
        intent: oteryn_protocol_oteryn::chat::private_channel::PrivateChannelIntent,
    ) -> Option<oteryn_protocol_oteryn::chat::ChatIntentResult> {
        self.private_channel_command(admitted, command_id, &intent)
            .await
    }

    async fn chat_guild_admit(
        &self,
        admitted: AdmittedSession,
    ) -> oteryn_protocol_oteryn::chat::guild_room::GuildRoomState {
        self.guild_chat_admit(admitted).await
    }

    async fn chat_party_admit(&self, admitted: AdmittedSession) {
        if admitted
            .continuity
            .selected_capabilities
            .contains(oteryn_protocol_oteryn::chat::party_room::CAPABILITY_CHAT_PARTY_ROOM_V1)
            && let Some(actor) = admitted.runtime_actor
            && let Some(_transport) = self.await_current_join_transport(actor, admitted).await
        {
            self.states.chat.party.bind(admitted);
        }
    }

    async fn chat_party_intent(
        &self,
        admitted: AdmittedSession,
        text: String,
    ) -> oteryn_protocol_oteryn::chat::ChatIntentResult {
        self.party_chat_send(admitted, text).await
    }

    async fn chat_guild_guest_intent(
        &self,
        admitted: AdmittedSession,
        intent: oteryn_protocol_oteryn::chat::guild_guest::GuildGuestIntent,
    ) -> Option<oteryn_protocol_oteryn::chat::ChatIntentResult> {
        self.guild_guest_command(admitted, intent).await
    }

    async fn chat_guild_intent(
        &self,
        admitted: AdmittedSession,
        text: String,
    ) -> oteryn_protocol_oteryn::chat::ChatIntentResult {
        self.guild_chat_send(admitted, text).await
    }

    async fn chat_next_bound(
        &self,
        admitted: AdmittedSession,
        remaining: &mut usize,
    ) -> Option<oteryn_protocol_oteryn::chat::ChatLine> {
        self.emit_mount_voice(admitted).await;
        self.guild_chat_next(admitted, remaining).await
    }

    async fn chat_next_delivery(
        &self,
        admitted: AdmittedSession,
        remaining: &mut usize,
    ) -> Option<(oteryn_protocol_oteryn::chat::ChatLine, Option<i64>)> {
        if let Some(line) = self.chat_next_bound(admitted, remaining).await {
            return Some((line, None));
        }
        if *remaining == 0 {
            return None;
        }
        *remaining -= 1;
        self.guild_war_chat_notice(admitted)
            .await
            .map(|(line, id)| (line, Some(id)))
    }

    async fn guild_war_notice_written(&self, admitted: AdmittedSession, notice: i64) {
        self.ack_guild_war_chat_notice(admitted, notice).await;
    }

    async fn chat_delivered(&self, session: GameSessionId) {
        self.states.chat.delivered(session);
    }

    async fn chat_rooms_changed_bound(
        &self,
        admitted: AdmittedSession,
    ) -> Option<oteryn_protocol_oteryn::chat::ChatRoomSet> {
        self.states.chat.take_public_rooms_change(&admitted)
    }

    async fn npc_session_open(&self, session: GameSessionId) {
        self.open_npc_session(session).await
    }

    fn recovered_npc_reply(
        &self,
        session: GameSessionId,
    ) -> Option<(u64, oteryn_protocol_oteryn::npc_service::NpcConversation)> {
        let (command, mut lines, render_player_name) = self
            .states
            .npc_conversations
            .recovered_reply_lines(session)?;
        if render_player_name {
            let name = self.states.chat.speaker_name(session)?;
            for line in &mut lines {
                *line = oteryn_gameplay_npc::quest_greetings::render_player_name(line, &name);
            }
        }
        Some((
            command,
            oteryn_protocol_oteryn::npc_service::NpcConversation { open: None, lines },
        ))
    }

    fn npc_reply_sent(&self, session: GameSessionId, command: u64, sequence: u64) {
        self.states
            .npc_conversations
            .record_reply_sequence(session, command, sequence);
    }

    fn npc_replies_acknowledged(&self, session: GameSessionId, applied: u64) {
        self.states
            .npc_conversations
            .acknowledge_replies(session, applied, false);
    }

    #[cfg(test)]
    fn recovered_npc_reply_delivered(&self, session: GameSessionId, command: u64) {
        self.states
            .npc_conversations
            .quest_lines_delivered(session, command);
    }

    async fn npc_follow(
        &self,
        _actor: ExactActorRef,
        session: GameSessionId,
        shown: Option<oteryn_protocol_oteryn::world_spatial_entities::EntityRef>,
    ) -> Option<npc_command::NpcUpdate> {
        self.follow_npc_session(_actor, session, shown).await
    }

    async fn resume_npc_bank(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
    ) -> Option<npc_command::NpcTalkOutcome> {
        // Retained-work lookups use the same non-blocking holder as background passes.
        // A busy lookup proves neither an absent original nor a terminal result. Retry the
        // idempotent reconciliation under the existing command budget before closing.
        let budget = AdmissionRetryBudget::for_command(self.root);
        let mut outcome = loop {
            let outcome = npc_command::resume_npc_talk(self, actor, command).await?;
            if !outcome.unknown
                || !budget
                    .retries_unavailable(AdmissionRefusal::Unavailable)
                    .await
            {
                break outcome;
            }
        };
        if let Some(name) = self.states.chat.speaker_name(command.game_session_id)
            && let Some(conversation) = &mut outcome.conversation
        {
            for line in &mut conversation.lines {
                *line = oteryn_gameplay_npc::quest_greetings::render_player_name(line, &name);
            }
        }
        Some(outcome)
    }

    async fn npc_talk(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        intent: oteryn_protocol_oteryn::npc_service::NpcTalkIntent,
    ) -> npc_command::NpcTalkOutcome {
        let conversations = &self.states.npc_conversations;
        let dialogue = conversations.dialogue_snapshot(command.game_session_id);
        let outcome = self.vocation_talk(actor, command, intent.clone()).await;
        let mut outcome = conversations.refuse_unissued_talk(dialogue, command, &intent, outcome);
        if let Some(name) = self.states.chat.speaker_name(command.game_session_id)
            && let Some(conversation) = &mut outcome.conversation
        {
            for line in &mut conversation.lines {
                *line = npc_talk::render_dialogue(line, &name);
            }
        }
        outcome
    }

    async fn take_party_membership_notices(
        &self,
        admitted: AdmittedSession,
    ) -> Option<Vec<crate::durability::world_party::MembershipNotice>> {
        let fence = {
            let Ok(runtime) =
                tokio::time::timeout(Duration::from_millis(100), self.runtime.lock()).await
            else {
                return None;
            };
            party_command::party_notice_fence(&admitted, &runtime)
        };
        let Some((fence, house)) = fence else {
            return Some(Vec::new());
        };
        let drain = || {
            self.root
                .with_periodic_lock_budget(self.root.take_party_membership_notices(
                    self.character,
                    self.holder,
                    fence,
                    house.clone(),
                ))
        };
        match DurabilityRoot::with_background_holder(drain()).await {
            // A refused checkout leaves the mailbox intact. Let each waiting peer
            // take a bounded foreground turn instead of racing the next background tick.
            Err(error) if error.is_holder_unavailable() => {
                AdmissionRetryBudget::for_command(self.root)
                    .retry_durability("party_membership_notices", drain)
                    .await
                    .ok()
            }
            result => result.ok(),
        }
    }

    fn server_save_countdown(
        &self,
    ) -> Option<crate::gameplay_transport::server_save_countdown::DueServerSaveCountdown> {
        self.states.server_save.current()
    }

    fn server_motd(&self) -> &str {
        self.server_motd
    }

    fn leader_monster_killed_available(&self) -> bool {
        self.active_generation
            .and_then(crate::content::ActiveGeneration::native_gameplay)
            .is_some()
    }

    fn server_messages_joined(&self, admitted: AdmittedSession) -> bool {
        let joined = !raid_notices::selected(admitted)
            || self.states.server_messages.join_selected(
                admitted.game_session_id,
                admitted.continuity.connection_generation,
                &admitted.continuity.selected_capabilities,
            );
        if joined
            && raid_notices::selected(admitted)
            && admitted
                .continuity
                .selected_capabilities
                .contains(oteryn_protocol_oteryn::quest_log::CAPABILITY_QUEST_LOG_V1)
            && let Ok(mut sessions) = self.states.quest_sessions.lock()
            && let Some(entry) = sessions.get_mut(&admitted.game_session_id)
            && entry.seasons.recovered_notice
            && self.states.server_messages.send_current(
                admitted.game_session_id,
                oteryn_protocol_oteryn::zones_nologout::ServerMessage::Advance(
                    "Your questlog has been updated.".into(),
                ),
            )
        {
            entry.seasons.recovered_notice = false;
        }
        joined
    }

    fn server_messages_left(&self, admitted: AdmittedSession) {
        self.states.server_modals.leave((
            admitted.game_session_id,
            admitted.continuity.connection_generation,
        ));
        self.states.server_messages.leave(
            admitted.game_session_id,
            admitted.continuity.connection_generation,
        );
    }

    fn take_server_notice(
        &self,
        admitted: AdmittedSession,
    ) -> Option<oteryn_protocol_oteryn::zones_nologout::ServerNotification> {
        if !raid_notices::selected(admitted) {
            return None;
        }
        self.states.server_messages.take_for_connection(admitted)
    }

    async fn server_messages_changed(&self, admitted: AdmittedSession) {
        if !raid_notices::selected(admitted) {
            std::future::pending::<()>().await;
        }
        self.states
            .server_messages
            .wait(
                admitted.game_session_id,
                admitted.continuity.connection_generation,
            )
            .await;
    }

    fn set_raid_subscription(&self, admitted: AdmittedSession, subscribed: bool) -> Option<bool> {
        self.states
            .server_messages
            .set_raid_subscription(admitted, subscribed)
    }

    fn record_delivered_raid_notice(&self, admitted: AdmittedSession) {
        self.states
            .server_messages
            .record_delivered_raid_notice(admitted);
    }

    fn acknowledge_delivered_raid_notice(
        &self,
        admitted: AdmittedSession,
        revision: Option<u64>,
    ) -> Option<bool> {
        self.states
            .server_messages
            .acknowledge_delivered_raid_notice(admitted, revision)
    }

    fn item_deadline_epoch(&self) -> u64 {
        self.states
            .item_deadline_epoch
            .load(std::sync::atomic::Ordering::Acquire)
    }

    fn take_newhaven_inventory_changed(&self, session: GameSessionId) -> bool {
        self.states
            .tutorial_sessions
            .take_inventory_changed(session)
    }

    fn take_tutorial_notice(
        &self,
        session: GameSessionId,
    ) -> Option<oteryn_protocol_oteryn::tutorial_notices::TutorialNotice> {
        self.states.tutorial_sessions.take(session)
    }

    async fn npc_trade_with_delivery(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        intent: oteryn_protocol_oteryn::npc_service::NpcTradeIntent,
        packed: bool,
    ) -> npc_trade_command::NpcTradeStep {
        npc_trade_command::npc_trade(self, actor, command, intent, packed).await
    }

    /// MAP-CUTOVER-1b: a bundle World offers the Item view set plus capability 18.
    /// MAP-ITEM-REF-1: any other World offers capability 4 (once Part B sets its gate) only when
    /// the active generation pins a non-empty Item key set. ADMIT0: boot validated
    /// `required_capabilities` against this same offer; a bundle World's floor holds 18, so
    /// admission requires it through the authenticated check in `admit`, not here.
    async fn native_world_presentation_available(&self) -> bool {
        self.native_map_cue_source_frame().await.is_some()
    }

    async fn native_map_cue_uses_native_floor(&self) -> Option<bool> {
        self.native_map_cue_source_frame().await
    }

    async fn native_current_actor_map_cue_frame(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<bool> {
        self.current_actor_map_cue_frame(actor, session).await
    }

    fn offered_capabilities(&self) -> &'static [capabilities::OfferedCapability] {
        store::with_store_offer(
            loop_training::offer(
                self,
                world_required_capabilities::offered_for_scope(
                    self.bundle_map().is_some(),
                    self.active_generation,
                ),
            ),
            self.store.is_some(),
        )
    }

    /// MAP-CUTOVER-1b: domain 17 of a bundle World at the actor's current position. The position
    /// is read under the runtime lock `step` takes (§1.4); the window is composed and encoded
    /// after the lock is released.
    async fn observe_world_map(
        &self,
        actor: ExactActorRef,
        view: &mut world_map::SessionMapView,
        items: &mut item_view::SessionItemView,
    ) -> Option<Result<Option<world_map::MapUpdate>, world_map::MapViewError>> {
        bundle_map_position::observe(self, actor, view, items).await
    }

    async fn observe(&self, actor: ExactActorRef) -> Option<WorldSpatialObservation> {
        self.observe_actor_position(actor).await
    }

    async fn use_receipt_read_failure_is_terminal(&self, definition: std::num::NonZeroU32) -> bool {
        let runtime = self.runtime.lock().await;
        item_ref_admission::pinned_index(&runtime, self.active_generation)
            .and_then(|index| index.definition_at(definition))
            .is_some_and(|(key, _)| {
                key != crate::durability::item_use::temple_scroll::TEMPLE_SCROLL_KEY
            })
    }

    /// MAP-ITEM-REF-1: domain 9 from the durable backpack, each definition through the Channel
    /// content pin's Item definition index.
    async fn observe_character_inventory(
        &self,
        _actor: ExactActorRef,
        game_session_id: GameSessionId,
    ) -> Option<item_view::InventoryItems> {
        item_ref_admission::observe_character_inventory(self, game_session_id).await
    }

    async fn observe_join_inventory(
        &self,
        actor: ExactActorRef,
        admitted: AdmittedSession,
        view: &item_view::SessionItemView,
    ) -> Option<item_view::InventoryItems> {
        let shine = |known: &item_view::InventoryItems| {
            let worn = known.equipment.iter().map(|(_, item)| item.appearance_id);
            let session = admitted.game_session_id;
            self.states.owner_copies.join_glow(session, worn);
        };
        if let Some(known) =
            item_ref_admission::join_inventory_from_memory(self, actor, admitted, view).await
        {
            shine(&known);
            return Some(known);
        }
        // A resumed session may have actions that are not saved yet.
        if !self.save_drops_near(admitted.game_session_id).await {
            return None;
        }
        if let Some(fence) = admitted.item_fence
            && self.save_before_a_stored_read(&fence).await
                == item_use::from_memory::StoredItems::Behind
        {
            return None;
        }
        let known = item_ref_admission::observe_join_inventory(self, actor, admitted, view).await?;
        shine(&known);
        Some(known)
    }

    async fn observe_character_equipment(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
    ) -> Option<
        Vec<(
            oteryn_protocol_oteryn::item_view::EquipmentSlot,
            item_view::ViewItem,
        )>,
    > {
        self.root
            .with_background_operation(async {
                // Named-House custody retains the Channel carrier's ExactActorRef.
                // Select the reader from the actual resident, not that carrier namespace.
                let in_house = self
                    .runtime
                    .lock()
                    .await
                    .house_actor_state(actor, game_session_id)
                    .is_ok();
                if in_house {
                    equipment_move::observe_house_character_equipment(self, actor, game_session_id)
                        .await
                } else {
                    equipment_move::observe_character_equipment(self, game_session_id).await
                }
            })
            .await
    }

    async fn committed_equipment_move(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
    ) -> crate::gameplay_transport::ReceiptOutcome<oteryn_protocol_oteryn::item_view::ItemMoveOutcome>
    {
        equipment_move::committed_equipment_move(self, actor, command).await
    }

    async fn probe_equipment_move_receipt(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
    ) -> Result<
        crate::gameplay_transport::ReceiptOutcome<
            oteryn_protocol_oteryn::item_view::ItemMoveOutcome,
        >,
        crate::gameplay_transport::HolderBusy,
    > {
        equipment_move::probe_equipment_move_receipt(self, actor, command).await
    }

    async fn move_equipment(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        request: item_move::EquipmentMove,
    ) -> item_move::EquipmentMoveResult {
        equipment_move::move_equipment(self, actor, command, request).await
    }

    async fn stash(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        intent: oteryn_protocol_oteryn::stash::StashIntent,
        item: Option<item_view::ItemKey>,
        row_open: bool,
    ) -> Option<oteryn_protocol_oteryn::stash::StashReply> {
        // In-process callers retry on an unavailable turn. The wire route uses stash_filtered.
        stash::execute(self, actor, command, intent, None, item, row_open)
            .await
            .ok()
    }

    async fn stash_filtered(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        intent: oteryn_protocol_oteryn::stash::StashIntent,
        filter: Option<oteryn_protocol_oteryn::stash::StashFilter>,
        item: Option<item_view::ItemKey>,
        row_open: bool,
    ) -> Result<oteryn_protocol_oteryn::stash::StashReply, crate::durability::DurabilityError> {
        stash::execute(self, actor, command, intent, filter, item, row_open).await
    }

    async fn stash_row_action(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: oteryn_protocol_oteryn::stash::StashRowIntent,
        row_open: bool,
    ) -> Result<Option<std::num::NonZeroU32>, crate::durability::DurabilityError> {
        stash::row_action(self, actor, command, intent, row_open).await
    }

    async fn depot(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        intent: oteryn_protocol_oteryn::depot::DepotIntent,
        item: Option<item_view::ItemKey>,
    ) -> Option<connection::DepotObservation> {
        self.depot_at(actor, command, intent, None, item).await
    }

    async fn depot_at(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        intent: oteryn_protocol_oteryn::depot::DepotIntent,
        slot: Option<u32>,
        item: Option<item_view::ItemKey>,
    ) -> Option<connection::DepotObservation> {
        self.depot_request(
            actor,
            command,
            oteryn_protocol_oteryn::depot::DepotRequest::local(intent, slot),
            item,
        )
        .await
    }

    async fn depot_request(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        request: oteryn_protocol_oteryn::depot::DepotRequest,
        item: Option<item_view::ItemKey>,
    ) -> Option<connection::DepotObservation> {
        depot::execute(self, actor, command, request, item).await
    }

    async fn committed_loop_move(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
    ) -> crate::gameplay_transport::ReceiptOutcome<oteryn_protocol_oteryn::item_view::ItemMoveOutcome>
    {
        match self.probe_loop_move_receipt(actor, command).await {
            Ok(replay) => replay,
            Err(busy) => {
                crate::gameplay_transport::park_command(busy);
                crate::gameplay_transport::ReceiptOutcome::ReceiptReadFailed(
                    crate::gameplay_transport::ReceiptReadFailure::Unavailable,
                )
            }
        }
    }

    async fn probe_loop_move_receipt(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
    ) -> Result<
        crate::gameplay_transport::ReceiptOutcome<
            oteryn_protocol_oteryn::item_view::ItemMoveOutcome,
        >,
        crate::gameplay_transport::HolderBusy,
    > {
        let replay = loop_move::probe_loop_move_receipt(self, command).await?;
        if replay
            == crate::gameplay_transport::ReceiptOutcome::Committed(
                oteryn_protocol_oteryn::item_view::ItemMoveOutcome::Moved,
            )
            && !loop_move::reconcile_drag_equipment(self, actor, command).await?
        {
            return Ok(
                crate::gameplay_transport::ReceiptOutcome::ReceiptReadFailed(
                    crate::gameplay_transport::ReceiptReadFailure::Unavailable,
                ),
            );
        }
        if replay == crate::gameplay_transport::ReceiptOutcome::Committed(oteryn_protocol_oteryn::item_view::ItemMoveOutcome::Moved)
            && let Err(error) = quest_collections::finish_replayed_move(self, actor, command,
                crate::durability::quest_state::collect_outcome::RecoverableCollectReceipt::LoopMove,
                true,
            )
            .await
        {
            crate::gameplay_transport::flag_checkout(error);
            return Ok(crate::gameplay_transport::ReceiptOutcome::ReceiptReadFailed(
                crate::gameplay_transport::ReceiptReadFailure::Unavailable,
            ));
        }
        Ok(replay)
    }

    async fn committed_house_loop_move(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        wire: &[u8],
    ) -> Result<Option<item_move::LoopMoveReplay>, crate::durability::DurabilityError> {
        use crate::durability::{
            DurabilityError, command_replay::ReceiptKey, consume_transform::HouseReceiptContext,
        };
        use oteryn_protocol_oteryn::item_view::COMMAND_TYPE_ITEM_MOVE_INTENT;
        let Some(fence) = command.item_fence else {
            return Ok(None);
        };
        if !matches!(
            fence.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Instance { .. }
        ) {
            return Ok(None);
        }
        let receipt = {
            let runtime = self.runtime.lock().await;
            if runtime
                .house_actor_state(actor, command.game_session_id)
                .is_err()
            {
                return Ok(None);
            }
            HouseReceiptContext::from_native_owner(&runtime, actor, command.game_session_id, fence)
                .map_err(|_| DurabilityError::CommitRejected)?
        };
        let id = crate::foundation::CommandId::new(command.command_id)
            .map_err(|_| DurabilityError::CommitRejected)?;
        let reference = crate::foundation::CommandRef::new(command.game_session_id, id);
        use crate::gameplay_transport::session_ingress::ItemMutationReceipt;
        // Retain the original owner before the read can yield. Only a proven
        // miss can let the route proceed to a different item-move owner.
        self.mark_item_mutation(reference, ItemMutationReceipt::HouseMove(receipt.clone()));
        #[cfg(test)]
        if let Ok(barrier) = HOUSE_MOVE_PROBE_BUSY.try_with(std::sync::Arc::clone) {
            barrier.0.notify_one();
            barrier.1.notified().await;
            return Err(DurabilityError::RootNotReady);
        }
        let replay = self
            .root
            .read_house_item_loop_move_receipt(
                self.character,
                self.holder,
                &receipt,
                ReceiptKey {
                    command: reference,
                    command_type: COMMAND_TYPE_ITEM_MOVE_INTENT,
                    payload: wire,
                },
            )
            .await;
        if matches!(replay, Ok(item_move::LoopMoveReplay::Absent)) {
            self.mark_item_mutation(reference, ItemMutationReceipt::Move);
        }
        if matches!(replay, Ok(item_move::LoopMoveReplay::Moved))
            && !loop_move::reconcile_drag_equipment(self, actor, command)
                .await
                .map_err(DurabilityError::HolderBusy)?
        {
            return Err(DurabilityError::Unavailable);
        }
        replay.map(Some)
    }

    async fn move_loop_item(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        request: item_move::LoopMove,
    ) -> item_move::LoopMoveResult {
        loop_move::move_loop_item_with_house_capacity(
            self, actor, command, request, false, None, None,
        )
        .await
    }

    async fn is_projected_non_container(&self, definition: std::num::NonZeroU32) -> bool {
        crate::gameplay_transport::item_ref_admission::is_projected_non_container(self, definition)
            .await
    }

    /// Carried or reachable proven direct Ground container (capability 14).
    async fn observe_container(
        &self,
        actor: ExactActorRef,
        fence: Option<crate::durability::item_transfer::CurrentCharacterItemFence>,
        target: item_view::ItemKey,
    ) -> Option<container_view::ContainerObservation> {
        loop_move::observe_container(self, actor, fence, target).await
    }

    async fn move_loop_item_with_house_capacity(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        request: item_move::LoopMove,
        house_capacity_v2: bool,
    ) -> item_move::LoopMoveResult {
        loop_move::move_loop_item_with_house_capacity(
            self,
            actor,
            command,
            request,
            house_capacity_v2,
            None,
            None,
        )
        .await
    }

    async fn move_loop_item_from_wire(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        request: item_move::LoopMove,
        house_capacity_v2: bool,
        binding: crate::durability::item_loop_move::HouseMoveBinding<'_>,
    ) -> item_move::LoopMoveResult {
        self.move_loop_item_with_source_from_wire(
            actor,
            command,
            request,
            house_capacity_v2,
            binding,
            None,
        )
        .await
    }

    async fn move_loop_item_with_source_from_wire(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        request: item_move::LoopMove,
        house_capacity_v2: bool,
        binding: crate::durability::item_loop_move::HouseMoveBinding<'_>,
        equipped_slot: Option<u8>,
    ) -> item_move::LoopMoveResult {
        let mut request = request;
        // The map view names a corpse by its creature; the move owner takes the corpse's item.
        if let item_view::ItemKey::Entity(identity) = request.item {
            let corpse = self.runtime.lock().await.bound_corpse(identity);
            let Some(corpse) = corpse else {
                return item_move::LoopMoveResult::Busy;
            };
            request.item = item_view::ItemKey::Instance(corpse.item.item_instance_id);
        }
        loop_move::move_loop_item_with_house_capacity(
            self,
            actor,
            command,
            request,
            house_capacity_v2,
            Some(binding),
            equipped_slot,
        )
        .await
    }

    async fn observe_container_with_house_capacity(
        &self,
        actor: ExactActorRef,
        fence: Option<crate::durability::item_transfer::CurrentCharacterItemFence>,
        target: item_view::ItemKey,
        house_capacity_v2: bool,
    ) -> Option<container_view::ContainerObservation> {
        loop_move::observe_container_with_house_capacity(
            self,
            actor,
            fence,
            target,
            house_capacity_v2,
        )
        .await
    }

    /// VIS-3: the Channel's players, live creatures and (NPC-LOAD-1) NPC actors, read in one
    /// owner work item, and (MAP-ITEM-REF-1 Part B) its bound corpses as objects in the same
    /// read.
    async fn observe_projected_entities(
        &self,
        actor: ExactActorRef,
        selected: SelectedCapabilities,
    ) -> Result<world_spatial::ChannelEntities, AdmissionRefusal> {
        let forecasts =
            selected.contains(oteryn_protocol_oteryn::actor_motion::CAPABILITY_ACTOR_MOTION_V1);
        if selected
            .contains(oteryn_protocol_oteryn::entity_names::CAPABILITY_WORLD_SPATIAL_ENTITIES_V2)
        {
            Box::pin(self.named_channel_entities(actor, forecasts)).await
        } else {
            self.observe_channel_entities_projected(actor, forecasts)
                .await
                .ok_or(AdmissionRefusal::Rejected)
        }
    }

    async fn observe_named_visible_entities(
        &self,
        actor: ExactActorRef,
    ) -> Option<world_spatial::ChannelEntities> {
        Box::pin(self.named_channel_entities(actor, false))
            .await
            .ok()
    }

    async fn observe_named_visible_entities_result(
        &self,
        actor: ExactActorRef,
    ) -> Result<world_spatial::ChannelEntities, AdmissionRefusal> {
        Box::pin(self.named_channel_entities(actor, false)).await
    }

    async fn observe_visible_entities(
        &self,
        actor: ExactActorRef,
    ) -> Option<world_spatial::ChannelEntities> {
        self.observe_channel_entities(actor).await
    }

    /// The Channel's current door `WORLD_OBJECT_OVERLAY` (USE-WIRE-V1, #162 5868482467), for
    /// the join/resync snapshot. Channel-global, unlike `observe`: no actor is involved.
    async fn observe_world_object_overlay(
        &self,
    ) -> Option<oteryn_protocol_oteryn::world_object::WorldObjectOverlayEntry> {
        self.observe_object_overlay().await
    }

    /// One Channel-owner work item for one actor (`MOVE-RL-02` = 1): the pinned context, one
    /// direct lookup in the active generation's qualified cells (`MOVE-RL-03` = 1) and the
    /// owner's compare-commit. A blocked or out-of-room destination is `Blocked`; any stale,
    /// unpositioned or mismatched binding is `Rejected`. Nothing moves unless the step commits.
    ///
    /// SPEED-1: the step is paced by the step duration onto its destination (CONDITIONS-0 §4.2):
    /// the player's effective speed, with the actor's active `SPEED` condition delta for
    /// `session` at the owner's time, and the destination's ground speed from the §1.11 seam.
    /// A destination whose duration cannot be computed is refused before anything moves.
    async fn paced_step(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        direction: StepDirection,
    ) -> (StepOutcome, Option<Duration>) {
        let is_house = async {
            self.runtime
                .lock()
                .await
                .house_actor_state(actor, session)
                .is_ok()
        };
        let is_house = match crate::durability::holder_deadline() {
            Some(deadline) => match tokio::time::timeout_at(deadline, is_house).await {
                Ok(is_house) => is_house,
                Err(_) => {
                    return crate::gameplay_transport::paced_movement::unmoved_step_at_deadline();
                }
            },
            None => is_house.await,
        };
        if is_house {
            return self.house_paced_step(actor, session, direction).await;
        }
        self.tutorial_paced_step(actor, session, direction).await
    }

    async fn committed_paced_movement(
        &self,
        admitted: AdmittedSession,
        moved_to: Option<oteryn_protocol_oteryn::world_spatial::WorldSpatialObservation>,
    ) {
        if let Some(actor) = admitted.runtime_actor {
            self.source_boss_exit_after_movement(actor, admitted.game_session_id, moved_to)
                .await;
        }
    }

    async fn mana_shield_remaining(&self, admitted: AdmittedSession) -> Option<(u32, u32)> {
        let actor = admitted.runtime_actor?;
        let session = admitted.game_session_id;
        let runtime = self.runtime.lock().await;
        let states = self.states.spell_states.lock().await;
        let state = if runtime.house_actor_state(actor, session).is_ok() {
            let fence = admitted.item_fence?;
            if fence.connection_generation.get() != admitted.continuity.connection_generation {
                return None;
            }
            states.house_spell_state(&runtime, actor, session, fence)?
        } else {
            if runtime
                .player_control_facts(actor, session)
                .ok()?
                .control_loss
                .is_some()
            {
                return None;
            }
            states.get(&runtime, actor, session)?
        };
        Some(
            state
                .owned_conditions()
                .active_at(
                    crate::domain::condition::ConflictKey::ManaShield,
                    self.owner_now().get(),
                )
                .map_or((0, 0), |shield| shield.mana_shield()),
        )
    }

    async fn turn_actor_valid(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        let runtime = self.runtime.lock().await;
        let states = self.states.spell_states.lock().await;
        !states.is_dead(actor)
            && !self.states.newhaven_travel.held(session)
            && runtime
                .player_control_facts(actor, session)
                .is_ok_and(|facts| facts.control_loss.is_none())
    }

    async fn turn_actor(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        direction: StepDirection,
    ) -> bool {
        use crate::foundation::MovementFacing;
        let mut runtime = loop {
            let runtime = self.runtime.lock().await;
            if !self.source_boss_publishing(session) {
                break runtime;
            }
            drop(runtime);
            if !self.wait_source_boss_publication(session).await {
                return false;
            }
        };
        let states = self.states.spell_states.lock().await;
        if states.is_dead(actor)
            || self.states.newhaven_travel.held(session)
            || !runtime
                .player_control_facts(actor, session)
                .is_ok_and(|facts| facts.control_loss.is_none())
        {
            return false;
        }
        let context = runtime.pinned_movement_context();
        let mut movement = runtime.borrow_movement_position();
        let Ok(expected) = movement.read(actor) else {
            return false;
        };
        if expected.context() != context {
            return false;
        }
        let facing = match direction {
            StepDirection::North => MovementFacing::North,
            StepDirection::East => MovementFacing::East,
            StepDirection::South => MovementFacing::South,
            StepDirection::West => MovementFacing::West,
            // TURN keeps its existing cardinal-only contract.
            _ => return false,
        };
        movement.commit_turn(expected, facing).is_ok()
    }

    async fn item_walk_route(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        target: AutoWalkTarget,
    ) -> Result<Option<AutoWalkRoute>, ()> {
        ComposedFreshAdmission::item_walk_route(self, actor, session, target).await
    }

    async fn item_walk_step(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        expected: crate::foundation::MovementPositionSnapshot,
        direction: StepDirection,
        follow: Option<(ExactActorRef, crate::foundation::MovementPositionSnapshot)>,
    ) -> (
        StepOutcome,
        Option<Duration>,
        Option<crate::foundation::MovementPositionSnapshot>,
    ) {
        ComposedFreshAdmission::item_walk_step(self, actor, session, expected, direction, follow)
            .await
    }

    async fn item_walk_valid(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        expected: crate::foundation::MovementPositionSnapshot,
    ) -> bool {
        let mut runtime = self.runtime.lock().await;
        let states = self.states.spell_states.lock().await;
        !states.is_dead(actor)
            && !self.states.newhaven_travel.held(session)
            && runtime
                .player_control_facts(actor, session)
                .is_ok_and(|facts| facts.control_loss.is_none())
            && runtime.borrow_movement_position().read(actor) == Ok(expected)
    }

    /// CHASE-1 (RANGED-0 §8): the owner's chase step (`attack::chase_step_now`).
    async fn chase_step(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<(StepOutcome, Option<Duration>)> {
        self.newhaven_chase_step(actor, session).await
    }

    async fn yield_chase_to_client(&self, actor: ExactActorRef, session: GameSessionId) {
        self.chase_yield_to_client(actor, session).await;
    }

    async fn chase_search_waiting(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        self.chase_search_waiting_now(actor, session).await
    }

    async fn actor_step_deadline(&self, actor: ExactActorRef) -> Option<tokio::time::Instant> {
        self.actor_step_deadline_now(actor).await
    }

    async fn begin_actor_step(
        &self,
        actor: ExactActorRef,
        holder: &std::sync::Arc<()>,
    ) -> Option<tokio::time::Instant> {
        self.begin_actor_step_now(actor, holder).await
    }

    async fn record_actor_step_deadline(
        &self,
        actor: ExactActorRef,
        holder: &std::sync::Arc<()>,
        due: Option<tokio::time::Instant>,
    ) {
        self.record_actor_step_deadline_now(actor, holder, due)
            .await;
    }

    async fn use_multi_training_statue(
        &self,
        admitted: AdmittedSession,
        target: &oteryn_protocol_oteryn::world_object::WorldObjectTarget,
    ) -> Option<UseOutcome> {
        self.offer_multi_training(admitted, target).await
    }

    async fn use_cult_quest_corpse(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        item: item_view::ItemKey,
        intent: &[u8],
    ) -> Result<Option<UseOutcome>, ()> {
        self.use_cult_initiate_corpse(actor, command, item, intent)
            .await
    }

    async fn use_map_item(
        &self,
        actor: ExactActorRef,
        admitted: AdmittedSession,
        command: connection::UseCommand,
        item: item_view::ItemKey,
        intent: oteryn_protocol_oteryn::world_object::UseIntent,
    ) -> Result<Option<UseOutcome>, ()> {
        if let Some(outcome) = self.read_training_book(admitted, item).await {
            return Ok(Some(outcome));
        }
        if let Some(outcome) = self.use_koshei_corpse(actor, command, item).await {
            return Ok(Some(outcome));
        }
        if matches!(
            item,
            item_view::ItemKey::Entity(_) | item_view::ItemKey::Instance(_)
        ) {
            return self.use_quest_corpse(actor, command, item, &intent).await;
        }
        Ok(self.use_ladder_handle(actor, command, item).await)
    }

    /// ITEM-USE-1c: one `USE` of a main backpack entry under capability 15.
    async fn use_item(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        item: item_view::ItemKey,
    ) -> UseOutcome {
        self.use_backpack_item(actor, command, item).await
    }

    fn is_mount_taming_machine(
        &self,
        intent: &oteryn_protocol_oteryn::world_object::UseIntent,
    ) -> bool {
        ComposedFreshAdmission::is_mount_taming_machine(self, intent)
    }

    async fn tame_mount(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        intent: oteryn_protocol_oteryn::world_object::UseIntent,
        source: Option<item_view::ItemKey>,
        item_target: Option<item_view::ItemKey>,
        visible: bool,
    ) -> Result<Option<UseOutcome>, ()> {
        self.tame_mount_impl(actor, command, intent, source, item_target, visible)
            .await
    }

    fn destroy_map_bars(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        source: house_destroy::wooden_bars::Source,
        target: house_destroy::wooden_bars::Target,
    ) -> std::pin::Pin<Box<dyn Future<Output = Option<UseOutcome>> + Send + '_>> {
        Box::pin(self.destroy_map_bars_impl(actor, command, source, target))
    }

    async fn observe_house_destroy(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        source: [u8; 16],
        target: [u8; 16],
    ) -> Option<house_destroy::Candidate> {
        self.observe_house_destroy_impl(actor, command, source, target)
            .await
    }
    async fn destroy_house_furniture(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        input: crate::durability::house_furniture_destroy::HouseDestroyCommand,
    ) -> Option<Result<UseOutcome, crate::durability::DurabilityError>> {
        self.destroy_house_furniture_impl(actor, command, input)
            .await
    }

    async fn use_pick(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        intent: oteryn_protocol_oteryn::world_object::UseIntent,
        source: Option<item_view::ItemKey>,
        target: Option<item_view::ItemKey>,
    ) -> Option<UseOutcome> {
        // A durable item may cover the rope spot. Let its terrain owner
        // claim the tile before the ground-item handlers claim the handle.
        if matches!(target, Some(item_view::ItemKey::Instance(_))) {
            match self
                .use_rope_tool(actor, command, &intent, source, target)
                .await
            {
                Ok(Some(outcome)) => return Some(outcome),
                Ok(None) => {}
                Err(item_craft::rope::RopeUseError::Preflight) => {
                    return Some(UseOutcome::rejected());
                }
                Err(item_craft::rope::RopeUseError::HolderBusy(busy)) => {
                    crate::gameplay_transport::park_command(busy);
                    return None;
                }
                Err(item_craft::rope::RopeUseError::OutcomeUnknown) => return None,
            }
        }
        if let Some(outcome) = self
            .use_machete_impl(actor, command, &intent, source, target)
            .await
        {
            return outcome;
        }
        // Ground skinning owns its replay even when a jam changed the carried tool.
        use oteryn_protocol_oteryn::world_object::UseTarget;
        if matches!(
            intent.target,
            UseTarget::ItemByDefinition(_) | UseTarget::Item(_)
        ) && matches!(
            target,
            Some(item_view::ItemKey::Instance(_) | item_view::ItemKey::Entity(_))
        ) {
            match self
                .use_skinning(actor, command, &intent, source, target)
                .await
            {
                Ok(Some(outcome)) => return Some(outcome),
                Ok(None) => {}
                Err(()) => return None,
            }
        }
        self.use_pick_impl(actor, command, intent, source, target)
            .await
    }

    async fn use_imbuement_item(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        intent: oteryn_protocol_oteryn::world_object::UseIntent,
        source: Option<item_view::ItemKey>,
        target: Option<item_view::ItemKey>,
    ) -> Option<UseOutcome> {
        self.use_imbuement_item_impl(actor, command, intent, source, target)
            .await
    }

    async fn use_item_completion(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        item: item_view::ItemKey,
    ) -> Option<UseOutcome> {
        self.complete_carried_use(actor, command, item, None).await
    }

    async fn use_object_from_memory(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        intent: &oteryn_protocol_oteryn::world_object::UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Option<UseOutcome> {
        self.use_map_object_from_memory(actor, command, intent, source, target)
            .await
    }

    async fn use_from_memory(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        source: item_use::from_memory::CarriedUse,
    ) -> Option<UseOutcome> {
        // A use with an unknown COMMIT is settled by its own owner first.
        if self.item_use_pending(actor, command.game_session_id).await {
            return None;
        }
        // An earlier action that still waits for its values would refuse this one.
        self.record_values(actor, command.game_session_id).await;
        let answer = self.use_carried_from_memory(actor, command, source).await;
        self.record_values(actor, command.game_session_id).await;
        answer
    }

    async fn use_rune_from_memory(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        intent: &oteryn_protocol_oteryn::world_object::UseIntent,
        source: rune_use_bridge::CarriedRuneSource,
        visible: bool,
        field_runes: bool,
    ) -> Option<UseOutcome> {
        // As above.
        if self.item_use_pending(actor, command.game_session_id).await {
            return None;
        }
        self.record_values(actor, command.game_session_id).await;
        let answer = self
            .use_carried_rune(actor, command, intent, source, visible, field_runes)
            .await;
        self.record_values(actor, command.game_session_id).await;
        answer
    }

    async fn move_from_memory(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        request: item_move::LoopMove,
    ) -> Option<item_move::LoopMoveResult> {
        self.move_carried_from_memory(actor, command, request).await
    }

    async fn equip_from_memory(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        request: item_move::EquipmentMove,
    ) -> Option<item_move::LoopMoveResult> {
        self.equip_carried_from_memory(actor, command, request)
            .await
    }

    async fn loot_from_memory(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        corpse: item_view::ItemKey,
        entry: item_view::ItemKey,
    ) -> Option<item_move::LoopMoveResult> {
        self.take_corpse_entry_from_memory(actor, command, corpse, entry)
            .await
    }

    async fn moved_from_memory(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
    ) -> bool {
        self.repeats_move_from_memory(actor, command).await
    }

    async fn before_stored_items(
        &self,
        admitted: AdmittedSession,
    ) -> item_use::from_memory::StoredItems {
        if !self.save_drops_near(admitted.game_session_id).await {
            return item_use::from_memory::StoredItems::Behind;
        }
        match admitted.item_fence {
            Some(fence) => self.save_before_stored_items(&fence).await,
            None => item_use::from_memory::StoredItems::NothingRemembered,
        }
    }

    async fn remembered_inventory(
        &self,
        game_session_id: GameSessionId,
        view: &item_view::SessionItemView,
    ) -> item_use::from_memory::Remembered<item_view::InventoryItems> {
        self.inventory_from_memory(game_session_id, view).await
    }

    async fn use_backpack_consumable(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        item: item_view::ItemKey,
        definition: std::num::NonZeroU32,
        handle: std::num::NonZeroU64,
    ) -> Option<UseOutcome> {
        if self.item_use_pending(actor, command.game_session_id).await {
            return None;
        }
        self.use_backpack_consumable_impl(actor, command, item, definition, handle)
            .await
    }

    async fn use_item_handle_completion(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        item: item_view::ItemKey,
        handle: std::num::NonZeroU64,
    ) -> Option<UseOutcome> {
        self.complete_carried_use(actor, command, item, Some(handle))
            .await
    }

    async fn replay_stamina_extension_handle(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        handle: std::num::NonZeroU64,
    ) -> Result<Option<UseOutcome>, ()> {
        self.replay_stamina_handle(actor, command, handle).await
    }

    async fn item_use_pending(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        if self
            .states
            .command_ingress
            .promotion_scroll_use_pending(session)
        {
            return true;
        }
        if self
            .states
            .command_ingress
            .condition_potion_use_pending(session)
            || self.states.command_ingress.crystal_use_pending(session)
        {
            return true;
        }
        let states = self.states.spell_states.lock().await;
        states.item_uses.stamina_extension_pending(actor, session)
            || states.item_uses.essence_pending(actor, session)
            || states
                .pending_gourmet
                .iter()
                .any(|pending| pending.actor == actor && pending.session == session)
            || states
                .pending_hireling_lamps
                .iter()
                .any(|pending| pending.actor == actor && pending.session == session)
            || states.pending_item_effects.iter().any(|pending| {
                pending.actor == actor && pending.request.command.game_session_id() == session
            })
    }

    async fn use_quest_tool(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: oteryn_protocol_oteryn::world_object::UseIntent,
        source: Option<item_view::ItemKey>,
        target: Option<item_view::ItemKey>,
        views: Option<&item_view::SessionItemView>,
    ) -> Result<Option<UseOutcome>, ()> {
        if let Some(outcome) = self
            .use_carried_demand(actor, command, &intent, source, target)
            .await?
        {
            return Ok(Some(outcome));
        }
        if intent.use_with.is_none()
            && intent.use_with_map_item.is_none()
            && intent.use_with_position.is_none()
        {
            return self
                .use_carried_item_disguise(actor, command, &intent, source)
                .await;
        }
        let corpse = match target {
            Some(item_view::ItemKey::Instance(id)) if intent.use_with_map_item.is_some() => {
                Some(id)
            }
            Some(item_view::ItemKey::Entity(identity)) if intent.use_with_map_item.is_some() => {
                self.runtime
                    .lock()
                    .await
                    .bound_corpse(identity)
                    .map(|corpse| corpse.item.item_instance_id)
            }
            _ => None,
        };
        // The tool proves its corpse by the stored rows. While their save is slow the use is tried
        // again inside its command time.
        if let Some(corpse) = corpse
            && !self.states.corpse_is_stored(corpse).await
        {
            crate::gameplay_transport::command_write::park_unsaved_corpse();
            return Ok(Some(UseOutcome::rejected()));
        }
        if corpse.is_some() || matches!(source, Some(item_view::ItemKey::Instance(_))) {
            return self
                .use_carried_quest_item(actor, command, &intent, source, corpse, views, false)
                .await;
        }
        self.use_carried_quest_item_selected(
            cosmetic_item_use::QuestItemCommand { actor, command },
            &intent,
            source,
            target,
            false,
            None,
            views,
        )
        .await
    }

    async fn use_quest_corpse(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        target: item_view::ItemKey,
    ) -> Result<Option<UseOutcome>, ()> {
        self.use_quest_corpse_reward(actor, command, target).await
    }

    async fn use_event_item(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        intent: oteryn_protocol_oteryn::world_object::UseIntent,
        source: Option<item_view::ItemKey>,
        visible_target: bool,
    ) -> Result<Option<UseOutcome>, crate::gameplay_transport::WriteState> {
        self.use_event_item_with_binding(actor, command, intent, source, None, visible_target)
            .await
    }

    async fn use_event_item_with_binding(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        intent: oteryn_protocol_oteryn::world_object::UseIntent,
        source: Option<item_view::ItemKey>,
        legacy_binding: Option<[u8; 16]>,
        visible_target: bool,
    ) -> Result<Option<UseOutcome>, crate::gameplay_transport::WriteState> {
        use crate::gameplay_transport::{
            ReceiptReadFailure, WriteState, current_write, unresolved_write,
        };
        if matches!(
            command.item_fence.map(|fence| fence.runtime_scope),
            Some(crate::foundation::RuntimeScopeRefV1::Instance { .. })
        ) {
            // The House bed-kit bridge also accepts a map target. Other named
            // Instances keep their existing map-item handlers and authority.
            if intent.use_with_map_item.is_some()
                && self
                    .runtime
                    .lock()
                    .await
                    .house_actor_state(actor, command.game_session_id)
                    .is_err()
            {
                return Ok(None);
            }
            return self
                .use_house_event_item(actor, command, &intent, source)
                .await;
        }
        // The legacy Channel owners may fail after issuing a write. Keep the
        // original command when the serve loop supplied a reservation.
        let legacy_error = |()| {
            current_write().observe(unresolved_write().unwrap_or(WriteState::ReceiptReadFailed(
                ReceiptReadFailure::Unavailable,
            )))
        };
        if matches!(
            intent.target,
            oteryn_protocol_oteryn::world_object::UseTarget::ItemByDefinition(_)
        ) {
            // A hotkey names the kind only; a kind without a cosmetic rule passes at once.
            let before = current_write();
            if let Some(outcome) = self
                .use_cosmetic_item_impl(actor, command, intent.clone(), source)
                .await
                .map_err(|()| match current_write() {
                    failure @ WriteState::ReceiptReadFailed(_) if before.is_not_issued() => failure,
                    _ => legacy_error(()),
                })?
            {
                return Ok(Some(outcome));
            }
            return self
                .use_event_item_impl(actor, command, intent, source, visible_target)
                .await
                .map_err(legacy_error);
        }
        // One pass answers for all owners below. A holder that is busy to the end parks the
        // command, as the first receipt read of a USE always did.
        if let Err(error) = self.admit_carried_use(command, source).await {
            crate::gameplay_transport::command_write::record_prewrite_read_error(&error);
            return Ok(Some(UseOutcome::rejected()));
        }
        if let Some(outcome) = self
            .use_dream_catcher(actor, command, &intent, source, visible_target)
            .await
        {
            return Ok(Some(outcome));
        }
        if let Some(outcome) = self
            .use_bundle_dropdown(
                actor,
                command,
                None,
                source.filter(|_| {
                    intent.use_with.is_none()
                        && intent.use_with_map_item.is_none()
                        && intent.use_with_position.is_none()
                }),
            )
            .await
        {
            return Ok(Some(outcome));
        }
        if let Some(outcome) = self
            .use_reward_bag_intent(actor, command, &intent, source, legacy_binding)
            .await
            .map_err(legacy_error)?
        {
            return Ok(Some(outcome));
        }
        if intent.use_with_map_item.is_none()
            && let Some(outcome) = self
                .use_quest_tool_object(actor, command, &intent, source, None)
                .await
                .map_err(legacy_error)?
        {
            return Ok(Some(outcome));
        }
        // A carried quest item that could not read its receipt returns before any write,
        // so a read failure it recorded on a clean command stays a read failure.
        let before = current_write();
        if let Some(outcome) = self
            .use_carried_item_disguise(actor, command, &intent, source)
            .await
            .map_err(|()| match current_write() {
                failure @ WriteState::ReceiptReadFailed(_) if before.is_not_issued() => failure,
                _ => legacy_error(()),
            })?
        {
            return Ok(Some(outcome));
        }
        let before = current_write();
        if let Some(outcome) = self
            .use_carried_quest_item(actor, command, &intent, source, None, None, visible_target)
            .await
            .map_err(|()| match current_write() {
                failure @ WriteState::ReceiptReadFailed(_) if before.is_not_issued() => failure,
                _ => legacy_error(()),
            })?
        {
            return Ok(Some(outcome));
        }
        let before = current_write();
        if let Some(outcome) = self
            .use_cosmetic_item_impl(actor, command, intent.clone(), source)
            .await
            .map_err(|()| match current_write() {
                failure @ WriteState::ReceiptReadFailed(_) if before.is_not_issued() => failure,
                _ => legacy_error(()),
            })?
        {
            return Ok(Some(outcome));
        }
        self.use_event_item_impl(actor, command, intent, source, visible_target)
            .await
            .map_err(legacy_error)
    }

    async fn use_consume_transform(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        intent: oteryn_protocol_oteryn::world_object::UseIntent,
        source: Option<item_view::ItemKey>,
        target: Option<item_view::ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        self.use_consume_transform(actor, command, intent, source, target)
            .await
    }

    async fn use_coin_converter(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        converter: item_view::ItemKey,
        coin: item_view::ItemKey,
    ) -> Result<Option<UseOutcome>, ()> {
        self.use_gold_converter(actor, command, converter, coin)
            .await
            .transpose()
    }

    async fn use_fluid_container(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        source: item_view::ItemKey,
        target: item_view::ItemKey,
    ) -> Option<UseOutcome> {
        self.pour_fluid(actor, command, source, target).await
    }

    async fn use_fluid_on_map(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        source: item_view::ItemKey,
        target: oteryn_protocol_oteryn::world_object::WorldObjectTarget,
    ) -> Option<UseOutcome> {
        self.use_fluid_map(actor, command, source, target).await
    }

    async fn use_item_by_definition(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        definition: std::num::NonZeroU32,
    ) -> UseOutcome {
        self.use_item_definition(actor, command, definition).await
    }

    async fn use_soul_war_source_items(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        intent: oteryn_protocol_oteryn::world_object::UseIntent,
        source: Option<item_view::ItemKey>,
        target: Option<item_view::ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        if let Some(outcome) = self
            .use_mimar_crystal(actor, command, &intent, source)
            .await?
        {
            return Ok(Some(outcome));
        }
        if let Some(outcome) = self
            .use_fight_item(actor, command, &intent, (source, target))
            .await?
        {
            return Ok(Some(outcome));
        }
        if let Some(outcome) = self
            .use_arbaziloth_rod(actor, command, &intent, source)
            .await
        {
            return Ok(Some(outcome));
        }
        self.dispatch_soul_war_source_use(actor, command, &intent, source, target)
            .await
    }

    async fn use_soulpit_items(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        intent: oteryn_protocol_oteryn::world_object::UseIntent,
        source: Option<item_view::ItemKey>,
        target: Option<item_view::ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        self.dispatch_soulpit_items(actor, command, &intent, source, target)
            .await
    }

    async fn use_dispenser_action(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        intent: oteryn_protocol_oteryn::world_object::UseIntent,
        source: Option<item_view::ItemKey>,
        target: Option<item_view::ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        self.use_dispenser(actor, command, &intent, source, target)
            .await
    }

    async fn legacy_gem_use_is_unusable(
        &self,
        actor: ExactActorRef,
        source_definition: std::num::NonZeroU32,
        intent: &oteryn_protocol_oteryn::world_object::UseIntent,
        target: Option<item_view::ItemKey>,
    ) -> bool {
        self.is_legacy_gem_use(actor, source_definition, intent, target)
            .await
    }

    async fn legacy_weapon_enchanting(
        &self,
        source_definition: std::num::NonZeroU32,
        target_definition: std::num::NonZeroU32,
    ) -> bool {
        self.is_legacy_weapon_enchanting(source_definition, target_definition)
            .await
    }

    async fn use_craft(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        intent: oteryn_protocol_oteryn::world_object::UseIntent,
        source: Option<item_view::ItemKey>,
        target: Option<item_view::ItemKey>,
    ) -> Option<UseOutcome> {
        self.use_cooking_conversion(actor, command, intent, source, target)
            .await
    }

    async fn is_rune_use_source(&self, definition: std::num::NonZeroU32) -> bool {
        let runtime = self.runtime.lock().await;
        item_ref_admission::pinned_index(&runtime, self.active_generation)
            .and_then(|index| index.definition_at(definition))
            .and_then(|(key, _)| key.strip_prefix("oteryn:item.tibia.i"))
            .and_then(|id| id.parse().ok())
            .is_some_and(|id| self.spells.rune(id).is_some())
    }

    async fn use_rune(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        intent: oteryn_protocol_oteryn::world_object::UseIntent,
        key: Option<item_view::ItemKey>,
        visible: bool,
        field_runes: bool,
    ) -> Option<UseOutcome> {
        let target = intent.use_with_position;
        let result = self
            .use_legacy_rune(actor, command, intent, key, visible, field_runes)
            .await;
        if let Some(at) = target
            && result.as_ref().is_some_and(|reply| {
                reply.disposition == oteryn_protocol_oteryn::world_object::UseDisposition::Committed
            })
        {
            let _ = self.publish_elemental_gate(at).await;
        }
        result
    }

    /// One `USE_INTENT` for the admitted actor against the one entry-room door (#162
    /// 5868482467, USE-WIRE-V1). The client names only the target placement and its expected
    /// revision; the server selects the unique bound transition
    /// (`LocalObjectRuntime::attempt_use`). Reach is same floor, Chebyshev distance <=1 from the
    /// door's own collision cell, no line-of-sight check. `runtime` is locked first, then
    /// `door`, the same fixed order `step` uses, so the two can never deadlock against each
    /// other; both stay locked for this whole decision so nothing else can move the acting actor
    /// or the door state in between.
    ///
    /// C2: a `USE` naming the injected entry chest is routed to [`Self::use_chest`] instead;
    /// every other placement takes the unchanged door path.
    async fn quest_callback_unresolved(&self, session: GameSessionId) -> bool {
        self.source_boss_use_unresolved(session)
            || self.has_pending_quest_callback(session)
            || self.states.dawnport_departures.held(session)
    }

    async fn prepare_quest_callback_resume(&self, admitted: &mut AdmittedSession) -> bool {
        let started = tokio::time::Instant::now();
        if let Some(actor) = admitted.runtime_actor
            && !self
                .resume_dawnport_departure(actor, admitted.game_session_id)
                .await
        {
            record_entry_decision("unplayable", 1, started.elapsed(), "callback_dawnport");
            return false;
        }
        record_entry_decision("playable", 1, started.elapsed(), "callback_dawnport");
        let mut phase = "quest_dialogue_resume";
        let mut started = tokio::time::Instant::now();
        if !tokio::time::timeout(std::time::Duration::from_secs(10), async {
            if !Box::pin(self.prepare_quest_dialogue_resume(admitted.game_session_id)).await {
                return false;
            }
            record_entry_decision("playable", 1, started.elapsed(), phase);
            phase = "grizzly_resume";
            started = tokio::time::Instant::now();
            if !self.prepare_grizzly_npc_resume(admitted).await {
                return false;
            }
            record_entry_decision("playable", 1, started.elapsed(), phase);
            phase = "quest_callbacks";
            started = tokio::time::Instant::now();
            self.reconcile_quest_callbacks(admitted.game_session_id)
                .await
        })
        .await
        .unwrap_or(false)
        {
            record_entry_decision("unplayable", 1, started.elapsed(), phase);
            return false;
        }
        record_entry_decision("playable", 1, started.elapsed(), phase);
        let started = tokio::time::Instant::now();
        if !crate::gameplay_transport::hireling::recover_pending_lamp_ingress(self, admitted).await
        {
            record_entry_decision("unplayable", 1, started.elapsed(), "hireling_ingress");
            return false;
        }
        record_entry_decision("playable", 1, started.elapsed(), "hireling_ingress");
        // Reconcile the original activation before reopening the command stream.
        if let Some(actor) = admitted.runtime_actor
            && !tokio::time::timeout(
                std::time::Duration::from_secs(10),
                self.settle_pending_stamina_extension(actor, admitted.game_session_id),
            )
            .await
            .unwrap_or(false)
        {
            record_entry_decision("unplayable", 1, started.elapsed(), "stamina_extension");
            return false;
        }
        let started = tokio::time::Instant::now();
        let recovered = self
            .states
            .command_ingress
            .recover_trade_continuity(admitted)
            .is_some()
            || admitted.continuity.next_command_id == 1;
        record_entry_decision(
            if recovered { "playable" } else { "unplayable" },
            1,
            started.elapsed(),
            "trade_continuity",
        );
        recovered
    }

    async fn use_event_world_object(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        target: oteryn_protocol_oteryn::world_object::WorldObjectTarget,
    ) -> Result<Option<UseOutcome>, ()> {
        if let Some(outcome) = self
            .use_herald_source_lever(actor, command, &target)
            .await?
        {
            return Ok(Some(outcome));
        }
        if let Some(result) = self.use_map_harvest_object(actor, command, &target).await? {
            return Ok(Some(result));
        }
        let intent = oteryn_protocol_oteryn::world_object::UseIntent {
            target: oteryn_protocol_oteryn::world_object::UseTarget::WorldObject(target),
            use_with: None,
            use_with_map_item: None,
            use_with_position: None,
        };
        self.use_map_consumable(actor, command, &intent, None).await
    }

    async fn use_object(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        target: oteryn_protocol_oteryn::world_object::WorldObjectTarget,
    ) -> UseOutcome {
        self.use_world_object(actor, command, target).await
    }

    async fn observe_spell_catalog(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<Vec<oteryn_protocol_oteryn::actor_spell_catalog::SpellCatalogEntry>> {
        self.actor_spell_catalog(actor, session).await
    }

    async fn observe_vitals(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
    ) -> Option<(u64, actor_spell::ActorVitals)> {
        self.observe_actor_vitals(actor, game_session_id).await
    }

    async fn observe_movement_vitals(
        &self,
        actor: ExactActorRef,
        admitted: AdmittedSession,
    ) -> Option<(u64, actor_spell::ActorVitals)> {
        let session = admitted.game_session_id;
        let (runtime, states) = self.runtime_with_spell_states().await;
        if runtime
            .player_control_facts(actor, session)
            .ok()?
            .control_loss
            .is_some()
            || !states.current_cooldown_transport(
                actor,
                session,
                admitted.continuity.connection_generation,
            )
        {
            return None;
        }
        actor_spell::observe_vitals(&runtime, &states, actor, session)
    }

    async fn vitals_publication_current(
        &self,
        actor: ExactActorRef,
        admitted: AdmittedSession,
    ) -> bool {
        let runtime = self.runtime.lock().await;
        let states = self.states.spell_states.lock().await;
        runtime
            .player_control_facts(actor, admitted.game_session_id)
            .is_ok_and(|facts| facts.control_loss.is_none())
            && states.current_cooldown_transport(
                actor,
                admitted.game_session_id,
                admitted.continuity.connection_generation,
            )
    }

    async fn observe_join_vitals(
        &self,
        actor: ExactActorRef,
        admitted: AdmittedSession,
        house: bool,
    ) -> crate::gameplay_transport::spell_cooldowns::JoinVitals {
        self.observe_actor_join(actor, admitted, house).await
    }

    async fn join_snapshot_fence(
        &self,
        actor: ExactActorRef,
        admitted: AdmittedSession,
    ) -> Option<crate::gameplay_transport::spell_cooldowns::JoinSnapshotFence> {
        let mut states = self.await_current_join_transport(actor, admitted).await?;
        Some(states.join_snapshot_fence(
            actor,
            admitted.game_session_id,
            admitted.continuity.connection_generation,
        ))
    }

    fn cooldown_clock_us(&self) -> u64 {
        self.owner_now().get()
    }

    async fn observe_house_vitals(
        &self,
        actor: ExactActorRef,
        admitted: AdmittedSession,
    ) -> Option<(u64, actor_spell::ActorVitals)> {
        let fence = admitted.item_fence?;
        if fence.game_session_id != admitted.game_session_id
            || fence.connection_generation.get() != admitted.continuity.connection_generation
        {
            return None;
        }
        self.observe_house_actor_vitals(actor, fence).await
    }

    /// One cast as one Channel-owner work item (`SPELL-RL-01` = 1), under the same runtime lock
    /// `step` and `use_object` take.
    async fn physical_native_cast_position(
        &self,
        position: oteryn_protocol_oteryn::actor_spell::SpellTargetPosition,
    ) -> Option<oteryn_protocol_oteryn::actor_spell::SpellTargetPosition> {
        let runtime = self.runtime.lock().await;
        let physical = self.wire_position_frame(&runtime)?.unproject(
            oteryn_protocol_oteryn::world_spatial::ActorPosition {
                x: position.x,
                y: position.y,
                floor: position.floor,
            },
        )?;
        Some(oteryn_protocol_oteryn::actor_spell::SpellTargetPosition {
            x: physical.x,
            y: physical.y,
            floor: physical.floor,
        })
    }

    async fn cast_spell(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        command_id: u64,
        intent: actor_spell::SpellCastIntent,
    ) -> actor_spell::SpellCastOutcome {
        self.cast_actor_spell(actor, game_session_id, command_id, intent)
            .await
    }

    async fn cast_core_spell_completion(
        &self,
        actor: ExactActorRef,
        admitted: &AdmittedSession,
        command_id: u64,
        intent: actor_spell::SpellCastIntent,
    ) -> Option<actor_spell::SpellCastOutcome> {
        let chat_selected = admitted
            .continuity
            .selected_capabilities
            .contains(oteryn_protocol_oteryn::chat::CAPABILITY_CHAT_V1);
        self.complete_actor_spell_with_chat(
            actor,
            admitted.game_session_id,
            command_id,
            intent,
            Some(chat_selected),
        )
        .await
    }

    async fn cast_spell_completion(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        command_id: u64,
        intent: actor_spell::SpellCastIntent,
    ) -> Option<actor_spell::SpellCastOutcome> {
        self.complete_actor_spell(actor, game_session_id, command_id, intent)
            .await
    }

    async fn cast_parameter_spell_completion(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: oteryn_protocol_oteryn::actor_spell_v2::ParameterSpellCastIntent,
    ) -> Option<(
        actor_spell::SpellCastOutcome,
        Option<oteryn_protocol_oteryn::actor_spell_v2::ParameterSpellCastResult>,
    )> {
        self.complete_parameter_spell(actor, session, command_id, intent)
            .await
    }

    /// Display contract §4: a read-only query of the facts, no Character fence and no Channel
    /// owner lock. More facts than catalogue keys prove an unknown key, so one more than the
    /// catalogue's size is read and the page build refuses it.
    async fn observe_achievement_notices(
        &self,
        account_id: [u8; 16],
    ) -> Option<oteryn_protocol_oteryn::achievement_notices::AchievementWatermark> {
        self.observe_account_achievement_notices(account_id).await
    }

    async fn observe_achievement_notice_facts(
        &self,
        admitted: AdmittedSession,
    ) -> Option<AchievementNoticeObservation> {
        AdmissionRetryBudget::for_command(self.root)
            .retry_unavailable(async || {
                self.observe_current_achievement_facts(admitted)
                    .await
                    .ok_or(AdmissionRefusal::Unavailable)
            })
            .await
            .ok()
    }

    async fn account_achievements(
        &self,
        request: AccountAchievementsRequest,
    ) -> AccountAchievementsReply {
        self.query_account_achievements(request).await
    }

    async fn world_event(&self, command: connection::UseCommand) -> world_event::Reply {
        world_event::query(self, command).await
    }

    async fn raid_schedule(&self, command: connection::UseCommand) -> raid_schedule::Reply {
        raid_schedule::query(self, command).await
    }

    async fn highscores(
        &self,
        world: WorldId,
        session: GameSessionId,
        query: oteryn_protocol_oteryn::highscores::HighscoresQuery,
    ) -> highscores::HighscoresReply {
        highscores::answer_session_highscores(self.root, self.world_id, world, session, query).await
    }

    async fn loyalty_highscores_v2(
        &self,
        world: WorldId,
        session: GameSessionId,
        query: oteryn_protocol_oteryn::highscores::HighscoresQuery,
        kind: Option<oteryn_protocol_oteryn::highscores_catalogue::WorldType>,
    ) -> highscores::HighscoresReply {
        crate::durability::highscores_catalogue::answer_session_loyalty_v2(
            self.root,
            self.world_id,
            world,
            session,
            query,
            kind,
        )
        .await
    }

    async fn highscores_catalogue(
        &self,
        world: WorldId,
        session: GameSessionId,
        query: Option<(
            oteryn_protocol_oteryn::highscores::HighscoresQuery,
            Option<oteryn_protocol_oteryn::highscores_catalogue::WorldType>,
        )>,
        include_battleye: bool,
    ) -> highscores::HighscoresReply {
        crate::durability::highscores_catalogue::answer_session(
            self.root,
            self.world_id,
            world,
            session,
            query,
            include_battleye,
        )
        .await
    }

    /// The periodic 1000 ms Serene evaluation of the admitted actor (SPELL-D8 §8.2), under the
    /// same runtime lock as a cast. DEATH-2: this cadence publishes lethal vitals before
    /// a subsequent tick places and refills the dead actor.
    async fn tick_vitals(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        continuity: &SessionContinuity,
    ) -> Option<(u64, actor_spell::ActorVitals)> {
        self.expire_house_furniture_on_tick(actor, game_session_id, None)
            .await;
        self.tick_actor_vitals(actor, game_session_id, continuity)
            .await
    }

    fn tick_native_regeneration(
        &self,
        actor: ExactActorRef,
        admitted: AdmittedSession,
    ) -> Option<(u64, actor_spell::ActorVitals)> {
        self.advance_actor_regeneration(actor, admitted)
    }

    async fn retry_house_login_awards(&self, admitted: AdmittedSession) {
        ComposedFreshAdmission::retry_house_login_awards(self, admitted).await;
    }

    async fn tick_house_vitals(
        &self,
        actor: ExactActorRef,
        admitted: AdmittedSession,
    ) -> Option<(u64, actor_spell::ActorVitals)> {
        self.tick_house_actor_vitals(actor, admitted).await
    }

    /// ATTACK-1b: one `ATTACK_TARGET_INTENT` as one Channel-owner work item, under the runtime
    /// lock; a dead or unbound actor takes no target.
    async fn attack_target(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        command_id: u64,
        target: Option<oteryn_protocol_oteryn::world_spatial_entities::EntityRef>,
    ) -> oteryn_protocol_oteryn::attack::AttackIntentDisposition {
        self.select_attack_target(actor, game_session_id, command_id, target)
            .await
    }

    async fn attack_target_with_refusal(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        target: Option<oteryn_protocol_oteryn::world_spatial_entities::EntityRef>,
    ) -> Result<AttackIntentDisposition, RefusalDetail> {
        self.select_attack_target_with_refusal(actor, session, command_id, target)
            .await
    }

    async fn fight_modes(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        modes: oteryn_protocol_oteryn::attack::FightModes,
    ) -> oteryn_protocol_oteryn::attack::AttackIntentDisposition {
        self.set_fight_modes(actor, game_session_id, modes).await
    }

    async fn expert_fight_modes(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
    ) -> Result<
        oteryn_protocol_oteryn::attack::AttackIntentDisposition,
        crate::durability::DurabilityError,
    > {
        self.set_expert_fight_modes(actor, session, command_id, modes)
            .await
    }

    async fn expert_fight_modes_with_refusal(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
    ) -> Result<Result<AttackIntentDisposition, RefusalDetail>, crate::durability::DurabilityError>
    {
        self.set_expert_fight_modes_with_refusal(actor, session, command_id, modes)
            .await
    }

    async fn held_expert_modes(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<oteryn_protocol_oteryn::pvp_expert::ExpertFightModes> {
        Some(self.states.attack.lock().await.expert_modes(actor, session))
    }

    async fn observe_expert_modes(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<oteryn_protocol_oteryn::pvp_expert::ExpertFightModes> {
        AdmissionRetryBudget::for_command(self.root)
            .retry_unavailable(async || {
                self.observe_expert_fight_modes(actor, session)
                    .await
                    .ok_or(AdmissionRefusal::Unavailable)
            })
            .await
            .ok()
    }

    async fn observe_combat_state(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
    ) -> Option<oteryn_protocol_oteryn::attack::ActorCombatState> {
        self.observe_actor_combat_state(actor, game_session_id)
            .await
    }

    async fn combat_unlock_deadline(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<tokio::time::Instant> {
        let states = self.states.spell_states.lock().await;
        let attack = self.states.attack.lock().await;
        let now = self.owner_now();
        let deadline = attack
            .in_fight_until(actor, session, now)
            .max(pvp_live::logout_deadline(&states, actor, session));
        let remaining = deadline.map_or(0, |until| until.get().saturating_sub(now.get()));
        tokio::time::Instant::now().checked_add(Duration::from_micros(remaining))
    }

    /// ATTACK-1b: every 250 ms while a session has domain 10, so a 2000 ms swing is late by at
    /// most one refresh; the Serene cadence drains as well.
    async fn tick_combat(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
    ) -> Option<oteryn_protocol_oteryn::attack::ActorCombatState> {
        self.tick_actor_combat(actor, game_session_id).await
    }

    fn take_rune_cast(&self, game_session_id: GameSessionId) -> bool {
        self.states.take_rune_cast(game_session_id)
    }

    async fn settle_cast_rewards(&self, game_session_id: GameSessionId) {
        self.drain_committed_cast_rewards(game_session_id).await;
    }

    async fn reconnect_controller_current(&self, admitted: AdmittedSession) -> bool {
        self.reconnect_controller_is_current(admitted).await
    }

    async fn issue_reconnect_proof(
        &self,
        admitted: AdmittedSession,
    ) -> Result<Option<Vec<u8>>, AdmissionRefusal> {
        self.issue_committed_reconnect_proof(admitted).await
    }

    async fn lose_control(
        &self,
        admitted: AdmittedSession,
        wait: Duration,
        reset: Option<&crate::durability::world_reset::RetiringWorldReset>,
    ) -> ControlLossResult {
        let admitted = match self.settle_activity_connection(admitted).await {
            Ok(admitted) => admitted,
            Err(()) => return ControlLossResult::Unknown,
        };
        let scoped = match self.resolve_runtime_view(admitted).await {
            Ok(scoped) => scoped,
            Err(()) => return ControlLossResult::Unknown,
        };
        let owner = scoped.as_ref().unwrap_or(self);
        owner.lose_control_for_cause(admitted, wait, reset).await
    }

    async fn enter_input(&self, session: GameSessionId) -> Option<input_gate::InputPermit<'_>> {
        if self.stands_still() {
            return None;
        }
        let permit = self.enter_receipt_recovery().await?;
        if !tokio::time::timeout(
            std::time::Duration::from_secs(10),
            self.reconcile_quest_callbacks(session),
        )
        .await
        .unwrap_or(false)
        {
            return None;
        }
        Some(permit)
    }

    async fn enter_receipt_recovery(&self) -> Option<input_gate::InputPermit<'_>> {
        self.states.input_gate.enter().await
    }

    async fn resume(
        &self,
        attempt: connection::ResumeAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        self.resume_session(attempt).await
    }

    async fn await_admitted_premium(&self, admitted: AdmittedSession) {
        let (Some(actor), Some(account), Some(coordinator)) = (
            admitted.runtime_actor,
            self.session_account(admitted.game_session_id),
            self.premium_coordinator,
        ) else {
            return;
        };
        if self.premium.wait_for_snapshot(account).await.is_err()
            || self.session_account(admitted.game_session_id) != Some(account)
        {
            return;
        }
        let budget = AdmissionRetryBudget::for_command(self.root);
        if budget
            .retry_durability("join_premium_activation", || {
                coordinator.market_premium_gate(account)
            })
            .await
            .is_ok()
        {
            let _ = self
                .refresh_and_apply_spell_access_for_transport(
                    actor,
                    admitted.game_session_id,
                    Some(&budget),
                    Some(admitted.continuity.connection_generation),
                )
                .await;
        }
    }

    async fn release_unaccepted_join(&self, admitted: AdmittedSession) -> GraceExpiryResult {
        let Some(controller) = admitted.controller else {
            return GraceExpiryResult::NotApplicable;
        };
        let scoped = match self.resolve_runtime_view(admitted).await {
            Ok(scoped) => scoped,
            Err(()) => return GraceExpiryResult::Unknown,
        };
        scoped
            .as_ref()
            .unwrap_or(self)
            .release_terminal_with_store(
                admitted,
                TerminalRelease::UnacceptedJoin(controller.transport),
                crate::durability::fresh_admission::FreshAdmissionStore::from_root(
                    self.root.clone(),
                ),
                false,
            )
            .await
    }

    /// The abandoned-session release follows the same fence, commit and settle steps as grace
    /// expiry (CHARM-DESC-FENCE-LEASE §3 item 1), under one transition token minted for it.
    async fn release_abandoned(&self, admitted: AdmittedSession) -> GraceExpiryResult {
        let admitted = match self.settle_activity_connection(admitted).await {
            Ok(admitted) => admitted,
            Err(()) => return GraceExpiryResult::Unknown,
        };
        let scoped = match self.resolve_runtime_view(admitted).await {
            Ok(scoped) => scoped,
            Err(()) => return GraceExpiryResult::Unknown,
        };
        let owner = scoped.as_ref().unwrap_or(self);
        owner.release_abandoned_session(admitted).await
    }

    async fn reconcile_terminal(&self, admitted: AdmittedSession) -> GraceExpiryResult {
        let admitted = match self.settle_activity_connection(admitted).await {
            Ok(admitted) => admitted,
            Err(()) => return GraceExpiryResult::Unknown,
        };
        let scoped = match self.resolve_runtime_view(admitted).await {
            Ok(scoped) => scoped,
            Err(()) => return GraceExpiryResult::Unknown,
        };
        let owner = scoped.as_ref().unwrap_or(self);
        owner.reconcile_terminal_session(admitted).await
    }

    async fn choose_offline_training(
        &self,
        admitted: AdmittedSession,
        family: usize,
    ) -> Option<oteryn_protocol_oteryn::loop_training::TrainingResult> {
        self.choose_offline_training(admitted, family).await
    }
    async fn offline_training_skills(
        &self,
        admitted: AdmittedSession,
    ) -> Option<oteryn_protocol_oteryn::loop_training::OfflineTrainingSkills> {
        self.offline_training_skills(admitted).await
    }
    async fn offline_training(
        &self,
        admitted: AdmittedSession,
        command: connection::UseCommand,
        target: item_view::ItemKey,
    ) -> Option<oteryn_protocol_oteryn::loop_training::TrainingResult> {
        self.offline_training(admitted, command, target).await
    }
    async fn exercise_training(
        &self,
        admitted: AdmittedSession,
        command: connection::UseCommand,
        intent: oteryn_protocol_oteryn::loop_training::ExerciseIntent,
        weapon: Option<item_view::ItemKey>,
        dummy: Option<item_view::ItemKey>,
    ) -> Option<oteryn_protocol_oteryn::loop_training::TrainingResult> {
        self.exercise_training(admitted, command, intent, weapon, dummy)
            .await
    }
    fn gameplay_idle_policy(&self) -> super::super::GameplayIdlePolicy {
        self.states.gameplay_idle_policy
    }

    fn observe_gameplay_idle(&self, admitted: AdmittedSession) {
        if admitted.world_id == self.world_id && admitted.channel_id == self.channel_id {
            self.states.gameplay_idle_presence.observe(admitted);
        }
    }

    async fn gameplay_idle_exemptions(&self, admitted: AdmittedSession) -> Option<(bool, bool)> {
        let actor = admitted.runtime_actor?;
        let mut runtime = self.runtime.lock().await;
        runtime.owner_fence().ok()?;
        let facts = runtime
            .player_control_facts(actor, admitted.game_session_id)
            .ok()?;
        if facts.control_loss.is_some() {
            return None;
        }
        let no_logout = self.no_logout_tile(&mut runtime, actor)?;
        drop(runtime);
        Some((self.idle_training(admitted).await?, no_logout))
    }

    async fn training_activity(&self, admitted: AdmittedSession, kind: u32) -> Option<bool> {
        self.loop_training_activity(admitted, kind).await
    }
    async fn account_closure_check(&self, admitted: AdmittedSession) -> bool {
        let Some(controller) = admitted.controller else {
            return false;
        };
        if !self
            .root
            .account_closure_requested(self.character, controller.account_id)
            .await
            .unwrap_or(false)
        {
            return false;
        }
        // In-fight/activity refusals close the transport and use normal durable
        // loss reconciliation. They never count as offline proof for the job.
        let _ = self.logout_activity_closure(admitted).await;
        true
    }
    async fn logout(&self, admitted: AdmittedSession) -> logout::LogoutReply {
        self.logout_session(admitted).await
    }
    async fn logout_command(
        &self,
        admitted: AdmittedSession,
        command_id: u64,
    ) -> logout::LogoutReply {
        self.logout_activity_command(admitted, command_id).await
    }
    async fn logout_idle(&self, admitted: AdmittedSession) -> logout::LogoutReply {
        self.logout_activity_idle(admitted).await
    }

    async fn expire_control_loss(&self, admitted: AdmittedSession) -> GraceExpiryResult {
        let admitted = match self.settle_activity_connection(admitted).await {
            Ok(admitted) => admitted,
            Err(()) => return GraceExpiryResult::Unknown,
        };
        let scoped = match self.resolve_runtime_view(admitted).await {
            Ok(scoped) => scoped,
            Err(()) => return GraceExpiryResult::Unknown,
        };
        let owner = scoped.as_ref().unwrap_or(self);
        owner.expire_session_control_loss(admitted).await
    }

    async fn admit(
        &self,
        attempt: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        self.admit_fresh_session(attempt).await
    }

    /// ITEM-MOVE-1 replay first: the receipt of this command 9's CommandRef in
    /// `game_item_transfer_receipts`, read under the cause lock. Without an item fence nothing can
    /// have committed for the session.
    async fn committed_item_move(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
    ) -> Result<
        Option<crate::durability::item_transfer::CommittedItemTransfer>,
        crate::durability::item_transfer::ItemTransferError,
    > {
        let replay = self.read_committed_item_move(actor, command).await?;
        if replay.is_some() {
            crate::gameplay_transport::record_committed();
            quest_collections::finish_replayed_move(
                self,
                actor,
                command,
                crate::durability::quest_state::collect_outcome::RecoverableCollectReceipt::Transfer,
                true,
            )
            .await
            .map_err(crate::durability::item_transfer::ItemTransferError::Unavailable)?;
        }
        Ok(replay)
    }

    /// READ-WRITE-1a: read a visible base placement without materializing it.
    async fn look_world_object(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        target: &oteryn_protocol_oteryn::world_object::WorldObjectTarget,
    ) -> LookReply {
        item_look::look_world_object(self, actor, game_session_id, target).await
    }

    /// LOOK-2: examine a freshly observed item admitted by the session's handle table.
    async fn look_item(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        fence: Option<CurrentCharacterItemFence>,
        views: &item_view::SessionItemView,
        target: ItemHandle,
    ) -> LookReply {
        item_look::look_item(self, actor, game_session_id, fence, views, target).await
    }

    /// LOOK-2: examine a current visible actor incarnation.
    async fn look_creature(
        &self,
        actor: ExactActorRef,
        _game_session_id: GameSessionId,
        target: EntityRef,
    ) -> ItemLookResult {
        item_look::look_creature(self, actor, target).await
    }

    /// MAP-ITEM-REF-1 Part B: a bound corpse's durable contents for `USE` (domain 11).
    async fn observe_item_target(
        &self,
        actor: ExactActorRef,
        target: item_view::ItemKey,
    ) -> Option<item_view::ItemTargetObservation> {
        item_ref_admission::observe_item_target(self, actor, target).await
    }

    /// MAP-ITEM-REF-1 Part B: command 9's corpse-entry TRANSFER into the main backpack.
    async fn split_corpse_entry(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        corpse: item_view::ItemKey,
        entry: item_view::ItemKey,
    ) -> Result<Result<(), item_move::LoopMoveRefusal>, item_move::CorpsePickupError> {
        let probe = quest_collections::collect_probe(self, &command);
        let result=crate::durability::quest_state::collect_outcome::with_collect_probe(
            probe,oteryn_gameplay_dispatch_items::gameplay_transport::item_ref_admission::split_corpse_entry(
                &self.items(),actor,command,corpse,entry)
        ).await;
        if matches!(result, Ok(Ok(())))
            && !quest_collections::after_move(self, actor, command).await
        {
            return Err(item_move::CorpsePickupError::Transfer(
                crate::durability::item_transfer::ItemTransferError::Unavailable(
                    crate::durability::DurabilityError::CommitOutcomeUnknown,
                ),
            ));
        }
        result
    }

    async fn take_corpse_entry(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        corpse: item_view::ItemKey,
        entry: item_view::ItemKey,
    ) -> Result<
        crate::durability::item_transfer::ItemTransferOutcome,
        crate::gameplay_transport::item_move::CorpsePickupError,
    > {
        let probe = quest_collections::collect_probe(self, &command);
        let result = crate::durability::quest_state::collect_outcome::with_collect_probe(
            probe,
            item_ref_admission::take_corpse_entry(self, actor, command, corpse, entry),
        )
        .await;
        if matches!(
            result,
            Ok(
                crate::durability::item_transfer::ItemTransferOutcome::Committed(_)
                    | crate::durability::item_transfer::ItemTransferOutcome::AlreadyCommitted(_)
            )
        ) && !quest_collections::after_move(self, actor, command).await
        {
            return Err(
                crate::gameplay_transport::item_move::CorpsePickupError::Transfer(
                    crate::durability::item_transfer::ItemTransferError::Unavailable(
                        crate::durability::DurabilityError::CommitOutcomeUnknown,
                    ),
                ),
            );
        }
        result
    }
}

#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static HOUSE_MOVE_PROBE_BUSY: std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

#[cfg(test)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::gameplay_transport) enum TransferGuard {
    Activity,
    House,
}

#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static TRANSFER_GUARD_BARRIER:
        (TransferGuard, std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>);
}

#[cfg(test)]
async fn transfer_guard_barrier(kind: TransferGuard) {
    let barrier = TRANSFER_GUARD_BARRIER
        .try_with(|(guard, barrier)| (*guard == kind).then(|| barrier.clone()))
        .ok()
        .flatten();
    if let Some(barrier) = barrier {
        barrier.0.notify_one();
        barrier.1.notified().await;
        barrier.1.notify_one();
    }
}
