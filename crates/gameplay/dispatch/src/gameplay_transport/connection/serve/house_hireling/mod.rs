//! The existing item/NPC owners while the real House scope owns the player.
//! House movement retains native House custody and the existing STEP pacing.
use super::*;
use crate::gameplay_transport::appearance_change::observation::ObservationError;
use crate::gameplay_transport::{ReceiptOutcome, ReceiptReadFailure, WriteState};
mod map;
mod reply;
mod snapshot;
pub(super) mod step;
pub(super) use reply::result;

pub(super) struct State {
    pub(super) cooldowns: Option<super::cooldowns::CooldownFeed>,
    spell_catalog: Option<super::spell_catalog::SessionCatalog>,
    actor: ExactActorRef,
    enabled: bool,
    pub(super) items: Option<SessionItemView>,
    pub(super) world_map: Option<SessionMapView>,
    pub(super) containers: Option<ContainerViewState>,
    visibility: Option<SessionVisibility>,
    appearances: SessionAppearance,
    spatial_revision: u64,
    capacity: Option<oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity>,
    capacity_vitals_max: Option<(u32, u32)>,
    capacity_refresh_at: Option<tokio::time::Instant>,
    emblems: Vec<oteryn_protocol_oteryn::guild_emblem::GuildEmblem>,
    movement_effect_revision: u64,
    npc_shown: Option<WireEntityRef>,
    npc_active: bool,
    stash_rows: Option<Vec<[u8; 16]>>,
    stash_revision: u64,
    pacer: StepPacer,
    step_holder: std::sync::Arc<()>,
    step_wait_receipts: bool,
}

impl State {
    pub(super) fn item_handles(
        &self,
    ) -> Option<&crate::gameplay_transport::item_view::ItemHandleTable> {
        self.items.as_ref().map(SessionItemView::table)
    }

    pub(super) async fn replay_item<A: FreshAdmissionAuthority>(
        &mut self,
        authority: &A,
        admitted: &mut AdmittedSession,
        command: oteryn_protocol_oteryn::ClientCommandView<'_>,
    ) -> ReceiptOutcome<Dispatch> {
        routing::item_move::replay(
            authority,
            self.actor,
            admitted,
            command,
            &mut self.items,
            &mut self.containers,
        )
        .await
    }

    pub(super) async fn route<A: FreshAdmissionAuthority>(
        &mut self,
        authority: &A,
        admitted: &mut AdmittedSession,
        command: oteryn_protocol_oteryn::ClientCommandView<'_>,
    ) -> Result<Dispatch, ServeEnd> {
        if !admitted
            .continuity
            .selected_capabilities
            .command_selected(command.command_type)
        {
            return Ok(Dispatch::Unregistered);
        }
        // Podiums use capability 150 independently of hirelings (Crystal game.cpp:4603-4636).
        if matches!(
            command.command_type,
            oteryn_protocol_oteryn::house_podium::COMMAND_QUERY
                | oteryn_protocol_oteryn::house_podium::COMMAND_SET
                | oteryn_protocol_oteryn::house_podium::COMMAND_PROJECTION
                | oteryn_protocol_oteryn::house_podium::preview::COMMAND_PREVIEW
        ) {
            self.stash_rows = None;
            return match routing::house_podium::route(authority, admitted, command).await {
                Some(dispatch) => Ok(dispatch),
                None if matches!(
                    command.command_type,
                    oteryn_protocol_oteryn::house_podium::COMMAND_SET
                        | oteryn_protocol_oteryn::house_podium::preview::COMMAND_PREVIEW
                ) =>
                {
                    Err(ServeEnd::Disconnected)
                }
                None => Ok(Dispatch::Interrupted(WriteState::ReceiptReadFailed(
                    ReceiptReadFailure::Unavailable,
                ))),
            };
        }
        if (matches!(
            command.command_type,
            oteryn_protocol_oteryn::house_sale::COMMAND
                | oteryn_protocol_oteryn::hireling::COMMAND_TYPE_HIRELING
                | oteryn_protocol_oteryn::hireling::management::COMMAND_TYPE_HIRELING_MANAGEMENT
                | oteryn_protocol_oteryn::npc_service::COMMAND_TYPE_NPC_TALK_INTENT
                | oteryn_protocol_oteryn::npc_service::COMMAND_TYPE_NPC_TRADE_INTENT
                | oteryn_protocol_oteryn::npc_shop::COMMAND_TYPE_NPC_SHOP
                | oteryn_protocol_oteryn::stash::COMMAND_TYPE_STASH_INTENT
                | oteryn_protocol_oteryn::stash::COMMAND_TYPE_STASH_ROW_ACTION
        ) || command.command_type == u32::from(oteryn_protocol_oteryn::mail::COMMAND_TYPE_MAIL))
            && let Some(ledger) = authority.session_commands()
        {
            let ordinal = crate::foundation::CommandId::new(command.command_id)
                .map_err(|_| ServeEnd::Disconnected)?;
            ledger
                .remember_use_wire(
                    crate::foundation::CommandRef::new(admitted.game_session_id, ordinal),
                    command.payload,
                )
                .ok_or(ServeEnd::Disconnected)?;
        }
        self.route_selected(authority, admitted, command).await
    }

