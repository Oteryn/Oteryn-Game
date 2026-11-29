//! P17 client replay capture: the real Exiva List payloads after the target denies everyone, adds
//! a named player and removes it again, plus the rejection of a malformed SetModes. The
//! consumer is the native Exiva result handler in `apps/client`.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::exiva::{
    CAPABILITY_EXIVA_SETTINGS_V1, COMMAND_TYPE_EXIVA_SETTINGS, PlayerList,
};

fn capture(root: &Path, name: &str, bytes: &[u8]) -> TestResult {
    use std::io::Write;

    std::fs::File::create_new(root.join(name))?.write_all(bytes)?;
    Ok(())
}

pub(super) fn fresh_capture_root(variable: &str) -> TestResult<std::path::PathBuf> {
    let root =
        std::path::PathBuf::from(std::env::var_os(variable).ok_or("P17 capture directory absent")?);
    if !root.symlink_metadata()?.is_dir() || root.read_dir()?.next().is_some() {
        return Err("P17 capture directory must be fresh and empty".into());
    }
    Ok(root)
}

pub(super) fn capture_digest(files: [&[u8]; 6]) -> String {
    use sha2::{Digest, Sha256};

    let mut digest = Sha256::new();
    for bytes in files {
        digest.update((bytes.len() as u64).to_be_bytes());
        digest.update(bytes);
    }
    digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>()
}

pub(super) async fn privacy_revision(clients: &SeamClients<'_>) -> TestResult<u64> {
    use sqlx::Connection;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let revision: Option<String> = sqlx::query_scalar(
        "SELECT revision::text FROM game_character_spell_privacy WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(clients.characters[0].as_slice())
    .fetch_optional(&mut database)
    .await?;
    Ok(revision.map_or(Ok(0), |value| value.parse())?)
}

pub(super) async fn assert_persisted(
    clients: &SeamClients<'_>,
    modes: u8,
    players: &[[u8; 16]],
    revision: u64,
) -> TestResult {
    use sqlx::Connection;

    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let (preferences, observed_revision): (serde_json::Value, String) = sqlx::query_as(
        "SELECT preferences, revision::text FROM game_character_spell_privacy
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(clients.characters[0].as_slice())
    .fetch_one(&mut database)
    .await?;
    let expected = serde_json::json!({
        "allow_all": modes & 1 != 0,
        "allow_player_whitelist": modes & 2 != 0,
        "allow_own_guild": modes & 4 != 0,
        "allow_own_party": modes & 8 != 0,
        "allow_vip_list": modes & 16 != 0,
        "allow_guild_whitelist": true,
        "player_whitelist": players,
        "guild_whitelist": [],
    });
    if observed_revision.parse::<u64>()? != revision {
        return Err(format!("P17 stored revision {observed_revision} != {revision}").into());
    }
    if preferences != expected {
        return Err(format!("P17 stored preferences {preferences} != {expected}").into());
    }
    evidence(&format!(
        "E2E_P17_POSTGRES modes={modes} players={players:?}"
    ));
    Ok(())
}

pub(super) fn check_custody_event(
    event: &oteryn_dev_client::SessionEvent,
    inventory: Option<&oteryn_dev_client::CharacterInventory>,
) -> TestResult {
    use oteryn_dev_client::SessionEvent;
    let changed = match event {
        SessionEvent::Inventory(delta) => inventory != Some(&delta.value),
        SessionEvent::OpenContainer(delta) => {
            delta.value.container_handle.is_some() || !delta.value.entries.is_empty()
        }
        SessionEvent::ContainerViews(delta) => !delta.value.views.is_empty(),
        SessionEvent::AchievementEarned(_) => true,
        _ => false,
    };
    if changed {
        return Err(format!("P17 unexpected custody or grant frame: {event:?}").into());
    }
    Ok(())
}

/// Check events queued before the terminal reply as well as the shared TLS drain.
pub(super) async fn logout_with_custody(client: &mut DevClientSession, url: &str) -> TestResult {
    let inventory = client.inventory().cloned();
    harness_support::asserted_logout(client, url).await?;
    for event in client.take_events() {
        check_custody_event(&event, inventory.as_ref())?;
    }
    if client.inventory() != inventory.as_ref() {
        return Err("P17 logout changed inventory".into());
    }
    Ok(())
}

pub(super) async fn settings(
    client: &mut DevClientSession,
    payload: &[u8],
) -> TestResult<oteryn_dev_client::client_runtime::raw_feature::GatedCommandResult> {
    let inventory = client.inventory().cloned();
    let reply = client
        .session_mut()
        .gated_command(
            CAPABILITY_EXIVA_SETTINGS_V1,
            COMMAND_TYPE_EXIVA_SETTINGS,
            payload,
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        evidence(&format!("E2E_P17_REFUSAL {reply:?}"));
    }
    for event in client.take_events() {
        check_custody_event(&event, inventory.as_ref())?;
    }
    if client.inventory() != inventory.as_ref() {
        return Err("P17 Exiva settings changed inventory".into());
    }
    Ok(reply)
}

async fn accepted(
    client: &mut DevClientSession,
    payload: &[u8],
) -> TestResult<(Vec<u8>, u64, u64)> {
    let reply = settings(client, payload).await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("settings {payload:?} refused: {reply:?}").into());
    }
    Ok((reply.payload, reply.server_sequence, reply.command_id))
}

