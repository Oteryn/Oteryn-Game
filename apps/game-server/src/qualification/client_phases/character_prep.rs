//! Disposable character preparation through the node control socket.
//! Seeded rows use the disposable node's root-only control socket and then
//! re-admit to read the durable state through the ordinary player path.
use super::*;

pub(super) fn declare_seeded(row: &str, prerequisites: &str, reason: &str) {
    evidence(&format!(
        "row={row} mode=seeded prerequisites={prerequisites} reason={reason:?}"
    ));
}

/// One part of a long row. A part that fails is printed and its row fails at the end, but the
/// parts that do not need it still run, so one round shows every defect and not only the first.
pub(super) async fn part<T>(
    row: &str,
    name: &str,
    budget_s: u64,
    action: impl Future<Output = TestResult<T>>,
) -> Option<T> {
    let budget = Duration::from_secs(budget_s);
    let error = match verdict::indexed_timeout(budget, verdict::observe(action)).await {
        Ok(Ok(value)) => return Some(value),
        Ok(Err(error)) => error.to_string(),
        Err(_) => format!("deadline exceeded ({budget_s}s)"),
    };
    evidence(&format!("{row}_GAP step={name} observed={error:?}"));
    None
}

pub(super) struct Seeded {
    pub(super) profile: &'static str,
    pub(super) reason: &'static str,
}

pub(super) struct DedicatedCharacter {
    accounts: [String; 1],
    characters: [[u8; 16]; 1],
}

impl DedicatedCharacter {
    pub(super) fn replace_slot(
        &self,
        scope: &SeamClients<'_>,
        index: usize,
    ) -> TestResult<(Vec<String>, Vec<[u8; 16]>)> {
        let mut accounts = scope.accounts.to_vec();
        let mut characters = scope.characters.to_vec();
        *accounts
            .get_mut(index)
            .ok_or("preparation account slot absent")? = self.accounts[0].clone();
        *characters
            .get_mut(index)
            .ok_or("preparation character slot absent")? = self.characters[0];
        Ok((accounts, characters))
    }

    pub(super) fn clients<'a>(&'a self, scope: &SeamClients<'a>) -> SeamClients<'a> {
        SeamClients {
            accounts: &self.accounts,
            characters: &self.characters,
            ..*scope
        }
    }
}

pub(super) async fn dedicated_character(
    scope: &SeamClients<'_>,
    account_env: &str,
) -> TestResult<DedicatedCharacter> {
    dedicated_named_character(scope, account_env, None).await
}

pub(super) async fn dedicated_named_character(
    scope: &SeamClients<'_>,
    account_env: &str,
    name: Option<&str>,
) -> TestResult<DedicatedCharacter> {
    let account = required(account_env)?;
    let account_id = crate::node::uuid_bytes(&account).ok_or("invalid preparation account")?;
    if scope
        .accounts
        .iter()
        .any(|existing| crate::node::uuid_bytes(existing) == Some(account_id))
    {
        return Err("preparation account overlaps a shared fixture".into());
    }
    let mut database = sqlx::PgConnection::connect(scope.url).await?;
    let rows: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT uuid_send(character_id) FROM game_character_roots
         WHERE account_id=$1::uuid AND world_id=encode($2,'hex')::uuid
           AND ($3::text IS NULL OR name=$3) LIMIT 2",
    )
    .bind(&account)
    .bind(scope.world.as_slice())
    .bind(name)
    .fetch_all(&mut database)
    .await?;
    database.close().await?;
    let [row] = rows.as_slice() else {
        return Err("preparation account must have exactly one character in this world".into());
    };
    Ok(DedicatedCharacter {
        accounts: [account],
        characters: [row.as_slice().try_into()?],
    })
}

/// Give the named slots their own untouched bootstrap characters, so that no earlier row's
/// walk, loot or build changes what the row proves.
pub(super) async fn dedicated_slots(
    clients: &SeamClients<'_>,
    slots: &[(usize, &str)],
) -> TestResult<(Vec<String>, Vec<[u8; 16]>)> {
    let mut accounts = clients.accounts.to_vec();
    let mut characters = clients.characters.to_vec();
    for &(index, account_env) in slots {
        let identity = dedicated_character(clients, account_env).await?;
        let replaced = identity.replace_slot(
            &SeamClients {
                accounts: &accounts,
                characters: &characters,
                ..*clients
            },
            index,
        )?;
        (accounts, characters) = replaced;
    }
    Ok((accounts, characters))
}

