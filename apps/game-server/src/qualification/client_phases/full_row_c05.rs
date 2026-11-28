//! C05 — parameter spells (locate/find person and named targets).
//!
//! Concrete player scenario derived from the C05 audit/matrix row and its chat,
//! parameter-cast, Exiva-preference, and PostgreSQL owner tests:
//! 1. Prepare the dedicated caster at level 8, then admit it and the ordinary target.
//!    Obtain the target's served name.
//! 2. Enable Allow All and prove the exact nearby locate reply and 20-mana cost.
//! 3. Disable Allow All and prove the caster is refused without cost.
//! 4. Log out and readmit the target, then prove the exact denial and refusal survived.
use super::full_row_c01::admission_error;
use super::*;
use oteryn_dev_client::{
    ChatDisposition, ChatIntent, ChatLine, ChatSpeechMode, DevClientSession, SessionEvent,
};
use oteryn_protocol_oteryn::{exiva, logout::LogoutResult};
use std::io::{Read, Seek, SeekFrom};

const MANA_POTION: u32 = 268;

const ACTIONS: &[&str] = &["allow", "locate", "deny", "refusal", "fresh-admission"];

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    character_prep::declare_seeded("C05", "level-8-exiva-build", "learn and cast Exiva");
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(90), verdict::observe(journey(clients))).await;
    let result = match result {
        Ok(result) => result,
        Err(_) => Err("step deadline: observed timeout while awaiting C05 server reply".into()),
    };
    if let Err(error) = &result {
        evidence(&format!("C05_GAP {error}"));
    }
    evidence(&format!(
        "SEAM_EVIDENCE e2e_all scenario=C05.full status={} seconds={:.3} evidence={}",
        if result.is_ok() { "PASS" } else { "FAIL" },
        started.elapsed().as_secs_f64(),
        result.as_ref().err().map_or_else(
            || "observed-all-required-actions".to_owned(),
            |error| super::full_row_c04::evidence_token(&error.to_string()),
        ),
    ));
}

async fn setting(client: &mut DevClientSession, payload: &[u8]) -> TestResult<Vec<u8>> {
    let reply = client
        .session_mut()
        .gated_command(
            exiva::CAPABILITY_EXIVA_SETTINGS_V1,
            exiva::COMMAND_TYPE_EXIVA_SETTINGS,
            payload,
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!(
            "settings step refused: status={:?} payload={:?}",
            reply.status, reply.payload
        )
        .into());
    }
    Ok(reply.payload)
}

pub(super) fn own_name(client: &DevClientSession) -> TestResult<String> {
    let entities = client
        .world_entities()
        .ok_or("name step missing entity snapshot")?;
    entities
        .iter()
        .find(|entry| entry.entity.identity == *entities.own_identity())
        .and_then(|entry| entry.display_name)
        .ok_or("name step missing own display name")?
        .as_str()
        .map(str::to_owned)
        .map_err(|error| format!("name step invalid UTF-8: {error:?}").into())
}