async fn list(client: &mut DevClientSession) -> TestResult<(Vec<u8>, PlayerList, u64, u64)> {
    let (payload, sequence, command) = accepted(client, &[5]).await?;
    let decoded = PlayerList::decode(&payload).ok_or("server List undecodable")?;
    Ok((payload, decoded, sequence, command))
}

fn own_name(client: &DevClientSession) -> TestResult<String> {
    let entities = client.world_entities().ok_or("entity snapshot absent")?;
    entities
        .iter()
        .find(|entry| entry.entity.identity == *entities.own_identity())
        .and_then(|entry| entry.display_name)
        .ok_or("own display name absent")?
        .as_str()
        .map(str::to_owned)
        .map_err(|error| format!("own name invalid UTF-8: {error:?}").into())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let capture_root = fresh_capture_root("E2E_P17_CLIENT_CAPTURE_DIR")?;
    let capture_root = capture_root.as_path();
    let mut caster = connect_character(clients, 0x43, 1).await?;
    let caster_name = own_name(&caster)?;
    logout_with_custody(&mut caster, clients.url).await?;
    drop(caster);
    let mut target = connect_character(clients, 0x42, 0).await?;
    let (_, initial, _, _) = list(&mut target).await?;
    if matches!(initial.modes, 0 | 2) || !initial.players.is_empty() {
        return Err(format!(
            "expected a distinct enabled mode and no explicit entries: {initial:?}"
        )
        .into());
    }
    let initial_revision = privacy_revision(clients).await?;
    let capture_session = uuid_text(target.join_snapshot().game_session_id.as_bytes());

    if accepted(&mut target, &[0, 0]).await?.0 != [1] {
        return Err("SetModes(0) lacked the accepted receipt".into());
    }
    let (denied_bytes, denied, denied_sequence, denied_command) = list(&mut target).await?;
    if denied.modes != 0 || !denied.players.is_empty() {
        return Err(format!("deny-all List mismatch: {denied:?}").into());
    }
    capture(capture_root, "p17-denied.bin", &denied_bytes)?;

    let mode_receipt = accepted(&mut target, &[0, 2]).await?;
    let (empty_bytes, empty, empty_seq, empty_id) = list(&mut target).await?;
    if mode_receipt.0 != [1] || empty
            != (PlayerList {
                modes: 2,
                players: Vec::new(),
            })
    {
        return Err("SetModes(2) did not enable the empty explicit list".into());
    }
    let mut add = vec![6];
    add.extend(caster_name.as_bytes());
    let add_receipt = accepted(&mut target, &add).await?;
    if add_receipt.0 != [1] {
        return Err("AddName lacked the accepted receipt".into());
    }
    let (allowed_bytes, allowed, allowed_sequence, allowed_command) = list(&mut target).await?;
    let [(caster_id, listed_name)] = allowed.players.as_slice() else {
        return Err(format!("allow List mismatch: {allowed:?}").into());
    };
    if allowed.modes != 2 || *caster_id != clients.characters[1] || listed_name != &caster_name {
        return Err(format!("allow List mismatch: {allowed:?}").into());
    }
    capture(capture_root, "p17-allowed.bin", &allowed_bytes)?;

    let refusal = settings(&mut target, &[0, 32]).await?;
    let (status, refused, refused_sequence, refused_command) = (
        refusal.status,
        refusal.payload,
        refusal.server_sequence,
        refusal.command_id,
    );
    if status != CommandStatus::Rejected || refused != [0] {
        return Err(format!("malformed SetModes: status={status:?} payload={refused:?}").into());
    }
    capture(capture_root, "p17-refused.bin", &refused)?;
    let (after_bytes, _, _, _) = list(&mut target).await?;
    if after_bytes != allowed_bytes {
        return Err("malformed SetModes changed the allow list".into());
    }

    let previous_session = target.join_snapshot().game_session_id;
    logout_with_custody(&mut target, clients.url).await?;
    drop(target);
    let mut target = connect_character(clients, 0x45, 0).await?;
    let retained_session = target.join_snapshot().game_session_id;
    let (retained_bytes, retained, retained_sequence, retained_command) = list(&mut target).await?;
    if retained_session == previous_session || retained != allowed {
        return Err(format!("fresh admission did not retain named permissions: expected {allowed:?}, got {retained:?}").into());
    }
    assert_persisted(clients, 2, &[*caster_id], initial_revision + 3).await?;
    capture(capture_root, "p17-retained.bin", &retained_bytes)?;

    let mut remove = vec![2];
    remove.extend(caster_id);
    let (remove_payload, remove_seq, remove_id) = accepted(&mut target, &remove).await?;
    if remove_payload != [1] {
        return Err("RemovePlayer lacked the accepted receipt".into());
    }
    let (removed_bytes, removed, removed_sequence, removed_command) = list(&mut target).await?;
    if removed.modes != 2 || !removed.players.is_empty() {
        return Err(format!("removal List mismatch: {removed:?}").into());
    }
    capture(capture_root, "p17-removed.bin", &removed_bytes)?;
    let previous_session = target.join_snapshot().game_session_id;
    logout_with_custody(&mut target, clients.url).await?;
    drop(target);
    let mut target = connect_character(clients, 0x44, 0).await?;
    if target.join_snapshot().game_session_id == previous_session
        || list(&mut target).await?.1 != removed
    {
        return Err("fresh admission did not retain the removed list".into());
    }
    assert_persisted(clients, 2, &[], initial_revision + 4).await?;
    // Leave the target's permissions as found.
    if accepted(&mut target, &[0, initial.modes]).await?.0 != [1]
        || list(&mut target).await?.1 != initial
    {
        return Err("restoring the target's initial settings did not take".into());
    }
    logout_with_custody(&mut target, clients.url).await?;
    release_row_characters(clients).await?;
    let id_hex: String = caster_id.iter().map(|byte| format!("{byte:02x}")).collect();
    if !(0 < denied_sequence
        && denied_sequence < allowed_sequence
        && allowed_sequence < refused_sequence
        && 0 < retained_sequence
        && retained_sequence < removed_sequence)
    {
        return Err("P17 capture results are out of order".into());
    }
    let binding = format!(
        "{capture_session}:{denied_sequence}:{allowed_sequence}:{refused_sequence}:{}:{retained_sequence}:{removed_sequence}",
        uuid_text(retained_session.as_bytes())
    );
    let mut expected = format!(
        "binding={binding}\ndenied_modes={}\nallowed_modes={}\nplayer={id_hex} {caster_name}\nremoved_modes={}\nrefused_status={status:?}\ndenied_command={denied_command}\nallowed_command={allowed_command}\nrefused_command={refused_command}\nretained_command={retained_command}\nremoved_command={removed_command}\nremove_receipt={remove_id}:{remove_seq}:{}\n",
        denied.modes, allowed.modes, removed.modes, remove_payload[0]
    );
    append_edit_frame(&mut expected, "mode_receipt", mode_receipt.2, mode_receipt.1, &mode_receipt.0);
    append_edit_frame(&mut expected, "empty_list", empty_id, empty_seq, &empty_bytes);
    append_edit_frame(&mut expected, "add_receipt", add_receipt.2, add_receipt.1, &add_receipt.0);
    capture(capture_root, "p17-expected.txt", expected.as_bytes())?;
    let fingerprint = capture_digest([
        &allowed_bytes,
        &denied_bytes,
        expected.as_bytes(),
        &refused,
        &removed_bytes,
        &retained_bytes,
    ]);
    Ok(format!("{binding}:{fingerprint}"))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(Duration::from_secs(120), verdict::observe(journey(clients)))
        .await
    {
        Ok(Ok(expected)) => evidence(&format!(
            "e2e_all scenario=P17.client status=CAPTURED evidence={expected}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=P17.client status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=P17.client status=FAIL evidence=timeout"),
    }
}

pub(super) fn append_edit_frame(metadata: &mut String, name: &str, command: u64, sequence: u64, payload: &[u8]) {
    use std::fmt::Write as _;
    let _ = write!(metadata, "{name}={command}:{sequence}");
    for byte in payload {
        let _ = write!(metadata, ":{byte}");
    }
    metadata.push('\n');
}