    async fn route_selected<A: FreshAdmissionAuthority>(
        &mut self,
        authority: &A,
        admitted: &mut AdmittedSession,
        command: oteryn_protocol_oteryn::ClientCommandView<'_>,
    ) -> Result<Dispatch, ServeEnd> {
        use oteryn_protocol_oteryn::{container_tree, hireling, stash, world_object};
        // These legacy owners can lose a write acknowledgement or a later
        // projection. An opaque failure cannot authorize a terminal refusal.
        let unavailable = || {
            Ok(Dispatch::Interrupted(
                crate::gameplay_transport::current_write(),
            ))
        };
        if matches!(
            command.command_type,
            oteryn_protocol_oteryn::server_modal::COMMAND_TYPE_SERVER_MODAL_QUERY
                | oteryn_protocol_oteryn::server_modal::COMMAND_TYPE_SERVER_MODAL_ANSWER
                | oteryn_protocol_oteryn::server_modal::COMMAND_TYPE_HIRELING_STORE_SELECTION
        ) {
            return Ok(routing::server_modal::route(authority, admitted, command).await);
        }
        if command.command_type == oteryn_protocol_oteryn::npc_shop::COMMAND_TYPE_NPC_SHOP
            && crate::gameplay_transport::npc_shop::receipt_query_selected(
                admitted.continuity.selected_capabilities,
                command.payload,
            )
        {
            self.stash_rows = None;
            return routing::npc_shop::route(
                authority,
                self.actor,
                admitted,
                command,
                &mut self.items,
            )
            .await
            .map_or_else(unavailable, Ok);
        }
        if command.command_type == oteryn_protocol_oteryn::house::COMMAND_TYPE_HOUSE_QUERY
            && oteryn_protocol_oteryn::house::decode_house_query(command.payload)
                .is_ok_and(|query| query.acl.is_some())
        {
            return Ok(routing::house::route(authority, self.actor, admitted, command).await);
        }
        if routing::store::handles_command(command.command_type) {
            self.stash_rows = None;
            return Ok(routing::store::route(authority, admitted, command).await);
        }
        if matches!(
            command.command_type,
            oteryn_protocol_oteryn::house_move_out::COMMAND_TYPE_HOUSE_MOVE_OUT
                | oteryn_protocol_oteryn::house_move_out::COMMAND_TYPE_HOUSE_MOVE_OUT_QUERY
        ) {
            self.stash_rows = None;
            return routing::house_move_out::route(authority, admitted, command)
                .await
                .ok_or(ServeEnd::Disconnected);
        }
        if command.command_type == oteryn_protocol_oteryn::house_sale::COMMAND {
            self.stash_rows = None;
            return routing::house_sale::route(authority, admitted, command)
                .await
                .map_or_else(unavailable, Ok);
        }
        // W18 rotation has its own capability445 and current named-House owner,
        // independently of the hireling service. The registered route retains
        // command selection, exact DTO decoding and the owner generation fence.
        if command.command_type == oteryn_protocol_oteryn::house_rotation::COMMAND {
            self.stash_rows = None;
            return routing::house_rotation::route(authority, admitted, command)
                .await
                .map_or_else(unavailable, Ok);
        }
        // Generic rotation has its own capability and owner, independently of hirelings.
        if command.command_type == oteryn_protocol_oteryn::item_rotate::COMMAND_TYPE_ITEM_ROTATE {
            self.stash_rows = None;
            return routing::item_rotate::route(authority, admitted, self.items.as_ref(), command)
                .await
                .map_or_else(unavailable, Ok);
        }
        match command.command_type {
            oteryn_protocol_oteryn::condition_status::COMMAND_TYPE_CONDITION_STATUS_QUERY => {
                return Ok(routing::condition_status::route(authority, admitted, command).await);
            }
            oteryn_protocol_oteryn::rest_status::COMMAND_TYPE_REST_STATUS_QUERY => {
                return Ok(routing::rest_status::route(authority, admitted, command).await);
            }
            oteryn_protocol_oteryn::battle_instinct_status::COMMAND_TYPE_BATTLE_INSTINCT_STATUS_QUERY => {
                return Ok(routing::battle_instinct_status::route(authority, admitted, command).await);
            }
            oteryn_protocol_oteryn::guild::COMMAND_TYPE_GUILD_QUERY => {
                self.stash_rows = None;
                return routing::guild::route(authority, admitted, command)
                    .await
                    .ok_or(ServeEnd::Disconnected);
            }
            oteryn_protocol_oteryn::house::COMMAND_TYPE_HOUSE_GUILD_ACL => {
                self.stash_rows = None;
                return Ok(routing::house::guild_acl(authority, self.actor, admitted, command).await);
            }
            oteryn_protocol_oteryn::house::COMMAND_TYPE_HOUSE_AUCTION_LIST => {
                self.stash_rows = None;
                return Ok(routing::house::auction_list(authority, self.actor, admitted, command).await);
            }
            oteryn_protocol_oteryn::weapon_proficiency_receipt::COMMAND_TYPE_WEAPON_PROFICIENCY_RECEIPT => {
                return Ok(routing::weapon_proficiency_receipt::route(authority, admitted, command).await);
            }
            oteryn_protocol_oteryn::actor_spell::COMMAND_TYPE_MANA_SHIELD_REMAINING => {
                return Ok(routing::mana_shield_remaining::route(
                    authority,
                    *admitted,
                    command.payload,
                )
                .await);
            }
            oteryn_protocol_oteryn::target_move::COMMAND_TYPE_FOLLOW_STATE => {
                let status = if command.payload.is_empty() {
                    CommandStatus::Accepted
                } else {
                    CommandStatus::Rejected
                };
                // The House step owner has no FOLLOW route.
                return Ok(Dispatch::Reply(status, Vec::new()));
            }
            oteryn_protocol_oteryn::item_inscription::COMMAND_TYPE_ITEM_INSCRIPTION_READ
            | oteryn_protocol_oteryn::item_inscription::COMMAND_TYPE_ITEM_INSCRIPTION_ATTRIBUTION =>
            {
                return Ok(routing::item_inscription::route(
                    authority,
                    admitted,
                    command,
                    &self.items,
                )
                .await);
            }
            oteryn_protocol_oteryn::server_info::COMMAND_TYPE_SERVER_INFO_QUERY => {
                return Ok(routing::server_info::route(authority, admitted, command).await);
            }
            oteryn_protocol_oteryn::actor_motion::COMMAND_TYPE_MOUNT => {
                return Ok(routing::mount::route(authority, self.actor, admitted, command).await);
            }
            // Raid notices reach a House connection too, so their subscription and
            // acknowledgement stay with the raid owner, independently of hirelings.
            oteryn_protocol_oteryn::raid_schedule::COMMAND_TYPE_RAID_SUBSCRIBE
            | oteryn_protocol_oteryn::raid_schedule::COMMAND_TYPE_RAID_NOTICE_ACK => {
                return routing::raid_schedule::route(authority, admitted, command)
                    .await
                    .ok_or(ServeEnd::Disconnected);
            }
            _ => {}
        }
        if command.command_type == u32::from(oteryn_protocol_oteryn::mail::COMMAND_TYPE_MAIL)
            && matches!(
                oteryn_protocol_oteryn::mail::decode_intent(command.payload),
                Ok(oteryn_protocol_oteryn::mail::MailIntent::WriteText { .. })
            )
        {
            return routing::mail::route(authority, self.actor, admitted, command, &self.items)
                .await
                .map_or_else(unavailable, Ok);
        }
        // Ordinary item USE and container views keep their existing capability gates
        // in a House without requiring the independent hireling mechanic.
        if !self.enabled
            && !(self.items.is_some()
                && matches!(
                    command.command_type,
                    world_object::COMMAND_TYPE_USE_INTENT
                        | container_tree::COMMAND_TYPE_CONTAINER_VIEW_INTENT
                        | container_tree::COMMAND_TYPE_CONTAINER_VIEW_SEEK
                        | oteryn_protocol_oteryn::item_view::COMMAND_TYPE_ITEM_MOVE_INTENT
                ))
        {
            return Ok(Dispatch::Unregistered);
        }
        if !matches!(
            command.command_type,
            stash::COMMAND_TYPE_STASH_INTENT | stash::COMMAND_TYPE_STASH_ROW_ACTION
        ) {
            self.stash_rows = None;
        }
        match command.command_type {
            world_object::COMMAND_TYPE_USE_INTENT => {
                if let Ok(intent) = decode_use_intent_target(
                    &admitted.continuity.selected_capabilities.to_vec(),
                    command.payload,
                ) && matches!(intent.target, UseTarget::WorldObject(_))
                    && intent.use_with.is_none()
                    && intent.use_with_map_item.is_none()
                    && intent.use_with_position.is_none()
                    && admitted
                        .continuity
                        .selected_capabilities
                        .contains(CAPABILITY_WORLD_INTERACTION_V1)
                {
                    use crate::gameplay_transport::server_modal::BedUseError;
                    return match authority
                        .server_modal_offer_bed(*admitted, command.command_id, intent.target, None)
                        .await
                    {
                        Ok(outcome) => {
                            Ok(Dispatch::Use(outcome.unwrap_or_else(UseOutcome::rejected)))
                        }
                        Err(BedUseError::Refused(disposition)) => Ok(Dispatch::Use(UseOutcome {
                            disposition,
                            ..UseOutcome::rejected()
                        })),
                        Err(BedUseError::Resync) => Err(ServeEnd::Closed(
                            FoundationProtocolError::StateRevisionMismatch,
                        )),
                        Err(BedUseError::Unavailable) => {
                            let write = crate::gameplay_transport::current_write();
                            Ok(Dispatch::Interrupted(match write {
                                WriteState::NotIssued => {
                                    WriteState::ReceiptReadFailed(ReceiptReadFailure::Unavailable)
                                }
                                write => write,
                            }))
                        }
                    };
                }
                // The same item directory contains carried and actual House map handles.
                // The House event owner classifies exact bed kits with native bed
                // map targets; creature/rune and other map targets keep their owners.
                let plain = decode_use_intent_target(
                    &admitted.continuity.selected_capabilities.to_vec(),
                    command.payload,
                )
                .is_ok_and(|intent| {
                    matches!(
                        intent.target,
                        UseTarget::Item(_) | UseTarget::ItemByDefinition(_)
                    ) && intent.use_with.is_none()
                        && (intent.use_with_map_item.is_none()
                            || (matches!(intent.target, UseTarget::Item(_))
                                && matches!(
                                    intent.use_with_map_item,
                                    Some(
                                        oteryn_protocol_oteryn::world_object::MapUseTarget::Object(
                                            _
                                        ) | oteryn_protocol_oteryn::world_object::MapUseTarget::Item(
                                            _
                                        )
                                    )
                                )))
                        && intent.use_with_position.is_none()
                });
                if !plain {
                    return Ok(Dispatch::Use(UseOutcome::rejected()));
                }
                let result = routing::use_item::route(
                    authority,
                    self.actor,
                    admitted,
                    command,
                    &mut self.items,
                    &mut self.containers,
                    &self.visibility,
                )
                .await;
                Ok(result.unwrap_or_else(Dispatch::Interrupted))
            }
            hireling::COMMAND_TYPE_HIRELING => {
                routing::hireling::route(authority, admitted, command)
                    .await
                    .map_or_else(unavailable, Ok)
            }
            hireling::management::COMMAND_TYPE_HIRELING_MANAGEMENT => {
                routing::hireling_management::route(authority, admitted, command)
                    .await
                    .map_or_else(unavailable, Ok)
            }
            oteryn_protocol_oteryn::npc_service::COMMAND_TYPE_NPC_TALK_INTENT => {
                let mut buffered = None;
                let mut relocation = None;
                routing::npc::route(
                    authority,
                    self.actor,
                    admitted,
                    command,
                    &mut buffered,
                    &mut relocation,
                )
                .await
                .map_or_else(unavailable, Ok)
            }
            // Existing native commands: NPC-TRADE-2, BAGS-WIRE-1 and NPC-TRADE-SELLALL-1.
            8 => {
                routing::npc_trade::route(authority, self.actor, admitted, command, &mut self.items)
                    .await
                    .map_or_else(unavailable, Ok)
            }
            oteryn_protocol_oteryn::item_view::COMMAND_TYPE_ITEM_MOVE_INTENT => {
                let selected = admitted.continuity.selected_capabilities;
                Ok(routing::item_move::route(
                    authority,
                    self.actor,
                    admitted,
                    command,
                    &mut self.items,
                    &mut self.containers,
                    selected,
                )
                .await)
            }
            container_tree::COMMAND_TYPE_CONTAINER_VIEW_INTENT
            | container_tree::COMMAND_TYPE_CONTAINER_VIEW_SEEK => routing::container_view::route(
                authority,
                self.actor,
                admitted,
                command,
                &mut self.containers,
                &mut self.items,
            )
            .await
            .map_or_else(unavailable, Ok),
            97 => {
                routing::npc_shop::route(authority, self.actor, admitted, command, &mut self.items)
                    .await
                    .map_or_else(unavailable, Ok)
            }
            stash::COMMAND_TYPE_STASH_INTENT => routing::stash::route(
                authority,
                self.actor,
                admitted,
                command,
                &self.items,
                &mut self.stash_rows,
            )
            .await
            .ok_or(ServeEnd::Disconnected),
            stash::COMMAND_TYPE_STASH_ROW_ACTION => routing::stash::row_action(
                authority,
                self.actor,
                admitted,
                command,
                self.stash_rows.as_deref(),
            )
            .await
            .ok_or(ServeEnd::Disconnected),
            _ => Ok(Dispatch::Unregistered),
        }
    }

