//! Capture and replay the two out-of-house refusals and the authorised stale revision.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::house_wrap as wrap;
use sha2::{Digest, Sha256};
use std::path::PathBuf;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let result =
        verdict::indexed_timeout(Duration::from_secs(180), verdict::observe(journey(clients)))
            .await;
    match result.unwrap_or_else(|_| Err("I10 client capture timed out".into())) {
        Ok(()) => evidence(
            "e2e_all scenario=I10.client status=PASS evidence=house-wrap-unwrap-and-stale-refusals",
        ),
        Err(error) => evidence(&format!(
            "e2e_all scenario=I10.client status=FAIL evidence={error}"
        )),
    }
}

const HOUSE: &str = "oteryn:content.house.upper_swamp_lane_2";
const AUCTION: &str = "01934f10-7c04-7024-805b-3b1122334491";

async fn seed_auction(clients: &SeamClients<'_>) -> TestResult {
    let catalogue: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../content/houses/houses-00500-00994.json"
    ))?;
    let house = catalogue["houses"]
        .as_array()
        .ok_or("I10 house fixture catalogue")?
        .iter()
        .find(|house| house["identity"]["key"] == HOUSE)
        .ok_or("I10 house fixture authored property missing")?;
    let rent = house["rent_gold"]
        .as_i64()
        .ok_or("I10 house fixture authored rent missing")?;
    if house["kind"] != "private_house" || rent <= 0 {
        return Err("I10 house fixture requires an authored private property with rent".into());
    }
    let world = uuid_text(&clients.world);
    let channel = uuid_text(&clients.channel);
    let character = uuid_text(&clients.characters[0]);
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let mut tx = sqlx::Connection::begin(&mut database).await?;
    evidence(&format!(
        "FIXTURE row=I10.client house={HOUSE} auction={AUCTION} rent={rent} character={character}"
    ));
    let property = sqlx::query(
        "INSERT INTO game_house_properties(world_id,house_key,kind,state,rent_gold,content_digest)
         SELECT world_id,$3,'private_house',2,$4,server_artifact_digest
         FROM game_content_activations WHERE world_id=$1::text::uuid AND channel_id=$2::text::uuid
         ORDER BY activation_sequence DESC LIMIT 1",
    )
    .bind(&world)
    .bind(&channel)
    .bind(HOUSE)
    .bind(rent)
    .execute(&mut *tx)
    .await?;
    if property.rows_affected() != 1 {
        return Err("I10 house fixture active content missing".into());
    }
    sqlx::query("INSERT INTO game_house_ownership VALUES($1::text::uuid,$2,NULL,1,game_character_uuid_v7())")
        .bind(&world).bind(HOUSE).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_house_auctions(auction_id,world_id,house_key,first_rent,ends_at,next_order)
                 VALUES($1::text::uuid,$2::text::uuid,$3,$4,clock_timestamp()-interval '1 second',2)")
        .bind(AUCTION).bind(&world).bind(HOUSE).bind(rent).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_house_bids VALUES($1::text::uuid,$2::text::uuid,$3::text::uuid,$4::text::uuid,1,$5,1,1,$5+1)")
        .bind(AUCTION).bind(&clients.accounts[0]).bind(&world).bind(&character).bind(rent).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn prepare(clients: &SeamClients<'_>) -> TestResult<DevClientSession> {
    character_prep::declare_seeded(
        "I10.client",
        "level 20, settled Upper Swamp Lane 2 auction and construction kit",
        "isolate the stale-revision probe from house auction and item acquisition",
    );
    let mut client = connect_character(clients, 0xb0, 0).await?;
    let session = client.join_snapshot().game_session_id;
    evidence("FIXTURE row=I10.client profile=house-i10-build level=20");
    request_fixture_control(
        uuid_text(session.as_bytes()),
        "--profile",
        String::from("house-i10-build"),
    )
    .await?;
    logout(&mut client, clients.url).await?;
    drop(client);
    let client = connect_character(clients, 0xb0, 0).await?;
    if client.join_snapshot().game_session_id == session {
        return Err("I10 seeded admission reused its original session".into());
    }
    let vitals = client.actor_vitals().ok_or("I10 fixture vitals missing")?;
    let (health, mana, _) = oteryn_gameplay_characters::vitals::maxima(
        "sorcerer",
        20,
        oteryn_protocol_oteryn::actor_spell::MAX_VITAL_POOL,
        oteryn_protocol_oteryn::actor_spell::MAX_SOUL,
    )
    .ok_or("I10 fixture has no source vitals")?;
    if (vitals.max_health, vitals.max_mana) != (health, mana) {
        return Err("step=fixture-admission observed=incorrect-level-20-vitals".into());
    }
    seed_auction(clients).await?;
    evidence("FIXTURE row=I10.client profile=house-i10");
    request_fixture_control(
        uuid_text(client.join_snapshot().game_session_id.as_bytes()),
        "--profile",
        String::from("house-i10"),
    )
    .await?;
    evidence("FIXTURE row=I10.client item=2775 count=1");
    character_prep::grant_item(&client, 2775, 1).await?;
    Ok(client)
}

