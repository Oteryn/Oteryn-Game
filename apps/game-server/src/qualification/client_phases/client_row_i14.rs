//! I14 client replay capture. The native session consumer is
//! `crates/session/src/domain_dispatch.rs::Session::apply_state_delta`; it decodes a Character
//! Inventory payload with `decode_character_inventory_with_equip_drop`, then replaces the store
//! returned by `crates/session/src/session_access.rs::Session::inventory`.
use super::*;
use oteryn_dev_client::SessionEvent;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let (status, detail) = match verdict::observe(capture(clients)).await {
        Ok(()) => (
            "PASS",
            "fresh-raw-wire-replay-inventory-2-to-1-and-relog".to_owned(),
        ),
        Err(error) => ("FAIL", error.to_string()),
    };
    evidence(&format!(
        "e2e_all scenario=I14.client status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

async fn capture(clients: &SeamClients<'_>) -> TestResult {
    let capture_dir = std::env::var_os("E2E_ALL_CAPTURE_DIR")
        .map(std::path::PathBuf::from)
        .ok_or("I14 requires a fresh E2E_ALL_CAPTURE_DIR")?
        .join("i14");
    std::fs::create_dir(&capture_dir)?;
    let fixture = character_prep::dedicated_character(clients, "NODE_BOOT_I14_ACCOUNT").await?;
    let scope = fixture.clients(clients);
    let mut client = connect_character(&scope, 0xb4, 0).await?;
    let purchase_session = client.join_snapshot().game_session_id;
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&scope.world)?,
        ChannelId::decode(&scope.channel)?,
    )?;
    let before_gold = full_e2ef7::player_gold(&mut client).await?;
    full_row_i14::acquire_with_approach::<true>(&mut client, world, 3577, 2).await?;
    let after_gold = full_e2ef7::player_gold(&mut client).await?;
    if before_gold.checked_sub(2 * full_row_i14::MEAT_PRICE) != Some(after_gold) {
        return Err("I14 client meat purchase did not debit the exact cost".into());
    }
    logout(&mut client).await?;
    drop(client);
    let index = provisioning::item_index()?;
    let meat = provisioning::item_reference(&index, 3577)?;
    let (live, wire) = oteryn_dev_client::native_session::capture_server_frames(async {
        let mut client = connect_character(&scope, 0xb4, 0).await?;
        if client.join_snapshot().game_session_id == purchase_session {
            return Err("I14 purchase relog reused the session".into());
        }
        let proof = consume(client.session_mut(), meat).await?;
        Ok::<_, Box<dyn std::error::Error>>((client, proof))
    })
    .await;
    let (client, live) = live?;
    let use_session = client.join_snapshot().game_session_id;
    let durability = verdict::observe(verify_relog(client, &scope, meat)).await;
    let replayed = async {
        let character = crate::foundation::CharacterId::decode(&scope.characters[0])?;
        persist_and_replay(
            &capture_dir,
            wire?,
            character,
            meat,
            use_session.as_bytes(),
            live,
        )
        .await
    }
    .await;
    match &replayed {
        Ok(()) => evidence(&format!(
            "I14_REPLAY status=PASS server_sequence={} base_revision={} new_revision={}",
            live.0, live.1, live.2
        )),
        Err(error) => evidence(&format!("I14_REPLAY status=FAIL evidence={error}")),
    }
    durability?;
    replayed
}

async fn verify_relog(
    mut client: oteryn_dev_client::DevClientSession,
    scope: &SeamClients<'_>,
    meat: std::num::NonZeroU32,
) -> TestResult {
    let use_session = client.join_snapshot().game_session_id;
    verdict::Harness::global().progress("persistence-logout");
    logout(&mut client).await?;
    drop(client);
    let mut fresh = connect_character(scope, 0xb4, 0).await?;
    if fresh.join_snapshot().game_session_id == use_session
        || fresh.inventory().map(|inventory| visible(inventory, meat)) != Some(1)
    {
        return Err("I14 meat debit did not survive fresh admission".into());
    }
    verdict::Harness::global().progress("cleanup-logout");
    logout(&mut fresh).await?;
    Ok(())
}