    pub(super) fn invalidate_capacity(&mut self) {
        self.capacity_refresh_at = None;
    }

    pub(super) async fn effects<S: AsyncWrite + Unpin, A: FreshAdmissionAuthority>(
        &mut self,
        stream: &mut S,
        authority: &A,
        admitted: &mut AdmittedSession,
        dispatch: Dispatch,
    ) -> Result<(), ServeEnd> {
        if super::inventory_capacity::changes_carried_weight(&dispatch) {
            self.invalidate_capacity();
        }
        let moved_to = match &dispatch {
            Dispatch::Step(outcome, _) => outcome.moved_to,
            _ => None,
        };
        match dispatch {
            Dispatch::NoLogout | Dispatch::Logout(LogoutResult::InFight { .. }) => {
                let text = if matches!(dispatch, Dispatch::NoLogout) {
                    oteryn_protocol_oteryn::zones_nologout::NO_LOGOUT_MESSAGE
                } else {
                    oteryn_protocol_oteryn::zones_nologout::IN_FIGHT_MESSAGE
                };
                let mut sequence = admitted.continuity.server_sequence;
                zones_nologout_transport::emit(stream, admitted, &mut sequence, text)
                    .await
                    .ok_or(ServeEnd::Disconnected)?;
            }
            Dispatch::Step(
                StepOutcome {
                    moved_to: Some(observation),
                    ..
                },
                _,
            ) if self.visibility.is_none() => {
                let sequence = admitted
                    .continuity
                    .server_sequence
                    .checked_add(1)
                    .ok_or(ServeEnd::Disconnected)?;
                let revision = self
                    .spatial_revision
                    .checked_add(1)
                    .ok_or(ServeEnd::Disconnected)?;
                let payload = encode_world_spatial(&observation);
                let frame = encode_state_delta(
                    admitted.continuity.connection_generation,
                    sequence,
                    STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                    self.spatial_revision,
                    revision,
                    DELTA_TYPE_WORLD_SPATIAL_V1,
                    &payload,
                )
                .map_err(|_| ServeEnd::Disconnected)?;
                self.spatial_revision = revision;
                admitted.continuity.spatial_revision = revision;
                admitted.continuity.server_sequence = sequence;
                write_frame(stream, &frame)
                    .await
                    .map_err(|_| ServeEnd::Disconnected)?;
            }
            Dispatch::Npc(_, update, changed) => {
                if changed {
                    self.inventory(stream, authority, admitted).await?;
                }
                self.npc(stream, authority, admitted, &update).await?;
            }
            Dispatch::NpcTrade(_, update, deltas) | Dispatch::NpcShop(_, _, update, deltas) => {
                for delta in deltas {
                    self.item_delta(stream, admitted, &delta).await?;
                }
                self.npc(stream, authority, admitted, &update).await?;
            }
            Dispatch::Use(outcome) if outcome.disposition == UseDisposition::Committed => {
                self.inventory(stream, authority, admitted).await?;
                self.vitals(stream, authority, admitted, false).await?;
            }
            Dispatch::ItemMove(_, deltas, _) => {
                for delta in deltas {
                    self.item_delta(stream, admitted, &delta).await?;
                }
            }
            Dispatch::UseItem(_, Some(delta))
            | Dispatch::ContainerView(_, Some(delta))
            | Dispatch::ContainerPage(_, delta) => {
                self.item_delta(stream, admitted, &delta).await?;
            }
            Dispatch::Stash(reply) => {
                self.stash_delta(stream, admitted, &reply).await?;
                if reply.outcome == oteryn_protocol_oteryn::stash::StashOutcome::Committed {
                    self.inventory(stream, authority, admitted).await?;
                }
            }
            _ => {}
        }
        let deadline = crate::gameplay_transport::operation_deadline(
            crate::gameplay_transport::COMMAND_HOLDER_WINDOW,
        );
        crate::gameplay_transport::within_operation(
            deadline,
            self.spatial(stream, authority, admitted, false, moved_to),
        )
        .await
        .map_err(|_| ServeEnd::Disconnected)?
    }