const ENTRANCE: TilePos = TilePos {
    x: 32348,
    y: 32252,
    floor: -7,
};
const DOOR: TilePos = TilePos {
    x: 32348,
    y: 32253,
    floor: -7,
};

pub(super) async fn walk_to(
    client: &mut DevClientSession,
    world: &BundleWorld,
    target: TilePos,
) -> TestResult {
    let start = tile(client.world_spatial().actor_position)?;
    let path = route_live(client, world, move |at| at == target)
        .await?
        .ok_or_else(|| format!("I10 authored route to {target:?} is unavailable"))?;
    let mut at = start;
    for direction in path {
        let expected =
            destination(world, at, direction).ok_or("I10 invalid authored route step")?;
        harness_support::route_step_expected(client, direction, expected).await?;
        at = expected;
    }
    if at != target {
        return Err(format!("I10 route ended at {at:?}, expected {target:?}").into());
    }
    Ok(())
}

pub(super) async fn enter_house(client: &mut DevClientSession, world: &BundleWorld) -> TestResult {
    walk_to(client, world, ENTRANCE).await?;
    transfer_house(client, false, DOOR).await
}

pub(super) async fn exit_house(client: &mut DevClientSession) -> TestResult {
    transfer_house(client, true, ENTRANCE).await
}

fn custody_position(client: &mut DevClientSession) -> TestResult<TilePos> {
    use oteryn_dev_client::client_runtime::house_transfer as transfer;
    use oteryn_protocol_oteryn::world_spatial::ActorPosition;
    if let Some(scope) = client
        .session_mut()
        .gated_snapshot(transfer::STATE_DOMAIN_HOUSE_SCOPE)
    {
        let ack = transfer::decode_house_transfer_ack(&scope.payload)
            .map_err(|error| format!("I10 invalid house custody snapshot: {error:?}"))?;
        let [x, y, floor] = ack.position;
        return tile(ActorPosition {
            x,
            y,
            floor: i16::try_from(floor)?,
        });
    }
    tile(client.world_spatial().actor_position)
}

async fn transfer_house(client: &mut DevClientSession, exit: bool, to: TilePos) -> TestResult {
    use oteryn_dev_client::client_runtime::house_transfer as transfer;
    let before = custody_position(client)?;
    let source_session = client.join_snapshot().game_session_id;
    evidence(&format!(
        "I10_CHECK step=house-transfer-request exit={exit} from={before:?} destination={to:?}"
    ));
    let request = transfer::encode_house_transfer_intent(&transfer::HouseTransferIntent {
        exit,
        house: HOUSE.into(),
    })
    .map_err(|error| format!("step=house-entry encoding={error:?}"))?;
    let reply = client
        .session_mut()
        .gated_command(
            transfer::CAPABILITY_HOUSE_TRANSFER_V1,
            transfer::COMMAND_TYPE_HOUSE_TRANSFER,
            &request,
        )
        .await?;
    let ack = transfer::decode_house_transfer_ack(&reply.payload).map_err(|error| {
        format!(
            "step=house-entry status={:?} decode={error:?}",
            reply.status
        )
    })?;
    let expected_house = (!exit).then_some(HOUSE);
    if reply.status != CommandStatus::Accepted
        || ack.house.as_deref() != expected_house
        || before == to
        || client.join_snapshot().game_session_id == source_session
        || custody_position(client)? != to
    {
        return Err(format!("step=house-entry status={:?} ack={ack:?}", reply.status).into());
    }
    evidence(&format!(
        "I10_CHECK step=house-transfer exit={exit} destination={to:?}"
    ));
    Ok(())
}

async fn catalogue(client: &mut DevClientSession) -> TestResult<wrap::Catalogue> {
    let payload = wrap::encode_catalogue_query(0).ok_or("I10 catalogue encoding")?;
    let reply = client
        .session_mut()
        .gated_command(
            wrap::CAPABILITY_HOUSE_FURNITURE_WRAP_V1,
            wrap::COMMAND_WRAP,
            &payload,
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!(
            "step=furniture-catalogue status={:?} reply={:?}",
            reply.status,
            wrap::Reply::decode(&reply.payload)
        )
        .into());
    }
    let page =
        wrap::Catalogue::decode(&reply.payload).ok_or("step=furniture-catalogue invalid-body")?;
    if page.page != 0 || page.more {
        return Err("step=furniture-catalogue expected complete page zero".into());
    }
    Ok(page)
}

