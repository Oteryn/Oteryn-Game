//! W04 client replay capture: the real RAID_SCHEDULE_QUERY state reply and the refused malformed
//! query. The consumer is `apply` in `apps/client/src/features/0149-raid-schedule/protocol.rs`.
use super::*;
use oteryn_dev_client::{DevClientSession, SessionEvent, client_runtime::raid_schedule as wire};
use oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity;
use oteryn_protocol_oteryn::refusal_detail::{
    CAPABILITY_REFUSAL_DETAIL_V1, RefusalDetail, split_refusal_detail,
};

pub(super) fn matches_malformed_query_refusal(capabilities: &[u32], payload: &[u8]) -> bool {
    capabilities.contains(&CAPABILITY_REFUSAL_DETAIL_V1)
        && split_refusal_detail(payload) == Ok((&[][..], Some(RefusalDetail::NotPossible)))
}

use sha2::{Digest, Sha256};
use std::fmt::Write as _;
use std::io::Write as _;

pub(super) fn assert_raid_commit(
    client: &DevClientSession,
    reply: &oteryn_dev_client::client_runtime::server_mechanic::ServerMechanicResponse,
    state: &wire::RaidScheduleState,
) -> TestResult {
    let log = std::env::var_os("NODE_BOOT_CAST_EVIDENCE_LOG")
        .ok_or("missing node evidence log for raid commit")?;
    let log = std::fs::read_to_string(log)?;
    let session = u128::from_be_bytes(*client.join_snapshot().game_session_id.as_bytes());
    let command = format!("session={session:032x} command_id={}", reply.command_id);
    let sequence = format!("{command} server_sequence={}", reply.server_sequence);
    let snapshot = format!(
        "{command} running={} committed_steps={} active_creatures={}",
        state.running, state.committed_steps, state.active_creatures
    );
    let find = |event: &str, fields: &str| -> TestResult<usize> {
        let token = format!("event={event} ");
        let mut matches = log
            .lines()
            .enumerate()
            .filter(|(_, line)| line.contains(&token) && line.ends_with(fields));
        let (index, line) = matches
            .next()
            .ok_or_else(|| format!("missing {event}: {fields}"))?;
        if matches.next().is_some() {
            return Err(format!("duplicate {event}: {fields}").into());
        }
        evidence(line);
        Ok(index)
    };
    if find("raid_commit_snapshot", &snapshot)? >= find("raid_result_sequence", &sequence)? {
        return Err("raid result sequence preceded its committed snapshot".into());
    }
    Ok(())
}

pub(super) async fn advance_to_badger_slot(
    clients: &SeamClients<'_>,
    row: &str,
) -> TestResult<i64> {
    if !cfg!(feature = "qualification-clock")
        || std::env::var("OTERYN_W04_SCHEDULE_ROW").as_deref() != Ok(row)
    {
        return Err(format!("missing disposable Badger clock scope for {row}").into());
    }
    let path = std::path::PathBuf::from(
        std::env::var_os("OTERYN_QUALIFICATION_CLOCK_FILE")
            .ok_or("missing qualification clock file")?,
    );
    if std::fs::read_to_string(&path)?.trim() != "0" {
        return Err("Badger requires an unused qualification clock".into());
    }

    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let (due, last_end, check_ordinal): (i64, i64, String) = sqlx::query_as(
        "SELECT s.next_check_at_ms, c.last_end_at_ms, s.check_ordinal::text
         FROM game_world_raid_schedules s
         JOIN game_world_raid_scheduler_clocks c USING (world_id, reset_epoch)
         WHERE s.world_id = encode($1, 'hex')::uuid AND s.raid_key = 'raid:badger'
         AND s.last_fired_at_ms IS NULL",
    )
    .bind(clients.world.as_slice())
    .fetch_one(&mut db)
    .await?;
    // Crystal 201189f8, data-global/raids/raids.xml: 180 minutes global margin.
    let slot = due.max(
        last_end
            .checked_add(10_800_000)
            .ok_or("Badger slot overflow")?,
    );
    let now = i64::try_from(oteryn_error_codes::unix_ms())?;
    if check_ordinal != "0" || slot <= now {
        return Err(format!("Badger clock was not at the first gated check: ordinal={check_ordinal} due={due} last_end={last_end} now={now}").into());
    }
    let elapsed = slot.checked_sub(now).ok_or("Badger clock overflow")?;
    let next = path.with_extension("w04-next");
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&next)?
        .write_all(elapsed.to_string().as_bytes())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&next, std::fs::Permissions::from_mode(0o644))?;
    }
    std::fs::rename(next, path)?;
    evidence(&format!(
        "FIXTURE row={row} world={} badger_draw_ordinal=0 elapsed_ms={elapsed} earliest_ms={slot}",
        uuid_text(&clients.world)
    ));
    Ok(slot)
}

