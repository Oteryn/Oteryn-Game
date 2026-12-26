//! Basic Guild wire composition. Only native Guild writers decide roles and durable effects.
use super::chat_intent::host::{AdmissionRefusal, AdmittedSession};
use super::chat_intent::host::{AdmissionRetryBudget, ComposedFreshAdmission};
use crate::domain::{
    CharacterId,
    guild::{GuildId, GuildName},
};
use crate::durability::guild::{
    GuildCommand, GuildEditRanksRequest, GuildError, GuildFoundRequest, GuildOperationIdentity,
    GuildOutcome, GuildRankRequest, GuildRequest, GuildResult, GuildTextRequest,
};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::{ChannelRuntimeV1, CommandId, CommandRef};
use oteryn_protocol_oteryn::guild::{self as wire, GuildIntent};
use sha2::{Digest, Sha256};

#[derive(Debug)]
pub enum GuildReply {
    Rejected,
    Payload(Vec<u8>),
    Unavailable,
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn guild_wire(
        &self,
        admitted: AdmittedSession,
        command_id: u64,
        command_type: u32,
        payload: &[u8],
    ) -> GuildReply {
        if super::guild_war::owns(command_type) {
            return self.guild_war_wire(admitted, command_id, payload).await;
        }
        if super::guild_bank::owns(command_type) {
            return self
                .guild_bank_wire(admitted, command_id, command_type, payload)
                .await;
        }
        let Some(fence) = admitted.item_fence else {
            return GuildReply::Rejected;
        };
        // Keep Channel custody across the durable decision, as Guild chat does. The native writer
        // independently checks recovery, admission, node, session generation, roots and Guild.
        let mut runtime = self.runtime.lock().await;
        let house_custody_current = |runtime: &ChannelRuntimeV1| {
            guild_session_current(runtime, admitted, fence)
                && admitted.runtime_actor.is_some_and(|actor| {
                    super::chat_intent::host::current_house_actor(
                        runtime,
                        actor,
                        admitted.game_session_id,
                        fence,
                    )
                })
        };
        let house_query =
            command_type == wire::COMMAND_TYPE_GUILD_QUERY && house_custody_current(&runtime);
        if !house_query && !guild_fence_current(&runtime, admitted, fence) {
            return GuildReply::Rejected;
        }
        if command_type == wire::COMMAND_TYPE_GUILD_QUERY {
            use oteryn_protocol_oteryn::chat::guild_guest;
            if guild_guest::is_rooms_query(payload) {
                if house_query {
                    drop(runtime);
                }
                if !admitted
                    .continuity
                    .selected_capabilities
                    .contains(guild_guest::CAPABILITY_CHAT_GUILD_GUEST_V1)
                {
                    return GuildReply::Rejected;
                }
                let Ok(after) = guild_guest::decode_rooms_query(payload) else {
                    return GuildReply::Rejected;
                };
                return match self
                    .root
                    .guild_chat_guest_rooms(self.character, self.holder, fence, after)
                    .await
                {
                    Ok(rooms) => guild_guest::encode_rooms(&rooms)
                        .map_or(GuildReply::Unavailable, GuildReply::Payload),
                    Err(error) => failure(error),
                };
            }
            use wire::activity;
            if activity::is_activity(payload) {
                if house_query {
                    drop(runtime);
                }
                if !admitted
                    .continuity
                    .selected_capabilities
                    .contains(activity::CAPABILITY_GUILD_ACTIVITY_V1)
                {
                    return GuildReply::Rejected;
                }
                let Ok(query) = activity::decode_activity_query(payload) else {
                    return GuildReply::Rejected;
                };
                return match self
                    .root
                    .query_guild_activity(self.character, self.holder, fence, query)
                    .await
                {
                    Ok(page) => activity::encode_activity_page(&page)
                        .map_or(GuildReply::Unavailable, GuildReply::Payload),
                    Err(error) => failure(error),
                };
            }
            let Ok(query) = wire::decode_guild_query(payload) else {
                return GuildReply::Rejected;
            };
            // Canonical encoding also exercises the shared request encoder on the production path.
            if wire::encode_guild_query(&query).is_err() {
                return GuildReply::Rejected;
            }
            let retry = AdmissionRetryBudget::for_command(self.root);
            let mut custody = Some(runtime);
            let result = loop {
                if house_query {
                    drop(custody.take());
                }
                let result = self
                    .root
                    .query_guild(self.character, self.holder, fence, query)
                    .await;
                if !matches!(&result, Err(GuildError::Unavailable(error)) if error.is_holder_unavailable())
                {
                    break result;
                }
                drop(custody.take());
                if !retry
                    .retries_unavailable(AdmissionRefusal::Unavailable)
                    .await
                {
                    break result;
                }
                let current = self.runtime.lock().await;
                let valid = if house_query {
                    house_custody_current(&current)
                } else {
                    guild_fence_current(&current, admitted, fence)
                };
                if !valid {
                    return GuildReply::Rejected;
                }
                custody = Some(current);
            };
            return match result {
                Ok(mut result) => {
                    // chsw: the member Channel is negotiated by capability 513.
                    if !admitted.continuity.selected_capabilities.contains(
                        oteryn_protocol_oteryn::channel_switch::CAPABILITY_SOCIAL_CHANNEL_V1,
                    ) && let wire::GuildQueryResult::Roster { members, .. } = &mut result
                    {
                        for member in members {
                            member.channel = None;
                        }
                    }
                    wire::encode_guild_query_result(&result)
                        .map_or(GuildReply::Unavailable, GuildReply::Payload)
                }
                Err(error) => failure(error),
            };
        }
        if command_type == oteryn_protocol_oteryn::house::COMMAND_TYPE_GUILDHALL_LEADERSHIP {
            return self
                .guildhall_leadership(admitted, command_id, payload)
                .await
                .unwrap_or(GuildReply::Rejected);
        }
        let text_edit = command_type == wire::COMMAND_TYPE_GUILD_TEXT_INTENT;
        if text_edit
            && !admitted
                .continuity
                .selected_capabilities
                .contains(wire::CAPABILITY_GUILD_TEXT_V1)
        {
            return GuildReply::Rejected;
        }
        let Ok(id) = CommandId::new(command_id) else {
            return GuildReply::Rejected;
        };
        let command = CommandRef::new(admitted.game_session_id, id);
        let derived = |tag: &[u8]| {
            super::chat_intent::host::derived(tag, admitted.game_session_id, command_id)
        };
        let Ok(now) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) else {
            return GuildReply::Unavailable;
        };
        let Ok(now) = i64::try_from(now.as_millis()) else {
            return GuildReply::Unavailable;
        };
        let identity = GuildOperationIdentity {
            occurrence: derived(b"oteryn:guild-wire-occurrence:v1"),
            transaction_id: derived(b"oteryn:guild-wire-transaction:v1"),
            event_id: derived(b"oteryn:guild-wire-event:v1"),
            occurred_at_unix_ms: now,
            wire_digest: Some(Sha256::digest(payload).into()),
        };
        if text_edit {
            let Ok(intent) = wire::decode_guild_text_intent(payload) else {
                return GuildReply::Rejected;
            };
            let retry = AdmissionRetryBudget::for_command(self.root);
            loop {
                let outcome = self
                    .edit_guild_text(fence, identity.clone(), command, &intent)
                    .await;
                if !matches!(
                    &outcome,
                    Err(GuildError::Unavailable(error)) if error.is_holder_unavailable()
                ) {
                    return reply(intent.guild, outcome, true);
                }
                // An earlier attempt may have committed before this holder was busy.
                // Release the actor custody while waiting and prove it again before retrying.
                drop(runtime);
                if !retry
                    .retries_unavailable(AdmissionRefusal::Unavailable)
                    .await
                {
                    return GuildReply::Unavailable;
                }
                runtime = self.runtime.lock().await;
                if !guild_fence_current(&runtime, admitted, fence) {
                    return GuildReply::Unavailable;
                }
            }
        }
        if command_type != wire::COMMAND_TYPE_GUILD_INTENT {
            return GuildReply::Rejected;
        }
        let Ok(intent) = wire::decode_guild_intent(payload) else {
            return GuildReply::Rejected;
        };
        if wire::encode_guild_intent(&intent).is_err()
            || !admitted
                .continuity
                .selected_capabilities
                .contains(intent.required_capability())
        {
            return GuildReply::Rejected;
        }
        let guild = match &intent {
            GuildIntent::Found { .. } => derived(b"oteryn:guild-wire-guild:v1"),
            GuildIntent::Invite { guild, .. }
            | GuildIntent::Join { guild }
            | GuildIntent::Leave { guild }
            | GuildIntent::Kick { guild, .. }
            | GuildIntent::SetRank { guild, .. }
            | GuildIntent::RevokeInvite { guild, .. }
            | GuildIntent::RevokeInviteByName { guild, .. } => *guild,
        };
        let Ok(guild_id) = GuildId::from_bytes(guild) else {
            return GuildReply::Rejected;
        };
        let operation = match &intent {
            GuildIntent::Found { .. } => GuildCommand::Found,
            GuildIntent::Invite { name, .. } | GuildIntent::RevokeInviteByName { name, .. } => {
                let revoke = matches!(intent, GuildIntent::RevokeInviteByName { .. });
                let Ok(name) = GuildName::parse(name) else {
                    return GuildReply::Rejected;
                };
                let target = match self
                    .root
                    .resolve_guild_invitee(self.character, self.holder, fence, command, name)
                    .await
                {
                    // Unknown/other-World names get the native refusal for naming oneself:
                    // NOT_ALLOWED for an invitation, NOT_INVITED for a revocation.
                    Ok(target) => target.unwrap_or(fence.character_id),
                    Err(error) => return failure(error),
                };
                if revoke {
                    GuildCommand::Revoke(target)
                } else {
                    GuildCommand::Invite(target)
                }
            }
            GuildIntent::Join { .. } => GuildCommand::Accept,
            GuildIntent::Leave { .. } => GuildCommand::Leave,
            GuildIntent::Kick { character, .. } => match CharacterId::from_bytes(*character) {
                Ok(c) => GuildCommand::Exclude(c),
                Err(_) => return GuildReply::Rejected,
            },
            GuildIntent::SetRank { character, .. } => match CharacterId::from_bytes(*character) {
                Ok(c) => GuildCommand::SetRank(c),
                Err(_) => return GuildReply::Rejected,
            },
            GuildIntent::RevokeInvite { character, .. } => {
                match CharacterId::from_bytes(*character) {
                    Ok(c) => GuildCommand::Revoke(c),
                    Err(_) => return GuildReply::Rejected,
                }
            }
        };
        let request = GuildRequest {
            identity,
            command,
            guild_id,
            operation,
        };
        let outcome = match intent {
            GuildIntent::Found { name } => {
                let Ok(name) = GuildName::parse(&name) else {
                    return wire::encode_guild_intent_result(&wire::GuildIntentResult {
                        code: 14,
                        guild,
                        revision: None,
                    })
                    .map_or(GuildReply::Unavailable, GuildReply::Payload);
                };
                let Some(premium) = self.premium_coordinator else {
                    return GuildReply::Unavailable;
                };
                self.root
                    .commit_guild_found(
                        self.character,
                        self.holder,
                        fence,
                        GuildFoundRequest {
                            identity: request.identity,
                            command,
                            guild_id,
                            name,
                        },
                        premium,
                    )
                    .await
            }
            GuildIntent::SetRank {
                level,
                expected_revision,
                ..
            } => {
                let Ok(rank) = GuildRankRequest::new(request, expected_revision, level) else {
                    return GuildReply::Rejected;
                };
                let Some(premium) = self.premium_coordinator else {
                    return GuildReply::Unavailable;
                };
                self.root
                    .commit_guild_rank(self.character, self.holder, fence, rank, premium)
                    .await
            }
            _ => {
                self.root
                    .commit_guild_membership(self.character, self.holder, fence, request)
                    .await
            }
        };
        reply(guild, outcome, false)
    }

    async fn edit_guild_text(
        &self,
        fence: CurrentCharacterItemFence,
        identity: GuildOperationIdentity,
        command: CommandRef,
        intent: &wire::GuildTextIntent,
    ) -> Result<GuildOutcome, GuildError> {
        use wire::GuildTextEdit::{Message, RankName, Title};
        let guild_id = GuildId::from_bytes(intent.guild).map_err(|_| GuildError::InvalidInput)?;
        let operation = match &intent.edit {
            Message(_) => GuildCommand::SetMessage,
            Title { character, .. } => GuildCommand::SetTitle(
                CharacterId::from_bytes(*character).map_err(|_| GuildError::InvalidInput)?,
            ),
            RankName { .. } => GuildCommand::EditRanks,
        };
        let request = GuildRequest {
            identity,
            command,
            guild_id,
            operation,
        };
        let revision = intent.expected_revision;
        match &intent.edit {
            Message(text) | Title { title: text, .. } => {
                let edit = GuildTextRequest::new(request, revision, text)?;
                self.root
                    .commit_guild_text(self.character, self.holder, fence, edit)
                    .await
            }
            RankName { level, names } => {
                let edit = GuildEditRanksRequest::rename(request, revision, *level, names.clone())?;
                self.root
                    .commit_guild_edit_ranks(self.character, self.holder, fence, edit)
                    .await
            }
        }
    }
}

