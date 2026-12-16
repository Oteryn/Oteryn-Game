//! NPC dialogue and shop-window helpers for the live-world journeys.
use super::*;
use oteryn_dev_client::{DevClientSession, EntityRef};
use oteryn_protocol_oteryn::npc_service as service;

fn capture(name: &str, bytes: &[u8]) {
    let Some(root) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return;
    };
    if let Err(error) = std::fs::write(Path::new(&root).join(name), bytes) {
        evidence(&format!("E01_CLIENT_CAPTURE_WRITE_ERROR file={name} error={error}"));
    }
}

async fn speak(client: &mut DevClientSession, npc: EntityRef, text: &str) -> TestResult {
    tokio::time::sleep(Duration::from_millis(260)).await;
    let disposition = oteryn_dev_client::client_runtime::npc_shop::talk(
        client.session_mut(),
        &service::NpcTalkIntent {
            npc_actor: npc,
            text: text.into(),
        },
    )
    .await?;
    if disposition != service::NpcIntentDisposition::Ok {
        return Err(format!("talk {text} refused: {disposition:?}").into());
    }
    Ok(())
}

pub(super) async fn open_trade(
    client: &mut DevClientSession,
    npc: EntityRef,
) -> TestResult<Vec<u8>> {
    speak(client, npc, "trade").await?;
    // A trade window may be opened without an accompanying spoken reply.
    Ok(client
        .session_mut()
        .read_gated_delta(service::STATE_DOMAIN_NPC_TRADE_WINDOW, 1)
        .await?
        .payload)
}

pub(super) async fn talk(
    client: &mut DevClientSession,
    npc: EntityRef,
    text: &str,
    capture_name: Option<&str>,
) -> TestResult<service::NpcConversation> {
    speak(client, npc, text).await?;
    let delta = client
        .session_mut()
        .read_gated_delta(service::STATE_DOMAIN_NPC_CONVERSATION, 1)
        .await?;
    if let Some(name) = capture_name {
        capture(name, &delta.payload);
    }
    service::decode_npc_conversation(&delta.payload)
        .map_err(|error| format!("conversation payload: {error:?}").into())
}
