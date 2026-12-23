//! W15d client replay capture: the player walks to the Way of the Monk guidance shrine and uses
//! it. The raw quest-journal `List` deltas received before and after the use are written byte
//! for byte with the join snapshot; the consumer is the native quest reducer
//! (`crates/client-runtime/src/features/0016-quest-log/state.rs`, `tests/e2e_w15d.rs`). The
//! shrine callback is one-way: the earlier full row already ran it for this Character, so the
//! use may be refused (`Rejected`, list unchanged) or commit (list changed); the observed outcome
//! is recorded and the list is asserted against it.
use super::*;
use crate::map::view::MapFacts;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::client_runtime::quest_log as journal;
use oteryn_protocol_oteryn::world_object::UseDisposition;

const SHRINE: TilePos = TilePos {
    x: 32454,
    y: 32292,
    floor: -7,
};
const APPEARANCE: u16 = 50242;

fn capture(name: &str, bytes: &[u8]) {
    let Some(root) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return;
    };
    if let Err(error) = std::fs::write(Path::new(&root).join(name), bytes) {
        evidence(&format!(
            "W15D_CLIENT_CAPTURE_WRITE_ERROR file={name} error={error}"
        ));
    }
}

struct Listed {
    base: u64,
    new: u64,
    sequence: u64,
    payload: Vec<u8>,
    entries: Vec<journal::QuestListEntry>,
}

fn list_text(entries: &[journal::QuestListEntry]) -> String {
    entries
        .iter()
        .map(|entry| format!("{}:{}", entry.quest_index, u8::from(entry.completed)))
        .collect::<Vec<_>>()
        .join(";")
}

async fn list(client: &mut DevClientSession) -> TestResult<Listed> {
    let deadline = tokio::time::Instant::now() + Duration::from_millis(1050);
    while tokio::time::Instant::now() < deadline {
        client.service_liveness(Duration::from_millis(50)).await?;
    }
    client.take_events();
    let payload = journal::encode_quest_log_query(&journal::QuestLogQuery::List)
        .map_err(|error| format!("list encode: {error:?}"))?;
    let reply = journal::send(client.session_mut(), &payload).await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("quest list reply={reply:?}").into());
    }
    let delta = client
        .session_mut()
        .read_gated_delta(journal::STATE_DOMAIN_QUEST_LOG, 1)
        .await?;
    let entries = match journal::decode_quest_log(&delta.payload)
        .map_err(|error| format!("quest list decode={error:?}"))?
        .view
    {
        Some(journal::QuestLogView::List(entries)) => entries,
        other => return Err(format!("quest list view={other:?}").into()),
    };
    Ok(Listed {
        base: delta.base_revision,
        new: delta.new_revision,
        sequence: delta.server_sequence,
        payload: delta.payload,
        entries,
    })
}

fn shrine_placement(world: &BundleWorld) -> TestResult<(Vec<u8>, u64)> {
    let tile = world
        .base()
        .tile(SHRINE.x, SHRINE.y, SHRINE.floor)
        .ok_or("authored guidance shrine tile absent")?;
    let ordinal = tile
        .ids()
        .iter()
        .zip(tile.depths())
        .filter(|(_, depth)| **depth == 0)
        .enumerate()
        .find_map(|(ordinal, (id, _))| {
            let ordinal = u8::try_from(ordinal).ok()?;
            world
                .facts()
                .base_entry(SHRINE, ordinal, *id)
                .filter(|facts| facts.appearance_id == APPEARANCE)
                .map(|_| ordinal)
        })
        .ok_or("authored guidance shrine appearance absent")?;
    let key = crate::map::view::placement_key(SHRINE, ordinal).ok_or("shrine placement key")?;
    let mut placement = world.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    Ok((placement, world.facts().object_revision(key)))
}

