//! Fenced, target-owned Exiva mode and player allow-list editing.

use crate::durability::{CheckoutOutcome, DurabilityError, spell_item_transaction as item_tx};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::host::{SocialHost, SocialOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{
    AdmissionRefusal, AdmittedSession,
};
use oteryn_protocol_oteryn::exiva::{Operation, Request};

pub async fn execute(
    owner: &SocialOwner<'_, '_, '_, '_, impl SocialHost>,
    admitted: AdmittedSession,
    command_id: u64,
    request: Request,
) -> Option<Vec<u8>> {
    if !admitted
        .continuity
        .selected_capabilities
        .contains(oteryn_protocol_oteryn::exiva::CAPABILITY_EXIVA_SETTINGS_V1)
    {
        return Some(vec![0]);
    }
    let fence = admitted.item_fence?;
    let active = owner.active_generation?;
    let content = active.native_gameplay()?;
    let command = CommandRef::new(admitted.game_session_id, CommandId::new(command_id).ok()?);
    let budget = AdmissionRetryBudget::for_command(owner.root);
    let (permit, pass) = loop {
        let busy = match owner.host.try_spell_lane_permit().await.checkout_outcome() {
            CheckoutOutcome::Acquired(permit) => {
                match owner.root.checkout_semantic_pass().checkout_outcome() {
                    CheckoutOutcome::Acquired(pass) => break (permit, pass),
                    CheckoutOutcome::Busy(busy) => busy,
                    CheckoutOutcome::Failed(error) => {
                        oteryn_gameplay_dispatch_core::gameplay_transport::report_checkout_failure(
                            &error,
                        );
                        return None;
                    }
                }
            }
            CheckoutOutcome::Busy(busy) => busy,
            CheckoutOutcome::Failed(error) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::report_checkout_failure(&error);
                return None;
            }
        };
        if !budget
            .retries_unavailable(AdmissionRefusal::Unavailable)
            .await
        {
            oteryn_gameplay_dispatch_core::gameplay_transport::park_command(busy);
            return None;
        }
    };
    let editing = !matches!(request.operation, Operation::List | Operation::GuildList);
    let mut context = owner;
    let result = pass.run_with_context(&mut context, move |holder, deadline, owner| Box::pin(async move {
        let mut tx = item_tx::begin_spell_owner_transaction(holder, deadline).await?;
        if editing
            && let Some(receipt) = crate::durability::spell_privacy::read_exiva_settings_receipt(&mut tx, fence.character_id, command).await?
        {
            permit.check_scope(fence.runtime_scope).map_err(|_| DurabilityError::Unavailable)?;
            item_tx::observe_spell_item_replay(&mut tx, owner.root, owner.character, owner.holder, &fence, command)
                .await.map_err(|_| DurabilityError::Unavailable)?;
            crate::durability::party_kill_xp::commit_party_kill_transaction(tx, deadline).await?;
            return Ok(vec![u8::from(receipt)]);
        }
        let authority = item_tx::assert_spell_item_authority_in_transaction(
            &mut tx, &permit, owner.root, owner.character, owner.holder, &fence,
            command, content.source_digest(),
        ).await.map_err(oteryn_gameplay_dispatch_core::gameplay_transport::spell_item_durability_error)?;
        // The owner seal locks the character; keep the writer's lock order even
        // when a preference row has not yet been initialized.
        sqlx::query("SELECT character_id FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid FOR UPDATE")
            .bind(authority.character_id_bytes().as_slice()).fetch_one(&mut *tx).await?;
        if editing
            && let Some(matches) = crate::durability::spell_privacy::read_exiva_settings_receipt(&mut tx, fence.character_id, command).await?
        {
            return Ok(vec![u8::from(matches)]);
        }
        let row: Option<(String, serde_json::Value)> = sqlx::query_as("SELECT revision::text,preferences FROM game_character_spell_privacy WHERE character_id=encode($1,'hex')::uuid FOR UPDATE")
            .bind(authority.character_id_bytes().as_slice()).fetch_optional(&mut *tx).await?;
        let (revision, mut preferences) = match row {
            Some((revision, value)) => (Some(revision.parse().map_err(|_| DurabilityError::InvalidStoredState)?), serde_json::from_value(value).map_err(|_| DurabilityError::InvalidStoredState)?),
            None => (None, crate::durability::spell_privacy::ExivaPreferences::source_initial_preferences()),
        };
        if request.operation == Operation::GuildList {
            let ids: Vec<Vec<u8>> = preferences.guild_whitelist.iter().map(|id| id.to_vec()).collect();
            let rows: Vec<(Vec<u8>, String)> = sqlx::query_as("SELECT uuid_send(g.guild_id),g.name FROM game_character_roots source JOIN game_guilds g USING(world_id) WHERE source.character_id=encode($1,'hex')::uuid AND g.state<>4 AND g.guild_id IN (SELECT encode(value,'hex')::uuid FROM unnest($2::bytea[]) value) ORDER BY g.name LIMIT 200")
                .bind(authority.character_id_bytes().as_slice()).bind(ids).fetch_all(&mut *tx).await?;
            let players = rows.into_iter().map(|(id, name)| Ok((id.try_into().map_err(|_| DurabilityError::InvalidStoredState)?, name))).collect::<Result<Vec<_>, DurabilityError>>()?;
            let mut payload = oteryn_protocol_oteryn::exiva::PlayerList { modes: u8::from(preferences.allow_guild_whitelist), players }.encode().ok_or(DurabilityError::InvalidStoredState)?;
            payload[0] = 3;
            return Ok(payload);
        }
        if request.operation == Operation::List {
            use oteryn_protocol_oteryn::exiva::PlayerList;
            let ids: Vec<Vec<u8>> = preferences.player_whitelist.iter().map(|id| id.to_vec()).collect();
            let rows: Vec<(Vec<u8>, String)> = sqlx::query_as("SELECT uuid_send(target.character_id),target.name FROM game_character_roots source JOIN game_character_roots target USING(world_id) WHERE source.character_id=encode($1,'hex')::uuid AND target.character_id IN (SELECT encode(value,'hex')::uuid FROM unnest($2::bytea[]) value) ORDER BY target.name LIMIT 200")
                .bind(authority.character_id_bytes().as_slice()).bind(ids).fetch_all(&mut *tx).await?;
            let players = rows.into_iter().map(|(id, name)| Ok((id.try_into().map_err(|_| DurabilityError::InvalidStoredState)?, name))).collect::<Result<Vec<_>, DurabilityError>>()?;
            let modes = u8::from(preferences.allow_all) | (u8::from(preferences.allow_player_whitelist) << 1)
                | (u8::from(preferences.allow_own_guild) << 2) | (u8::from(preferences.allow_own_party) << 3)
                | (u8::from(preferences.allow_vip_list) << 4);
            return PlayerList { modes, players }.encode().ok_or(DurabilityError::InvalidStoredState);
        }
        let mut request = request;
        if request.operation == Operation::AddName {
            // Crystal protocolgame.cpp:11882-11891 resolves names at the server.
            let player: Option<Vec<u8>> = sqlx::query_scalar("SELECT uuid_send(target.character_id) FROM game_character_roots source JOIN game_character_roots target USING(world_id) WHERE source.character_id=encode($1,'hex')::uuid AND target.name_key=game_character_name_key($2) AND target.lifecycle=1 LIMIT 1")
                .bind(authority.character_id_bytes().as_slice()).bind(request.name.as_deref().ok_or(DurabilityError::InvalidStoredState)?).fetch_optional(&mut *tx).await?;
            let Some(player) = player else { return Ok(vec![0]); };
            request.player = Some(player.try_into().map_err(|_| DurabilityError::InvalidStoredState)?);
            request.operation = Operation::AddPlayer;
        }
        if request.operation == Operation::AddGuildName {
            let guild: Option<Vec<u8>> = sqlx::query_scalar("SELECT uuid_send(g.guild_id) FROM game_character_roots source JOIN game_guilds g USING(world_id) WHERE source.character_id=encode($1,'hex')::uuid AND g.name_key=game_character_name_key($2) AND g.state<>4")
                .bind(authority.character_id_bytes().as_slice()).bind(request.name.as_deref().ok_or(DurabilityError::InvalidStoredState)?).fetch_optional(&mut *tx).await?;
            let Some(guild) = guild else {return Ok(vec![0]);};
            request.guild = Some(guild.try_into().map_err(|_|DurabilityError::InvalidStoredState)?);
            request.operation = Operation::AddGuild;
        }
        match request.operation {
            Operation::SetGuildList => preferences.allow_guild_whitelist = request.modes == 1,
            Operation::SetModes => {
                preferences.allow_all = request.modes & 1 != 0;
                preferences.allow_player_whitelist = request.modes & 2 != 0;
                preferences.allow_own_guild = request.modes & 4 != 0;
                preferences.allow_own_party = request.modes & 8 != 0;
                preferences.allow_vip_list = request.modes & 16 != 0;
            }
            Operation::AddPlayer => {
                let player = request.player.ok_or(DurabilityError::InvalidStoredState)?;
                let known: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_roots source JOIN game_character_roots target USING(world_id) WHERE source.character_id=encode($1,'hex')::uuid AND target.character_id=encode($2,'hex')::uuid AND target.lifecycle=1)")
                    .bind(authority.character_id_bytes().as_slice()).bind(player.as_slice()).fetch_one(&mut *tx).await?;
                if !known { return Ok(vec![0]); }
                preferences.player_whitelist.push(player);
                preferences.player_whitelist.sort_unstable();
                preferences.player_whitelist.dedup();
                if preferences.player_whitelist.len() > 200 {
                    return Ok(vec![0]);
                }
            }
            Operation::RemovePlayer => {
                preferences.player_whitelist.retain(|id| Some(*id) != request.player);
            }
            Operation::AddGuild => {
                let guild = request.guild.ok_or(DurabilityError::InvalidStoredState)?;
                let known: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_roots source JOIN game_guilds guild ON guild.world_id=source.world_id WHERE source.character_id=encode($1,'hex')::uuid AND guild.guild_id=encode($2,'hex')::uuid AND guild.state<>4)")
                    .bind(authority.character_id_bytes().as_slice()).bind(guild.as_slice()).fetch_one(&mut *tx).await?;
                if !known { return Ok(vec![0]); }
                preferences.guild_whitelist.push(guild);
                preferences.guild_whitelist.sort_unstable();
                preferences.guild_whitelist.dedup();
                if preferences.guild_whitelist.len() > 200 {
                    return Ok(vec![0]);
                }
            }
            Operation::RemoveGuild => {
                preferences.guild_whitelist.retain(|id| Some(*id) != request.guild);
            }
            Operation::List | Operation::GuildList | Operation::AddGuildName | Operation::AddName => return Err(DurabilityError::InvalidStoredState),
        }
        crate::durability::spell_privacy::write_exiva_preferences_in_transaction(
            &mut tx, &authority, revision, &preferences,
        ).await.map_err(oteryn_gameplay_dispatch_core::gameplay_transport::spell_item_durability_error)?;
        crate::durability::party_kill_xp::commit_party_kill_transaction(tx, deadline).await?;
        Ok(vec![1])
    })).await;
    if editing
        && matches!(
            result,
            Err(DurabilityError::CommitOutcomeUnknown | DurabilityError::RootPassDeadlineExceeded)
        )
    {
        use crate::durability::command_receipt::{LostCommandReply, ReplyReceipt};
        return match budget
            .retry_command_guard(async || {
                owner
                    .root
                    .read_current_command_reply(
                        fence,
                        command.command_id(),
                        ReplyReceipt::ExivaSettings,
                    )
                    .await
            })
            .await
        {
            Ok(LostCommandReply::Stored { payload, .. }) => Some(payload),
            Ok(LostCommandReply::Absent) => Some(vec![0]),
            _ => None,
        };
    }
    match crate::durability::CheckoutResult::classify(result).checkout_outcome() {
        CheckoutOutcome::Acquired(reply) => Some(reply),
        CheckoutOutcome::Busy(busy) => {
            oteryn_gameplay_dispatch_core::gameplay_transport::park_command(busy);
            None
        }
        CheckoutOutcome::Failed(error) => {
            oteryn_gameplay_dispatch_core::gameplay_transport::report_checkout_failure(&error);
            Some(vec![0])
        }
    }
}