/// Read the session until `found` names the awaited state, instead of reading it once.
/// `found` also gets the events that arrived since its last call.
pub(super) async fn await_state<T>(
    client: &mut oteryn_dev_client::DevClientSession,
    what: &str,
    mut found: impl FnMut(
        &mut oteryn_dev_client::DevClientSession,
        Vec<oteryn_dev_client::SessionEvent>,
    ) -> Option<T>,
) -> TestResult<T> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let events = client.take_events();
        if let Some(value) = found(client, events) {
            return Ok(value);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("{what} not observed within 5s").into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

/// Whether a refused command met a busy owner, so that nothing happened and it may be sent again:
/// the bare busy payload, or `RefusalDetail::Busy` in detail field 15 (capabilities 66 and 744).
/// The bytes `[8, 10]` are no such answer. They are field 1, the outcome of the command itself:
/// `SpellCastDisposition::Rejected`, `UseDisposition::NoTarget` or `ItemMoveOutcome::SlotMismatch`.
pub(super) fn is_busy_refusal(status: CommandStatus, payload: &[u8]) -> bool {
    use oteryn_protocol_oteryn::refusal_detail::{RefusalDetail, split_command_refusal_detail};
    let busy = status == CommandStatus::Rejected
        && (payload == oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL
            || matches!(
                split_command_refusal_detail(payload),
                Ok((_, Some(RefusalDetail::Busy)))
            ));
    note_busy_answer(busy);
    busy
}

/// Busy answers since the last row verdict: how many, the longest time that they went on without
/// another answer between them, and since when they go on now.
static BUSY_ANSWERS: std::sync::Mutex<(u64, Duration, Option<tokio::time::Instant>)> =
    std::sync::Mutex::new((0, Duration::ZERO, None));

/// Records whether one command met a busy server. `is_busy_refusal` calls it for every reply
/// that it judges; a caller that sees the emptied typed reply calls it itself.
pub(super) fn note_busy_answer(busy: bool) {
    let mut answers = BUSY_ANSWERS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(since) = answers.2 {
        answers.1 = answers.1.max(since.elapsed());
    }
    if busy {
        answers.0 += 1;
        answers.2.get_or_insert_with(tokio::time::Instant::now);
    } else {
        answers.2 = None;
    }
}

/// The busy answers for the verdict of the row that ends here; the next row starts from zero.
pub(in crate::qualification) fn take_busy_answers() -> (u64, Duration) {
    let mut answers = BUSY_ANSWERS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (resends, longest, _) = std::mem::replace(&mut *answers, (0, Duration::ZERO, None));
    (resends, longest)
}

/// The client session empties the body of a busy reply (session `gated_command.rs`), so a row
/// that reads only the typed reply takes a busy owner for a plain refusal. Busy changed nothing:
/// the same command is sent again, within the bound that fixture logout gives a Busy reply. A
/// server that stays busy is an error, so no row can take it for the refusal that it expects;
/// any other reply comes back as it came.
pub(in crate::qualification) trait SettledReply {
    async fn settled_reply(
        &mut self,
        capability: u32,
        command_type: u32,
        payload: &[u8],
    ) -> Result<
        oteryn_dev_client::native_session::GatedCommandResult,
        oteryn_dev_client::native_session::SessionError,
    >;
}

impl<S: oteryn_dev_client::native_session::SessionStream> SettledReply
    for oteryn_dev_client::native_session::Session<S>
{
    async fn settled_reply(
        &mut self,
        capability: u32,
        command_type: u32,
        payload: &[u8],
    ) -> Result<
        oteryn_dev_client::native_session::GatedCommandResult,
        oteryn_dev_client::native_session::SessionError,
    > {
        let sent = tokio::time::Instant::now();
        loop {
            let (reply, frame) = self
                .gated_command_with_frame(capability, command_type, payload)
                .await?;
            let (_, raw) =
                oteryn_dev_client::native_session::GatedCommandResult::decode_wire_frame(&frame)?;
            if !is_busy_refusal(raw.status, &raw.payload) {
                return Ok(reply);
            }
            evidence(&format!(
                "COMMAND busy type={command_type} after_ms={}",
                sent.elapsed().as_millis()
            ));
            if sent.elapsed() >= Duration::from_secs(15) {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    format!("command type {command_type} still answered busy after 15 s"),
                )
                .into());
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }
}

/// The id of the command sent last. A busy reply uses up its id, so the reply of
/// `settled_reply` belongs to this id and not to the one that was free before the call.
pub(super) fn last_command_id<S: oteryn_dev_client::native_session::SessionStream>(
    client: &oteryn_dev_client::native_session::Session<S>,
) -> u64 {
    client.next_command_id().saturating_sub(1)
}

/// The same bound for the raw reply of one command; see `SettledReply`.
pub(super) async fn command_unless_busy(
    client: &mut oteryn_dev_client::DevClientSession,
    capability: u32,
    command_type: u32,
    payload: &[u8],
) -> TestResult<oteryn_dev_client::native_session::GatedCommandResult> {
    Ok(client
        .session_mut()
        .settled_reply(capability, command_type, payload)
        .await?)
}

/// One item move with its raw reply payload and the time the answer took. The typed outcome
/// folds a busy refusal into Rejected (session_commands.rs, `exchange_move`), so the raw reply
/// tells them apart. Busy moved nothing: the same move is sent again.
pub(in crate::qualification) async fn move_item_unless_busy(
    client: &mut oteryn_dev_client::DevClientSession,
    intent: &oteryn_protocol_oteryn::item_view::ItemMoveIntent,
) -> TestResult<(oteryn_dev_client::ItemMoveOutcomeResult, Vec<u8>, u128)> {
    let until = tokio::time::Instant::now() + Duration::from_secs(15);
    loop {
        let sent = tokio::time::Instant::now();
        client.session_mut().capture_command_result();
        let moved = client.move_item(intent).await?;
        let frame = client
            .session_mut()
            .take_command_result_capture()
            .ok_or("item move result frame was not retained")?;
        let (_, reply) =
            oteryn_dev_client::native_session::GatedCommandResult::decode_wire_frame(&frame)?;
        if is_busy_refusal(reply.status, &reply.payload) && tokio::time::Instant::now() < until {
            evidence(&format!(
                "ITEM_MOVE busy source={:?}, sent again",
                intent.source
            ));
            client.service_liveness(Duration::from_millis(250)).await?;
            continue;
        }
        return Ok((moved, reply.payload, sent.elapsed().as_millis()));
    }
}

/// The equipment toggle, repeated on a busy reply in the same way.
pub(super) async fn equip_unless_busy(
    client: &mut oteryn_dev_client::DevClientSession,
    definition: std::num::NonZeroU32,
) -> TestResult<(oteryn_dev_client::ItemMoveOutcomeResult, Vec<u8>, u128)> {
    let until = tokio::time::Instant::now() + Duration::from_secs(15);
    loop {
        let sent = tokio::time::Instant::now();
        client.session_mut().capture_command_result();
        let moved = client
            .session_mut()
            .equip_item_definition(definition)
            .await?;
        let frame = client
            .session_mut()
            .take_command_result_capture()
            .ok_or("equip result frame was not retained")?;
        let (_, reply) =
            oteryn_dev_client::native_session::GatedCommandResult::decode_wire_frame(&frame)?;
        if is_busy_refusal(reply.status, &reply.payload) && tokio::time::Instant::now() < until {
            evidence(&format!("EQUIP busy definition={definition}, sent again"));
            client.service_liveness(Duration::from_millis(250)).await?;
            continue;
        }
        return Ok((moved, reply.payload, sent.elapsed().as_millis()));
    }
}

/// USE one carried item. A busy refusal changed nothing, so the same USE is sent again within
/// `limit`. Any other answer, a typed `Rejected` included, is returned as it came, with the
/// moment its own USE was sent.
pub(super) async fn use_item_unless_busy(
    client: &mut oteryn_dev_client::DevClientSession,
    handle: oteryn_protocol_oteryn::item_view::ItemHandle,
    limit: Duration,
) -> TestResult<(
    oteryn_dev_client::native_session::GatedCommandResult,
    oteryn_protocol_oteryn::world_object::UseDisposition,
    tokio::time::Instant,
)> {
    use oteryn_protocol_oteryn::world_object;
    let payload = world_object::encode_use_item_intent(handle);
    let deadline = tokio::time::Instant::now() + limit;
    loop {
        let sent = tokio::time::Instant::now();
        let reply = client.session_mut().world_context_use(&payload).await?;
        let busy = is_busy_refusal(reply.status, &reply.payload);
        if busy && tokio::time::Instant::now() < deadline {
            evidence(&format!("ITEM_USE busy handle={handle}, sent again"));
            client.service_liveness(Duration::from_millis(50)).await?;
            continue;
        }
        if busy || (reply.status == CommandStatus::Rejected && reply.payload.is_empty()) {
            return Ok((reply, world_object::UseDisposition::Rejected, sent));
        }
        let disposition = client
            .session_mut()
            .decode_use_receipt(&reply.payload)
            .map_err(|error| format!("item use result: {error:?} reply={reply:?}"))?
            .disposition;
        return Ok((reply, disposition, sent));
    }
}

/// The revision that the player's map shows for the authored object behind a placement key.
pub(super) fn published_revision(
    client: &mut oteryn_dev_client::DevClientSession,
    placement: &[u8],
) -> TestResult<u64> {
    use oteryn_protocol_oteryn::world_map::MapOrigin;
    let (at, wanted) = placement
        .last_chunk::<8>()
        .and_then(|key| crate::map::view::placement_of(u64::from_be_bytes(*key)))
        .ok_or("placement without a map key")?;
    let map = client
        .session_mut()
        .world_map_snapshot()
        .ok_or("no live map")?;
    map.tiles
        .iter()
        .find(|shown| tile(shown.position).ok() == Some(at))
        .and_then(|shown| {
            shown.items.iter().find_map(|item| match item.origin {
                MapOrigin::BaseOrdinal {
                    ordinal,
                    object_revision,
                } if ordinal == wanted => Some(object_revision),
                _ => None,
            })
        })
        .ok_or_else(|| format!("the map shows no object {wanted} at {at:?}").into())
}

/// Send one encoded USE. A busy refusal changed nothing, so the same USE is sent again for up to
/// 15 seconds. Any other answer is returned as it came.
pub(super) async fn use_payload_unless_busy(
    client: &mut oteryn_dev_client::DevClientSession,
    payload: &[u8],
) -> TestResult<oteryn_dev_client::native_session::GatedCommandResult> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    loop {
        let reply = client.session_mut().world_context_use(payload).await?;
        if !is_busy_refusal(reply.status, &reply.payload) || tokio::time::Instant::now() >= deadline
        {
            return Ok(reply);
        }
        evidence("ITEM_USE busy, sent again");
        client.service_liveness(Duration::from_millis(100)).await?;
    }
}

