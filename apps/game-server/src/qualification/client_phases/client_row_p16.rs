//! P16 client replay capture: the real Eremo blessing dialogue (greeting, the quote for The
//! Wisdom of Solitude and the answer to the confirmation). The consumer is
//! `DialoguePanel::request`/`apply` in `crates/client-ui/src/features/0003-npc-service`.
use super::client_row_p20::{approach_npc, capture, hex, talk};
use super::*;
use oteryn_dev_client::DevClientSession;

const NPC: &str = "oteryn:npc.eremo";

async fn journey(clients: &SeamClients<'_>, mut client: DevClientSession) -> TestResult<String> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let npc = approach_npc(&mut client, world, &metadata.npcs, NPC).await?;
    let (greeting_bytes, greeting) = talk(&mut client, npc, "hi").await?;
    if greeting.is_empty() {
        return Err("hi produced an empty conversation".into());
    }
    capture("P16", "p16-greeting.bin", &greeting_bytes);
    let (quote_bytes, quote) = talk(&mut client, npc, "The Wisdom of Solitude").await?;
    if quote != ["Would you like to receive that protection for a sacrifice of 2000 gold, child?"] {
        return Err(format!("blessing quote observed={quote:?}").into());
    }
    capture("P16", "p16-quote.bin", &quote_bytes);
    let (answer_bytes, answer) = talk(&mut client, npc, "no").await?;
    capture("P16", "p16-answer.bin", &answer_bytes);
    if answer.is_empty() {
        return Err("declining the blessing produced no answer".into());
    }
    let expected = format!(
        "npc_identity={}\nnpc_generation={}\ngreeting={}\nquote={}\nanswer={}\n",
        hex(&npc.identity),
        npc.generation,
        greeting.join("|"),
        quote.join("|"),
        answer.join("|")
    );
    capture("P16", "p16-expected.txt", expected.as_bytes());
    let _ = client.session_mut().logout().await?;
    Ok(expected.replace('\n', ";").replace(' ', "_"))
}

pub(super) async fn run_packet(
    clients: &SeamClients<'_>,
    fixture: &mut character_prep::PositionFixture,
) {
    match character_prep::from_npc_fixture(
        clients,
        fixture,
        NPC,
        Duration::from_secs(120),
        async |client| journey(clients, client).await,
    )
    .await
    {
        Ok(expected) => evidence(&format!(
            "e2e_all scenario=P16.client status=CAPTURED evidence={expected}"
        )),
        Err(error) => evidence(&format!(
            "e2e_all scenario=P16.client status=FAIL evidence={error}"
        )),
    }
}
