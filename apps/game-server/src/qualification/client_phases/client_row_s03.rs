//! S03 live guild founding, own summary, roster and invitation with a byte-for-byte client replay.
use super::*;
use oteryn_dev_client::client_runtime::guild::guild as wire;
use oteryn_dev_client::{DevClientSession, WireCapture};
use oteryn_protocol_oteryn::CommandStatus;
use sha2::{Digest, Sha256};

const GUILD_NAME: &str = "Qualification Guard";

fn capture(root: &Path, name: &str, bytes: &[u8]) -> TestResult {
    use std::io::Write;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(root.join(name))?
        .write_all(bytes)?;
    Ok(())
}

struct CaptureSet {
    root: std::path::PathBuf,
    hashes: std::collections::BTreeMap<String, Vec<u8>>,
}

impl CaptureSet {
    fn new(root: std::path::PathBuf) -> TestResult<Self> {
        let mut directory = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            directory.mode(0o700);
        }
        directory.create(&root)?;
        Ok(Self {
            root,
            hashes: Default::default(),
        })
    }

    fn save(&mut self, name: &str, bytes: &[u8]) -> TestResult {
        capture(&self.root, name, bytes)?;
        self.hashes
            .insert(name.into(), Sha256::digest(bytes).to_vec());
        Ok(())
    }

    async fn save_wire(
        &mut self,
        role: &str,
        recording: WireCapture,
        character: &[u8; 16],
    ) -> TestResult {
        let (server, commands) = recording.finish().await?;
        self.save(&format!("{role}.server"), &server)?;
        self.save(&format!("{role}.commands"), &commands)?;
        self.save(&format!("{role}.character"), character)
    }
}

fn own_name(client: &DevClientSession) -> TestResult<String> {
    let entities = client.world_entities().ok_or("world entities missing")?;
    entities
        .iter()
        .find(|entity| entity.entity.identity == *entities.own_identity())
        .and_then(|entity| entity.display_name.as_ref())
        .ok_or("own display name missing")?
        .as_str()
        .map(str::to_owned)
        .map_err(|e| format!("invalid display name: {e:?}").into())
}

async fn raw(client: &mut DevClientSession, kind: u32, payload: Vec<u8>) -> TestResult<Vec<u8>> {
    let reply = client
        .session_mut()
        .gated_command(wire::CAPABILITY_GUILD_V1, kind, &payload)
        .await?;
    evidence(&format!(
        "S03_CLIENT_FRAME session={} command={} sequence={} kind={kind} status={:?}",
        uuid_text(client.join_snapshot().game_session_id.as_bytes()),
        reply.command_id,
        reply.server_sequence,
        reply.status,
    ));
    if reply.status != CommandStatus::Accepted || reply.payload.is_empty() {
        return Err(format!("guild command failed: {reply:?}").into());
    }
    Ok(reply.payload)
}

async fn intent(
    client: &mut DevClientSession,
    value: &wire::GuildIntent,
) -> TestResult<wire::GuildIntentResult> {
    let payload = wire::encode_guild_intent(value).map_err(|e| format!("encode intent: {e:?}"))?;
    let bytes = raw(client, wire::COMMAND_TYPE_GUILD_INTENT, payload).await?;
    let decoded = wire::decode_guild_intent_result(&bytes)
        .map_err(|e| format!("intent reply undecodable: {e:?}"))?;
    Ok(decoded)
}

async fn query(
    client: &mut DevClientSession,
    value: &wire::GuildQuery,
) -> TestResult<wire::GuildQueryResult> {
    let payload = wire::encode_guild_query(value).map_err(|e| format!("encode query: {e:?}"))?;
    let bytes = raw(client, wire::COMMAND_TYPE_GUILD_QUERY, payload).await?;
    let decoded = wire::decode_guild_query_result(&bytes)
        .map_err(|e| format!("query reply undecodable: {e:?}"))?;
    Ok(decoded)
}