pub(super) async fn grant_item(
    client: &oteryn_dev_client::DevClientSession,
    id: u32,
    count: u32,
) -> TestResult {
    grant_items(client, &[(id, count)]).await
}

pub(super) async fn grant_items(
    client: &oteryn_dev_client::DevClientSession,
    items: &[(u32, u32)],
) -> TestResult {
    grant_items_at("NODE_BOOT_CONTROL_SOCKET", client, items).await
}

/// The same grant through the node that serves the character's own World.
pub(super) async fn grant_items_at(
    socket_env: &str,
    client: &oteryn_dev_client::DevClientSession,
    items: &[(u32, u32)],
) -> TestResult {
    let mut items = items.to_vec();
    items.sort_unstable_by_key(|&(id, _)| id);
    let selections = items
        .into_iter()
        .map(|(id, count)| format!("{id}:{count}"))
        .collect::<Vec<_>>()
        .join(",");
    request_fixture_control_at(
        socket_env,
        uuid_text(client.join_snapshot().game_session_id.as_bytes()),
        "--items",
        selections,
    )
    .await
    .map_err(|error| {
        // The shard log redaction drops every line containing "grant", the verdict line
        // included, so the failure carries only the node client's last stderr line.
        let last = error.rsplit(" | ").find(|line| !line.trim().is_empty());
        format!("backpack fixture items: {}", last.unwrap_or(&error))
    })?;
    Ok(())
}