// Crystal 201189f8 Badger rectangle in the pinned Global coordinate frame.
fn badger_tile((x, y, floor): (i32, i32, i32)) -> bool {
    floor == 7 && (32633..=32715).contains(&x) && (31645..=31708).contains(&y)
}

#[test]
fn badger_placement_rejects_outside_tiles() {
    assert!(badger_tile((32633, 31645, 7)));
    assert!(badger_tile((32715, 31708, 7)));
    for tile in [
        (32632, 31645, 7),
        (32716, 31708, 7),
        (32633, 31644, 7),
        (32715, 31709, 7),
        (32633, 31645, 6),
    ] {
        assert!(!badger_tile(tile));
    }
}

fn assert_badger_schedule(log: &str, firing: &str) -> TestResult {
    let prefix = format!("event=w04_badger_schedule firing={firing} ");
    let mut records = log.lines().filter_map(|line| line.strip_prefix(&prefix));
    if records.next() != Some("margin_ms=10800000 mean_interval_s=86400")
        || records.next().is_some()
    {
        return Err(format!("missing or incorrect Badger schedule for firing {firing}").into());
    }
    Ok(())
}

#[test]
fn w04_rejects_short_margin_and_doubled_interval() -> TestResult {
    let prefix = "event=w04_badger_schedule firing=abc ";
    let expected = format!("{prefix}margin_ms=10800000 mean_interval_s=86400");
    assert_badger_schedule(&expected, "abc")?;
    for wrong in [
        expected.replace("10800000", "7200000"),
        expected.replace("86400", "172800"),
        format!("{expected}\n{expected}"),
        expected.replace("firing=abc", "firing=def"),
    ] {
        assert!(assert_badger_schedule(&wrong, "abc").is_err());
    }
    Ok(())
}