    pub(super) async fn replayed_stash<S: AsyncWrite + Unpin>(
        &mut self,
        stream: &mut S,
        admitted: &mut AdmittedSession,
        reply: &oteryn_protocol_oteryn::stash::StashReply,
    ) -> Result<(), ServeEnd> {
        self.stash_rows = None;
        self.stash_delta(stream, admitted, reply).await
    }

    async fn stash_delta<S: AsyncWrite + Unpin>(
        &mut self,
        stream: &mut S,
        admitted: &mut AdmittedSession,
        reply: &oteryn_protocol_oteryn::stash::StashReply,
    ) -> Result<(), ServeEnd> {
        let revision = self
            .stash_revision
            .checked_add(1)
            .ok_or(ServeEnd::Disconnected)?;
        let sequence = admitted
            .continuity
            .server_sequence
            .checked_add(1)
            .ok_or(ServeEnd::Disconnected)?;
        let payload = oteryn_protocol_oteryn::stash::encode_stash_reply(reply)
            .map_err(|_| ServeEnd::Disconnected)?;
        let frame = encode_state_delta(
            admitted.continuity.connection_generation,
            sequence,
            oteryn_protocol_oteryn::stash::DOMAIN_STASH,
            self.stash_revision,
            revision,
            1,
            &payload,
        )
        .map_err(|_| ServeEnd::Disconnected)?;
        self.stash_revision = revision;
        admitted.continuity.server_sequence = sequence;
        write_frame(stream, &frame)
            .await
            .map_err(|_| ServeEnd::Disconnected)?;
        Ok(())
    }

