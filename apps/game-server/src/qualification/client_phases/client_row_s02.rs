//! Live S02 capture of party icon queries and automatic joined-state updates.
use super::*;
use oteryn_dev_client::client_runtime::party as runtime;
use oteryn_dev_client::{DevClientSession, EntityRef};
use oteryn_protocol_oteryn::{CommandStatus, party_skull};
use runtime::party::PartyIntent;
use sha2::{Digest, Sha256};

const CAPTURES: [&str; 11] = [
    "s02-invited.bin",
    "s02-member.bin",
    "s02-leader.bin",
    "s02-invitee.bin",
    "s02-member_push.bin",
    "s02-leader_push.bin",
    "s02-relog_leader.bin",
    "s02-relog_peer.bin",
    "s02-expected.txt",
    "s02-inviter_pending_push.bin",
    "s02-invitee_pending_push.bin",
];
const REPLAY: &str =
    "play::feature_0134_party_skull::protocol::e2e_s02::e2e_s02_replays_party_shields_and_skulls";

struct CaptureDirectory {
    path: std::path::PathBuf,
    digests: std::collections::BTreeMap<&'static str, String>,
}

impl CaptureDirectory {
    fn new() -> TestResult<Self> {
        let output = std::process::Command::new("mktemp").arg("-d").output()?;
        if !output.status.success() {
            return Err("S02 could not create a private capture directory".into());
        }
        Ok(Self {
            path: std::str::from_utf8(&output.stdout)?.trim_end().into(),
            digests: Default::default(),
        })
    }

    fn write(&mut self, name: &'static str, bytes: impl AsRef<[u8]>) -> TestResult {
        let bytes = bytes.as_ref();
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(self.path.join(name))?;
        std::io::Write::write_all(&mut file, bytes)?;
        self.digests.insert(name, hex(&Sha256::digest(bytes)));
        Ok(())
    }
}

impl Drop for CaptureDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

async fn replay(captures: CaptureDirectory) -> TestResult {
    let digests = CAPTURES
        .iter()
        .map(|name| {
            captures
                .digests
                .get(name)
                .map(String::as_str)
                .ok_or("S02 missing captured file digest")
        })
        .collect::<Result<Vec<_>, _>>()?
        .join(":");
    let budget = Duration::from_secs(480);
    verdict::Harness::global().bounded_wait(tokio::time::Instant::now() + budget, "client replay");
    let output = tokio::task::spawn_blocking(
        move || -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
            let output = std::process::Command::new("timeout")
                .args([
                    "--kill-after=5s",
                    "470s",
                    "cargo",
                    "+1.100.0",
                    "test",
                    "--locked",
                    "-j1",
                ])
                .args([
                    "-p",
                    "oteryn-client",
                    "--lib",
                    REPLAY,
                    "--",
                    "--exact",
                    "--ignored",
                ])
                .current_dir(env!("CARGO_MANIFEST_DIR"))
                .env("E2E_ALL_CAPTURE_DIR", &captures.path)
                .env("S02_CAPTURE_DIGESTS", digests)
                .output()?;
            let stdout = std::str::from_utf8(&output.stdout)?;
            let test_line = format!("test {REPLAY} ... ok");
            if !output.status.success()
                || !stdout.lines().any(|line| line == test_line)
                || !stdout
                    .lines()
                    .any(|line| line.starts_with("test result: ok. 1 passed; 0 failed; 0 ignored;"))
            {
                let stderr = String::from_utf8_lossy(&output.stderr);
                let last_error = stderr.lines().last().unwrap_or_default();
                return Err(
                    format!("S02 replay failed: {} {stdout} {last_error}", output.status).into(),
                );
            }
            if let Some(export) = std::env::var_os("E2E_ALL_CAPTURE_DIR") {
                for name in CAPTURES {
                    std::fs::copy(captures.path.join(name), Path::new(&export).join(name))?;
                }
            }
            Ok(test_line)
        },
    )
    .await?;
    let line = output.map_err(|error| error.to_string())?;
    evidence(&format!("S02_CLIENT_REPLAY {line}"));
    Ok(())
}