pub(super) async fn assert_badger_slot(clients: &SeamClients<'_>, slot: i64) -> TestResult {
    // Crystal 201189f8, data-global/raids/abdendriel/badgers.xml: one 100-Badger
    // wave due at one second. The durable legacy scheduler has 60-second slots.
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let (firing, fired, due, wave, completion, identities): (String, i64, i64, i64, i64, Vec<i16>) =
        sqlx::query_as(
            "SELECT replace(f.firing_id::text, '-', ''), f.fired_at_ms, f.deadline_ms, w.committed_at_ms, done.committed_at_ms,
                ARRAY(SELECT CASE
                         WHEN c.wave = 0 AND c.entry = 0
                           AND c.creature_key = 'oteryn:creature.badger'
                           AND c.state = 1 AND p.placed
                           AND p.recorded_at_ms BETWEEN w.committed_at_ms AND done.committed_at_ms
                         THEN c.creature_index ELSE -1::smallint END
                     FROM game_world_raid_creatures c
                     LEFT JOIN game_world_raid_creature_placements p
                     USING (firing_id, channel_id, wave, entry, creature_index)
                     WHERE c.firing_id = f.firing_id AND c.channel_id = w.channel_id
                     ORDER BY c.wave, c.entry, c.creature_index)
         FROM game_world_raid_firings f
         JOIN game_world_raid_step_receipts w USING (firing_id)
         JOIN game_world_raid_step_receipts done USING (firing_id, channel_id)
         WHERE f.world_id = encode($1, 'hex')::uuid AND f.raid_key = 'raid:badger'
           AND w.channel_id = encode($2, 'hex')::uuid
           AND f.ordinal = 1
           AND w.step_ordinal = 0 AND w.action_kind = 2
           AND done.step_ordinal = 1 AND done.action_kind = 3
           AND NOT EXISTS (
               SELECT 1 FROM game_world_raid_firings extra
               WHERE extra.world_id = f.world_id AND extra.raid_key = f.raid_key
                 AND extra.firing_id <> f.firing_id
           )",
        )
        .bind(clients.world.as_slice())
        .bind(clients.channel.as_slice())
        .fetch_one(&mut db)
        .await?;
    let log = std::env::var_os("NODE_BOOT_CAST_EVIDENCE_LOG")
        .ok_or("missing node evidence log for raid placements")?;
    let log = std::fs::read_to_string(log)?;
    assert_badger_schedule(&log, &firing)?;
    let mut placements = std::collections::BTreeMap::new();
    for line in log.lines().filter(|line| {
        line.contains("event=raid_placement ")
            && line
                .split_whitespace()
                .any(|field| field.strip_prefix("firing=") == Some(firing.as_str()))
    }) {
        let number = |name: &str| -> TestResult<i32> {
            let prefix = format!("{name}=");
            Ok(line
                .split_whitespace()
                .find_map(|field| field.strip_prefix(&prefix))
                .ok_or_else(|| format!("missing placement {name}: {line}"))?
                .parse()?)
        };
        let index = number("index")?;
        let position = (number("x")?, number("y")?, number("floor")?);
        if number("wave")? != 0
            || number("entry")? != 0
            || !badger_tile(position)
            || placements.insert(index, position).is_some()
        {
            return Err(format!("invalid Badger placement: {line}").into());
        }
    }
    if !placements.keys().copied().eq(0..100) {
        return Err("missing exact Badger placement identities".into());
    }
    if !(slot..slot + 60_000).contains(&fired)
        || due != fired + 1_000
        || wave != due
        || completion <= wave
        || !identities.into_iter().eq(0..100)
    {
        return Err(format!(
            "Badger slot or wave mismatch: slot={slot} fired={fired} due={due} wave={wave} completion={completion}"
        ).into());
    }
    evidence(&format!(
        "W04_TIMING slot={slot} fired={fired} due={due} wave={wave} completion={completion}"
    ));
    Ok(())
}

pub(super) fn log_malformed_refusal(id: u64, sequence: u64, status: CommandStatus, payload: &[u8]) {
    evidence(&format!(
        "W04_REFUSAL command_id={id} server_sequence={sequence} status={status:?} payload={payload:?}"
    ));
}

