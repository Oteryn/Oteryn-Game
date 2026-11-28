//! Q01 records the real USE exchanges after M09 buys the rod and bait.
use super::*;
use oteryn_dev_client::CharacterInventory;
use oteryn_dev_client::native_session::{GatedCommandResult, Session, SessionStream};
use oteryn_protocol_oteryn::world_object::{
    UseDisposition, WorldObjectTarget, encode_use_item_intent,
};
use serde_json::{Value, json};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

pub(super) const FISHING_CHARACTER: usize = 1;
pub(super) const COIN_CHARACTER: usize = 0;
const CAPABILITIES: &[u32] = &[
    oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
    oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
    oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1,
    oteryn_protocol_oteryn::world_object::CAPABILITY_ITEM_USE_V1,
    oteryn_protocol_oteryn::world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
    oteryn_protocol_oteryn::logout::CAPABILITY_LOGOUT_V1,
    oteryn_protocol_oteryn::capability_tables::CAPABILITY_WORLD_SPATIAL_FIELDS,
    oteryn_protocol_oteryn::coin_conversion::CAPABILITY_COIN_CONVERSION_V1,
];
const FISHING_ATTEMPTS: usize = 128;

type Wire = Arc<Mutex<Vec<u8>>>;

struct Recorded {
    tls: tokio_rustls::client::TlsStream<TcpStream>,
    wire: Wire,
}

impl AsyncRead for Recorded {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let start = buf.filled().len();
        let result = Pin::new(&mut this.tls).poll_read(cx, buf);
        if let Poll::Ready(Ok(())) = result {
            let bytes = &buf.filled()[start..];
            let mut wire = this
                .wire
                .lock()
                .map_err(|_| io::Error::other("Q01 capture lock"))?;
            if wire.len() + bytes.len() > 16 * 1024 * 1024 {
                return Poll::Ready(Err(io::Error::other("Q01 capture limit")));
            }
            wire.extend_from_slice(bytes);
        }
        result
    }
}

impl AsyncWrite for Recorded {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.get_mut().tls).poll_write(cx, buf)
    }
    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().tls).poll_flush(cx)
    }
    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().tls).poll_shutdown(cx)
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn frames(wire: &Wire) -> TestResult<Vec<String>> {
    let raw = std::mem::take(&mut *wire.lock().map_err(|_| "Q01 capture lock")?);
    let mut input = raw.as_slice();
    let mut frames = Vec::new();
    while let Some((prefix, rest)) = input.split_first_chunk::<4>() {
        let length = oteryn_protocol_oteryn::FrameLength::from_prefix(prefix)?.get() as usize;
        let (frame, next) = rest.split_at_checked(length).ok_or("Q01 truncated frame")?;
        frames.push(hex(frame));
        input = next;
    }
    if !input.is_empty() || frames.is_empty() {
        return Err("Q01 missing complete frame batch".into());
    }
    Ok(frames)
}

async fn connect(
    clients: &SeamClients<'_>,
    tag: u8,
    character: usize,
) -> TestResult<(Session<Recorded>, Wire)> {
    let wire = Wire::default();
    let client =
        client_row_i12::connect_for_capture(clients, tag, character, CAPABILITIES, |tls| {
            Recorded {
                tls,
                wire: Arc::clone(&wire),
            }
        })
        .await?;
    if !CAPABILITIES.iter().all(|&id| client.is_selected(id)) {
        return Err(format!(
            "Q01 capture capabilities: {:?}",
            client.selected_capabilities()
        )
        .into());
    }
    Ok((client, wire))
}

pub(super) async fn logout<S: SessionStream>(client: &mut Session<S>) -> TestResult {
    use oteryn_protocol_oteryn::logout::LogoutResult;

    const ATTEMPTS: usize = 4;
    for attempt in 1..=ATTEMPTS {
        let reply = client.logout().await?;
        match (reply.status, reply.result) {
            (_, Some(LogoutResult::Accepted)) => return Ok(()),
            (CommandStatus::Rejected, Some(LogoutResult::Busy)) if attempt < ATTEMPTS => {
                // The logout owner lifts its release fence before the Busy refusal.
                evidence(&format!(
                    "M09_LOGOUT_BUSY retry={}/{ATTEMPTS} command_id={}",
                    attempt + 1,
                    reply.command_id
                ));
            }
            _ => return Err(format!("Q01 logout attempt {attempt}: {reply:?}").into()),
        }
    }
    Err("Q01 logout retry bound exhausted".into())
}

