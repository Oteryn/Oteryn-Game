//! S04b client replay capture: a real private channel (create, invite, join, one line) and the
//! excluded-poster refusal. The session retains typed chat deltas only, so the captured channel
//! list and line are the server-delivered values encoded with the production chat encoders (the
//! same convention as C09). The consumer is `Session::apply_state_delta` and
//! `Session::private_channel_list` in `crates/session/src/private_channels.rs`.
use super::*;
use oteryn_dev_client::{ChatDisposition, ChatIntent, ChatLine, DevClientSession, SessionEvent};
use oteryn_protocol_oteryn::chat::{self, private_channel as wire};
use wire::{ChatChannelList, PrivateChannelIntent};

fn capture(name: &str, bytes: &[u8]) {
    let Some(root) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return;
    };
    if let Err(error) = std::fs::write(Path::new(&root).join(name), bytes) {
        evidence(&format!(
            "S04B_CLIENT_CAPTURE_WRITE_ERROR file={name} error={error}"
        ));
    }
}

fn own_name(client: &DevClientSession) -> TestResult<String> {
    let entities = client.world_entities().ok_or("world entities missing")?;
    entities
        .iter()
        .find(|entity| entity.entity.identity == *entities.own_identity())
        .and_then(|entity| entity.display_name.as_ref())
        .ok_or("own display name missing")?
        .as_str()
        .map(str::to_owned)
        .map_err(|e| format!("invalid display name: {e:?}").into())
}

async fn chat(client: &mut DevClientSession, intent: ChatIntent) -> TestResult<ChatDisposition> {
    Ok(client.chat(&intent).await?.disposition)
}

async fn accepted(client: &mut DevClientSession, intent: PrivateChannelIntent) -> TestResult {
    let disposition = chat(client, ChatIntent::PrivateChannel(intent)).await?;
    if disposition != ChatDisposition::Ok {
        return Err(format!("private channel command refused: {disposition:?}").into());
    }
    Ok(())
}

async fn channel_list(client: &mut DevClientSession) -> TestResult<ChatChannelList> {
    accepted(client, PrivateChannelIntent::List).await?;
    client.service_liveness(Duration::from_millis(250)).await?;
    client
        .take_events()
        .into_iter()
        .filter_map(|event| match event {
            SessionEvent::ChatChannelList(delta) => Some(delta.value),
            _ => None,
        })
        .next_back()
        .ok_or_else(|| "channel list delta missing".into())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let owner = character_prep::dedicated_character(clients, "NODE_BOOT_Q_S04B_ACCOUNT").await?;
    let (accounts, characters) = owner.replace_slot(clients, 0)?;
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let mut a = connect_character(clients, 0x4d, 0).await?;
    let mut b = connect_character(clients, 0x4e, 1).await?;
    let a_name = own_name(&a)?;
    let b_name = own_name(&b)?;
    if a_name == b_name {
        return Err("both admissions have the same character name".into());
    }
    let selected: Vec<String> = b
        .selected_capabilities()
        .iter()
        .map(u32::to_string)
        .collect();

    character_prep::grant_premium(&a).await?;
    evidence("S04B_FIXTURE account=q_s04b premium=granted role=channel_owner");
    if channel_list(&mut a).await?.own_channel.is_some() {
        return Err("owner already has a private channel before Create".into());
    }
    accepted(&mut a, PrivateChannelIntent::Create).await?;
    let channel_id = channel_list(&mut a)
        .await?
        .own_channel
        .ok_or("own channel absent after Create")?;
    accepted(
        &mut a,
        PrivateChannelIntent::Invite {
            name: b_name.clone(),
        },
    )
    .await?;
    let invited = channel_list(&mut b).await?;
    if !invited
        .invited
        .iter()
        .any(|invite| invite.channel_id == channel_id && invite.owner_name == a_name)
    {
        return Err(format!("peer invitation missing: {invited:?}").into());
    }
    capture(
        "s04b-invited-list.bin",
        &wire::encode_channel_list(&invited).map_err(|e| format!("encode list: {e:?}"))?,
    );
    let join_session = b.join_snapshot().game_session_id;
    let join = b
        .chat(&ChatIntent::PrivateChannel(PrivateChannelIntent::Join {
            channel_id,
        }))
        .await?;
    evidence(&format!(
        "S04B_JOIN session={} character={} world={} channel={} command_id={} server_sequence={} status={:?} disposition={:?}",
        uuid_text(join_session.as_bytes()),
        uuid_text(&clients.characters[1]),
        uuid_text(&clients.world),
        channel_id,
        join.command_id,
        join.result_server_sequence,
        join.status,
        join.disposition,
    ));
    if join.disposition != ChatDisposition::Ok {
        return Err(format!("private channel Join refused: {:?}", join.disposition).into());
    }

    let text = "s04b-channel-line";
    mp::observations::while_servicing_liveness(
        accepted(
            &mut a,
            PrivateChannelIntent::Say {
                channel_id,
                text: text.into(),
            },
        ),
        async || {
            b.service_liveness(Duration::from_millis(50)).await?;
            Ok(())
        },
    )
    .await??;
    b.service_liveness(Duration::from_millis(250)).await?;
    let line = b
        .take_events()
        .into_iter()
        .find_map(|event| match event {
            SessionEvent::ChatLine(delta) => match &delta.value {
                ChatLine::PrivateChannel(line)
                    if line.channel_id == channel_id
                        && line.speaker_name == a_name
                        && line.text == text =>
                {
                    Some(delta.value)
                }
                _ => None,
            },
            _ => None,
        })
        .ok_or("channel line not delivered to the peer")?;
    capture(
        "s04b-line.bin",
        &chat::encode_chat_line(&line).map_err(|e| format!("encode line: {e:?}"))?,
    );

    accepted(
        &mut a,
        PrivateChannelIntent::Exclude {
            name: b_name.clone(),
        },
    )
    .await?;
    let before_refusal = channel_list(&mut b).await?;
    if before_refusal
        .invited
        .iter()
        .any(|invite| invite.channel_id == channel_id)
    {
        return Err("excluded peer still has a channel invitation".into());
    }
    let refusal = chat(
        &mut b,
        ChatIntent::PrivateChannel(PrivateChannelIntent::Say {
            channel_id,
            text: "must refuse".into(),
        }),
    )
    .await?;
    if refusal != ChatDisposition::NotInvited {
        return Err(format!("excluded post disposition {refusal:?}").into());
    }
    if channel_list(&mut b).await? != before_refusal {
        return Err("refused post changed the peer's channel list".into());
    }
    let expected = format!(
        "owner={a_name}\nchannel={channel_id}\ntext={text}\nselected={}\nrefusal=NotInvited\n",
        selected.join(",")
    );
    capture("s04b-expected.txt", expected.as_bytes());
    accepted(&mut a, PrivateChannelIntent::Leave { channel_id }).await?;
    if channel_list(&mut a).await?.own_channel.is_some() {
        return Err("closed private channel still listed for owner".into());
    }
    for client in [&mut a, &mut b] {
        let reply = client.session_mut().logout().await?;
        if reply.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
            return Err(format!("logout refused: {:?}", reply.result).into());
        }
    }
    Ok(expected.replace('\n', ";"))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(Duration::from_secs(120), verdict::observe(journey(clients)))
        .await
    {
        Ok(Ok(expected)) => evidence(&format!(
            "e2e_all scenario=S04b.client status=CAPTURED evidence={expected}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=S04b.client status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=S04b.client status=FAIL evidence=timeout"),
    }
}