const ROW_BUDGET: Duration = Duration::from_secs(120);

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let relog_deadline = tokio::time::Instant::now() + ROW_BUDGET;
    let mut client = connect_world(clients, 0xfd).await?;
    if !client
        .selected_capabilities()
        .contains(&wire::CAPABILITY_RAID_SCHEDULE_V1)
    {
        return Err("admission did not offer raid-schedule capability 149".into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(90);
    let mut observation = RaidObservation::begin(&mut client, clients, deadline).await?;
    let (_, initial) = query(&mut client).await?;
    observation.drain(&mut client)?;
    if !initial.raid_key.is_empty()
        || initial.running
        || initial.committed_steps != 0
        || initial.active_creatures != 0
    {
        return Err(format!("expected idle schedule before Badger wave: {:?}", initial).into());
    }
    let slot = advance_to_badger_slot(clients, "W04.client").await?;
    let mut wave = None;
    let mut pre_wave = None;
    verdict::Harness::global().bounded_wait(deadline, "observe-badger");
    let (wave, reply) = loop {
        let (reply, state) = observe_query(&mut client, &mut observation).await?;
        match (
            state.raid_key.as_str(),
            state.running,
            state.committed_steps,
            state.active_creatures,
        ) {
            ("", false, 0, 0) if pre_wave.is_none() => {}
            ("raid:badger", true, 0, 0) if wave.is_none() => {
                assert_raid_commit(&client, &reply, &state)?;
                pre_wave = Some(reply);
            }
            ("raid:badger", true, 1, 100) if pre_wave.is_some() => {
                assert_raid_commit(&client, &reply, &state)?;
                wave = Some(reply);
            }
            ("raid:badger", false, 2, 100)
                if wave
                    .as_ref()
                    .is_some_and(|prior| prior.server_sequence < reply.server_sequence) =>
            {
                assert_raid_commit(&client, &reply, &state)?;
                break (wave.take().ok_or("missing running wave")?, reply);
            }
            _ => return Err(format!("unexpected Badger phase: {state:?} reply={reply:?}").into()),
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "expected running Badger wave and exact completed state: saw_wave={} observed={state:?}", wave.is_some()
            ).into());
        }
        client.service_liveness(Duration::from_millis(100)).await?;
    };
    let pre_wave = pre_wave.ok_or("missing running pre-wave reply")?;
    assert_badger_slot(clients, slot).await?;
    let refused = client
        .session_mut()
        .gated_command(
            wire::CAPABILITY_RAID_SCHEDULE_V1,
            wire::COMMAND_TYPE_RAID_SCHEDULE_QUERY,
            &[0],
        )
        .await?;
    log_malformed_refusal(
        refused.command_id,
        refused.server_sequence,
        refused.status,
        &refused.payload,
    );
    if refused.status != CommandStatus::Rejected
        || !matches_malformed_query_refusal(client.selected_capabilities(), &refused.payload)
    {
        return Err(format!("malformed query was not refused: {refused:?}").into());
    }
    let (after_refusal, after_state) = observe_query(&mut client, &mut observation).await?;
    if after_refusal.payload != reply.payload {
        return Err("raid schedule changed across the malformed refusal".into());
    }
    assert_raid_commit(&client, &after_refusal, &after_state)?;
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    observation.logout(client, clients).await?;
    let mut fresh = connect_released_character_recording(clients, 0xfc, 1, None).await?;
    let fresh_session = uuid_text(fresh.join_snapshot().game_session_id.as_bytes());
    if session == fresh_session {
        return Err("Badger relog reused the observation session".into());
    }
    let mut fresh_observation = RaidObservation::begin(&mut fresh, clients, relog_deadline).await?;
    observation.assert_relog(&fresh_observation)?;
    let (restored, state) = query(&mut fresh).await?;
    assert_completed_badger(&state)?;
    assert_raid_commit(&fresh, &restored, &state)?;
    assert_badger_slot(clients, slot).await?;
    fresh_observation.drain(&mut fresh)?;
    let root = std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("missing live capture directory")?;
    let bytes = serde_json::to_vec(&serde_json::json!({
        "session": session,
        "pre_wave": (pre_wave.command_id, pre_wave.server_sequence, pre_wave.status as u32, &pre_wave.payload),
        "wave": (wave.command_id, wave.server_sequence, wave.status as u32, &wave.payload),
        "accepted": (reply.command_id, reply.server_sequence, reply.status as u32, &reply.payload),
        "refused": (refused.command_id, refused.server_sequence, refused.status as u32, &refused.payload),
        "after_refusal": (after_refusal.command_id, after_refusal.server_sequence, after_refusal.status as u32, &after_refusal.payload),
        "fresh_session": fresh_session,
        "restored": (restored.command_id, restored.server_sequence, restored.status as u32, &restored.payload),
    }))?;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(Path::new(&root).join("w04-exchange.json"))?
        .write_all(&bytes)?;
    let mut digest = String::with_capacity(64);
    for byte in Sha256::digest(&bytes) {
        write!(digest, "{byte:02x}")?;
    }
    Ok(digest)
}