/// Give a disposable character a numbered key for a live USE-WITH check. The
/// control grant mints the item, then the released-character fixture attaches
/// its number. This setup exercises door use independently of key acquisition.
pub(super) async fn seed_numbered_key(
    clients: &SeamClients<'_>,
    index: usize,
    client: &mut oteryn_dev_client::DevClientSession,
    item_id: u32,
    number: u16,
) -> TestResult {
    grant_item(client, item_id, 1).await?;
    harness_support::seed_logout(client).await?;
    wait_character_released(clients, index).await?;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let mut tx = db.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let attached = sqlx::query(
        "INSERT INTO game_item_keys (item_instance_id, key_number, minted_transaction_id)
         SELECT i.item_instance_id, $4, i.minted_transaction_id
           FROM game_item_container_slots s
           JOIN game_item_container_entries e ON e.parent_item_instance_id=s.item_instance_id
           JOIN game_item_instances i ON i.item_instance_id=e.item_instance_id
          WHERE s.character_id=encode($1,'hex')::uuid AND s.world_id=encode($2,'hex')::uuid
            AND i.definition_production_key=$3 AND i.lifecycle=1 AND i.quantity=1",
    )
    .bind(clients.characters[index].as_slice())
    .bind(clients.world.as_slice())
    .bind(format!("oteryn:item.tibia.i{item_id}"))
    .bind(i32::from(number))
    .execute(&mut *tx)
    .await?;
    if attached.rows_affected() != 1 {
        return Err(format!(
            "numbered key fixture expected one backpack item, found {}",
            attached.rows_affected()
        )
        .into());
    }
    tx.commit().await?;
    Ok(())
}

/// Give the named backpack Items of a logged-out character a forge tier. No control command
/// grants one, and the ordinary forge route costs more than any row budget.
pub(super) async fn seed_released_tier(
    clients: &SeamClients<'_>,
    index: usize,
    ids: &[u32],
    tier: i16,
) -> TestResult {
    wait_character_released(clients, index).await?;
    let keys: Vec<_> = ids
        .iter()
        .map(|id| format!("oteryn:item.tibia.i{id}"))
        .collect();
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let mut tx = database.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let seeded = sqlx::query(
        "INSERT INTO game_item_tiers(item_instance_id,tier)
         SELECT i.item_instance_id,$4 FROM game_item_container_slots s
         JOIN game_item_container_entries e ON e.parent_item_instance_id=s.item_instance_id
         JOIN game_item_instances i ON i.item_instance_id=e.item_instance_id
         WHERE s.character_id=encode($1,'hex')::uuid AND s.world_id=encode($2,'hex')::uuid
           AND i.definition_production_key=ANY($3)",
    )
    .bind(clients.characters[index].as_slice())
    .bind(clients.world.as_slice())
    .bind(&keys)
    .bind(tier)
    .execute(&mut *tx)
    .await?;
    if seeded.rows_affected() != u64::try_from(ids.len())? {
        return Err(format!("forge tier seeded on {} of {ids:?}", seeded.rows_affected()).into());
    }
    tx.commit().await?;
    database.close().await?;
    Ok(())
}