    async fn item_delta<S: AsyncWrite + Unpin>(
        &self,
        stream: &mut S,
        admitted: &mut AdmittedSession,
        delta: &ItemViewDelta,
    ) -> Result<(), ServeEnd> {
        let (sequence, frame) = item_view_delta(
            admitted.continuity.connection_generation,
            admitted.continuity.server_sequence,
            delta,
        )
        .ok_or(ServeEnd::Disconnected)?;
        admitted.continuity.server_sequence = sequence;
        write_frame(stream, &frame)
            .await
            .map_err(|_| ServeEnd::Disconnected)
    }

    pub(super) async fn inventory<S: AsyncWrite + Unpin, A: FreshAdmissionAuthority>(
        &mut self,
        stream: &mut S,
        authority: &A,
        admitted: &mut AdmittedSession,
    ) -> Result<(), ServeEnd> {
        self.refresh_inventory(stream, authority, admitted).await?;
        self.refresh_map(stream, authority, admitted).await
    }

    pub(super) async fn refresh_inventory<S: AsyncWrite + Unpin, A: FreshAdmissionAuthority>(
        &mut self,
        stream: &mut S,
        authority: &A,
        admitted: &mut AdmittedSession,
    ) -> Result<(), ServeEnd> {
        if let Some(items) = self.items.as_mut() {
            let mut sequence = admitted.continuity.server_sequence;
            item_use_view_refresh::refresh(
                stream,
                authority,
                self.actor,
                admitted,
                items,
                self.containers.as_mut(),
                &mut sequence,
            )
            .await
            .ok_or(ServeEnd::Disconnected)?;
        }
        Ok(())
    }