// Only gold is provisioned. The starter backpack must already belong to this
// character, and the node must have released the preceding session.
pub(super) async fn fund(
    clients: &SeamClients<'_>,
    index: &crate::content::item_ref::ItemDefinitionIndex,
    character: usize,
) -> TestResult {
    let mut client = connect_character(clients, 0xb8, character).await?;
    logout(client.session_mut()).await?;
    drop(client);
    wait_character_released(clients, character).await?;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let key = "oteryn:item.tibia.i3031";
    let revision = index.revision(key).ok_or("Q01 gold revision")?;
    let mut tx = db.begin().await?;
    // Bypass mint provenance only for this explicitly permitted gold fixture.
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let result = sqlx::query(
        "WITH bag AS (
            SELECT s.character_id, s.world_id, s.item_instance_id AS parent,
                   COALESCE((SELECT max(e.placement_ordinal) FROM game_item_container_entries e
                             WHERE e.parent_item_instance_id=s.item_instance_id),0) AS last
            FROM game_item_container_slots s WHERE s.character_id=encode($1,'hex')::uuid
        ), stacks AS MATERIALIZED (
            SELECT bag.*, n, uuidv7() AS item FROM bag CROSS JOIN generate_series(1,4) AS n
        ), minted AS (
            INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,
                definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
            SELECT item,world_id,'Item',$2,$3,100,1,uuidv7() FROM stacks RETURNING item_instance_id
        )
        INSERT INTO game_item_container_entries(item_instance_id,world_id,character_id,
            parent_item_instance_id,placement_ordinal,placed_transaction_id)
        SELECT item,world_id,character_id,parent,last+n,uuidv7()
        FROM stacks JOIN minted ON item_instance_id=item",
    )
    .bind(clients.characters[character].as_slice())
    .bind(key)
    .bind(revision)
    .execute(&mut *tx)
    .await?;
    if result.rows_affected() != 4 {
        return Err("Q01 gold fixture requires the production starter backpack".into());
    }
    tx.commit().await?;
    Ok(())
}

pub(super) async fn place_buyer(clients: &SeamClients<'_>, at: TilePos) -> TestResult {
    wait_character_released(clients, FISHING_CHARACTER).await?;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let result = sqlx::query(
        "UPDATE game_character_last_positions
         SET tile_x=$1, tile_y=$2, tile_floor=$3, write_sequence=write_sequence+1
         WHERE character_id=encode($4,'hex')::uuid AND world_id=encode($5,'hex')::uuid",
    )
    .bind(i32::from(at.x))
    .bind(i32::from(at.y))
    .bind(-i16::from(at.floor))
    .bind(clients.characters[FISHING_CHARACTER].as_slice())
    .bind(clients.world.as_slice())
    .execute(&mut db)
    .await?;
    if result.rows_affected() != 1 {
        return Err("Q01 shop fixture requires the released fisher's saved position".into());
    }
    evidence(&format!(
        "FIXTURE_PLACEMENT row=M09.client purpose=buy-tackle tile={at:?}"
    ));
    Ok(())
}

fn inventory(client: &Session<Recorded>) -> TestResult<&CharacterInventory> {
    client
        .inventory()
        .ok_or_else(|| "Q01 missing inventory".into())
}

fn counts<const N: usize>(inventory: &CharacterInventory, refs: [NonZeroU32; N]) -> [u64; N] {
    refs.map(|reference| {
        inventory
            .entries
            .iter()
            .filter(|item| item.item_definition_ref == reference)
            .map(|item| u64::from(item.count.get()))
            .sum()
    })
}

async fn wait_counts<const N: usize>(
    client: &mut Session<Recorded>,
    refs: [NonZeroU32; N],
    expected: [u64; N],
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while counts(inventory(client)?, refs) != expected {
        client
            .wait_for_events(deadline.saturating_duration_since(tokio::time::Instant::now()))
            .await?;
    }
    Ok(())
}

fn disposition(reply: &GatedCommandResult) -> TestResult<UseDisposition> {
    if reply.status != CommandStatus::Accepted {
        return Err(format!(
            "Q01 USE status {:?}, command {}",
            reply.status, reply.command_id
        )
        .into());
    }
    oteryn_protocol_oteryn::world_object::decode_use_result(&reply.payload)
        .map_err(|error| format!("Q01 USE result: {error:?}").into())
}

fn step(wire: &Wire, payload: &[u8], feedback: &str, counts: &[u64]) -> TestResult<Value> {
    Ok(
        json!({"payload":hex(payload), "feedback":feedback, "counts":counts, "frames":frames(wire)?}),
    )
}

