//! C09 client replay capture: create real HP/mana deficits, consume fixture food, then
//! capture the ACTOR_VITALS payload applied by `crates/session/src/domain_dispatch.rs` through
//! `Session::apply_domain_delta` and exposed by `Session::actor_vitals` in `session_access.rs`.
use super::*;
use oteryn_dev_client::{DevClientSession, SessionEvent};
use oteryn_protocol_oteryn::actor_spell::ActorVitals;
use oteryn_protocol_oteryn::world_object::UseDisposition;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(420), verdict::observe(journey(clients)))
            .await;
    match result {
        Ok(Ok(())) => evidence(&format!(
            "e2e_all scenario=C09.client status=PASS seconds={:.3} evidence=live-consumption-durable-debit-original-frame-replay",
            started.elapsed().as_secs_f64()
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=C09.client status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=C09.client status=FAIL evidence=journey-timeout"),
    }
}

fn quantity(client: &DevClientSession, reference: std::num::NonZeroU32) -> u64 {
    client.inventory().map_or(0, |inventory| {
        inventory
            .entries
            .iter()
            .filter(|item| item.item_definition_ref == reference)
            .map(|item| u64::from(item.count.get()))
            .sum()
    })
}

async fn replay_capture(
    character_id: oteryn_protocol_oteryn::CharacterId,
    capture: &oteryn_dev_client::InboundCapture,
    session_id: &oteryn_protocol_oteryn::GameSessionId,
    sequences: (u64, u64, u64),
    meat: std::num::NonZeroU32,
    expected: (ActorVitals, ActorVitals),
) -> TestResult {
    use oteryn_protocol_oteryn::actor_spell::encode_actor_vitals;
    use sha2::{Digest, Sha256};

    let log = std::path::PathBuf::from(required("NODE_BOOT_CAST_EVIDENCE_LOG")?);
    let root = log
        .parent()
        .ok_or("node log directory missing")?
        .join("c09-replay");
    let bytes = capture.bytes().ok_or("C09 inbound transcript overflow")?;
    if bytes.is_empty() {
        return Err("C09 inbound transcript empty".into());
    }
    write_replay_capture(&root, &bytes)?;
    let binding = serde_json::to_string(&(
        character_id.as_bytes(),
        session_id.as_bytes(),
        sequences,
        meat,
        encode_actor_vitals(&expected.0).map_err(|e| format!("C09 baseline: {e:?}"))?,
        encode_actor_vitals(&expected.1).map_err(|e| format!("C09 regeneration: {e:?}"))?,
        Sha256::digest(&bytes).to_vec(),
    ))?;
    let (_, module) = module_path!()
        .split_once("::")
        .ok_or("C09 replay module missing")?;
    let test = format!("{module}::c09_live_food_capture_replay");
    let mut command = std::process::Command::new(std::env::current_exe()?);
    command
        .args(["--ignored", "--exact", &test, "--nocapture"])
        .env("C09_REPLAY_BINDING", binding)
        .env("C09_REPLAY_DIRECTORY", &root);
    let output = tokio::task::spawn_blocking(move || command.output()).await??;
    let log = root.join("replay.log");
    std::fs::write(&log, [&output.stdout[..], &output.stderr[..]].concat())?;
    let stdout = std::str::from_utf8(&output.stdout)?;
    if !output.status.success()
        || !stdout
            .lines()
            .any(|line| line.starts_with("test result: ok. 1 passed; 0 failed;"))
    {
        return Err(format!("C09 named replay failed: {}", log.display()).into());
    }
    evidence(&format!(
        "C09_REPLAY test={test} capture={} log={} verdict=PASS",
        root.display(),
        log.display()
    ));
    Ok(())
}

#[tokio::test]
#[ignore = "requires the capture and binding produced by a live C09 invocation"]
async fn c09_live_food_capture_replay() -> TestResult {
    use oteryn_dev_client::native_session::{Admission, Session};
    use oteryn_protocol_oteryn::{CharacterId, GameSessionId, actor_spell::decode_actor_vitals};
    use sha2::{Digest, Sha256};

    let root = Path::new(&required("C09_REPLAY_DIRECTORY")?).to_path_buf();
    let (character, session, sequences, meat, before, after, digest): (
        Vec<u8>,
        Vec<u8>,
        (u64, u64, u64),
        std::num::NonZeroU32,
        Vec<u8>,
        Vec<u8>,
        Vec<u8>,
    ) = serde_json::from_str(&required("C09_REPLAY_BINDING")?)?;
    let character_id = CharacterId::decode(&character)?;
    let session_id = GameSessionId::decode(&session)?;
    let expected = (
        decode_actor_vitals(&before).map_err(|e| format!("C09 baseline: {e:?}"))?,
        decode_actor_vitals(&after).map_err(|e| format!("C09 regeneration: {e:?}"))?,
    );
    let bytes = std::fs::read(root.join("inbound.frames"))?;
    if bytes.is_empty() || Sha256::digest(&bytes).to_vec() != digest {
        return Err("C09 live transcript digest mismatch".into());
    }
    let transport = tokio::io::join(std::io::Cursor::new(bytes), tokio::io::sink());
    let mut replay = Session::admit(
        transport,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id,
            admission_material: b"offline-c09-replay",
            client_build_id: "oteryn-dev-client/c09-replay",
            supported_capabilities: oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES,
            deadline: Duration::from_secs(2),
        },
    )
    .await?;
    if replay.join_snapshot().game_session_id != session_id
        || replay
            .replay_food_vitals(sequences.0, sequences.1, sequences.2)
            .await?
            != expected
    {
        return Err("C09 raw replay disagrees with the live session or vitals".into());
    }
    let inventory = replay.inventory().ok_or("C09 replay inventory absent")?;
    if inventory
        .entries
        .iter()
        .any(|item| item.item_definition_ref == meat)
    {
        return Err("C09 replay did not observe the meat debit".into());
    }
    evidence(&format!(
        "C09_REPLAY verified before={} use={} regenerated={}",
        sequences.0, sequences.1, sequences.2
    ));
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    const ACCOUNT: &str = "NODE_BOOT_C09_ACCOUNT";
    const MEAT: u32 = 3577;
    if !requires_platform_grant(&required(ACCOUNT)?) {
        return Err("C09 dedicated account lacks Platform admission".into());
    }
    let dedicated = character_prep::dedicated_character(clients, ACCOUNT).await?;
    let clients = dedicated.clients(clients);
    let character_id = oteryn_protocol_oteryn::CharacterId::decode(&clients.characters[0])?;
    let index = provisioning::item_index()?;
    let meat = provisioning::item_reference(&index, MEAT)?;
    let mut preparation = connect_character(&clients, 0xc9, 0).await?;
    if quantity(&preparation, meat) != 0 || preparation.inventory().is_none() {
        return Err("C09 initial fixture inventory did not prove zero meat".into());
    }
    character_prep::declare_seeded("C09.client", "level=20", "inputs for live regeneration");
    let before_session = preparation.join_snapshot().game_session_id;
    request_fixture_control(
        uuid_text(before_session.as_bytes()),
        "--profile",
        "c09-sorcerer".into(),
    )
    .await?;
    super::full_row_c09::accepted_logout(&mut preparation).await?;
    drop(preparation);
    let limit = std::num::NonZeroUsize::MIN.saturating_add(32 * 1024 * 1024 - 1);
    let (mut client, capture) =
        connect_character_with_capture(&clients, 0xc9, 0, Some(limit)).await?;
    let capture = capture.ok_or("C09 capture disabled")?;
    let actual = client.actor_vitals().ok_or("C09 seeded vitals absent")?;
    let (hp, mp) = (245, 450);
    let food_session = client.join_snapshot().game_session_id;
    if food_session == before_session
        || quantity(&client, meat) != 0
        || (actual.max_health, actual.max_mana) != (hp, mp)
    {
        return Err(
            "C09 fresh fixture admission did not prove level-derived vitals and zero meat".into(),
        );
    }
    if super::full_row_c09::food_remaining(&mut client, None).await? != 0 {
        return Err("C09 fresh fixture started fed".into());
    }
    super::full_row_c02::earn_gold(&mut client, world, &metadata.spawns, 5).await?;
    super::full_row_c09::buy_meat(&mut client, world, meat, 1).await?;
    if quantity(&client, meat) != 1 {
        return Err("C09 purchase did not deliver exactly one meat".into());
    }
    verdict::Harness::global().progress("c09-combat");
    let (health_before, _, mana_before, _) =
        super::full_row_c09::damage_and_spend_mana(&mut client, world, "utevo lux").await?;
    let before = *client.actor_vitals().ok_or("deficit vitals absent")?;
    if before.health >= health_before || before.mana >= mana_before {
        return Err(format!("C09 live deficits were lost before food use: {before:?}").into());
    }
    let handle = client
        .inventory()
        .and_then(|inventory| {
            inventory
                .entries
                .iter()
                .find(|item| item.item_definition_ref == meat)
        })
        .map(|item| item.handle)
        .ok_or("meat handle absent")?;
    let before_meat = quantity(&client, meat);
    let baseline = client.last_server_sequence();
    let use_reply = client.use_item(handle).await?;
    if use_reply.status != CommandStatus::Accepted
        || use_reply.disposition != UseDisposition::Committed
    {
        return Err("food use was not committed".into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    loop {
        client.service_liveness(Duration::from_millis(50)).await?;
        for event in client.take_events() {
            if let SessionEvent::ActorVitals(delta) = event
                && delta.server_sequence > use_reply.result_server_sequence
                && delta.value.health > before.health
                && delta.value.mana > before.mana
            {
                if before_meat.checked_sub(1) != Some(quantity(&client, meat)) {
                    return Err("C09 captured regeneration without exactly one meat debit".into());
                }
                let remaining = super::full_row_c09::food_remaining(
                    &mut client,
                    Some(use_reply.result_server_sequence),
                )
                .await?;
                if !(1..=180_000).contains(&remaining) {
                    return Err(format!("C09 invalid live meat credit {remaining}").into());
                }
                super::full_row_c09::accepted_logout(&mut client).await?;
                drop(client);
                let mut fresh = connect_character(&clients, 0xca, 0).await?;
                if fresh.join_snapshot().game_session_id == food_session
                    || fresh.inventory().is_none()
                    || quantity(&fresh, meat) != 0
                {
                    return Err("C09 fresh session did not retain the exact meat debit".into());
                }
                let restored = super::full_row_c09::food_remaining(&mut fresh, None).await?;
                if !(1..=remaining).contains(&restored) {
                    return Err(
                        format!("C09 durable food credit invalid {remaining}->{restored}").into(),
                    );
                }
                super::full_row_c09::accepted_logout(&mut fresh).await?;
                replay_capture(
                    character_id,
                    &capture,
                    &food_session,
                    (
                        baseline,
                        use_reply.result_server_sequence,
                        delta.server_sequence,
                    ),
                    meat,
                    (before, delta.value),
                )
                .await?;
                return Ok(());
            }
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "food regeneration timeout before={before:?} current={:?}",
                client.actor_vitals()
            )
            .into());
        }
    }
}

fn write_replay_capture(root: &Path, bytes: &[u8]) -> TestResult {
    std::fs::create_dir(root)?;
    std::fs::write(root.join("inbound.frames"), bytes)?;
    Ok(())
}

#[test]
fn c09_missing_capture_directory_is_an_error() {
    let directory = Path::new(file!()).join("cannot-create-child-under-source");
    assert!(write_replay_capture(&directory, b"frame").is_err());
}