    async fn npc<S: AsyncWrite + Unpin, A: FreshAdmissionAuthority>(
        &mut self,
        stream: &mut S,
        authority: &A,
        admitted: &mut AdmittedSession,
        update: &NpcUpdate,
    ) -> Result<(), ServeEnd> {
        let mut sequence = admitted.continuity.server_sequence;
        let frames = npc_update_frames(
            authority,
            (
                admitted.game_session_id,
                admitted.continuity.selected_capabilities,
            ),
            admitted.continuity.connection_generation,
            &mut sequence,
            &mut admitted.continuity.npc,
            update,
            &mut self.npc_shown,
        )
        .ok_or(ServeEnd::Disconnected)?;
        admitted.continuity.server_sequence = sequence;
        for frame in frames {
            write_frame(stream, &frame)
                .await
                .map_err(|_| ServeEnd::Disconnected)?;
        }
        Ok(())
    }

    pub(super) async fn spatial<S: AsyncWrite + Unpin, A: FreshAdmissionAuthority>(
        &mut self,
        stream: &mut S,
        authority: &A,
        admitted: &mut AdmittedSession,
        periodic: bool,
        moved_to: Option<WorldSpatialObservation>,
    ) -> Result<(), ServeEnd> {
        if moved_to.is_some()
            && let (Some(views), Some(items)) = (self.containers.as_mut(), self.items.as_mut())
        {
            let reads = crate::gameplay_transport::operation_deadline(
                crate::gameplay_transport::COMMAND_HOLDER_WINDOW,
            );
            let delta = super::super::moved_step::reobserve_containers(
                authority, self.actor, admitted, views, items, reads,
            )
            .await
            .map_err(|_| ServeEnd::Disconnected)?;
            if let Some(delta) = delta {
                self.item_delta(stream, admitted, &delta).await?;
            }
        }
        if let Some(view) = self.visibility.as_mut() {
            let selected = admitted.continuity.selected_capabilities;
            let mut entities = if moved_to.is_some() {
                // Publish the committed position with known names. The next
                // visibility refresh can enrich any newly visible actors.
                let names =
                    oteryn_protocol_oteryn::entity_names::CAPABILITY_WORLD_SPATIAL_ENTITIES_V2;
                let mut channel = authority
                    .observe_projected_entities(self.actor, selected.without_projection(names))
                    .await
                    .map_err(|_| ServeEnd::Disconnected)?;
                if selected.contains(names) {
                    view.defer_unnamed_actors(&mut channel);
                }
                channel
            } else {
                match crate::gameplay_transport::entity_names::observe_result(
                    authority, self.actor, selected,
                )
                .await
                {
                    Ok(entities) => entities,
                    Err(super::AdmissionRefusal::Unavailable) => return Ok(()),
                    Err(_) => return Err(ServeEnd::Disconnected),
                }
            };
            if let Some(observation) = moved_to {
                let own = entities
                    .entities
                    .iter_mut()
                    .find(|entry| entry.identity == entities.observer)
                    .ok_or(ServeEnd::Disconnected)?;
                own.position = observation.actor_position;
            }
            let sequence = admitted.continuity.server_sequence;
            let projection = self
                .appearances
                .refresh_result(
                    stream,
                    authority,
                    self.actor,
                    admitted,
                    view,
                    &entities,
                    self.items.as_mut(),
                    (sequence, self.spatial_revision),
                    (moved_to.is_some(), periodic),
                )
                .await;
            let (_, revision) = match projection {
                Ok(published) => published,
                Err(
                    ObservationError::HolderBusy
                    | ObservationError::SlowReads
                    | ObservationError::Changed { .. },
                ) => {
                    return Ok(());
                }
                Err(ObservationError::RespawnPending) if periodic => {
                    return Ok(());
                }
                Err(_) => return Err(ServeEnd::Disconnected),
            };
            self.spatial_revision = revision;
            admitted.continuity.spatial_revision = revision;
        }
        self.refresh_map(stream, authority, admitted).await?;
        super::native_cues::refresh_house_effects(
            stream,
            authority,
            self.actor,
            admitted,
            &mut self.movement_effect_revision,
        )
        .await
    }