async fn committed_receipt(
    clients: &SeamClients<'_>,
    game_session: &[u8; 16],
    command: u64,
) -> TestResult<String> {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let committed: Vec<u8> = sqlx::query_scalar(
        "SELECT uuid_send(transaction_id) FROM game_coin_exchange_receipts
            WHERE game_session_id=encode($1,'hex')::uuid
              AND command_id=$2::text::numeric AND character_id=encode($3,'hex')::uuid
              AND result=1 AND exchange=1 AND amount=1
              AND item_source=(inputs->0->>'item')::uuid AND (inputs->0->>'count')::int=100
              AND outputs->0->>'key'='oteryn:item.tibia.i3035' AND (outputs->0->>'count')::int=1
",
    )
    .bind(game_session.as_slice())
    .bind(command.to_string())
    .bind(clients.characters[COIN_CHARACTER].as_slice())
    .fetch_optional(&mut db)
    .await?
    .ok_or("Q01 expected a committed gold-to-platinum receipt")?;
    Ok(hex(&committed))
}

pub(super) async fn journey(
    row: &mut Row,
    clients: &SeamClients<'_>,
    water: MapObject,
    fishing: [NonZeroU32; 3],
) -> TestResult {
    use oteryn_dev_client::client_runtime::world_interaction::{Target, use_with_payload};

    let (mut client, wire) = connect(clients, 0xba, FISHING_CHARACTER).await?;
    let initial = frames(&wire)?;
    let before = counts(inventory(&client)?, fishing);
    if before[0..2] != [1, 1] {
        return Err(
            format!("Q01 expected one rod and one worm after acquisition: {before:?}").into(),
        );
    }
    let rod = inventory(&client)?
        .entries
        .iter()
        .find(|item| item.item_definition_ref == fishing[0])
        .ok_or("Q01 rod handle")?
        .handle;
    let map = client
        .world_map_snapshot()
        .ok_or("Q01 missing served map")?;
    let water_position = ActorPosition {
        x: i32::from(water.at.x),
        y: i32::from(water.at.y),
        floor: -i16::from(water.at.floor),
    };
    use oteryn_protocol_oteryn::world_map::{MapDefinition, MapOrigin};
    let item = map
        .tiles
        .iter()
        .find(|tile| tile.position == water_position)
        .and_then(|tile| {
            tile.items
                .iter()
                .rev()
                .find(|item| matches!(item.definition, MapDefinition::Item(_)))
        })
        .filter(|item| item.appearance_id == water.appearance)
        .ok_or("Q01 planned water is not the served tile's top selectable item")?;
    let target = match item.origin {
        MapOrigin::Handle(handle) => Target::Item(handle),
        MapOrigin::BaseOrdinal {
            ordinal,
            object_revision,
        } => {
            let key = crate::map::view::placement_key(water.at, ordinal)
                .ok_or("Q01 water placement key")?;
            let mut placement = map.header.bundle_digest.to_vec();
            placement.extend_from_slice(&key.to_be_bytes());
            Target::Object(WorldObjectTarget {
                placement,
                expected_revision: object_revision,
            })
        }
        MapOrigin::DisplayOnly => return Err("Q01 served water is display-only".into()),
    };
    let payload = use_with_payload(rod, &target)?;
    let caught = [1, 0, before[2] + 1];
    let mut steps = Vec::new();
    for attempt in 1..=FISHING_ATTEMPTS {
        let reply = client.world_context_use(&payload).await?;
        match disposition(&reply)? {
            UseDisposition::Committed => {
                wait_counts(&mut client, fishing, caught).await?;
                steps.push(step(&wire, &payload, "Use with: completed", &caught)?);
                row.pass("fishing-replies-and-deltas", (attempt, caught));
                break;
            }
            UseDisposition::NothingToUse if counts(inventory(&client)?, fishing) == before => {
                steps.push(step(
                    &wire,
                    &payload,
                    "Use with: nothing to use here",
                    &before,
                )?);
            }
            other => return Err(format!("Q01 fishing attempt {attempt}: {other:?}").into()),
        }
    }
    if counts(inventory(&client)?, fishing) != caught {
        return Err(
            format!("Q01 fishing exhausted {FISHING_ATTEMPTS} attempts without a catch").into(),
        );
    }
    let reply = client.world_context_use(&payload).await?;
    if disposition(&reply)? != UseDisposition::NothingToUse
        || counts(inventory(&client)?, fishing) != caught
    {
        return Err(
            "Q01 no-bait refusal changed the catch inventory or was not NothingToUse".into(),
        );
    }
    steps.push(step(
        &wire,
        &payload,
        "Use with: nothing to use here",
        &caught,
    )?);
    row.pass("no-bait-refusal", caught);
    let catch_inventory = inventory(&client)?.clone();

    let session = client.join_snapshot().game_session_id;
    logout(&mut client).await?;
    drop(client);
    let (mut fresh, wire) = connect(clients, 0xbb, FISHING_CHARACTER).await?;
    if fresh.join_snapshot().game_session_id == session
        || counts(inventory(&fresh)?, fishing) != caught
    {
        return Err("Q01 fresh admission did not retain the catch inventory".into());
    }
    let fresh_frames = frames(&wire)?;
    logout(&mut fresh).await?;
    if let Some(root) = std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        let root = Path::new(&root);
        let expected = catch_inventory
            .entries
            .iter()
            .map(|item| format!("{} {}\n", item.item_definition_ref, item.count))
            .collect::<String>();
        let legacy =
            oteryn_protocol_oteryn::item_view::encode_character_inventory(&catch_inventory)
                .map_err(|error| format!("Q01 M09 projection: {error:?}"))?;
        fs::write(root.join("m09-inventory.bin"), legacy)?;
        fs::write(root.join("m09-expected.txt"), expected)?;
    }
    write_capture(
        "q01-fishing.json",
        &json!({
            "character_id":hex(&clients.characters[FISHING_CHARACTER]), "initial":initial,
            "fishing":steps, "fishing_refs":fishing,
            "water":[water_position.x,water_position.y,water_position.floor],
            "fresh":fresh_frames,
        }),
    )?;
    row.pass("fresh-inventory", caught);
    Ok(())
}