async fn query(
    client: &mut oteryn_dev_client::DevClientSession,
) -> TestResult<(
    oteryn_dev_client::client_runtime::server_mechanic::ServerMechanicResponse,
    wire::RaidScheduleState,
)> {
    let command_id = client.next_command_id();
    let reply = client
        .session_mut()
        .gated_command(
            wire::CAPABILITY_RAID_SCHEDULE_V1,
            wire::COMMAND_TYPE_RAID_SCHEDULE_QUERY,
            &[],
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        evidence(&format!("W04_REFUSAL reply={reply:?}"));
        return Err(format!("RAID_SCHEDULE_QUERY refusal={reply:?}").into());
    }
    if reply.command_id != command_id {
        return Err(format!("raid query expected command {command_id}, got {reply:?}").into());
    }
    let state = wire::decode_raid_schedule_state(&reply.payload)
        .map_err(|error| format!("raid state malformed: {error:?}"))?;
    Ok((reply, state))
}

pub(super) async fn observe_query(
    client: &mut DevClientSession,
    observation: &mut RaidObservation,
) -> TestResult<(
    oteryn_dev_client::client_runtime::server_mechanic::ServerMechanicResponse,
    wire::RaidScheduleState,
)> {
    // The wave can commit between any two requests. Each observation is a
    // single command and a refusal cannot be replaced by a later observation.
    let result = query(client).await;
    observation.drain(client)?;
    result
}

fn assert_completed_badger(state: &wire::RaidScheduleState) -> TestResult {
    // The admitted Badger variant has one wave of 100 and one completion step.
    if state.raid_key != "raid:badger"
        || state.running
        || state.committed_steps != 2
        || state.active_creatures != 100
    {
        return Err(format!(
            "expected completed Badger wave with 100 retained creatures: {state:?}"
        )
        .into());
    }
    Ok(())
}

#[derive(Default)]
pub(super) struct RaidObservation {
    capacity: Option<InventoryCapacity>,
}

async fn assert_committed_capacity(
    clients: &SeamClients<'_>,
    published: InventoryCapacity,
) -> TestResult {
    // The level-one sorcerer has the Global/Newhaven 600 oz base (D1199).
    // Native item definitions supply centi-ounce weights for this fixture's loadout.
    const LOADOUT: &[(i32, i64, u64)] = &[
        (266, 2, 270),
        (268, 10, 270),
        (2854, 1, 1800),
        (3003, 1, 1800),
        (3031, 50, 10),
        (3355, 1, 2200),
        (3457, 1, 3500),
        (3552, 1, 900),
        (3559, 1, 1800),
        (3561, 1, 2400),
        (3578, 1, 520),
        (21348, 1, 1500),
        (21351, 1, 210),
        (21400, 1, 1400),
        (34017, 1, 500),
    ];
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let (level, vocation, keys, quantities): (i64, String, Vec<String>, Vec<i64>) = sqlx::query_as(
        "WITH RECURSIVE character AS (SELECT encode($1, 'hex')::uuid AS character_id),
         roots AS (
             SELECT item_instance_id FROM game_item_container_slots JOIN character USING (character_id)
             UNION ALL
             SELECT item_instance_id FROM game_character_equipment_slots JOIN character USING (character_id)
         ), carried(item_instance_id) AS (
             SELECT item_instance_id FROM roots
             UNION
             SELECT e.item_instance_id FROM carried c JOIN (
                 SELECT item_instance_id, parent_item_instance_id FROM game_item_container_entries
                 UNION ALL
                 SELECT item_instance_id, parent_item_instance_id FROM game_item_nested_entries
             ) e ON e.parent_item_instance_id = c.item_instance_id
         ), inventory AS (
             SELECT definition_production_key AS key, quantity::bigint AS quantity
             FROM carried JOIN game_item_instances USING (item_instance_id) WHERE lifecycle = 1
         )
         SELECT p.level::bigint, b.vocation,
             ARRAY(SELECT key FROM inventory ORDER BY key, quantity),
             ARRAY(SELECT quantity FROM inventory ORDER BY key, quantity)
         FROM character JOIN game_character_progression_state p USING (character_id)
         JOIN game_character_build_state b USING (character_id)",
    )
    .bind(clients.characters[1].as_slice())
    .fetch_one(&mut db)
    .await?;
    let mut expected: Vec<_> = LOADOUT
        .iter()
        .map(|&(id, quantity, _)| (format!("oteryn:item.tibia.i{id}"), quantity))
        .collect();
    expected.sort_unstable();
    if level != 1 || vocation != "sorcerer" || !keys.into_iter().zip(quantities).eq(expected) {
        return Err("committed W04 character or inventory differs from the capacity oracle".into());
    }
    let carried: u64 = LOADOUT
        .iter()
        .map(|&(_, quantity, weight)| quantity as u64 * weight)
        .sum();
    let committed = InventoryCapacity::from_carried(60_000, carried)
        .ok_or("committed W04 capacity is outside the wire range")?;
    if published != committed {
        return Err(format!(
            "capacity publication {published:?} differs from committed {committed:?}"
        )
        .into());
    }
    evidence(&format!(
        "W04_CAPACITY_READBACK character={} level={level} vocation={vocation} carried={carried} capacity={} free={}",
        uuid_text(&clients.characters[1]),
        committed.capacity,
        committed.free
    ));
    Ok(())
}