    async fn vitals<S: AsyncWrite + Unpin, A: FreshAdmissionAuthority>(
        &mut self,
        stream: &mut S,
        authority: &A,
        admitted: &mut AdmittedSession,
        tick: bool,
    ) -> Result<(), ServeEnd> {
        // The existing owner advances/checkpoints gourmet conditions even when
        // the client did not select the optional vitals projection.
        let current = if tick {
            authority.tick_house_vitals(self.actor, *admitted).await
        } else {
            authority.observe_house_vitals(self.actor, *admitted).await
        };
        let frames = super::cooldowns::frames(
            authority,
            self.cooldowns.as_ref(),
            &mut admitted.continuity,
            None,
        )?;
        super::cooldowns::write_batch(stream, &frames, None).await?;
        if let Some((_, vitals)) = &current
            && self
                .capacity_vitals_max
                .replace((vitals.max_health, vitals.max_mana))
                .is_some_and(|previous| previous != (vitals.max_health, vitals.max_mana))
        {
            self.capacity_refresh_at = None;
        }
        if !admitted
            .continuity
            .selected_capabilities
            .domain_selected(STATE_DOMAIN_ACTOR_VITALS)
            || admitted.continuity.vitals_revision == 0
        {
            return Ok(());
        }
        if let Some((to, value)) =
            current.filter(|(revision, _)| *revision > admitted.continuity.vitals_revision)
        {
            let (sequence, frame) = vitals_delta(
                admitted.continuity.connection_generation,
                admitted.continuity.server_sequence,
                admitted.continuity.vitals_revision,
                to,
                &value,
                admitted
                    .continuity
                    .selected_capabilities
                    .contains(oteryn_protocol_oteryn::actor_spell::CAPABILITY_DEATH_OCCURRENCE_V1),
            )
            .ok_or(ServeEnd::Disconnected)?;
            admitted.continuity.server_sequence = sequence;
            admitted.continuity.vitals_revision = to;
            write_frame(stream, &frame)
                .await
                .map_err(|_| ServeEnd::Disconnected)?;
        }
        Ok(())
    }