fn reply(
    guild: [u8; 16],
    outcome: Result<GuildOutcome, GuildError>,
    private_edit: bool,
) -> GuildReply {
    match outcome {
        Ok(GuildOutcome::Committed(receipt) | GuildOutcome::Replayed(receipt)) => {
            // Legacy refusals can carry the revision or closed state of an unreadable Guild.
            // Apply the same public projection on first delivery and on receipt replay.
            let (result, revision) = if private_edit
                && matches!(
                    receipt.result,
                    GuildResult::NotAllowed | GuildResult::GuildDisbanding
                ) {
                (GuildResult::NotAllowed, None)
            } else {
                (receipt.result, receipt.revision)
            };
            let Ok(code) = u8::try_from(result.code() + 1) else {
                return GuildReply::Unavailable;
            };
            wire::encode_guild_intent_result(&wire::GuildIntentResult {
                code,
                guild,
                revision,
            })
            .map_or(GuildReply::Unavailable, GuildReply::Payload)
        }
        Err(error) => failure(error),
    }
}
pub(super) fn guild_fence_current(
    runtime: &ChannelRuntimeV1,
    admitted: AdmittedSession,
    fence: CurrentCharacterItemFence,
) -> bool {
    let binding = runtime.binding();
    guild_session_current(runtime, admitted, fence)
        && Some(admitted.channel_id) == binding.channel_id()
        && fence.runtime_scope == binding.runtime_scope()
        && fence.scope_ownership_generation == binding.scope_generation()
        && runtime.owner_fence().is_ok()
        && admitted.runtime_actor.is_some_and(|actor| {
            runtime
                .player_control_facts(actor, admitted.game_session_id)
                .is_ok_and(|facts| facts.control_loss.is_none())
        })
}
fn guild_session_current(
    runtime: &ChannelRuntimeV1,
    admitted: AdmittedSession,
    fence: CurrentCharacterItemFence,
) -> bool {
    admitted
        .continuity
        .selected_capabilities
        .contains(wire::CAPABILITY_GUILD_V1)
        && fence.game_session_id == admitted.game_session_id
        && fence.connection_generation.get() == admitted.continuity.connection_generation
        && admitted.world_id == runtime.binding().world_id()
}
fn failure(error: GuildError) -> GuildReply {
    match error {
        GuildError::Unavailable(error) if error.is_holder_unavailable() => {
            super::chat_intent::host::record_prewrite_read_error(&error);
            GuildReply::Unavailable
        }
        GuildError::InvalidInput | GuildError::NotCurrent | GuildError::ConflictingOccurrence => {
            GuildReply::Rejected
        }
        // Never sequence an unknown commit as a rejection. Disconnect; the retained command
        // replays its immutable native receipt after reconnect, including after process restart.
        GuildError::Unavailable(_) => GuildReply::Unavailable,
    }
}