fn own(client: &DevClientSession) -> TestResult<EntityRef> {
    let entities = client.world_entities().ok_or("entity snapshot absent")?;
    entities
        .iter()
        .find(|entry| &entry.entity.identity == entities.own_identity())
        .map(|entry| entry.entity)
        .ok_or_else(|| "own actor absent".into())
}

fn require_fresh_party_reply(status: CommandStatus) -> TestResult {
    if status != CommandStatus::Accepted {
        return Err(format!("party command was not freshly accepted: {status:?}").into());
    }
    Ok(())
}

async fn party(
    client: &mut DevClientSession,
    intent: Option<PartyIntent>,
) -> TestResult<runtime::party::PartyResult> {
    let command = match intent {
        Some(intent) => {
            runtime::PartyCommand::intent(intent).map_err(|e| format!("party input: {e:?}"))?
        }
        None => runtime::PartyCommand::query(),
    };
    let reply = client
        .session_mut()
        .gated_command(
            runtime::party::CAPABILITY_PARTY_V1,
            command.kind,
            &command.payload,
        )
        .await?;
    if let Err(error) = require_fresh_party_reply(reply.status) {
        evidence(&format!("S02_PARTY_REFUSAL {reply:?}"));
        return Err(error);
    }
    let operation = runtime::party::decode_party_result(&reply.payload)
        .map_err(|e| format!("party operation: {e:?}"))?;
    if operation.disposition != runtime::party::PartyDisposition::Ok {
        evidence(&format!(
            "S02_PARTY_REFUSAL {reply:?} disposition={:?}",
            operation.disposition
        ));
        return Err(format!("party refused: {:?}", operation.disposition).into());
    }
    Ok(operation)
}

pub(super) fn live_player_name(client: &DevClientSession, entity: EntityRef) -> TestResult<String> {
    Ok(client
        .world_entities()
        .and_then(|entities| entities.iter().find(|entry| entry.entity == entity))
        .and_then(|entry| entry.display_name.as_ref())
        .ok_or("S02 named player absent from the live world view")?
        .as_str()
        .map_err(|_| "S02 invalid player name in the live world view")?
        .to_owned())
}

pub(super) fn require_joined_roster(
    operation: &runtime::party::PartyResult,
    leader: (EntityRef, &str),
    peer: (EntityRef, &str),
) -> TestResult {
    if operation.disposition != runtime::party::PartyDisposition::Ok
        || operation.shared_xp_enabled
        || !operation.invitations.is_empty()
        || operation.members.len() != 2
        || operation.members[0].handle == 0
        || operation.members[1].handle == 0
        || operation.members[0].handle == operation.members[1].handle
        || ![(leader, true), (peer, false)]
            .into_iter()
            .all(|((entity, name), is_leader)| {
                operation.members.iter().any(|member| {
                    member.name == name
                        && member.leader == is_leader
                        && member.expires_at == 0
                        && matches!(member.list.as_slice(), [entry]
                        if entry.entity == entity && entry.name == name && !entry.summon)
                })
            })
    {
        return Err(format!("S02 incorrect accepted join membership: {operation:?}").into());
    }
    Ok(())
}

fn check_icons(icons: &[party_skull::PartyIcon], expected: [(EntityRef, u8); 2]) -> TestResult {
    if icons.len() != expected.len()
        || !expected.into_iter().all(|(entity, shield)| {
            icons.contains(&party_skull::PartyIcon {
                entity,
                shield,
                skull: 0,
            })
        })
    {
        return Err(format!(
            "S02 icon set mismatch expected={expected:?} skulls=0 actual={icons:?}"
        )
        .into());
    }
    Ok(())
}

fn require_unpartied(state: &runtime::party::PartyResult) -> TestResult {
    if state.shared_xp_enabled || !state.members.is_empty() || !state.invitations.is_empty() {
        return Err(format!("S02 expected no party or invitations: {state:?}").into());
    }
    Ok(())
}

