//! W11 capture of the live taint projection and typed starter lever refusal.
use super::full_row_w11::{STARTER_TAINTS, command, durable_starter_state, logout};
use super::*;
use oteryn_dev_client::client_runtime::boss_encounter as wire;
use sha2::{Digest, Sha256};

const BOSS: &str = "oteryn:creature.goshnar_s_cruelty";

// Crystal 201189f8, data-global/lib/quests/soul_war.lua:422, first roster slot.
// Global identifies the encounter but does not publish the server-side roster coordinates.
const LEVER_SLOT: TilePos = TilePos {
    x: 33854,
    y: 31854,
    floor: -6,
};

async fn place_starter(clients: &SeamClients<'_>) -> TestResult {
    use sqlx::Connection;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let placed = sqlx::query(
        "UPDATE game_character_last_positions p
         SET tile_x=$3,tile_y=$4,tile_floor=$5,write_sequence=write_sequence+1
         WHERE p.character_id=encode($1,'hex')::uuid AND p.world_id=encode($2,'hex')::uuid
           AND NOT EXISTS (SELECT 1 FROM game_durability_reconnect_sessions s
             WHERE s.character_id=p.character_id AND s.world_id=p.world_id AND s.session_state<>3)",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.world.as_slice())
    .bind(i32::from(LEVER_SLOT.x))
    .bind(i32::from(LEVER_SLOT.y))
    .bind(-i16::from(LEVER_SLOT.floor))
    .execute(&mut db)
    .await?;
    if placed.rows_affected() != 1 {
        return Err("expected one offline Cruelty starter position".into());
    }
    evidence(&format!(
        "FIXTURE_PLACEMENT row=W11.client character={} tile=33854,31854,6 source=Crystal_201189f8",
        uuid_text(&clients.characters[0]),
    ));
    Ok(())
}

async fn cruelty_publication(clients: &SeamClients<'_>) -> TestResult<(i64, i64)> {
    use sqlx::Connection;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    Ok(sqlx::query_as(
        "SELECT count(*), count(*) FILTER (WHERE p.enabled
           AND p.room_template_key='oteryn:room.soul-war-cruelty-source'
           AND p.boss_creature_key=$3 AND p.minimum_level=250
           AND p.lever_positions->0=jsonb_build_object('x',33854,'y',31854,'floor',6)
           AND p.server_artifact_digest=(SELECT a.server_artifact_digest FROM game_content_activations a
             WHERE a.world_id=p.world_id AND a.channel_id=encode($4,'hex')::uuid
             ORDER BY a.activation_sequence DESC LIMIT 1))
         FROM game_boss_room_publications p
         WHERE p.world_id=encode($1,'hex')::uuid AND p.boss_key=$2",
    )
    .bind(clients.world.as_slice())
    .bind("oteryn:boss.goshnar_s_cruelty")
    .bind(BOSS)
    .bind(clients.channel.as_slice())
    .fetch_one(&mut db)
    .await?)
}

fn capture(root: &Path, name: &str, bytes: &[u8]) -> TestResult {
    use std::io::Write as _;

    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(root.join(name))?
        .write_all(bytes)?;
    Ok(())
}