fn write_capture(name: &str, value: &Value) -> TestResult {
    if let Some(root) = std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        fs::write(Path::new(&root).join(name), serde_json::to_vec(value)?)?;
    }
    Ok(())
}

pub(super) async fn coin_journey(
    row: &mut Row,
    clients: &SeamClients<'_>,
    index: &crate::content::item_ref::ItemDefinitionIndex,
) -> TestResult {
    fund(clients, index, COIN_CHARACTER).await?;
    let (mut client, wire) = connect(clients, 0xbc, COIN_CHARACTER).await?;
    let initial = frames(&wire)?;
    let coins = [
        reference(index, 3031)?,
        reference(index, 3035)?,
        reference(index, 3043)?,
    ];
    let coin_before = counts(inventory(&client)?, coins);
    let source = inventory(&client)?
        .entries
        .iter()
        .find(|item| item.item_definition_ref == coins[0] && item.count.get() == 100)
        .ok_or("Q01 missing full gold stack")?
        .handle;
    let payload = encode_use_item_intent(source);
    let reply = client
        .world_context_use(&payload)
        .await
        .map_err(|error| format!("Q01 plain coin USE before receipt: {error}"))?;
    if disposition(&reply)? != UseDisposition::Committed {
        return Err(format!("Q01 plain conversion refused: {:?}", disposition(&reply)?).into());
    }
    let coin_after = [coin_before[0] - 100, coin_before[1] + 1, coin_before[2]];
    wait_counts(&mut client, coins, coin_after).await?;
    if inventory(&client)?
        .entries
        .iter()
        .any(|item| item.handle == source)
    {
        return Err("Q01 conversion did not retire the selected full gold stack".into());
    }
    let coin_step = step(&wire, &payload, "Use: completed", &coin_after)?;
    let session = client.join_snapshot().game_session_id;
    let receipt = committed_receipt(clients, session.as_bytes(), reply.command_id).await?;
    logout(&mut client).await?;
    drop(client);
    let (mut fresh, wire) = connect(clients, 0xbd, COIN_CHARACTER).await?;
    if fresh.join_snapshot().game_session_id == session
        || counts(inventory(&fresh)?, coins) != coin_after
    {
        return Err("Q01 fresh admission did not retain the converted coins".into());
    }
    let fresh_frames = frames(&wire)?;
    logout(&mut fresh).await?;
    write_capture(
        "q01-coin-conversion.json",
        &json!({
            "character_id":hex(&clients.characters[COIN_CHARACTER]), "initial":initial,
            "coin_refs":coins, "coin_before":coin_before,
            "coin":coin_step, "fresh":fresh_frames,
            "receipt":{"transaction_id":receipt,"command_id":reply.command_id},
        }),
    )?;
    row.pass("coin-conversion-receipt", (coin_before, coin_after));
    Ok(())
}
