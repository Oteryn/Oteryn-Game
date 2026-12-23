//! P12c client replay capture: real CHARACTER_INFO QuerySelf replies (full and paged) and the
//! refused QueryVisible of another character. The consumer is `apply` in
//! `apps/client/src/features/0097-character-info/protocol.rs`.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::client_runtime::character_info_panel as info;

pub(super) async fn connect_p12c(
    clients: &SeamClients<'_>,
    tag: u8,
    index: usize,
) -> TestResult<DevClientSession> {
    let extensions = [
        oteryn_protocol_oteryn::character_info::CAPABILITY_CHARACTER_INFO_REFUSAL_V1,
        oteryn_protocol_oteryn::vip::CAPABILITY_VIP_UNAVAILABLE_DETAIL_V1,
    ];
    let mut supported = oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES.to_vec();
    supported.extend(extensions);
    // The client offers these by default; a repeated id is an invalid capability set.
    supported.sort_unstable();
    supported.dedup();
    let client = connect_character_with_capabilities(clients, tag, index, &supported).await?;
    for capability in extensions {
        if !client.selected_capabilities().contains(&capability) {
            return Err(format!("P12c admission did not select capability {capability}").into());
        }
    }
    Ok(client)
}

fn capture(name: &str, bytes: &[u8]) {
    let Some(root) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return;
    };
    if let Err(error) = std::fs::write(Path::new(&root).join(name), bytes) {
        evidence(&format!(
            "P12C_CLIENT_CAPTURE_WRITE_ERROR file={name} error={error}"
        ));
    }
}

async fn send(
    client: &mut DevClientSession,
    operation: info::CharacterInfoOperation,
) -> TestResult<oteryn_dev_client::client_runtime::server_mechanic::ServerMechanicResponse> {
    Ok(client
        .session_mut()
        .gated_command(
            info::CAPABILITY_CHARACTER_INFO_V1,
            info::COMMAND_TYPE_CHARACTER_INFO,
            &info::encode_operation(operation),
        )
        .await?)
}

/// The summary values, deaths and PvP kills of a QuerySelf reply.
fn summary(bytes: &[u8]) -> TestResult<String> {
    if bytes.first() != Some(&0) || bytes.len() < 71 {
        return Err(format!("malformed character-info reply len={}", bytes.len()).into());
    }
    let mut values = Vec::new();
    for at in 0..8 {
        values.push(i64::from_le_bytes(bytes[1 + at * 8..9 + at * 8].try_into()?).to_string());
    }
    Ok(format!(
        "values={}|deaths={}|kills={}",
        values.join(","),
        u16::from_le_bytes(bytes[65..67].try_into()?),
        u16::from_le_bytes(bytes[67..69].try_into()?)
    ))
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let mut client = connect_p12c(clients, 0x31, 0).await?;
    let mut summaries = Vec::new();
    for (name, offset, limit) in [("query", 0, 50), ("paged", 1, 1)] {
        let page = info::PageRequest::new(offset, limit).ok_or("page")?;
        let reply = send(&mut client, info::CharacterInfoOperation::QuerySelf(page)).await?;
        if reply.status != CommandStatus::Accepted {
            return Err(format!("QuerySelf {name} status={:?}", reply.status).into());
        }
        capture(&format!("p12c-{name}.bin"), &reply.payload);
        summaries.push(summary(&reply.payload)?);
    }
    let target = clients.characters[1];
    let refused = send(
        &mut client,
        info::CharacterInfoOperation::QueryVisible {
            character: target,
            page: info::PageRequest::new(0, 1).ok_or("page")?,
        },
    )
    .await?;
    if refused.status != CommandStatus::Rejected
        || refused.payload != [info::CharacterInfoRefusal::AuthorizationDenied as u8]
    {
        return Err(format!("QueryVisible expected authorization denied, got {refused:?}").into());
    }
    let target: String = target.iter().map(|byte| format!("{byte:02x}")).collect();
    let expected = format!(
        "query={}\npaged={}\nvisible_target={target}\nrefused_status=Rejected\n",
        summaries[0], summaries[1]
    );
    capture("p12c-expected.txt", expected.as_bytes());
    super::full_row_p05::logout_after_combat(&mut client).await?;
    Ok(expected.replace('\n', ";"))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(Duration::from_secs(120), verdict::observe(journey(clients)))
        .await
    {
        Ok(Ok(expected)) => evidence(&format!(
            "e2e_all scenario=P12c.client status=CAPTURED evidence={expected}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=P12c.client status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=P12c.client status=FAIL evidence=timeout"),
    }
}