impl RaidObservation {
    pub(super) async fn begin(
        client: &mut DevClientSession,
        clients: &SeamClients<'_>,
        deadline: tokio::time::Instant,
    ) -> TestResult<Self> {
        let mut observation = Self::default();
        loop {
            observation.drain(client)?;
            if let Some(published) = observation.capacity {
                assert_committed_capacity(clients, published).await?;
                return Ok(observation);
            }
            if tokio::time::Instant::now() >= deadline {
                return Err("missing initial inventory capacity publication".into());
            }
            client.service_liveness(Duration::from_millis(100)).await?;
        }
    }

    fn observe_capacity(&mut self, update: InventoryCapacity) -> TestResult {
        if let Some(initial) = self.capacity {
            return Err(format!(
                "unexpected inventory capacity publication during Badger observation: {initial:?} -> {update:?}"
            )
            .into());
        }
        self.capacity = Some(update);
        Ok(())
    }

    pub(super) fn assert_relog(&self, fresh: &Self) -> TestResult {
        if self.capacity.is_none() || self.capacity != fresh.capacity {
            return Err(format!(
                "inventory capacity changed across Badger observation relog: {:?} -> {:?}",
                self.capacity, fresh.capacity
            )
            .into());
        }
        Ok(())
    }

    pub(super) async fn logout(
        &mut self,
        mut client: DevClientSession,
        clients: &SeamClients<'_>,
    ) -> TestResult {
        use oteryn_protocol_oteryn::{
            MessageType,
            achievement_notices::STATE_DOMAIN_ACCOUNT_ACHIEVEMENT_NOTICES,
            container_tree::STATE_DOMAIN_CONTAINER_VIEWS,
            decode_state_delta, decode_wire_envelope,
            item_view::{STATE_DOMAIN_CHARACTER_INVENTORY, STATE_DOMAIN_OPEN_CONTAINER},
            world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
            world_spatial_entities::{
                DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2, DeltaSidecar, EntityFields,
                decode_world_spatial_entities_delta_with_sidecar,
            },
            zones_nologout::{STATE_DOMAIN_SERVER_MESSAGES, decode_server_notification},
        };

        self.drain(&mut client)?;
        let mut last_sequence = client.last_server_sequence();
        let fields = EntityFields::selected(client.selected_capabilities());
        let baseline = self
            .capacity
            .ok_or("missing admission capacity before logout")?;
        // Admission was already checked. No capacity publication is allowed during logout.
        let mut capacity = super::harness_support::CapacityAssertions::new(
            client.selected_capabilities(),
            baseline,
            u64::from(baseline.capacity - baseline.free),
            0,
        )?;
        let frames =
            super::harness_support::asserted_logout_frames(client, clients.url, &mut capacity)
                .await?;
        for frame in frames {
            let envelope = decode_wire_envelope(&frame)?;
            let sequence = envelope.server_sequence();
            if sequence != 0 {
                if last_sequence.checked_add(1) != Some(sequence) {
                    return Err(format!("unexpected logout frame sequence {sequence}").into());
                }
                last_sequence = sequence;
            }
            if envelope.message_type() != MessageType::StateDelta {
                continue;
            }
            let delta = decode_state_delta(envelope.payload())?;
            match delta.domain_id {
                STATE_DOMAIN_ACCOUNT_ACHIEVEMENT_NOTICES
                | STATE_DOMAIN_CHARACTER_INVENTORY
                | STATE_DOMAIN_CONTAINER_VIEWS
                | STATE_DOMAIN_OPEN_CONTAINER => {
                    return Err(format!(
                        "unexpected collateral domain {} during Badger logout at sequence {sequence}",
                        delta.domain_id
                    ).into());
                }
                STATE_DOMAIN_SERVER_MESSAGES => {
                    let notice = decode_server_notification(delta.payload)
                        .map_err(|error| format!("invalid logout server message: {error:?}"))?;
                    reject_raid_announcement(&notice.message)?;
                }
                STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY
                    if delta.delta_type == DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2 =>
                {
                    let (_, _, sidecar) =
                        decode_world_spatial_entities_delta_with_sidecar(delta.payload, fields)
                            .map_err(|error| {
                                format!("invalid logout visibility delta: {error:?}")
                            })?;
                    if let Some(DeltaSidecar::InventoryCapacity(update)) = sidecar {
                        self.observe_capacity(update)?;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    pub(super) fn drain(&mut self, client: &mut DevClientSession) -> TestResult {
        let duplicates = client.take_duplicate_outcomes();
        if !duplicates.is_empty() {
            return Err(format!("unexpected duplicate raid outcomes: {duplicates:?}").into());
        }
        for event in client.take_events() {
            match event {
                SessionEvent::InventoryCapacity(delta) => {
                    if delta.server_sequence != 1 {
                        return Err(format!(
                            "inventory capacity must be the first post-admission frame: {delta:?}"
                        )
                        .into());
                    }
                    self.observe_capacity(delta.value)?;
                    evidence(&format!(
                        "W04_INVENTORY_CAPACITY server_sequence={} capacity={} free={}",
                        delta.server_sequence, delta.value.capacity, delta.value.free
                    ));
                }
                SessionEvent::Inventory(_)
                | SessionEvent::ContainerViews(_)
                | SessionEvent::OpenContainer(_)
                | SessionEvent::AchievementEarned(_) => {
                    return Err(format!(
                        "unexpected collateral event during Badger observation: {event:?}"
                    )
                    .into());
                }
                SessionEvent::ServerMessage(delta) => {
                    reject_raid_announcement(&delta.value)?;
                }
                _ => {}
            }
        }
        Ok(())
    }
}

fn reject_raid_announcement(
    message: &oteryn_protocol_oteryn::zones_nologout::ServerMessage,
) -> TestResult {
    Err(format!("unexpected server message during unannounced Badger raid: {message:?}").into())
}

#[test]
fn w04_rejects_announcement_as_status_text() {
    use oteryn_protocol_oteryn::zones_nologout::ServerMessage;
    assert!(reject_raid_announcement(&ServerMessage::StatusText("Badgers!".into())).is_err());
}

#[test]
fn w04_inventory_capacity_accepts_one_baseline_and_rejects_collateral() -> TestResult {
    let initial = InventoryCapacity {
        capacity: 60_000,
        free: 37_730,
    };
    let mut original = RaidObservation::default();
    assert!(original.assert_relog(&RaidObservation::default()).is_err());
    original.observe_capacity(initial)?;
    assert!(original.observe_capacity(initial).is_err());
    let changed = InventoryCapacity {
        free: 37_729,
        ..initial
    };
    assert!(original.observe_capacity(changed).is_err());
    let mut fresh = RaidObservation::default();
    fresh.observe_capacity(initial)?;
    original.assert_relog(&fresh)?;
    let mut changed_fresh = RaidObservation::default();
    changed_fresh.observe_capacity(changed)?;
    assert!(original.assert_relog(&changed_fresh).is_err());
    Ok(())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(ROW_BUDGET, verdict::observe(journey(clients))).await {
        Ok(Ok(observed)) => evidence(&format!(
            "e2e_all scenario=W04.client status=CAPTURED evidence={observed}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=W04.client status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=W04.client status=FAIL evidence=timeout"),
    }
}