fn furniture(
    catalogue: &wrap::Catalogue,
    name: &str,
    action: wrap::Action,
) -> TestResult<wrap::Request> {
    let mut matches = catalogue
        .entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.name == name && entry.action == action);
    let (index, _) = matches.next().ok_or_else(|| {
        format!(
            "step=furniture-catalogue missing={name:?} action={action:?} entries={:?}",
            catalogue.entries
        )
    })?;
    if matches.next().is_some() {
        return Err(format!("step=furniture-catalogue ambiguous={name:?}").into());
    }
    let mut request = catalogue
        .request(index)
        .ok_or("I10 furniture catalogue entry")?;
    request.position = [32348, 32254, 7];
    Ok(request)
}

async fn exchange(
    client: &mut DevClientSession,
    request: wrap::Request,
) -> TestResult<(CommandStatus, wrap::Reply)> {
    let reply = client
        .session_mut()
        .gated_command(
            wrap::CAPABILITY_HOUSE_FURNITURE_WRAP_V1,
            wrap::COMMAND_WRAP,
            &request.encode(),
        )
        .await?;
    let decoded = wrap::Reply::decode(&reply.payload).ok_or_else(|| {
        format!(
            "step=furniture-exchange action={:?} status={:?} payload={:?}",
            request.action, reply.status, reply.payload
        )
    })?;
    Ok((reply.status, decoded))
}

async fn committed(client: &mut DevClientSession, request: wrap::Request) -> TestResult<u64> {
    let observed = exchange(client, request).await?;
    match observed {
        (CommandStatus::Accepted, wrap::Reply::Committed(revision))
            if request.expected_revision.checked_add(1) == Some(revision) =>
        {
            Ok(revision)
        }
        _ => Err(format!(
            "step=furniture-commit action={:?} observed={observed:?}",
            request.action
        )
        .into()),
    }
}

async fn capture_refusal(
    client: &mut DevClientSession,
    directory: &Path,
    key: &str,
    request: wrap::Request,
    expected: wrap::Refusal,
    digest: &mut Sha256,
) -> TestResult {
    use std::io::Write as _;
    let session = client.join_snapshot().game_session_id;
    let position = custody_position(client)?;
    let inventory = client
        .inventory()
        .cloned()
        .ok_or("I10 inventory unavailable before refusal")?;
    let bytes = request.encode();
    let result = client
        .session_mut()
        .gated_command(
            wrap::CAPABILITY_HOUSE_FURNITURE_WRAP_V1,
            wrap::COMMAND_WRAP,
            &bytes,
        )
        .await?;
    let reply = wrap::Reply::decode(&result.payload);
    evidence(&format!(
        "I10_REFUSAL step={key} command_id={} server_sequence={} status={:?} reply={reply:?}",
        result.command_id, result.server_sequence, result.status,
    ));
    if result.status != CommandStatus::Rejected || reply != Some(wrap::Reply::Refused(expected)) {
        return Err(format!(
            "I10 {key}: expected {expected:?}, got {:?} {reply:?}",
            result.status
        )
        .into());
    }
    if client.join_snapshot().game_session_id != session
        || custody_position(client)? != position
        || client.inventory() != Some(&inventory)
    {
        return Err(format!("I10 {key}: refusal changed session, position or inventory").into());
    }
    let metadata = format!(
        "session={}\ncommand_id={}\nserver_sequence={}\n",
        uuid_text(session.as_bytes()),
        result.command_id,
        result.server_sequence
    );
    for (suffix, contents) in [
        ("request.bin", bytes.as_slice()),
        ("exchange.txt", metadata.as_bytes()),
        ("status.bin", &(result.status as u32).to_be_bytes()),
        ("reply.bin", result.payload.as_slice()),
    ] {
        digest.update((contents.len() as u64).to_be_bytes());
        digest.update(contents);
        std::fs::File::create_new(directory.join(format!("i10-{key}-{suffix}")))?
            .write_all(contents)?;
    }
    Ok(())
}

pub(super) async fn logout(client: &mut DevClientSession, url: &str) -> TestResult {
    harness_support::asserted_logout(client, url).await?;
    Ok(())
}

pub(super) struct Capture {
    directory: PathBuf,
    digest: Sha256,
    replay: String,
}

impl Capture {
    pub(super) fn new(name: &str) -> TestResult<Self> {
        let directory = PathBuf::from(required("E2E_ALL_CAPTURE_DIR")?).join(name);
        let replay = required("NODE_BOOT_I10_REPLAY_BINARY")?;
        std::fs::create_dir(&directory)?;
        Ok(Self {
            directory,
            digest: Sha256::new(),
            replay,
        })
    }

