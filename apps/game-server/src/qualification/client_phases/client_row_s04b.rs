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
        evidence(&format!("S04B_CLIENT_CAPTURE_WRITE_ERROR file={name} error={error}"));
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

async fn chat(
    client: &mut DevClientSession,
    intent: ChatIntent,
) -> TestResult<ChatDisposition> {
    for attempt in 0..=2 {
        let reply = client.chat(&intent).await?;
        if !matches!(
            reply.disposition,
            ChatDisposition::Muted | ChatDisposition::Exhausted
        ) || attempt == 2
        {
            return Ok(reply.disposition);
        }
        client
            .service_liveness(Duration::from_secs(u64::from(reply.wait_seconds.max(1))))
            .await?;
    }
    Err("chat retry bound exhausted".into())
}

async fn accepted(client: &mut DevClientSession, intent: PrivateChannelIntent) -> TestResult {
    let disposition = chat(client, ChatIntent::PrivateChannel(intent)).await?;
    if disposition != ChatDisposition::Ok {
        return Err(format!("private channel command refused: {disposition:?}").into());
    }
    Ok(())
}

async fn channel_list(
    client: &mut DevClientSession,
    awaited: impl Fn(&ChatChannelList) -> bool,
) -> TestResult<ChatChannelList> {
    accepted(client, PrivateChannelIntent::List).await?;
    super::character_prep::await_state(client, "channel list delta", |_, events| {
        events
            .into_iter()
            .filter_map(|event| match event {
                SessionEvent::ChatChannelList(delta) => Some(delta.value),
                _ => None,
            })
            .filter(|list| awaited(list))
            .next_back()
    })
    .await
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    // A dedicated Premium pair above the private-message level; no other row moves it.
    let (accounts, characters) = character_prep::dedicated_slots(
        clients,
        &[
            (0, "NODE_BOOT_S04B_FIRST_ACCOUNT"),
            (1, "NODE_BOOT_S04B_SECOND_ACCOUNT"),
        ],
    )
    .await?;
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let a = connect_character(clients, 0x4d, 0).await?;
    let mut a = provisioning::provision_profile(a, clients, 0, 100, "knight").await?;
    let b = connect_character(clients, 0x4e, 1).await?;
    let mut b = provisioning::provision_profile(b, clients, 1, 100, "knight").await?;
    let a_name = own_name(&a)?;
    let b_name = own_name(&b)?;
    if a_name == b_name {
        return Err("both admissions have the same character name".into());
    }
    let selected: Vec<String> = b.selected_capabilities().iter().map(u32::to_string).collect();

    accepted(&mut a, PrivateChannelIntent::Create).await?;
    let channel_id = channel_list(&mut a, |list| list.own_channel.is_some())
        .await?
        .own_channel
        .ok_or("own channel absent after Create")?;
    accepted(&mut a, PrivateChannelIntent::Invite { name: b_name.clone() }).await?;
    let invited = channel_list(&mut b, |list| {
        list.invited.iter().any(|invite| invite.owner_name == a_name)
    })
    .await?;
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
    accepted(&mut b, PrivateChannelIntent::Join { channel_id }).await?;

    let text = "s04b-channel-line";
    accepted(
        &mut a,
        PrivateChannelIntent::Say {
            channel_id,
            text: text.into(),
        },
    )
    .await?;
    let line = super::character_prep::await_state(
        &mut b,
        "channel line delivered to the peer",
        |_, events| {
            events.into_iter().find_map(|event| match event {
                SessionEvent::ChatLine(delta) => match &delta.value {
                    ChatLine::PrivateChannel(line)
                        if line.channel_id == channel_id && line.text == text =>
                    {
                        Some(delta.value)
                    }
                    _ => None,
                },
                _ => None,
            })
        },
    )
    .await?;
    capture(
        "s04b-line.bin",
        &chat::encode_chat_line(&line).map_err(|e| format!("encode line: {e:?}"))?,
    );

    accepted(&mut a, PrivateChannelIntent::Exclude { name: b_name.clone() }).await?;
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
    let expected = format!(
        "owner={a_name}\nchannel={channel_id}\ntext={text}\nselected={}\nrefusal=NotInvited\n",
        selected.join(",")
    );
    capture("s04b-expected.txt", expected.as_bytes());
    accepted(&mut a, PrivateChannelIntent::Leave { channel_id }).await?;
    let _ = a.session_mut().logout().await?;
    let _ = b.session_mut().logout().await?;
    Ok(expected.replace('\n', ";"))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(Duration::from_secs(120), verdict::observe(journey(clients))).await {
        Ok(Ok(expected)) => evidence(&format!(
            "e2e_all scenario=S04b.client status=CAPTURED evidence={expected}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=S04b.client status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=S04b.client status=FAIL evidence=timeout"),
    }
}