async fn read_taints(client: &mut oteryn_dev_client::DevClientSession) -> TestResult<wire::Taints> {
    let query = wire::query_taints("").ok_or("taint query encoder")?;
    let reply = command(client, query.kind, &query.payload).await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("taint readback status={:?}", reply.status).into());
    }
    wire::decode(&reply.payload)
        .and_then(|snapshot| snapshot.taints)
        .ok_or_else(|| "taint readback missing".into())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let root = std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("W11 capture directory missing")?;
    let root = Path::new(&root);
    let dedicated =
        character_prep::dedicated_character(clients, "NODE_BOOT_W11_CLIENT_ACCOUNT").await?;
    let clients = &dedicated.clients(clients);
    {
        let mut town = connect_character(clients, 0xb6, 0).await?;
        logout(&mut town).await?;
    }
    place_starter(clients).await?;
    let mut client = connect_character(clients, 0x02, 0).await?;
    if tile(client.world_spatial().actor_position)? != LEVER_SLOT {
        return Err("Cruelty starter did not admit on the authored roster slot".into());
    }
    let query = wire::query_taints("").ok_or("taint query encoder")?;
    let durable_before = durable_starter_state(&clients.characters[0]).await?;
    let taints = command(&mut client, query.kind, &query.payload).await?;
    if taints.status != CommandStatus::Accepted {
        return Err(format!("taint query status={:?}", taints.status).into());
    }
    let snapshot = wire::decode(&taints.payload).ok_or("malformed taint snapshot")?;
    let taint = snapshot.taints.ok_or("taint projection absent")?;
    if taint != STARTER_TAINTS {
        return Err(format!("unexpected starter taints: {taint:?}").into());
    }
    let inventory_before = client.inventory().cloned();
    let container_before = client.open_container().cloned();
    let nested_before = client.session_mut().container_views().cloned();
    if cruelty_publication(clients).await? != (0, 0) {
        return Err("Cruelty source publication already present before lever command".into());
    }
    let lever = command(
        &mut client,
        wire::COMMAND_TYPE_BOSS_LEVER,
        &wire::encode_boss_key(BOSS).map_err(|error| format!("boss key: {error:?}"))?,
    )
    .await?;
    let reply = wire::decode_boss_activity_reply(&lever.payload)
        .map_err(|error| format!("lever reply malformed: {error:?} status={:?}", lever.status))?;
    if lever.status != CommandStatus::Rejected
        || reply != wire::BossActivityReply::Refused(wire::BossActivityRefusal::Level)
    {
        return Err(format!("starter lever status={:?} reply={reply:?}", lever.status).into());
    }
    let client_position = client.world_spatial().actor_position;
    if cruelty_publication(clients).await? != (1, 1) || tile(client_position)? != LEVER_SLOT {
        return Err(
            "level refusal lacks the exact new Cruelty source publication and roster slot".into(),
        );
    }
    evidence(&format!(
        "W11_AUTHORED_LEVER session={} command_id={} server_sequence={} source=soul-war-cruelty tile=33854,31854,6",
        uuid_text(client.join_snapshot().game_session_id.as_bytes()),
        lever.command_id,
        lever.server_sequence,
    ));
    if read_taints(&mut client).await? != taint
        || client.inventory() != inventory_before.as_ref()
        || client.open_container() != container_before.as_ref()
        || client.session_mut().container_views() != nested_before.as_ref()
    {
        return Err("typed lever refusal changed starter state".into());
    }
    let original = client.join_snapshot().game_session_id;
    logout(&mut client).await?;
    if client.inventory() != inventory_before.as_ref()
        || client.open_container() != container_before.as_ref()
        || client.session_mut().container_views() != nested_before.as_ref()
    {
        return Err("late inventory or container change through logout".into());
    }
    drop(client);
    let mut fresh = connect_character(clients, 0xb5, 0).await?;
    if fresh.join_snapshot().game_session_id == original || read_taints(&mut fresh).await? != taint
    {
        return Err("W11 refusal taints did not survive fresh admission".into());
    }
    if durable_starter_state(&clients.characters[0]).await? != durable_before {
        return Err("starter quest or inventory rows changed after refused entry".into());
    }
    logout(&mut fresh).await?;

    let session = uuid_text(original.as_bytes());
    let frames = [taints, lever].map(|frame| {
        (
            frame.command_id,
            frame.server_sequence,
            format!("{:?}", frame.status),
            frame.payload,
        )
    });
    let slot = tile(client_position)?;
    let bytes = serde_json::to_vec(&(&session, (slot.x, slot.y, slot.floor), frames))?;
    let digest: String = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    capture(root, "w11-live.json", &bytes)?;
    Ok(format!("session={session} sha256={digest}"))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(Duration::from_secs(120), verdict::observe(journey(clients)))
        .await
    {
        Ok(Ok(observed)) => evidence(&format!(
            "e2e_capture scenario=W11.client status=CAPTURED evidence={observed}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=W11.client status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=W11.client status=FAIL evidence=timeout"),
    }
}