/// Keep the raw reply and record every decoded icon in its original order.
async fn icon(
    client: &mut DevClientSession,
    target: EntityRef,
    view: &str,
    expected: [(EntityRef, u8); 2],
) -> TestResult<(Vec<u8>, u8, u8, String, String)> {
    let (reply, frame) = client
        .session_mut()
        .gated_command_with_frame(
            party_skull::CAPABILITY_PARTY_SKULL_V1,
            party_skull::COMMAND_TYPE_PARTY_SKULL_QUERY,
            &[],
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!(
            "S02 icon query refused view={view} session={} command_id={} status={:?} server_sequence={} payload_hex={}",
            hex(client.join_snapshot().game_session_id.as_bytes()),
            reply.command_id,
            reply.status,
            reply.server_sequence,
            hex(&reply.payload),
        ).into());
    }
    let icons = party_skull::decode_party_icons(&reply.payload)
        .map_err(|e| format!("icon reply undecodable: {e:?}"))?;
    check_icons(&icons, expected)?;
    icon_capture(
        client,
        target,
        view,
        &icons,
        frame,
        reply.command_id,
        reply.server_sequence,
    )
}

fn icon_capture(
    client: &DevClientSession,
    target: EntityRef,
    view: &str,
    icons: &[party_skull::PartyIcon],
    frame: Vec<u8>,
    command_id: u64,
    sequence: u64,
) -> TestResult<(Vec<u8>, u8, u8, String, String)> {
    use std::fmt::Write as _;
    const SHIELDS: [&str; 12] = [
        "None",
        "Invitation yellow",
        "Invitation blue",
        "Member",
        "Leader",
        "Shared member",
        "Shared leader",
        "Inactive blinking member",
        "Inactive blinking leader",
        "Inactive member",
        "Inactive leader",
        "Outsider gray",
    ];
    const SKULLS: [&str; 7] = ["None", "Yellow", "Green", "White", "Red", "Black", "Orange"];
    let found = icons
        .iter()
        .find(|entry| entry.entity == target)
        .ok_or("target absent from the icon reply")?;
    let mut rows = String::new();
    for entry in icons {
        let identity = entry.entity.identity;
        let generation = entry.entity.generation;
        let shield = entry.shield;
        let skull = entry.skull;
        let shield_label = SHIELDS
            .get(usize::from(shield))
            .ok_or("unknown party shield")?;
        let skull_label = SKULLS.get(usize::from(skull)).ok_or("unknown skull")?;
        writeln!(
            rows,
            "{view}\t{}\t{generation}\t{shield}\t{skull}\tEntity {identity:02x?} / {generation} | Shield: {shield_label} | Skull: {skull_label}",
            hex(&identity),
        )?;
    }
    let receipt = format!(
        "{view}_session={}\n{view}_command={}\n{view}_sequence={}\n{view}_status={}\n",
        hex(client.join_snapshot().game_session_id.as_bytes()),
        command_id,
        sequence,
        if command_id == 0 {
            0
        } else {
            CommandStatus::Accepted as u32
        },
    );
    Ok((frame, found.shield, found.skull, rows, receipt))
}

/// The original sidecar must arrive on the idle transport, before any roster or icon query.
async fn shield_push(
    client: &mut DevClientSession,
    target: EntityRef,
    view: &str,
    past_sequence: u64,
    previous: [(EntityRef, u8); 2],
    expected: [(EntityRef, u8); 2],
) -> TestResult<(Vec<u8>, u8, u8, String, String)> {
    use oteryn_protocol_oteryn::{
        decode_state_delta, decode_wire_envelope, world_spatial_entities::*,
    };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(12);
    loop {
        let frames = client.session_mut().finish_party_icon_capture();
        full_row_s02::check_pending_events(client)?;
        let mut capture = None;
        for raw in frames {
            let envelope = decode_wire_envelope(&raw)?;
            let sequence = envelope.server_sequence();
            let delta = decode_state_delta(envelope.payload())?;
            let (_, _, icons) = decode_world_spatial_entities_delta_with_icons(
                delta.payload,
                EntityFields::selected(&[party_skull::CAPABILITY_PARTY_SKULL_V1]),
            )
            .map_err(|error| format!("S02 invalid icon sidecar: {error:?}"))?;
            let icons = icons.ok_or("S02 automatic update lacked party icons")?;
            if sequence <= past_sequence {
                return Err(
                    format!("S02 stale automatic {view} update sequence={sequence}").into(),
                );
            }
            if capture.is_none() && check_icons(&icons, previous).is_ok() {
                continue;
            }
            check_icons(&icons, expected)?;
            if capture.is_some() {
                return Err(format!("S02 duplicate automatic {view} update").into());
            }
            evidence(&format!(
                "S02_AUTOMATIC_ICONS view={view} sequence={sequence}"
            ));
            capture = Some(icon_capture(
                client, target, view, &icons, raw, 0, sequence,
            )?);
        }
        if let Some(capture) = capture {
            return Ok(capture);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "S02 missing automatic shield update for {view} after sequence {past_sequence}"
            )
            .into());
        }
        client.session_mut().begin_party_icon_capture();
        client.service_liveness(Duration::from_millis(100)).await?;
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn sees(client: &DevClientSession, target: EntityRef) -> bool {
    client
        .world_entities()
        .is_some_and(|view| view.iter().any(|entry| entry.entity == target))
}