pub(super) async fn cast(
    client: &mut DevClientSession,
    target: &str,
) -> TestResult<(oteryn_dev_client::ChatOutcome, Vec<String>)> {
    client.take_events();
    let reply = client
        .chat(&ChatIntent::Say {
            mode: ChatSpeechMode::Say,
            text: format!("exiva \"{target}\""),
        })
        .await?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut messages = Vec::new();
    loop {
        for event in client.take_events() {
            if let SessionEvent::ChatLine(delta) = event
                && let ChatLine::Private { speaker_name, text } = delta.value
                && speaker_name == "Game"
            {
                messages.push(text);
            }
        }
        if !messages.is_empty() || tokio::time::Instant::now() >= deadline {
            break;
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
    Ok((reply, messages))
}

pub(super) async fn connect_caster(clients: &SeamClients<'_>) -> TestResult<DevClientSession> {
    prepare_caster(clients, false).await
}

fn preparation_busy_reason(log: &str, command_offset: usize) -> TestResult<&str> {
    let field =
        |line: &str, prefix: &str| line.split_ascii_whitespace().any(|field| field == prefix);
    let mut joins = log
        .lines()
        .filter(|line| field(line, "event=join_progress") && field(line, "phase=snapshot_flushed"));
    let trace = joins
        .next()
        .and_then(|line| {
            line.split_ascii_whitespace()
                .find(|field| field.starts_with("trace="))
        })
        .filter(|_| joins.next().is_none())
        .ok_or("C05 preparation could not identify one caster admission trace")?;
    let mut refusals = log
        .get(command_offset..)
        .ok_or("C05 preparation log offset invalid")?
        .lines()
        .filter(|line| field(line, "event=logout_busy") && field(line, trace));
    let reason = refusals
        .next()
        .filter(|_| refusals.next().is_none())
        .ok_or("C05 preparation Busy has no unique Server reason for this request")?;
    if !reason
        .split_ascii_whitespace()
        .any(|field| field.starts_with("ts="))
        || !(field(reason, "stage=release_retry_lifted")
            || field(reason, "stage=release_offline_training"))
    {
        return Err(format!("C05 preparation Busy cannot be retried: {reason}").into());
    }
    Ok(reason)
}

async fn logout_caster_preparation(
    client: &mut DevClientSession,
    log: &mut std::fs::File,
    admission_offset: u64,
) -> TestResult {
    const MAX_DIAGNOSTICS_BYTES: u64 = 2 * 1024 * 1024;
    const MAX_ATTEMPTS: usize = 3;

    for attempt in 1..=MAX_ATTEMPTS {
        let command_offset = usize::try_from(log.seek(SeekFrom::End(0))? - admission_offset)?;
        let reply = client.session_mut().logout().await?;
        match (reply.status, reply.result) {
            (CommandStatus::Accepted, Some(LogoutResult::Accepted)) => return Ok(()),
            (CommandStatus::Rejected, Some(LogoutResult::Busy)) => {
                evidence(&format!(
                    "C05_PREPARATION_LOGOUT attempt={attempt} wire_code=3 reply={reply:?}"
                ));
                log.seek(SeekFrom::Start(admission_offset))?;
                let mut diagnostics = String::new();
                (&mut *log)
                    .take(MAX_DIAGNOSTICS_BYTES + 1)
                    .read_to_string(&mut diagnostics)?;
                if diagnostics.len() as u64 > MAX_DIAGNOSTICS_BYTES {
                    return Err("C05 preparation diagnostics exceed the log bound".into());
                }
                let reason = preparation_busy_reason(&diagnostics, command_offset)?;
                evidence(&format!(
                    "C05_PREPARATION_BUSY attempt={attempt} server={reason}"
                ));
                if attempt < MAX_ATTEMPTS {
                    client.service_liveness(Duration::from_millis(250)).await?;
                } else {
                    return Err(
                        format!("C05 caster preparation logout remained Busy: {reply:?}").into(),
                    );
                }
            }
            _ => return Err(format!("C05 caster preparation logout refused: {reply:?}").into()),
        }
    }
    Err("C05 caster preparation logout attempt bound exhausted".into())
}

async fn prepare_caster(
    clients: &SeamClients<'_>,
    supply_mana_potion: bool,
) -> TestResult<DevClientSession> {
    let mut log = std::fs::File::open(required("NODE_BOOT_CAST_EVIDENCE_LOG")?)?;
    let admission_offset = log.seek(SeekFrom::End(0))?;
    let mut initial = connect_character(clients, 0xc5, 0)
        .await
        .map_err(|error| admission_error("caster-initial-admission", error))?;
    let old_session = initial.join_snapshot().game_session_id;
    request_fixture_control_at(
        "NODE_BOOT_CONTROL_SOCKET",
        uuid_text(old_session.as_bytes()),
        "--profile",
        "c05-exiva".into(),
    )
    .await?;
    if supply_mana_potion {
        character_prep::grant_item(&initial, MANA_POTION, 1).await?;
    }
    logout_caster_preparation(&mut initial, &mut log, admission_offset).await?;
    drop(initial);
    let mut caster = connect_character(clients, 0xc5, 0)
        .await
        .map_err(|error| admission_error("caster-preparation", error))?;
    if caster.join_snapshot().game_session_id == old_session {
        return Err("C05 caster preparation reused its original session".into());
    }
    if full_e2ef7::player_level(&mut caster).await? != 8 {
        return Err("Exiva caster did not admit at level 8".into());
    }
    let (max_health, max_mana, _) = oteryn_gameplay_characters::vitals::maxima(
        "sorcerer",
        8,
        oteryn_protocol_oteryn::actor_spell::MAX_VITAL_POOL,
        oteryn_protocol_oteryn::actor_spell::MAX_SOUL,
    )
    .ok_or("caster preparation has no source vitals")?;
    if !caster.actor_vitals().is_some_and(|vitals| {
        vitals.max_health == max_health && vitals.max_mana == max_mana && vitals.mana >= 20
    }) {
        return Err(format!(
            "caster preparation did not load level-8 sorcerer vitals: {:?}",
            caster.actor_vitals()
        )
        .into());
    }
    Ok(caster)
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let identity =
        character_prep::dedicated_character(clients, "NODE_BOOT_EXIVA_ACCOUNT_ID").await?;
    let caster_clients = identity.clients(clients);
    let target_identity =
        character_prep::dedicated_character(clients, "NODE_BOOT_C05_TARGET_ACCOUNT").await?;
    let target_clients = target_identity.clients(clients);
    let mut caster = prepare_caster(&caster_clients, true).await?;
    let mut target = connect_character(&target_clients, 0xc6, 0)
        .await
        .map_err(|error| admission_error("target-admission", error))?;
    let target_name = own_name(&target)?;
    let initial = exiva::PlayerList::decode(&setting(&mut target, &[5]).await?)
        .ok_or("initial settings list invalid")?;
    if initial.modes != 30 || !initial.players.is_empty() {
        return Err(
            format!("initial Exiva settings differ from expected defaults: {initial:?}").into(),
        );
    }
    let caster_position = caster.world_spatial().actor_position;
    let target_position = target.world_spatial().actor_position;
    if caster_position.floor != target_position.floor
        || caster_position
            .x
            .abs_diff(target_position.x)
            .max(caster_position.y.abs_diff(target_position.y))
            >= 5
    {
        return Err(format!(
            "C05 expected adjacent spawn positions, got {caster_position:?} and {target_position:?}"
        )
        .into());
    }
    if setting(&mut target, &[0, 1]).await? != [1] {
        return Err("allow step missing committed [1] reply".into());
    }
    let list = exiva::PlayerList::decode(&setting(&mut target, &[5]).await?)
        .ok_or("allow step invalid settings list")?;
    if list.modes != 1 || !list.players.is_empty() {
        return Err(format!("allow step observed modes={}", list.modes).into());
    }
    evidence(&format!(
        "C05_CHECK {} PASS accepted-settings-reply",
        ACTIONS[0]
    ));

    let catalog = caster
        .session_mut()
        .gated_snapshot(
            oteryn_protocol_oteryn::actor_spell_catalog::STATE_DOMAIN_ACTOR_SPELL_CATALOG,
        )
        .ok_or("step=locate-eligibility observed=no-served-spell-catalog")?;
    let entries = oteryn_protocol_oteryn::actor_spell_catalog::decode_catalog(&catalog.payload)
        .map_err(|error| format!("step=locate-eligibility observed=invalid-catalog:{error:?}"))?;
    if let Some(gap) = locate_eligibility(&entries) {
        return Err(gap.into());
    }
    let before = caster
        .actor_vitals()
        .copied()
        .ok_or("locate step missing vitals")?;
    let (reply, messages) = cast(&mut caster, &target_name).await?;
    let after = caster
        .actor_vitals()
        .copied()
        .ok_or("locate step missing post-cast vitals")?;
    if reply.status != CommandStatus::Accepted
        || reply.disposition != ChatDisposition::Ok
        || before.mana.checked_sub(20) != Some(after.mana)
        || messages != [format!("{target_name} is standing next to you.")]
    {
        return Err(format!("locate step command={} observed status={:?} disposition={:?} mana={}->{} replies={messages:?}", reply.command_id, reply.status, reply.disposition, before.mana, after.mana).into());
    }
    evidence(&format!(
        "C05_CHECK {} PASS locate-reply-and-mana-delta",
        ACTIONS[1]
    ));

    // Let the existing two-second spell cooldown elapse before the first refusal.
    // The paid cast depleted mana, so restore it through one real inventory use.
    let spell_ready = tokio::time::Instant::now() + Duration::from_secs(2);
    let potion = provisioning::item_reference(&provisioning::item_index()?, MANA_POTION)?;
    let handle = caster
        .inventory()
        .and_then(|inventory| {
            inventory
                .entries
                .iter()
                .find(|entry| entry.item_definition_ref == potion)
        })
        .map(|entry| entry.handle)
        .ok_or("C05 caster has no provisioned Mana Potion")?;
    let result = caster.use_item(handle).await?;
    if result.status != CommandStatus::Accepted
        || result.disposition != oteryn_protocol_oteryn::world_object::UseDisposition::Committed
    {
        return Err(format!("C05 Mana Potion USE refused: {result:?}").into());
    }
    let potion_deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while !caster
        .actor_vitals()
        .is_some_and(|vitals| vitals.mana == vitals.max_mana)
    {
        if tokio::time::Instant::now() >= potion_deadline {
            return Err("C05 Mana Potion did not restore the full mana pool".into());
        }
        caster.service_liveness(Duration::from_millis(50)).await?;
    }
    while tokio::time::Instant::now() < spell_ready {
        caster.service_liveness(Duration::from_millis(25)).await?;
        target.service_liveness(Duration::from_millis(25)).await?;
    }

    if setting(&mut target, &[0, 0]).await? != [1] {
        return Err("deny step missing committed [1] reply".into());
    }
    let denied = exiva::PlayerList::decode(&setting(&mut target, &[5]).await?)
        .ok_or("deny step invalid settings list")?;
    if denied.modes != 0 || !denied.players.is_empty() {
        return Err(format!("deny step observed {denied:?}").into());
    }
    evidence(&format!(
        "C05_CHECK {} PASS observed-deny-settings",
        ACTIONS[2]
    ));
    let before_refusal = caster
        .actor_vitals()
        .copied()
        .ok_or("refusal step missing vitals")?;
    if before_refusal.mana != before_refusal.max_mana {
        return Err("refusal step expected an unspent mana pool".into());
    }
    let (refused, messages) = cast(&mut caster, &target_name).await?;
    let after_refusal = caster
        .actor_vitals()
        .copied()
        .ok_or("refusal step missing post-cast vitals")?;
    let protected =
        "The character you are trying to find with Exiva is currently protected from your spell.";
    if refused.status != CommandStatus::Rejected
        || refused.disposition != ChatDisposition::Rejected
        || before_refusal != after_refusal
        || messages != [protected]
    {
        return Err(format!("refusal step observed status={:?} disposition={:?} replies={messages:?} vitals_changed={}", refused.status, refused.disposition, before_refusal != after_refusal).into());
    }
    evidence(&format!("C05_CHECK {} PASS protected-no-cost", ACTIONS[3]));

    let old_session = target.join_snapshot().game_session_id;
    let logout = target.session_mut().logout().await?;
    if logout.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("fresh-admission step logout refused: {:?}", logout.result).into());
    }
    drop(target);
    let mut target = connect_character(&target_clients, 0xc7, 0)
        .await
        .map_err(|error| admission_error("target-readmission", error))?;
    if target.join_snapshot().game_session_id == old_session {
        return Err("fresh-admission step reused game session".into());
    }
    let list = exiva::PlayerList::decode(&setting(&mut target, &[5]).await?)
        .ok_or("fresh-admission step invalid settings list")?;
    if list != denied {
        return Err(format!("fresh-admission step observed modes={}", list.modes).into());
    }
    let before = caster
        .actor_vitals()
        .copied()
        .ok_or("fresh refusal missing vitals")?;
    if before.mana != before.max_mana {
        return Err("fresh refusal expected an unspent mana pool".into());
    }
    let (refused, messages) = cast(&mut caster, &target_name).await?;
    let after = caster
        .actor_vitals()
        .copied()
        .ok_or("fresh refusal missing post-cast vitals")?;
    if refused.status != CommandStatus::Rejected
        || refused.disposition != ChatDisposition::Rejected
        || before != after
        || messages != [protected]
    {
        return Err(format!(
            "fresh-admission refusal observed status={:?} disposition={:?} before={before:?} after={after:?} replies={messages:?}",
            refused.status, refused.disposition
        )
        .into());
    }
    evidence(&format!("C05_CHECK {} PASS durable-denial", ACTIONS[4]));
    for client in [&mut caster, &mut target] {
        let logout = client.session_mut().logout().await?;
        if logout.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
            return Err(format!("C05 final logout refused: {:?}", logout.result).into());
        }
    }
    Ok(())
}