/// Give one Item in the backpack of a released character a fresh Powerful Strike (Critical Hit)
/// imbuement, as [`seed_released_tier`] does for a forge tier. The caller declares it.
pub(super) async fn seed_released_strike(
    clients: &SeamClients<'_>,
    index: usize,
    id: u32,
) -> TestResult {
    wait_character_released(clients, index).await?;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let mut tx = database.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let seeded = sqlx::query(
        "INSERT INTO game_item_imbuements(item_instance_id,slot,category,imbuement_key,
             imbuement_revision,tier,remaining_ms,applying_occurrence_id,applying_transaction_id)
         SELECT i.item_instance_id,0,0,'oteryn:imbuement.strike',$4,3,72000000,
             game_character_uuid_v7(),game_character_uuid_v7()
         FROM game_item_container_slots s
         JOIN game_item_container_entries e ON e.parent_item_instance_id=s.item_instance_id
         JOIN game_item_instances i ON i.item_instance_id=e.item_instance_id
         WHERE s.character_id=encode($1,'hex')::uuid AND s.world_id=encode($2,'hex')::uuid
           AND i.definition_production_key=$3",
    )
    .bind(clients.characters[index].as_slice())
    .bind(clients.world.as_slice())
    .bind(format!("oteryn:item.tibia.i{id}"))
    .bind(oteryn_gameplay_items::imbuement::IMBUEMENT_CATALOGUE_REVISION)
    .execute(&mut *tx)
    .await?;
    if seeded.rows_affected() != 1 {
        return Err(format!("strike seeded on {} of item {id}", seeded.rows_affected()).into());
    }
    tx.commit().await?;
    database.close().await?;
    Ok(())
}

/// Grant declared Items to the row character, then re-admit it so that the served snapshot
/// carries them.
pub(super) async fn connect_world_with_items(
    clients: &SeamClients<'_>,
    tag: u8,
    items: &[(u32, u32)],
) -> TestResult<oteryn_dev_client::DevClientSession> {
    let mut seed = connect_world(clients, tag).await?;
    grant_items(&seed, items).await?;
    harness_support::seed_logout(&mut seed).await?;
    drop(seed);
    connect_world(clients, tag).await
}

pub(super) async fn grant_premium(client: &oteryn_dev_client::DevClientSession) -> TestResult {
    request_fixture_control(
        uuid_text(client.join_snapshot().game_session_id.as_bytes()),
        "--profile",
        "premium".to_owned(),
    )
    .await?;
    Ok(())
}

/// Give one unused character its level and vocation build, then release it.
pub(super) async fn prepare_build(
    clients: &SeamClients<'_>,
    index: usize,
    level: u32,
    profile: &'static str,
) -> TestResult {
    let client = connect_character(clients, 0x9e, index).await?;
    let mut client =
        provisioning::provision_profile(client, clients, index, level, profile).await?;
    let (result, detail, _, _) = fixture_logout_retrying_busy(&mut client).await?;
    if result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("{profile} fixture logout refused: {detail}").into());
    }
    drop(client);
    wait_character_released(clients, index).await
}

pub(super) async fn place_released_character(
    clients: &SeamClients<'_>,
    index: usize,
    row: &str,
    at: TilePos,
    purpose: &str,
) -> TestResult {
    wait_character_released(clients, index).await?;
    // A character that has never played has no saved position. One login and logout writes it.
    let saved = async {
        let mut db = sqlx::PgConnection::connect(clients.url).await?;
        sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM game_character_last_positions
             WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid)",
        )
        .bind(clients.characters[index].as_slice())
        .bind(clients.world.as_slice())
        .fetch_one(&mut db)
        .await
    };
    if !within_fixture_database(&format!("{row} position read"), saved).await?? {
        let mut first = connect_character(clients, 0xd6, index).await?;
        harness_support::seed_logout(&mut first).await?;
        drop(first);
        wait_character_released(clients, index).await?;
    }
    write_released_position(clients, index, row, at, purpose).await
}

async fn has_saved_position(clients: &SeamClients<'_>, index: usize) -> TestResult<bool> {
    let read = async {
        let mut db = sqlx::PgConnection::connect(clients.url).await?;
        sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM game_character_last_positions
             WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid)",
        )
        .bind(clients.characters[index].as_slice())
        .bind(clients.world.as_slice())
        .fetch_one(&mut db)
        .await
    };
    Ok(within_fixture_database("saved position read", read).await??)
}

