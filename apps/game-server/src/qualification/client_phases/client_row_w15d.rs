//! W15d client replay capture: the player walks to the Way of the Monk guidance shrine and uses
//! it. The raw quest-journal `List` deltas received before and after the use are written byte
//! for byte with the join snapshot; the consumer is the native quest reducer
//! (`crates/client-runtime/src/features/0016-quest-log/state.rs`, `tests/e2e_w15d.rs`). The
//! selected run requires a committed first use, a refused repeat, durable
//! journal state after relog, and replay of the live bytes through that reducer.
use super::*;
use full_row_w15d::{
    APPEARANCE, SHRINE, approach, assert_durable_guidance, assert_guidance_reward,
    assert_no_late_inventory, first_guidance_inventory, logout_once, object_target, pilgrimage,
    pilgrimage_index, prepare, published_shrine_revision,
};
use oteryn_dev_client::client_runtime::quest_log as journal;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use sha2::{Digest, Sha256};

fn capture(name: &str, bytes: &[u8]) -> TestResult {
    use std::io::Write;
    let root = std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("W15d capture directory required")?;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(Path::new(&root).join(name))?
        .write_all(bytes)?;
    Ok(())
}

fn line_text(line: &journal::QuestLine) -> String {
    let done = line
        .missions
        .iter()
        .any(|mission| mission.name == "Shrine of Guidance" && mission.done);
    format!("{}:{}", line.quest_index, u8::from(done))
}

async fn journey(clients: &SeamClients<'_>, world: &BundleWorld) -> TestResult<String> {
    if std::env::var_os("E2E_ALL_CAPTURE_DIR").is_none() {
        return Err("W15d capture directory required".into());
    }
    let character =
        full_row_w15d::dedicated_character(clients, "NODE_BOOT_Q_W15D_CLIENT_ACCOUNT").await?;
    let scope = character.clients(clients);
    let mut client = prepare("W15d.client", &scope, 0x88).await?;
    approach(&mut client, world).await?;
    let snapshot = client
        .session_mut()
        .gated_snapshot(journal::STATE_DOMAIN_QUEST_LOG)
        .ok_or("step=snapshot quest log snapshot absent")?
        .clone();
    let target = object_target(world, SHRINE, APPEARANCE)?;
    let index = pilgrimage_index()?;
    let before = pilgrimage(&mut client, index, false).await?;
    assert_guidance_reward(&client, 0)?;
    let prior_inventory = client
        .inventory()
        .ok_or("Guidance inventory view absent")?
        .clone();
    client.take_events();
    let used = client
        .session_mut()
        .use_object(&target.placement, target.expected_revision)
        .await?;
    if used.status != CommandStatus::Accepted || used.disposition != UseDisposition::Committed {
        return Err(format!("step=use observed={used:?}").into());
    }
    let inventory =
        first_guidance_inventory(&mut client, &prior_inventory, used.result_server_sequence)
            .await?;
    let after = pilgrimage(&mut client, index, true).await?;
    assert_guidance_reward(&client, 1)?;
    let revision = published_shrine_revision(&mut client, &target)?;
    let repeated = client
        .session_mut()
        .use_object(&target.placement, revision)
        .await?;
    evidence(&format!("W15D_REPEAT_USE outcome={repeated:?}"));
    if repeated.status != CommandStatus::Rejected
        || repeated.disposition != UseDisposition::Rejected
        || pilgrimage(&mut client, index, true).await?.line != after.line
    {
        return Err(format!("step=repeat-use observed={repeated:?}").into());
    }
    assert_guidance_reward(&client, 1)?;
    let session = client.join_snapshot().game_session_id;
    logout_once(&mut client, scope.url).await?;
    assert_no_late_inventory(&mut client, &inventory)?;
    drop(client);
    let mut fresh = connect_character(&scope, 0x89, 0).await?;
    if fresh.join_snapshot().game_session_id == session
        || pilgrimage(&mut fresh, index, true).await?.line != after.line
    {
        return Err("step=relog missing durable post-USE quest list".into());
    }
    assert_durable_guidance(&scope).await?;
    assert_guidance_reward(&fresh, 1)?;
    logout_once(&mut fresh, scope.url).await?;

    let outcome = "Committed";
    let session_id = uuid_text(session.as_bytes());
    let expected = format!(
        "session={session_id}\nuse_command={}\nuse_sequence={}\nsnapshot_revision={}\nuse={outcome}\nlist_before={}\nbefore_base={}\nbefore_new={}\nbefore_sequence={}\n\
         list_after={}\nafter_base={}\nafter_new={}\nafter_sequence={}\n",
        used.command_id,
        used.result_server_sequence,
        snapshot.revision,
        line_text(&before.line),
        before.base,
        before.new,
        before.sequence,
        line_text(&after.line),
        after.base,
        after.new,
        after.sequence,
    );
    if before.sequence >= used.result_server_sequence
        || used.result_server_sequence >= after.sequence
    {
        return Err("W15d capture sequence mismatch".into());
    }
    let files = [
        ("w15d-snapshot.bin", snapshot.payload.as_slice()),
        ("w15d-before.bin", before.payload.as_slice()),
        ("w15d-after.bin", after.payload.as_slice()),
        ("w15d-expected.txt", expected.as_bytes()),
    ];
    let mut digests = Vec::with_capacity(files.len());
    for (name, bytes) in files {
        capture(name, bytes)?;
        digests.push(
            Sha256::digest(bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>(),
        );
    }
    let capture_sha256 = digests.join(",");
    Ok(format!(
        "session={session_id} capture_sha256={capture_sha256} use={outcome} before={} after={}",
        line_text(&before.line),
        line_text(&after.line)
    ))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>, world: &BundleWorld) {
    let started = std::time::Instant::now();
    match verdict::indexed_timeout(
        Duration::from_secs(900),
        verdict::observe(journey(clients, world)),
    )
    .await
    {
        Ok(Ok(observed)) => evidence(&format!(
            "e2e_all scenario=W15d.client status=CAPTURED seconds={:.3} evidence={observed}",
            started.elapsed().as_secs_f64()
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=W15d.client status=FAIL evidence={}",
            error.to_string().replace(' ', "_")
        )),
        Err(_) => evidence("e2e_all scenario=W15d.client status=FAIL evidence=timeout"),
    }
}