pub(super) fn offer_guild_text(
    base: &[super::chat_intent::host::OfferedCapability],
    available: bool,
) -> Vec<super::chat_intent::host::OfferedCapability> {
    base.iter()
        .copied()
        .filter(|offer| available || offer.id != wire::CAPABILITY_GUILD_TEXT_V1)
        .collect()
}

macro_rules! authority_methods {
    () => {
        fn guild_text_available(&self) -> bool {
            false
        }
        fn guild_wire_records_available(&self) -> bool {
            false
        }

        fn guild_command(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _id: u64,
            _kind: u32,
            _payload: &[u8],
        ) -> impl std::future::Future<Output = $crate::gameplay_transport::guild_intent::GuildReply>
        {
            async { $crate::gameplay_transport::guild_intent::GuildReply::Rejected }
        }
        fn guild_leadership_command(
            &self,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
            id: u64,
            payload: &[u8],
        ) -> impl std::future::Future<
            Output = Result<
                $crate::gameplay_transport::guild_intent::GuildReply,
                oteryn_protocol_oteryn::refusal_detail::RefusalDetail,
            >,
        > {
            async move {
                Ok(self
                    .guild_command(
                        admitted,
                        id,
                        oteryn_protocol_oteryn::house::COMMAND_TYPE_GUILDHALL_LEADERSHIP,
                        payload,
                    )
                    .await)
            }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        fn guild_text_available(&self) -> bool {
            true
        }
        fn guild_wire_records_available(&self) -> bool {
            true
        }

        async fn guild_command(
            &self,
            admitted: connection::AdmittedSession,
            id: u64,
            kind: u32,
            payload: &[u8],
        ) -> guild_intent::GuildReply {
            self.guild_wire(admitted, id, kind, payload).await
        }
        async fn guild_leadership_command(
            &self,
            admitted: connection::AdmittedSession,
            id: u64,
            payload: &[u8],
        ) -> Result<guild_intent::GuildReply, oteryn_protocol_oteryn::refusal_detail::RefusalDetail>
        {
            self.guildhall_leadership_wire(admitted, id, payload).await
        }
    };
}
pub(super) use composed_methods;