    pub(super) async fn outside(&mut self, client: &mut DevClientSession) -> TestResult {
        let position = client.world_spatial().actor_position;
        for (key, action) in [
            ("wrap", wrap::Action::Wrap),
            ("unwrap", wrap::Action::Unwrap),
        ] {
            capture_refusal(
                client,
                &self.directory,
                key,
                wrap::Request {
                    action,
                    item: [0; 16],
                    expected_revision: 0,
                    acl_revision: 0,
                    position: [position.x, position.y, i32::from(position.floor)],
                },
                wrap::Refusal::NotInHouse,
                &mut self.digest,
            )
            .await?;
        }
        Ok(())
    }

    pub(super) async fn stale(
        &mut self,
        client: &mut DevClientSession,
        request: wrap::Request,
    ) -> TestResult {
        capture_refusal(
            client,
            &self.directory,
            "refusal",
            request,
            wrap::Refusal::Stale,
            &mut self.digest,
        )
        .await
    }
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let mut capture = Capture::new("i10")?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let account = character_prep::dedicated_character(clients, "NODE_BOOT_I10_ACCOUNT").await?;
    let scope = account.clients(clients);
    let mut prepared = prepare(&scope).await?;
    logout(&mut prepared, scope.url).await?;
    drop(prepared);

    let mut client = connect_character(&scope, 0xb2, 0).await?;
    capture.outside(&mut client).await?;

    enter_house(&mut client, world).await?;
    let kit = furniture(
        &catalogue(&mut client).await?,
        "red cushioned chair kit",
        wrap::Action::Unwrap,
    )?;
    let revision = committed(&mut client, kit).await?;
    let before_refusal = catalogue(&mut client).await?;
    let current = furniture(&before_refusal, "red cushioned chair", wrap::Action::Wrap)?;
    if current.item != kit.item || current.expected_revision != revision {
        return Err("I10 catalogue did not expose the newly installed chair".into());
    }
    capture
        .stale(
            &mut client,
            wrap::Request {
                // The kit revision predates the committed installation of this same item.
                expected_revision: kit.expected_revision,
                ..current
            },
        )
        .await?;
    if catalogue(&mut client).await? != before_refusal {
        return Err("I10 stale refusal changed the furniture catalogue".into());
    }
    exit_house(&mut client).await?;
    let prior_session = client.join_snapshot().game_session_id;
    logout(&mut client, clients.url).await?;
    drop(client);
    let mut fresh = connect_character(&scope, 0xb3, 0).await?;
    if fresh.join_snapshot().game_session_id == prior_session {
        return Err("I10 durability check reused its original session".into());
    }
    enter_house(&mut fresh, world).await?;
    let after_relog = catalogue(&mut fresh).await?;
    if after_relog.entries != before_refusal.entries
        || after_relog.acl_revision != before_refusal.acl_revision
    {
        return Err("I10 installed furniture or ACL changed across relog".into());
    }
    logout(&mut fresh, scope.url).await?;
    capture.replay().await
}

impl Capture {
    pub(super) async fn replay(self) -> TestResult {
        let Self {
            directory,
            digest,
            replay,
        } = self;
        let digest = digest
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        evidence(&format!(
            "I10_CAPTURE directory={} digest={digest}",
            directory.display()
        ));
        let replay_marker = format!("I10_REPLAY_CAPTURE_OK digest={digest}");
        let replay_log = directory.join("replay.log");
        let output = tokio::task::spawn_blocking(move || {
        std::process::Command::new(replay)
            .args([
                "play::feature_0207_house_furniture_wrap::protocol::e2e_i10::e2e_i10_replays_wrap_unwrap_and_stale_refusals",
                "--exact",
                "--ignored",
                "--nocapture",
            ])
            .env("NODE_BOOT_I10_CAPTURE_DIGEST", &digest)
            .env("E2E_ALL_CAPTURE_DIR", &directory)
            .output()
    })
    .await??;
        let stdout = String::from_utf8(output.stdout)?;
        use std::io::Write as _;
        let mut log = std::fs::File::create_new(replay_log)?;
        log.write_all(stdout.as_bytes())?;
        log.write_all(&output.stderr)?;
        if !output.status.success()
            || !stdout
                .lines()
                .any(|line| line.starts_with("test result: ok. 1 passed; 0 failed; 0 ignored;"))
            || !stdout.lines().any(|line| line == replay_marker)
        {
            return Err(format!(
                "I10 named replay failed: {stdout} {}",
                String::from_utf8_lossy(&output.stderr)
            )
            .into());
        }
        evidence(&format!(
            "I10_REPLAY {}",
            stdout
                .lines()
                .find(|line| line.contains("1 passed"))
                .unwrap_or_default()
        ));
        Ok(())
    }
}