    pub(super) async fn tick<S: AsyncWrite + Unpin, A: FreshAdmissionAuthority>(
        &mut self,
        stream: &mut S,
        authority: &A,
        admitted: &mut AdmittedSession,
    ) -> Result<(), ServeEnd> {
        if self.enabled
            || admitted.continuity.selected_capabilities.contains(
                oteryn_protocol_oteryn::inventory_capacity::CAPABILITY_INVENTORY_CAPACITY_V1,
            )
        {
            self.vitals(stream, authority, admitted, self.enabled)
                .await?;
        }
        if let Some(catalog) = &mut self.spell_catalog {
            let mut sequence = admitted.continuity.server_sequence;
            catalog
                .refresh(stream, authority, self.actor, admitted, &mut sequence)
                .await?;
        }
        if self.npc_active
            && let Some(update) = authority
                .npc_follow(self.actor, admitted.game_session_id, self.npc_shown)
                .await
        {
            self.npc(stream, authority, admitted, &update).await?;
        }
        if self
            .items
            .as_ref()
            .is_some_and(|view| view.inventory_refresh_pending)
        {
            self.refresh_inventory(stream, authority, admitted).await?;
        }
        self.spatial(stream, authority, admitted, true, None)
            .await?;
        let Some(view) = self.visibility.as_ref() else {
            return Ok(());
        };
        use oteryn_protocol_oteryn::{
            guild_emblem::CAPABILITY_GUILD_EMBLEM_V1,
            inventory_capacity::CAPABILITY_INVENTORY_CAPACITY_V1,
            world_spatial_entities::DeltaSidecar,
        };
        let selected = admitted.continuity.selected_capabilities;
        let now = tokio::time::Instant::now();
        if selected.contains(CAPABILITY_INVENTORY_CAPACITY_V1)
            && self.capacity_refresh_at.is_none_or(|next| now >= next)
        {
            self.capacity_refresh_at = Some(now + std::time::Duration::from_secs(5));
            if let Some(capacity) = authority.observe_inventory_capacity(*admitted).await
                && self.capacity != Some(capacity)
            {
                write_sidecar(
                    stream,
                    view,
                    admitted,
                    &mut self.spatial_revision,
                    &DeltaSidecar::InventoryCapacity(capacity),
                )
                .await?;
                self.capacity = Some(capacity);
            }
        }
        if selected.contains(CAPABILITY_GUILD_EMBLEM_V1)
            && let Some(mut emblems) = authority.observe_guild_emblems(*admitted).await
        {
            emblems.retain(|emblem| view.shows(emblem.entity));
            emblems.sort_by_key(|emblem| emblem.entity);
            if self.emblems != emblems {
                write_sidecar(
                    stream,
                    view,
                    admitted,
                    &mut self.spatial_revision,
                    &DeltaSidecar::GuildEmblems(emblems.clone()),
                )
                .await?;
                self.emblems = emblems;
            }
        }
        Ok(())
    }
}

async fn write_sidecar<S: AsyncWrite + Unpin>(
    stream: &mut S,
    view: &SessionVisibility,
    admitted: &mut AdmittedSession,
    revision: &mut u64,
    sidecar: &oteryn_protocol_oteryn::world_spatial_entities::DeltaSidecar,
) -> Result<(), ServeEnd> {
    let (seq, next) = super::sidecar::write_view(
        stream,
        view,
        admitted.continuity.connection_generation,
        admitted.continuity.server_sequence,
        *revision,
        sidecar,
    )
    .await?;
    admitted.continuity.server_sequence = seq;
    admitted.continuity.spatial_revision = next;
    *revision = next;
    Ok(())
}