async fn persist_and_replay(
    capture_dir: &std::path::Path,
    wire: Vec<u8>,
    character: crate::foundation::CharacterId,
    meat: std::num::NonZeroU32,
    session_id: &[u8; 16],
    live: InventoryProof,
) -> TestResult {
    let path = capture_dir.join(format!("i14-food-server-{}.wire", uuid_text(session_id)));
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(&path)?.write_all(&wire)?;
    let captured = std::fs::read(path)?;
    if captured != wire {
        return Err("I14 capture differs from this run's inbound wire bytes".into());
    }
    replay(captured, character, meat, session_id, live).await
}

type InventoryProof = (u64, u64, u64);

fn visible(
    inventory: &oteryn_protocol_oteryn::item_view::CharacterInventory,
    meat: std::num::NonZeroU32,
) -> u64 {
    inventory
        .entries
        .iter()
        .filter(|entry| entry.item_definition_ref == meat)
        .map(|entry| u64::from(entry.count.get()))
        .sum()
}

async fn consume<S: oteryn_dev_client::native_session::SessionStream>(
    session: &mut oteryn_dev_client::native_session::Session<S>,
    meat: std::num::NonZeroU32,
) -> TestResult<InventoryProof> {
    let before = session.inventory().ok_or("I14 client inventory absent")?;
    if visible(before, meat) != 2 {
        return Err("I14 expected exactly two meat before use".into());
    }
    let mut expected = before.clone();
    let meat_stack = expected
        .entries
        .iter_mut()
        .find(|entry| entry.item_definition_ref == meat)
        .ok_or("I14 server-issued meat handle absent")?;
    if meat_stack.count.get() != 2 {
        return Err("I14 expected one stack of two meat at admission".into());
    }
    let handle = meat_stack.handle;
    meat_stack.count = std::num::NonZeroU32::MIN;
    session.take_events();
    let reply = session.use_item(handle).await?;
    if reply.disposition != oteryn_protocol_oteryn::world_object::UseDisposition::Committed {
        return Err(format!("I14 food use reply={:?}", reply.disposition).into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let remaining = deadline
            .checked_duration_since(tokio::time::Instant::now())
            .ok_or("I14 committed food use sent no inventory delta")?;
        let mut proof = None;
        for event in session.wait_for_events(remaining).await? {
            match event {
                SessionEvent::Inventory(delta) => {
                    if proof.is_some() || delta.value != expected {
                        return Err("I14 expected one inventory publication changing only the used meat stack from two to one".into());
                    }
                    proof = Some((
                        delta.server_sequence,
                        delta.base_revision,
                        delta.new_revision,
                    ));
                }
                SessionEvent::OpenContainer(_) | SessionEvent::ContainerViews(_) => {
                    return Err("I14 food use changed a container view".into());
                }
                _ => {}
            }
        }
        if let Some(proof) = proof {
            if session.inventory() != Some(&expected) {
                return Err(
                    "I14 inventory after food use differs from the expected publication".into(),
                );
            }
            return Ok(proof);
        }
    }
}

async fn replay(
    wire: Vec<u8>,
    character_id: crate::foundation::CharacterId,
    meat: std::num::NonZeroU32,
    session_id: &[u8],
    expected: InventoryProof,
) -> TestResult {
    use oteryn_dev_client::native_session::{Admission, Session};
    let mut unread = wire.as_slice();
    let mut outbound = Vec::new();
    {
        let stream = tokio::io::join(&mut unread, &mut outbound);
        let mut client = Session::admit(
            stream,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id,
                admission_material: b"offline-replay",
                client_build_id: "oteryn-dev-client/world-qualification",
                supported_capabilities: oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES,
                deadline: Duration::from_secs(5),
            },
        )
        .await?;
        if client.join_snapshot().game_session_id.as_bytes() != session_id {
            return Err("I14 replay did not admit the captured live session".into());
        }
        let actual = consume(&mut client, meat).await?;
        if actual != expected {
            return Err(format!(
                "I14 replay sequence/revision mismatch: live={expected:?} replay={actual:?}"
            )
            .into());
        }
    }
    if !unread.is_empty() {
        return Err(format!("I14 replay left {} captured bytes unread", unread.len()).into());
    }
    Ok(())
}

async fn logout(client: &mut oteryn_dev_client::DevClientSession) -> TestResult {
    let reply = client.session_mut().logout().await?;
    if reply.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("I14 logout refused: {reply:?}").into());
    }
    Ok(())
}