fn locate_eligibility(
    entries: &[oteryn_protocol_oteryn::actor_spell_catalog::SpellCatalogEntry],
) -> Option<String> {
    match entries.iter().find(|entry| entry.words.eq_ignore_ascii_case("exiva")) {
        Some(entry) if entry.available => None,
        Some(entry) => Some(format!("step=locate-eligibility observed=exiva-unavailable required-level={} learned={} need=prepared-exiva-eligibility", entry.level, entry.learned)),
        None => Some("step=locate-eligibility observed=exiva-absent-from-vocation-catalogue need=served-exiva-for-admitted-vocation".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_requires_one_timestamped_busy_on_the_caster_trace() -> TestResult {
        let join = "ts=1 event=join_progress trace=caster phase=snapshot_flushed\n";
        let busy = "ts=2 event=logout_busy trace=caster stage=release_retry_lifted";
        assert_eq!(
            preparation_busy_reason(&format!("{join}{busy}"), join.len())?,
            busy
        );
        for other in [
            "ts=2 event=logout_busy trace=other stage=release_retry_lifted",
            "ts=2 event=logout_busy trace=caster stage=foreground_demand",
            "event=logout_busy trace=caster stage=release_retry_lifted",
        ] {
            assert!(preparation_busy_reason(&format!("{join}{other}"), join.len()).is_err());
        }
        assert!(preparation_busy_reason(&format!("{join}{busy}\n{busy}"), join.len()).is_err());
        Ok(())
    }

    #[test]
    fn missing_exiva_is_distinct_from_a_cast_refusal() {
        assert_eq!(
            locate_eligibility(&[]).as_deref(),
            Some(
                "step=locate-eligibility observed=exiva-absent-from-vocation-catalogue need=served-exiva-for-admitted-vocation"
            )
        );
    }
}