async fn write_released_position(
    clients: &SeamClients<'_>,
    index: usize,
    row: &str,
    at: TilePos,
    purpose: &str,
) -> TestResult {
    let write = async {
        let mut db = sqlx::PgConnection::connect(clients.url).await?;
        sqlx::query(
            "UPDATE game_character_last_positions
         SET tile_x=$1, tile_y=$2, tile_floor=$3, write_sequence=write_sequence+1
         WHERE character_id=encode($4,'hex')::uuid AND world_id=encode($5,'hex')::uuid",
        )
        .bind(i32::from(at.x))
        .bind(i32::from(at.y))
        .bind(-i16::from(at.floor))
        .bind(clients.characters[index].as_slice())
        .bind(clients.world.as_slice())
        .execute(&mut db)
        .await
    };
    let updated = within_fixture_database(&format!("{row} position write"), write).await??;
    if updated.rows_affected() != 1 {
        return Err(
            format!("{row} fixture needs a saved position for the released character").into(),
        );
    }
    evidence(&format!(
        "FIXTURE_PLACEMENT row={row} purpose={purpose} tile={at:?}"
    ));
    Ok(())
}

/// The temple where this character respawns: that of its stored home town, or of the world's
/// default town while none is stored.
pub(super) async fn home_temple(
    clients: &SeamClients<'_>,
    index: usize,
    world: &BundleWorld,
) -> TestResult<TilePos> {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let stored: Option<i32> = sqlx::query_scalar(
        "SELECT town_id FROM game_character_home_towns WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(clients.characters[index].as_slice())
    .fetch_optional(&mut db)
    .await?;
    db.close().await?;
    let towns = &world.base().subareas;
    let temple = match stored {
        Some(id) => Some(u32::try_from(id)?),
        None => towns.default_town,
    }
    .and_then(|id| towns.town(id))
    .and_then(|town| town.temple)
    .ok_or("the character's home town has no compiled temple")?;
    Ok(TilePos {
        x: temple.x,
        y: temple.y,
        floor: temple.floor,
    })
}

/// Set one quest track of a released character. Rows declare it as seeded and never use it for
/// the state they are to prove.
pub(super) async fn seed_quest_track(
    clients: &SeamClients<'_>,
    index: usize,
    quest: &str,
    track: &str,
    value: i64,
) -> TestResult {
    wait_character_released(clients, index).await?;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let mut tx = db.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    quest_sweep::write_track(
        &mut tx,
        &clients.characters[index],
        &quest_sweep::SeedRow {
            quest: quest.to_owned(),
            track: track.to_owned(),
            value,
        },
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Mark a quest of a released character as completed. The same rules as for `seed_quest_track`.
pub(super) async fn seed_quest_completed(
    clients: &SeamClients<'_>,
    index: usize,
    quest: &str,
) -> TestResult {
    wait_character_released(clients, index).await?;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let mut tx = db.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let written = sqlx::query(
        "INSERT INTO game_character_quest_states
         (character_id,quest_key,pinned_content_revision,definition_hash,
          started_character_revision,completed_character_revision,committed_character_revision)
         SELECT character_id,$2,'node-boot-fixture',sha256(convert_to($2,'UTF8')),
                character_revision,character_revision,character_revision
         FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid
         ON CONFLICT(character_id,quest_key) DO UPDATE SET
           completed_character_revision=EXCLUDED.completed_character_revision,
           committed_character_revision=EXCLUDED.committed_character_revision",
    )
    .bind(clients.characters[index].as_slice())
    .bind(quest)
    .execute(&mut *tx)
    .await?;
    if written.rows_affected() != 1 {
        return Err(format!("completed quest fixture {quest} was not written").into());
    }
    tx.commit().await?;
    Ok(())
}

pub(super) fn nearby_start(
    world: &BundleWorld,
    target: TilePos,
    matches: impl Fn(TilePos) -> bool,
) -> Option<TilePos> {
    for radius in (1_i16..=4).rev() {
        for (dx, dy) in (-radius..=radius).flat_map(|dx| (-radius..=radius).map(move |dy| (dx, dy)))
        {
            if dx.abs().max(dy.abs()) != radius {
                continue;
            }
            let Some((x, y)) = target
                .x
                .checked_add_signed(dx)
                .zip(target.y.checked_add_signed(dy))
            else {
                continue;
            };
            let at = TilePos {
                x,
                y,
                floor: target.floor,
            };
            if world.enterable(at) && matches(at) {
                return Some(at);
            }
        }
    }
    None
}

// Start on a real, walkable tile with at least one STEP before the goal.
pub(super) fn placement_start(
    world: &BundleWorld,
    target: TilePos,
    goal: impl Fn(TilePos) -> bool,
) -> Option<TilePos> {
    nearby_start(world, target, |at| {
        !goal(at) && route(world, at, &goal).is_some()
    })
}

pub(super) fn interaction_start(
    world: &BundleWorld,
    target: TilePos,
    range: u16,
) -> Option<TilePos> {
    placement_start(world, target, |at| {
        at.floor == target.floor
            && (1..=range).contains(&at.x.abs_diff(target.x).max(at.y.abs_diff(target.y)))
    })
}

pub(super) fn npc_fixture_tile(
    world: &BundleWorld,
    npc: &oteryn_world_bundle::npc::Npc,
) -> Option<TilePos> {
    // An NPC in a room no wider than the talking range has no walkable tile outside that range:
    // the start then lies inside it, still with a way that leads closer to the NPC.
    [3, 2, 1].into_iter().find_map(|range| {
        npc.placements.iter().find_map(|p| {
            interaction_start(
                world,
                TilePos {
                    x: p.x,
                    y: p.y,
                    floor: p.floor,
                },
                range,
            )
        })
    })
}

pub(super) struct PositionFixture {
    row: &'static str,
    index: usize,
    origin: Option<TilePos>,
}

impl PositionFixture {
    pub(super) const fn new(row: &'static str, index: usize) -> Self {
        Self {
            row,
            index,
            origin: None,
        }
    }

    pub(super) async fn relocate(
        &mut self,
        clients: &SeamClients<'_>,
        client: &mut oteryn_dev_client::DevClientSession,
        at: TilePos,
        purpose: &str,
    ) -> TestResult {
        let origin = tile(client.world_spatial().actor_position)?;
        full_e2ef5::player_logout(client).await?;
        self.origin.get_or_insert(origin);
        place_released_character(clients, self.index, self.row, at, purpose).await?;
        *client = connect_character(clients, 0xd5, self.index).await?;
        let admitted = tile(client.world_spatial().actor_position)?;
        let near = |one: TilePos, other: TilePos| {
            one.floor == other.floor && one.x.abs_diff(other.x).max(one.y.abs_diff(other.y)) <= 1
        };
        // The server admits a character beside its saved tile when a creature stands there.
        let taken = near(admitted, at)
            && client.world_entities().is_some_and(|entities| {
                entities
                    .others()
                    .any(|entry| tile(entry.position).is_ok_and(|held| near(held, at)))
            });
        if admitted != at && !taken {
            return Err(format!(
                "{} admission did not restore fixture tile {at:?}, admitted at {admitted:?}",
                self.row
            )
            .into());
        }
        Ok(())
    }

    async fn restore(&mut self, clients: &SeamClients<'_>) -> TestResult {
        let Some(at) = self.origin.take() else {
            return Ok(());
        };
        pending_origins()
            .entry(character_release_need(clients, self.index))
            .or_insert((self.row, at));
        wait_character_released(clients, self.index).await
    }
}

/// Origins of fixtures whose row could not put them back, because the character was still held.
/// The next observed release restores them, so no later row starts from the relocated tile.
fn pending_origins()
-> std::sync::MutexGuard<'static, BTreeMap<verdict::Need, (&'static str, TilePos)>> {
    static PENDING: std::sync::Mutex<BTreeMap<verdict::Need, (&'static str, TilePos)>> =
        std::sync::Mutex::new(BTreeMap::new());
    PENDING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Owe a character that is still held the town start, over any earlier origin.
pub(super) fn owe_town_start(clients: &SeamClients<'_>, index: usize) {
    pending_origins().insert(
        character_release_need(clients, index),
        ("shared-start", TOWN),
    );
}

/// Runs after every observed release. The origin stays pending until its write succeeded.
pub(super) async fn restore_pending_origin(clients: &SeamClients<'_>, index: usize) -> TestResult {
    let need = character_release_need(clients, index);
    let Some((row, at)) = pending_origins().get(&need).copied() else {
        return Ok(());
    };
    // A character that never left its first position has no saved one to move.
    if has_saved_position(clients, index).await? {
        write_released_position(clients, index, row, at, "restore-start").await?;
    } else {
        evidence(&format!(
            "FIXTURE_PLACEMENT row={row} purpose=restore-start saved=none"
        ));
    }
    pending_origins().remove(&need);
    Ok(())
}

/// Reuse the saved-position fixture for journeys that need a distant production NPC.
pub(super) async fn from_npc_fixture<T>(
    clients: &SeamClients<'_>,
    fixture: &mut PositionFixture,
    key: &str,
    budget: Duration,
    run: impl AsyncFnOnce(oteryn_dev_client::DevClientSession) -> TestResult<T>,
) -> TestResult<T> {
    let row = fixture.row;
    let index = fixture.index;
    let outcome = verdict::indexed_timeout(budget, async {
        let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
        let metadata = crate::qualification::client_world::served_walk(&bytes)?;
        let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
        let world = load_world(
            bytes,
            &pin,
            WorldId::decode(&clients.world)?,
            ChannelId::decode(&clients.channel)?,
        )?;
        let npc = metadata
            .npcs
            .npcs
            .iter()
            .find(|npc| npc.key == key)
            .ok_or_else(|| format!("{row} fixture NPC {key} missing from compiled bundle"))?;
        let at = npc_fixture_tile(world, npc).ok_or_else(|| {
            format!("{row} fixture has no walkable start outside speech range of {key}")
        })?;
        let mut client = connect_character(clients, 0xd5, index).await?;
        fixture.relocate(clients, &mut client, at, key).await?;
        run(client).await
    })
    .await;
    let restored = fixture.restore(clients).await;
    journey_error_first(
        row,
        outcome.unwrap_or_else(|elapsed| Err(elapsed.into())),
        restored,
    )
}

/// A failed restore fails the row, but never replaces the journey's own error.
fn journey_error_first<T>(
    row: &str,
    outcome: TestResult<T>,
    restored: TestResult,
) -> TestResult<T> {
    match (outcome, restored) {
        (Ok(value), Ok(())) => Ok(value),
        (Ok(_), Err(error)) => Err(error),
        (Err(error), Ok(())) => Err(error),
        (Err(error), Err(restore)) => {
            evidence(&format!(
                "FIXTURE_PLACEMENT row={row} purpose=restore-start error={restore}"
            ));
            Err(error)
        }
    }
}

/// Keep the restored position outside the watchdog's cancellation boundary but
/// inside the row, so a failed restore fails this row only.
pub(super) async fn indexed_with_position_restore(
    row: &'static str,
    clients: &SeamClients<'_>,
    index: usize,
    run: impl AsyncFnOnce(&mut PositionFixture),
) {
    let fixture = PositionFixture {
        row,
        index,
        origin: None,
    };
    verdict::indexed_with_cleanup(
        row,
        fixture,
        async |fixture| {
            run(fixture).await;
            release_row_characters(clients).await
        },
        async |fixture| {
            let restored = fixture.restore(clients).await;
            // Town is the last write for the shared pair, after the row's own restore.
            reset_shared_row_characters(clients).await;
            restored
        },
    )
    .await;
}

/// Run a row that changes its character for good (level, home town, boss cooldown) as a
/// dedicated bootstrap character in slot 1, so the shared character keeps its state.
/// No other row uses that character, so its position is not restored: a restore that a
/// lingering session refuses would stop every later row.
pub(super) async fn indexed_with_dedicated_character(
    row: &'static str,
    clients: &SeamClients<'_>,
    account_env: &str,
    run: impl AsyncFnOnce(&SeamClients<'_>, &mut PositionFixture),
) {
    let slots = match dedicated_character(clients, account_env).await {
        Ok(identity) => identity.replace_slot(clients, 1),
        Err(error) => Err(error),
    };
    let (accounts, characters) = match slots {
        Ok(slots) => slots,
        Err(error) => {
            verdict::indexed(row, async { Err(error) }).await;
            return;
        }
    };
    let scoped = SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let mut fixture = PositionFixture {
        row,
        index: 1,
        origin: None,
    };
    verdict::indexed(row, async {
        run(&scoped, &mut fixture).await;
        release_row_characters(&scoped).await
    })
    .await;
}

pub(super) fn spawn_start(
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    key: &str,
    eligible: impl Fn(TilePos) -> bool,
) -> Option<TilePos> {
    let creature = spawns.creatures.iter().position(|entry| entry.key == key)?;
    spawns
        .sources
        .iter()
        .flat_map(|source| {
            source
                .points
                .iter()
                .filter(|point| point.creature as usize == creature)
                .map(|point| TilePos {
                    x: point.x,
                    y: point.y,
                    floor: source.floor,
                })
        })
        .filter(|spawn| eligible(*spawn))
        .find_map(|spawn| {
            character_prep::placement_start(world, spawn, |at| {
                at.floor == spawn.floor
                    && at.x.abs_diff(spawn.x).max(at.y.abs_diff(spawn.y)) == 1
                    && world
                        .base()
                        .tile(at.x, at.y, at.floor)
                        .is_some_and(|tile| !tile.protection_zone())
            })
        })
}

pub(super) fn item_id(key: &str) -> TestResult<u32> {
    Ok(key
        .strip_prefix("oteryn:item.tibia.i")
        .ok_or("seeded item has no numeric Tibia id")?
        .parse()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_two_busy_forms_are_a_busy_refusal() {
        let refused = |payload: &[u8]| is_busy_refusal(CommandStatus::Rejected, payload);
        assert!(refused(oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL));
        assert!(refused(&[0x78, 10]));
        assert!(refused(&[8, 6, 0x78, 10]));
        assert!(!refused(&[8, 10]));
        assert!(!refused(&[8, 6, 0x78, 9]));
        assert!(!refused(&[]));
        assert!(!is_busy_refusal(CommandStatus::Accepted, &[0x78, 10]));
    }

    #[test]
    fn a_failed_restore_fails_the_row_without_hiding_the_journey_error() {
        let text = |result: TestResult| result.map_err(|error| error.to_string());
        let first = |outcome, restored| text(journey_error_first("W23.full", outcome, restored));
        assert_eq!(first(Ok(()), Ok(())), Ok(()));
        assert_eq!(
            first(Ok(()), Err("restore".into())),
            Err("restore".to_owned())
        );
        assert_eq!(
            first(Err("journey".into()), Ok(())),
            Err("journey".to_owned())
        );
        assert_eq!(
            first(Err("journey".into()), Err("restore".into())),
            Err("journey".to_owned())
        );
    }
}