async fn wait_for_pair_visibility(
    leader: &mut DevClientSession,
    peer: &mut DevClientSession,
    leader_ref: EntityRef,
    peer_ref: EntityRef,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while !sees(leader, peer_ref) || !sees(peer, leader_ref) {
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "party peers missing from served visibility at {:?} and {:?}",
                leader.world_spatial().actor_position,
                peer.world_spatial().actor_position,
            )
            .into());
        }
        let (leader_live, peer_live) = tokio::join!(
            leader.service_liveness(Duration::from_millis(50)),
            peer.service_liveness(Duration::from_millis(50)),
        );
        leader_live?;
        peer_live?;
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>, captures: &mut CaptureDirectory) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    use full_row_s02::{
        admission_capacity, carried_tree, check_pending_events, inventory_contents, logout,
        plan_s02_route, service_peer_during, starter_capacity, walk_s02,
    };

    let mut leader = connect_character(clients, 0x49, 0).await?;
    let leader_capacity =
        admission_capacity(&mut leader, 0, "client-admission", starter_capacity(false)).await?;
    let (mut peer, peer_capacity) = service_peer_during(&mut leader, async {
        let mut peer = connect_character(clients, 0x4a, 1).await?;
        let capacity =
            admission_capacity(&mut peer, 1, "client-admission", starter_capacity(false)).await?;
        Ok((peer, capacity))
    })
    .await?;
    let leader_inventory = inventory_contents(&leader)?;
    let peer_inventory = inventory_contents(&peer)?;
    let durable_inventory = carried_tree(clients).await?;
    let other = tile(peer.world_spatial().actor_position)?;
    let path = plan_s02_route(&leader, world, |at| {
        at != other
            && at.floor == other.floor
            && u32::from(at.x.abs_diff(other.x)) + u32::from(at.y.abs_diff(other.y)) == 1
    })?;
    service_peer_during(&mut peer, walk_s02(&mut leader, world, &path)).await?;
    let (leader_ref, peer_ref) = (own(&leader)?, own(&peer)?);
    wait_for_pair_visibility(&mut leader, &mut peer, leader_ref, peer_ref).await?;

    require_unpartied(&party(&mut leader, None).await?)?;
    require_unpartied(&party(&mut peer, None).await?)?;
    icon(
        &mut leader,
        peer_ref,
        "before",
        [(leader_ref, 0), (peer_ref, 0)],
    )
    .await?;
    let leader_before_invite = leader.session_mut().last_server_sequence();
    let peer_before_invite = peer.session_mut().last_server_sequence();
    leader.session_mut().begin_party_icon_capture();
    peer.session_mut().begin_party_icon_capture();
    party(&mut leader, Some(PartyIntent::Invite(peer_ref))).await?;
    let neutral = [(leader_ref, 0), (peer_ref, 0)];
    let (inviter_pending, invitee_pending) = tokio::join!(
        shield_push(
            &mut leader,
            peer_ref,
            "inviter_pending_push",
            leader_before_invite,
            neutral,
            [(leader_ref, 4), (peer_ref, 2)]
        ),
        shield_push(
            &mut peer,
            leader_ref,
            "invitee_pending_push",
            peer_before_invite,
            neutral,
            [(leader_ref, 1), (peer_ref, 0)]
        ),
    );
    let (inviter_pending_bytes, _, _, _, inviter_pending_receipt) = inviter_pending?;
    let (invitee_pending_bytes, _, _, _, invitee_pending_receipt) = invitee_pending?;
    captures.write("s02-inviter_pending_push.bin", inviter_pending_bytes)?;
    captures.write("s02-invitee_pending_push.bin", invitee_pending_bytes)?;
    let (invitee_bytes, _, _, invitee_rows, invitee_receipt) = icon(
        &mut peer,
        leader_ref,
        "invitee",
        [(leader_ref, 1), (peer_ref, 0)],
    )
    .await?;
    let (invited_bytes, invited_shield, invited_skull, invited_rows, invited_receipt) = icon(
        &mut leader,
        peer_ref,
        "invited",
        [(leader_ref, 4), (peer_ref, 2)],
    )
    .await?;
    if (invited_shield, invited_skull) != (2, 0) {
        return Err(format!("inviter icons observed={invited_shield}/{invited_skull}").into());
    }
    captures.write(CAPTURES[0], invited_bytes)?;

    let state = party(&mut peer, None).await?;
    let leader_name = live_player_name(&leader, leader_ref)?;
    let peer_name = live_player_name(&leader, peer_ref)?;
    let handle = super::full_row_s02::invitation_handle(&state, &leader_name)?;
    let leader_sequence = leader.session_mut().last_server_sequence();
    let peer_sequence = peer.session_mut().last_server_sequence();
    leader.session_mut().begin_party_icon_capture();
    peer.session_mut().begin_party_icon_capture();
    party(&mut peer, Some(PartyIntent::Accept(handle))).await?;
    let (member_push, leader_push) = tokio::join!(
        shield_push(
            &mut leader,
            peer_ref,
            "member_push",
            leader_sequence,
            [(leader_ref, 4), (peer_ref, 2)],
            [(leader_ref, 4), (peer_ref, 3)]
        ),
        shield_push(
            &mut peer,
            leader_ref,
            "leader_push",
            peer_sequence,
            [(leader_ref, 1), (peer_ref, 0)],
            [(leader_ref, 4), (peer_ref, 3)]
        ),
    );
    let (member_push_bytes, _, _, member_push_rows, member_push_receipt) = member_push?;
    let (leader_push_bytes, _, _, leader_push_rows, leader_push_receipt) = leader_push?;
    for observer in [&mut leader, &mut peer] {
        require_joined_roster(
            &party(observer, None).await?,
            (leader_ref, &leader_name),
            (peer_ref, &peer_name),
        )?;
    }
    let (member_bytes, peer_shield, peer_skull, member_rows, member_receipt) = icon(
        &mut leader,
        peer_ref,
        "member",
        [(leader_ref, 4), (peer_ref, 3)],
    )
    .await?;
    let (leader_bytes, leader_shield, leader_skull, leader_rows, leader_receipt) = icon(
        &mut peer,
        leader_ref,
        "leader",
        [(leader_ref, 4), (peer_ref, 3)],
    )
    .await?;
    if (peer_shield, peer_skull) != (3, 0) || (leader_shield, leader_skull) != (4, 0) {
        return Err(format!(
            "joined icons observed={peer_shield}/{peer_skull} {leader_shield}/{leader_skull}"
        )
        .into());
    }
    captures.write(CAPTURES[1], member_bytes)?;
    captures.write(CAPTURES[2], leader_bytes)?;
    let expected = format!(
        "peer_identity={}\npeer_generation={}\nleader_identity={}\nleader_generation={}\ninvited_shield={invited_shield}\ninvited_skull={invited_skull}\nmember_shield={peer_shield}\nmember_skull={peer_skull}\nleader_shield={leader_shield}\nleader_skull={leader_skull}\n{invited_receipt}{member_receipt}{leader_receipt}{invitee_receipt}{member_push_receipt}{leader_push_receipt}{inviter_pending_receipt}{invitee_pending_receipt}",
        hex(&peer_ref.identity),
        peer_ref.generation,
        hex(&leader_ref.identity),
        leader_ref.generation,
    );
    let previous_sessions = [
        leader.join_snapshot().game_session_id,
        peer.join_snapshot().game_session_id,
    ];
    service_peer_during(&mut peer, logout(&mut leader, clients.url)).await?;
    require_unpartied(&party(&mut peer, None).await?)?;
    check_pending_events(&mut peer)?;
    super::full_row_s02::require_durable_unpartied(clients).await?;
    if inventory_contents(&peer)? != peer_inventory
        || carried_tree(clients).await? != durable_inventory
    {
        return Err("S02 peer inventory changed after the inviter logged out".into());
    }
    logout(&mut peer, clients.url).await?;
    drop((leader, peer));
    let mut leader = connect_character(clients, 0x4b, 0).await?;
    admission_capacity(&mut leader, 0, "client-relog", leader_capacity).await?;
    let mut peer = service_peer_during(&mut leader, async {
        let mut peer = connect_character(clients, 0x4c, 1).await?;
        admission_capacity(&mut peer, 1, "client-relog", peer_capacity).await?;
        Ok(peer)
    })
    .await?;
    if leader.join_snapshot().game_session_id == previous_sessions[0]
        || peer.join_snapshot().game_session_id == previous_sessions[1]
    {
        return Err("S02 logout verification reused a session".into());
    }
    require_unpartied(&party(&mut leader, None).await?)?;
    require_unpartied(&party(&mut peer, None).await?)?;
    let (leader_ref, peer_ref) = (own(&leader)?, own(&peer)?);
    wait_for_pair_visibility(&mut leader, &mut peer, leader_ref, peer_ref).await?;
    let (relog_leader, _, _, relog_leader_rows, relog_leader_receipt) = icon(
        &mut leader,
        peer_ref,
        "relog_leader",
        [(leader_ref, 0), (peer_ref, 0)],
    )
    .await?;
    let (relog_peer, _, _, relog_peer_rows, relog_peer_receipt) = icon(
        &mut peer,
        leader_ref,
        "relog_peer",
        [(leader_ref, 0), (peer_ref, 0)],
    )
    .await?;
    for (name, bytes) in CAPTURES[3..8].iter().zip([
        invitee_bytes,
        member_push_bytes,
        leader_push_bytes,
        relog_leader,
        relog_peer,
    ]) {
        captures.write(name, bytes)?;
    }
    captures.write(
        "s02-expected.txt",
        format!(
            "{expected}{relog_leader_receipt}{relog_peer_receipt}fresh_leader_identity={}\nfresh_leader_generation={}\nfresh_peer_identity={}\nfresh_peer_generation={}\n\n{invited_rows}{invitee_rows}{member_push_rows}{leader_push_rows}{member_rows}{leader_rows}{relog_leader_rows}{relog_peer_rows}",
            hex(&leader_ref.identity), leader_ref.generation, hex(&peer_ref.identity), peer_ref.generation,
        ),
    )?;
    check_pending_events(&mut leader)?;
    check_pending_events(&mut peer)?;
    super::full_row_s02::require_durable_unpartied(clients).await?;
    if inventory_contents(&leader)? != leader_inventory
        || inventory_contents(&peer)? != peer_inventory
        || carried_tree(clients).await? != durable_inventory
    {
        return Err("S02 client inventory changed across the party scenario and relog".into());
    }
    logout(&mut leader, clients.url).await?;
    logout(&mut peer, clients.url).await?;
    Ok(())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let start = std::time::Instant::now();
    let result = verdict::observe(async {
        let mut captures = CaptureDirectory::new()?;
        verdict::indexed_timeout(Duration::from_secs(120), journey(clients, &mut captures))
            .await
            .map_err(|_| "S02 live capture timed out")??;
        replay(captures).await
    })
    .await;
    let (status, detail) = match result {
        Ok(()) => ("PASS", "live-party-icons-and-client-reducer".to_owned()),
        Err(error) => ("FAIL", error.to_string().replace('\n', " ")),
    };
    evidence(&format!(
        "e2e_all scenario=S02.client status={status} seconds={:.3} evidence={detail}",
        start.elapsed().as_secs_f64()
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepted_join_rejects_incorrect_members_even_with_correct_icons() {
        let leader = EntityRef {
            identity: [1; 16],
            generation: 2,
        };
        let peer = EntityRef {
            identity: [2; 16],
            generation: 3,
        };
        let member = |entity, name: &str, leader, handle| runtime::party::PartyEntry {
            handle,
            name: name.into(),
            leader,
            expires_at: 0,
            party_spell_remaining_ms: None,
            channel: None,
            list: vec![oteryn_protocol_oteryn::party::PartyListEntity {
                entity,
                name: name.into(),
                vocation: 0,
                summon: false,
                distance: 1,
                health_percent: Some(100),
                mana_percent: Some(100),
                skull: None,
                portrait: None,
                portrait_colours: [[0; 3]; 4],
            }],
        };
        let mut joined = runtime::party::PartyResult::refused(runtime::party::PartyDisposition::Ok);
        let check = |result: &runtime::party::PartyResult| {
            require_joined_roster(result, (leader, "Leader"), (peer, "Peer"))
        };
        assert!(check(&joined).is_err());
        joined.members = vec![
            member(leader, "Leader", true, 1),
            member(peer, "Peer", false, 2),
        ];
        assert!(check(&joined).is_ok());
        let mut wrong = joined.clone();
        wrong.members[1].list[0].entity.generation -= 1;
        assert!(check(&wrong).is_err());
        let mut wrong = joined.clone();
        wrong.members[1].leader = true;
        assert!(check(&wrong).is_err());
        let mut wrong = joined.clone();
        wrong.members[1] = wrong.members[0].clone();
        assert!(check(&wrong).is_err());
        joined.invitations.push(joined.members[1].clone());
        assert!(check(&joined).is_err());
    }

    #[test]
    fn duplicate_and_rejected_party_replies_are_not_fresh() {
        assert!(require_fresh_party_reply(CommandStatus::Accepted).is_ok());
        assert!(require_fresh_party_reply(CommandStatus::DuplicateReplay).is_err());
        assert!(require_fresh_party_reply(CommandStatus::Rejected).is_err());
    }

    #[test]
    fn relog_check_rejects_retained_membership_or_invitation() {
        let mut state = runtime::party::PartyResult::refused(runtime::party::PartyDisposition::Ok);
        assert!(require_unpartied(&state).is_ok());
        state.members.push(runtime::party::PartyEntry {
            list: vec![],
            handle: 1,
            name: "Party leader".into(),
            leader: true,
            expires_at: 0,
            party_spell_remaining_ms: None,
            channel: None,
        });
        assert!(require_unpartied(&state).is_err());
        state.invitations = std::mem::take(&mut state.members);
        assert!(require_unpartied(&state).is_err());
    }

    #[test]
    fn icon_check_rejects_extra_duplicate_and_incorrect_icons() {
        let leader = EntityRef {
            identity: [1; 16],
            generation: 2,
        };
        let peer = EntityRef {
            identity: [2; 16],
            generation: 3,
        };
        let expected = [(leader, 4), (peer, 3)];
        let icons = [
            party_skull::PartyIcon {
                entity: leader,
                shield: 4,
                skull: 0,
            },
            party_skull::PartyIcon {
                entity: peer,
                shield: 3,
                skull: 0,
            },
        ];
        assert!(check_icons(&icons, expected).is_ok());
        assert!(check_icons(&[icons[0], icons[1], icons[1]], expected).is_err());
        assert!(check_icons(&[icons[0], icons[0]], expected).is_err());
        assert!(
            check_icons(
                &[
                    party_skull::PartyIcon {
                        shield: 3,
                        ..icons[0]
                    },
                    icons[1]
                ],
                expected
            )
            .is_err()
        );
        assert!(
            check_icons(
                &[
                    party_skull::PartyIcon {
                        skull: 3,
                        ..icons[0]
                    },
                    icons[1]
                ],
                expected
            )
            .is_err()
        );
    }
}