fn capacity_baseline(
    client: &DevClientSession,
    initial_sequence: u64,
    capacity: u32,
    items: &[(String, String, i64)],
) -> TestResult<harness_support::CapacityAssertions> {
    use oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity;
    // Item weights in centi-ounces from the individual Global Fandom articles,
    // retained verbatim in imports/tibiawiki/facts/items-stats.json.
    let mut carried = 0;
    for (_, key, quantity) in items {
        let weight = match key.strip_prefix("oteryn:item.tibia.i") {
            Some("266" | "268") => 270,
            Some("2854" | "3003" | "3559") => 1800,
            Some("3031") => 1,
            Some("3035" | "3043") => 10,
            Some("23721") => 150,
            Some("3272" | "21348") => 1500,
            Some("3355") => 2200,
            Some("34017") => 500,
            Some("3412") => 4000,
            Some("3457") => 3500,
            Some("3552") => 900,
            Some("3561") => 2400,
            Some("3578") => 520,
            Some("21351") => 210,
            Some("21400") => 1400,
            _ => return Err(format!("S03 capacity reference missing for {key}").into()),
        };
        carried += weight * u64::try_from(*quantity)?;
    }
    let committed = InventoryCapacity::from_carried(u64::from(capacity), carried)
        .ok_or("S03 committed capacity outside wire range")?;
    harness_support::CapacityAssertions::new(
        client.selected_capabilities(),
        committed,
        carried,
        initial_sequence,
    )
}

fn check_events(
    client: &mut DevClientSession,
    capacity: &mut harness_support::CapacityAssertions,
) -> TestResult {
    use oteryn_dev_client::native_session::SessionEvent;

    for event in client.session_mut().take_events() {
        match event {
            SessionEvent::InventoryCapacity(delta) => {
                capacity.observe_capacity(delta.value, delta.server_sequence, &mut None)?;
            }
            SessionEvent::Inventory(_)
            | SessionEvent::ContainerViews(_)
            | SessionEvent::OpenContainer(_)
            | SessionEvent::AchievementEarned(_) => {
                return Err(format!("S03 unexpected collateral event: {event:?}").into());
            }
            _ => {}
        }
    }
    capacity.require_initial()
}

async fn inventory_snapshot(
    url: &str,
    character: &[u8; 16],
) -> TestResult<Vec<(String, String, i64)>> {
    use sqlx::Connection;

    let mut db = sqlx::PgConnection::connect(url).await?;
    Ok(sqlx::query_as(
        "WITH RECURSIVE placement AS (
             (SELECT item_instance_id, NULL::uuid AS parent, 'backpack' AS slot
                FROM game_item_container_slots WHERE character_id = encode($1, 'hex')::uuid
              UNION
              SELECT item_instance_id, NULL::uuid, 'equipment:' || slot::text
                FROM game_character_equipment_slots WHERE character_id = encode($1, 'hex')::uuid
              UNION
              SELECT n.item_instance_id, p.item_instance_id, 'gold-pouch:' || n.placement_ordinal::text
                FROM game_item_character_inbox_locations p JOIN game_item_instances i USING(item_instance_id)
                JOIN game_item_nested_entries n ON n.parent_item_instance_id = p.item_instance_id
               WHERE p.character_id = encode($1, 'hex')::uuid
                 AND i.definition_production_key = 'oteryn:item.tibia.i23721')
             UNION
             SELECT child.item_instance_id, child.parent_item_instance_id, child.placement_ordinal::text
               FROM placement p JOIN (
                    SELECT item_instance_id, parent_item_instance_id, placement_ordinal
                      FROM game_item_container_entries
                    UNION ALL
                    SELECT item_instance_id, parent_item_instance_id, placement_ordinal
                      FROM game_item_nested_entries
               ) child ON child.parent_item_instance_id = p.item_instance_id
         )
         SELECT jsonb_build_array(p.parent, p.slot, i.item_instance_id, i.world_id,
                    i.definition_family, i.definition_production_key, i.definition_revision_ref,
                    i.quantity, i.lifecycle)::text, i.definition_production_key, i.quantity::bigint
           FROM placement p JOIN game_item_instances i USING(item_instance_id)
          ORDER BY p.item_instance_id, p.parent, p.slot",
    )
    .bind(character.as_slice())
    .fetch_all(&mut db)
    .await?)
}