/// The shrine lies too far from the shared start to walk within the row budget, so the Character
/// starts beside it; `origin` keeps the position to put back.
async fn connect_beside_the_shrine(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    origin: &mut Option<TilePos>,
) -> TestResult<DevClientSession> {
    let beside = super::character_prep::interaction_start(world, SHRINE, 1)
        .ok_or("step=walk no fixture approach to the guidance shrine")?;
    let mut client = connect_world(clients, 0x88).await?;
    let from = tile(client.world_spatial().actor_position)?;
    super::full_row_p05::logout_after_combat(&mut client).await?;
    drop(client);
    super::character_prep::place_released_character(
        clients,
        1,
        "W15d.client",
        beside,
        "guidance-shrine",
    )
    .await?;
    *origin = Some(from);
    connect_world(clients, 0x89).await
}

async fn journey(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    origin: &mut Option<TilePos>,
) -> TestResult<String> {
    let mut client = connect_beside_the_shrine(clients, world, origin).await?;
    let snapshot = client
        .session_mut()
        .gated_snapshot(journal::STATE_DOMAIN_QUEST_LOG)
        .ok_or("step=snapshot quest log snapshot absent")?
        .clone();
    let path = route(world, tile(client.world_spatial().actor_position)?, |at| {
        at.floor == SHRINE.floor
            && at.x.abs_diff(SHRINE.x).max(at.y.abs_diff(SHRINE.y)) <= 1
            && at != SHRINE
    })
    .ok_or("step=walk no player route to the guidance shrine")?;
    walk(&mut client, world, &path).await?;
    let (placement, revision) = shrine_placement(world)?;
    let before = list(&mut client).await?;
    let used = client
        .session_mut()
        .use_object(&placement, revision)
        .await?;
    let outcome = match (used.status, used.disposition) {
        (CommandStatus::Accepted, UseDisposition::Committed) => "Committed",
        (CommandStatus::Rejected, UseDisposition::Rejected) => "Rejected",
        other => return Err(format!("step=use observed={other:?}").into()),
    };
    let after = list(&mut client).await?;
    let changed = after.entries != before.entries;
    if changed != (outcome == "Committed") {
        return Err(format!("step=list use={outcome} list_changed={changed}").into());
    }
    let expected = format!(
        "snapshot_revision={}\nuse={outcome}\nlist_before={}\nbefore_base={}\nbefore_new={}\nbefore_sequence={}\n\
         list_after={}\nafter_base={}\nafter_new={}\nafter_sequence={}\n",
        snapshot.revision,
        list_text(&before.entries),
        before.base,
        before.new,
        before.sequence,
        list_text(&after.entries),
        after.base,
        after.new,
        after.sequence,
    );
    capture("w15d-snapshot.bin", &snapshot.payload);
    capture("w15d-before.bin", &before.payload);
    capture("w15d-after.bin", &after.payload);
    capture("w15d-expected.txt", expected.as_bytes());
    super::full_row_p05::logout_after_combat(&mut client).await?;
    Ok(format!(
        "use={outcome} before={} after={}",
        list_text(&before.entries),
        list_text(&after.entries)
    ))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>, world: &BundleWorld) {
    let mut origin = None;
    let outcome = verdict::indexed_timeout(
        Duration::from_secs(180),
        verdict::observe(journey(clients, world, &mut origin)),
    )
    .await;
    if let Some(at) = origin
        && let Err(error) = super::character_prep::place_released_character(
            clients,
            1,
            "W15d.client",
            at,
            "restore-start",
        )
        .await
    {
        evidence(&format!(
            "ROW_FIXTURE_RESTORE_ERROR row=W15d.client error={error}"
        ));
    }
    match outcome {
        Ok(Ok(observed)) => evidence(&format!(
            "e2e_all scenario=W15d.client status=CAPTURED evidence={observed}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=W15d.client status=FAIL evidence={}",
            error.to_string().replace(' ', "_")
        )),
        Err(_) => evidence("e2e_all scenario=W15d.client status=FAIL evidence=timeout"),
    }
}