async fn assert_committed_guild(
    url: &str,
    guild: &[u8; 16],
    founder: &[u8; 16],
    invitee: &[u8; 16],
    expires: u64,
    session: &[u8; 16],
    found_command: u64,
    invite_command: u64,
) -> TestResult {
    use sqlx::Connection;

    let mut db = sqlx::PgConnection::connect(url).await?;
    let (name, state, revision, motd, formation_ms): (String, i16, i64, String, i64) =
        sqlx::query_as(
            "SELECT name, state, revision::bigint, motd, formation_deadline - created_at
         FROM game_guilds WHERE guild_id = encode($1, 'hex')::uuid",
        )
        .bind(guild.as_slice())
        .fetch_one(&mut db)
        .await?;
    let ranks: Vec<(i16, String)> = sqlx::query_as(
        "SELECT level, name FROM game_guild_ranks
         WHERE guild_id = encode($1, 'hex')::uuid ORDER BY level",
    )
    .bind(guild.as_slice())
    .fetch_all(&mut db)
    .await?;
    let members: Vec<(String, i16, String)> = sqlx::query_as(
        "SELECT character_id::text, rank_level, title FROM game_guild_members
         WHERE guild_id = encode($1, 'hex')::uuid OR character_id = encode($2, 'hex')::uuid
         ORDER BY character_id LIMIT 2",
    )
    .bind(guild.as_slice())
    .bind(invitee.as_slice())
    .fetch_all(&mut db)
    .await?;
    let invitations: Vec<(String, String, String, i64)> = sqlx::query_as(
        "SELECT guild_id::text, character_id::text, inviter::text, expires_at FROM game_guild_invitations
         WHERE guild_id = encode($1, 'hex')::uuid OR character_id = encode($2, 'hex')::uuid
         ORDER BY character_id LIMIT 2",
    )
    .bind(guild.as_slice())
    .bind(invitee.as_slice())
    .fetch_all(&mut db)
    .await?;
    let operations: Vec<(String, String, String, i16, i16, i64, bool)> = sqlx::query_as(
        "SELECT o.game_session_id::text, o.command_id::text, o.target::text,
                o.action, o.result, o.revision::bigint,
                COALESCE(e.guild_id = o.guild_id
                    AND sha256(e.payload) = e.payload_sha256
                    AND e.payload_sha256 = o.audit_sha256
                    AND convert_from(e.payload, 'UTF8')::jsonb = jsonb_build_object(
                        'version', 1,
                        'occurrence', ARRAY(SELECT get_byte(uuid_send(o.occurrence), n) FROM generate_series(0, 15) AS n ORDER BY n),
                        'transaction_id', ARRAY(SELECT get_byte(uuid_send(o.transaction_id), n) FROM generate_series(0, 15) AS n ORDER BY n),
                        'event_id', ARRAY(SELECT get_byte(uuid_send(o.event_id), n) FROM generate_series(0, 15) AS n ORDER BY n),
                        'guild_id', ARRAY(SELECT get_byte(uuid_send(o.guild_id), n) FROM generate_series(0, 15) AS n ORDER BY n),
                        'world_id', ARRAY(SELECT get_byte(uuid_send(o.world_id), n) FROM generate_series(0, 15) AS n ORDER BY n),
                        'actor', ARRAY(SELECT get_byte(uuid_send(o.actor), n) FROM generate_series(0, 15) AS n ORDER BY n),
                        'target', ARRAY(SELECT get_byte(uuid_send(o.target), n) FROM generate_series(0, 15) AS n ORDER BY n),
                        'action', o.action,
                        'previous_revision', o.revision - 1,
                        'revision', o.revision,
                        'rank_before', NULL::integer,
                        'rank_after', CASE WHEN o.action = 6 THEN 1 END,
                        'removed_invitations', 0,
                        'occurred_at_unix_ms', e.occurred_at), false)
         FROM game_guild_operations o LEFT JOIN game_guild_event_outbox e
              ON e.occurrence = o.occurrence AND e.event_id = o.event_id
         WHERE o.guild_id = encode($1, 'hex')::uuid
         ORDER BY o.revision LIMIT 3",
    )
    .bind(guild.as_slice())
    .fetch_all(&mut db)
    .await?;
    let source = uuid_text(session);
    if operations
        != [
            (
                source.clone(),
                found_command.to_string(),
                uuid_text(founder),
                6,
                0,
                1,
                true,
            ),
            (
                source,
                invite_command.to_string(),
                uuid_text(invitee),
                1,
                0,
                2,
                true,
            ),
        ]
    {
        return Err(format!("S03 unexpected committed guild operations: {operations:?}").into());
    }
    // TibiaWiki Global gives a three-day formation period and assigns the founder Leader.
    // https://www.tibiawiki.com.br/index.php?title=Guild&oldid=350754
    if formation_ms != 259_200_000
        || (name.as_str(), state, revision, motd.as_str()) != (GUILD_NAME, 1, 2, "")
        || ranks
            != [
                (1, "Leader".into()),
                (2, "Vice Leader".into()),
                (3, "Member".into()),
            ]
        || members != [(uuid_text(founder), 1, String::new())]
        || invitations
            != [(
                uuid_text(guild),
                uuid_text(invitee),
                uuid_text(founder),
                i64::try_from(expires)?,
            )]
    {
        return Err(format!("S03 committed guild mismatch: {name:?} {state} {revision} {motd:?} {ranks:?} {members:?} {invitations:?}").into());
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let identity = character_prep::dedicated_character(clients, "NODE_BOOT_S03_ACCOUNT").await?;
    let founder_scope = identity.clients(clients);
    let mut founder = connect_character(&founder_scope, 0x4f, 0).await?;
    character_prep::declare_seeded(
        "S03.client",
        "q_s03,level-8",
        "guild founding prerequisites",
    );
    request_fixture_control(
        uuid_text(founder.join_snapshot().game_session_id.as_bytes()),
        "--profile",
        "s03-sorcerer".to_owned(),
    )
    .await?;
    harness_support::asserted_logout(&mut founder, clients.url).await?;
    drop(founder);
    let founder_wire = WireCapture::default();
    let mut founder = connect_character_recording(&founder_scope, 0x51, 0, Some(founder_wire.clone()))
        .await?;
    let founder_initial_sequence = founder.last_server_sequence() + 1;
    if full_e2ef7::player_level(&mut founder).await? != 8 {
        return Err("S03 founder did not reload at level 8".into());
    }
    character_prep::declare_seeded("S03.client", "q_s03,Premium", "founder Premium entitlement");
    character_prep::grant_premium(&founder).await?;
    full_e2ef7::require_current_light_premium(&mut founder).await?;
    let founder_session = founder.join_snapshot().game_session_id;
    let mut captures = CaptureSet::new(std::env::temp_dir().join(format!(
        "s03-capture-{}",
        uuid_text(founder_session.as_bytes())
    )))?;
    let invitee_wire = WireCapture::default();
    let mut invitee = connect_character_recording(clients, 0x50, 1, Some(invitee_wire.clone()))
        .await?;
    let invitee_initial_sequence = invitee.last_server_sequence() + 1;
    let founder_name = own_name(&founder)?;
    let invitee_name = own_name(&invitee)?;

    if query(&mut founder, &wire::GuildQuery::Own).await? != wire::GuildQueryResult::Own(None) {
        return Err("S03 founder already has a guild".into());
    }
    if query(&mut invitee, &wire::GuildQuery::Own).await? != wire::GuildQueryResult::Own(None) {
        return Err("S03 invitee already belongs to a guild".into());
    }
    if query(&mut invitee, &wire::GuildQuery::Invitations).await?
        != wire::GuildQueryResult::Invitations(Vec::new())
    {
        return Err("S03 invitee already has invitations".into());
    }

    let founder_inventory = inventory_snapshot(clients.url, &founder_scope.characters[0]).await?;
    let invitee_inventory = inventory_snapshot(clients.url, &clients.characters[1]).await?;
    // Global Newhaven's 600 oz base and the Sorcerer's 10 oz per level.
    // https://tibia.fandom.com/wiki/Capacity
    const FOUNDER_CAPACITY: u32 = 67_000;
    const INVITEE_CAPACITY: u32 = 60_000;
    let mut founder_capacity = capacity_baseline(
        &founder,
        founder_initial_sequence,
        FOUNDER_CAPACITY,
        &founder_inventory,
    )?;
    let mut invitee_capacity = capacity_baseline(
        &invitee,
        invitee_initial_sequence,
        INVITEE_CAPACITY,
        &invitee_inventory,
    )?;
    check_events(&mut founder, &mut founder_capacity)?;
    check_events(&mut invitee, &mut invitee_capacity)?;
    let found_command = founder.session_mut().next_command_id();
    let found = intent(
        &mut founder,
        &wire::GuildIntent::Found {
            name: GUILD_NAME.into(),
        },
    )
    .await?;
    if found.code != 1 || found.revision != Some(1) {
        return Err(format!("Found refused: {found:?}").into());
    }
    let own = query(&mut founder, &wire::GuildQuery::Own).await?;
    let wire::GuildQueryResult::Own(Some(summary)) = own else {
        return Err("own guild summary absent after Found".into());
    };
    if summary.name != GUILD_NAME
        || summary.guild != found.guild
        || summary.own_rank != 1
        || !summary.title.is_empty()
        || !summary.message.is_empty()
        || summary.state != 1
        || summary.revision != 1
        || summary.ranks != ["Leader", "Vice Leader", "Member"]
    {
        return Err(format!("own summary mismatch: {summary:?}").into());
    }
    let roster = query(
        &mut founder,
        &wire::GuildQuery::Roster {
            guild: found.guild,
            after: None,
        },
    )
    .await?;
    let wire::GuildQueryResult::Roster {
        guild,
        revision,
        members,
        next,
    } = &roster
    else {
        return Err("roster reply has the wrong shape".into());
    };
    if *guild != found.guild || *revision != summary.revision || next.is_some() {
        return Err("S03 roster identity, revision or cursor mismatch".into());
    }
    let [member] = members.as_slice() else {
        return Err(format!("roster mismatch: {members:?}").into());
    };
    let expected_channel = founder
        .selected_capabilities()
        .contains(&oteryn_protocol_oteryn::channel_switch::CAPABILITY_SOCIAL_CHANNEL_V1)
        .then_some(founder_scope.channel);
    if member.name != founder_name
        || !member.title.is_empty()
        || member.channel != expected_channel
        || member.character != founder_scope.characters[0]
        || member.level != 1
    {
        return Err(format!("roster member {} is not the founder", member.name).into());
    }
    let invite_command = founder.session_mut().next_command_id();
    let invite = intent(
        &mut founder,
        &wire::GuildIntent::Invite {
            guild: found.guild,
            name: invitee_name.clone(),
        },
    )
    .await?;
    if invite.code != 1 || invite.guild != found.guild || invite.revision != Some(2) {
        return Err(format!("Invite refused: {invite:?}").into());
    }
    let invitee_own = query(&mut invitee, &wire::GuildQuery::Own).await?;
    if invitee_own != wire::GuildQueryResult::Own(None) {
        return Err("S03 invitation created invitee membership".into());
    }
    let invitations = query(&mut invitee, &wire::GuildQuery::Invitations).await?;
    let wire::GuildQueryResult::Invitations(list) = invitations else {
        return Err("invitation reply has the wrong shape".into());
    };
    let [invitation] = list.as_slice() else {
        return Err(format!("invitation mismatch: {list:?}").into());
    };
    if invitation.name != GUILD_NAME || invitation.guild != found.guild {
        return Err(format!("invitation names {}", invitation.name).into());
    }
    let expected = format!(
        "guild_name={GUILD_NAME}\nfounder={founder_name}\ninvitee={invitee_name}\nroster_channel={expected_channel:?}\n"
    );
    captures.save("s03-expected.txt", expected.as_bytes())?;
    let own_after_invite = query(&mut founder, &wire::GuildQuery::Own).await?;
    let mut updated_summary = summary;
    updated_summary.revision = 2;
    if own_after_invite != wire::GuildQueryResult::Own(Some(updated_summary)) {
        return Err("S03 invitation changed founding state beyond the revision".into());
    }
    let invitee_session = invitee.join_snapshot().game_session_id;
    harness_support::asserted_logout(&mut founder, clients.url).await?;
    harness_support::asserted_logout(&mut invitee, clients.url).await?;
    check_events(&mut founder, &mut founder_capacity)?;
    check_events(&mut invitee, &mut invitee_capacity)?;
    drop((founder, invitee));
    captures.save_wire("founder", founder_wire, &founder_scope.characters[0]).await?;
    captures.save_wire("invitee", invitee_wire, &clients.characters[1]).await?;
    let founder_wire = WireCapture::default();
    let invitee_wire = WireCapture::default();
    let mut founder = connect_character_recording(&founder_scope, 0x52, 0, Some(founder_wire.clone()))
        .await?;
    let mut invitee = connect_character_recording(clients, 0x53, 1, Some(invitee_wire.clone()))
        .await?;
    let mut founder_capacity = capacity_baseline(
        &founder,
        founder.last_server_sequence() + 1,
        FOUNDER_CAPACITY,
        &founder_inventory,
    )?;
    let mut invitee_capacity = capacity_baseline(
        &invitee,
        invitee.last_server_sequence() + 1,
        INVITEE_CAPACITY,
        &invitee_inventory,
    )?;
    if founder.join_snapshot().game_session_id == founder_session
        || invitee.join_snapshot().game_session_id == invitee_session
        || query(&mut founder, &wire::GuildQuery::Own).await? != own_after_invite
        || query(&mut invitee, &wire::GuildQuery::Own).await? != wire::GuildQueryResult::Own(None)
        || query(&mut invitee, &wire::GuildQuery::Invitations).await?
            != wire::GuildQueryResult::Invitations(vec![invitation.clone()])
    {
        return Err("S03 guild or invitation did not persist across fresh login".into());
    }
    assert_committed_guild(
        clients.url,
        &found.guild,
        &founder_scope.characters[0],
        &clients.characters[1],
        invitation.expires_at_unix_ms,
        founder_session.as_bytes(),
        found_command,
        invite_command,
    )
    .await?;
    let persisted_roster = query(
        &mut founder,
        &wire::GuildQuery::Roster {
            guild: found.guild,
            after: None,
        },
    )
    .await?;
    let wire::GuildQueryResult::Roster {
        guild,
        members,
        next,
        revision,
    } = persisted_roster
    else {
        return Err("S03 relogged roster has the wrong shape".into());
    };
    if guild != found.guild
        || revision != 2
        || next.is_some()
        || members.as_slice() != [member.clone()]
    {
        return Err("S03 exact founder roster did not persist across fresh login".into());
    }
    if inventory_snapshot(clients.url, &founder_scope.characters[0]).await? != founder_inventory
        || inventory_snapshot(clients.url, &clients.characters[1]).await? != invitee_inventory
    {
        return Err("S03 durable carried inventory or nested placement changed across relog".into());
    }
    harness_support::asserted_logout(&mut founder, clients.url).await?;
    harness_support::asserted_logout(&mut invitee, clients.url).await?;
    check_events(&mut founder, &mut founder_capacity)?;
    check_events(&mut invitee, &mut invitee_capacity)?;

    if inventory_snapshot(clients.url, &founder_scope.characters[0]).await? != founder_inventory
        || inventory_snapshot(clients.url, &clients.characters[1]).await? != invitee_inventory
    {
        return Err("S03 durable carried inventory or nested placement changed".into());
    }
    drop((founder, invitee));
    captures.save_wire("founder-relog", founder_wire, &founder_scope.characters[0]).await?;
    captures.save_wire("invitee-relog", invitee_wire, &clients.characters[1]).await?;
    const TEST: &str = "guild::e2e_s03::guild_replay_found_summary_roster_and_invitation";
    let replay = required("NODE_BOOT_S03_REPLAY_BIN")?;
    let capture_root = captures.root;
    let replay_root = capture_root.clone();
    let capture_hashes = serde_json::to_string(&captures.hashes)?;
    let output = tokio::task::spawn_blocking(move || {
        std::process::Command::new(replay)
            .env("E2E_ALL_CAPTURE_DIR", replay_root)
            .env("S03_CAPTURE_HASHES", capture_hashes)
            .args([TEST, "--exact"])
            .output()
    })
    .await??;
    let replay_log = String::from_utf8(output.stdout)?;
    capture(&capture_root, "replay.log", replay_log.as_bytes())?;
    evidence(&format!(
        "S03_CLIENT_CAPTURE directory={}",
        capture_root.display()
    ));
    if !output.status.success()
        || !replay_log
            .lines()
            .any(|line| line == format!("test {TEST} ... ok"))
        || replay_log
            .lines()
            .filter(|line| line.starts_with("test result: ok. 1 passed; 0 failed; 0 ignored;"))
            .count()
            != 1
    {
        return Err(format!("S03 client replay failed: {replay_log}").into());
    }
    evidence(&format!(
        "S03_CLIENT_REPLAY status=PASS tests=1 test={TEST} log={}",
        capture_root.join("replay.log").display()
    ));
    Ok(expected.replace('\n', ";").replace(' ', "_"))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(Duration::from_secs(120), verdict::observe(journey(clients)))
        .await
    {
        Ok(Ok(expected)) => evidence(&format!(
            "e2e_all scenario=S03.client status=PASS evidence={expected}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=S03.client status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=S03.client status=FAIL evidence=timeout"),
    }
}
