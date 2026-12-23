//! Capture the real capability-64 receipts consumed by the native M01 client adapter.
use super::*;
use oteryn_dev_client::client_runtime::target_move::{
    WalkDisposition, WalkResponse, project, send,
};
use oteryn_dev_client::native_session::GatedCommandResult;
use oteryn_protocol_oteryn::target_move::*;

// The whole qualification tree is test-only (lib.rs); the D295 gate needs the load gated too.
#[cfg(test)]
#[allow(dead_code)] // The UI replay also uses this capture format.
#[path = "../../../../../tools/qualification/e2e_all/m01_replay.rs"]
mod m01_replay;

pub(super) async fn run_packet(clients: &SeamClients<'_>, scenario: &str) {
    match verdict::observe(journey(clients, scenario)).await {
        Ok(()) => evidence(&format!("e2e_capture scenario={scenario} status=CAPTURED")),
        Err(error) => {
            evidence(&format!("M01_CLIENT_CAPTURE_GAP {error}"));
            evidence(&format!(
                "e2e_all scenario={scenario} status=FAIL evidence=movement-relog-or-replay-failed",
            ));
        }
    }
}

struct Capture {
    root: std::path::PathBuf,
    run: String,
    batch: String,
    session: String,
    scenario: String,
    prefix: &'static str,
}

impl Capture {
    fn start(client: &Client, scenario: &str) -> TestResult<Self> {
        let root = std::path::PathBuf::from(required("E2E_ALL_CAPTURE_DIR")?);
        let run = required("M01_CAPTURE_RUN")?;
        let batch = required("OTERYN_E2E_ROW_BATCH")?;
        if run.is_empty()
            || run.contains(char::is_whitespace)
            || !m01_replay::selects_m01(&batch, scenario)
        {
            return Err(
                "M01 requires a fresh run identity and a batch selecting the M01 row".into(),
            );
        }
        let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
        let capture = Self {
            root,
            run,
            batch,
            session,
            scenario: scenario.to_owned(),
            prefix: m01_replay::capture_prefix(scenario)?,
        };
        capture.write(
            "run",
            format!(
                "{} {} {} {}\n",
                capture.scenario, capture.batch, capture.run, capture.session
            )
            .as_bytes(),
        )?;
        Ok(capture)
    }

    fn write(&self, name: &str, bytes: &[u8]) -> TestResult {
        use sha2::{Digest, Sha256};
        use std::io::Write;
        let file = format!("{}-{name}", self.prefix);
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(self.root.join(&file))?
            .write_all(bytes)?;
        let digest: String = Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        evidence(&format!(
            "M01_CAPTURE_FILE scenario={} name={file} sha256={digest}",
            self.scenario
        ));
        Ok(())
    }

    fn walk_landings(&self, client: &mut Client, sequences: &[u64]) -> TestResult {
        if sequences.len() != m01_replay::LANDINGS.len() {
            return Err("M01 capture needs exactly four autowalk landings".into());
        }
        let native = client.session_mut();
        let caps = native
            .selected_capabilities()
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>();
        self.write("capabilities", caps.join(" ").as_bytes())?;
        for (name, sequence) in m01_replay::LANDINGS
            .into_iter()
            .zip(sequences.iter().copied())
        {
            let delta = native
                .raw_world_entity_deltas()
                .iter()
                .find(|delta| delta.server_sequence == sequence)
                .ok_or("M01 live landing delta no longer retained")?;
            let mut bytes = format!("{} {sequence}\n", self.session).into_bytes();
            bytes.extend_from_slice(&delta.payload);
            self.write(name, &bytes)?;
        }
        Ok(())
    }

    fn finish(self) -> TestResult {
        self.write("complete", format!("{}\n", self.scenario).as_bytes())
    }

    async fn command(
        &self,
        client: &mut oteryn_dev_client::DevClientSession,
        name: &str,
        intent: TargetMoveIntent,
    ) -> TestResult<u64> {
        client.session_mut().capture_command_result();
        let response = match intent {
            TargetMoveIntent::Walk(position) => send(client.session_mut(), position).await,
            intent => {
                let payload = encode_target_move_intent(intent)
                    .map_err(|error| format!("M01 {name} encode: {error:?}"))?;
                project(
                    &client
                        .session_mut()
                        .gated_command(
                            CAPABILITY_TARGET_MOVE_V1,
                            COMMAND_TYPE_TARGET_MOVE_INTENT,
                            &payload,
                        )
                        .await?,
                )
            }
        };
        if !client.session_mut().take_duplicate_outcomes().is_empty() {
            return Err(format!("M01 {name}: duplicate command reply").into());
        }
        let expected = WalkResponse {
            status: CommandStatus::Accepted,
            disposition: Some(WalkDisposition::Accepted),
        };
        let frame = client
            .session_mut()
            .take_command_result_capture()
            .ok_or("M01 command result frame was not retained")?;
        let (_, receipt) = GatedCommandResult::decode_wire_frame(&frame)?;
        let response = response.map_err(|error| format!(
            "M01 {name} malformed result command_id={} server_sequence={} status={:?} payload={:?}: {error}",
            receipt.command_id, receipt.server_sequence, receipt.status, receipt.payload
        ))?;
        if response != expected {
            return Err(format!(
                "M01 {name} command_id={} server_sequence={} observed {response:?}, expected {expected:?}",
                receipt.command_id, receipt.server_sequence
            ).into());
        }
        let mut bytes = format!("{}\n", self.session).into_bytes();
        bytes.extend(frame);
        self.write(name, &bytes)?;
        Ok(receipt.server_sequence)
    }
}

type Client = oteryn_dev_client::DevClientSession;
const LANDING_DEADLINE: Duration = Duration::from_secs(8);

// The retained temple corridor is x=32369, floor -7. Assert each fixed landing.
fn temple(north: u16) -> ActorPosition {
    ActorPosition {
        x: 32369,
        y: i32::from(32238 - north),
        floor: 7,
    }
}

fn position(client: &Client) -> ActorPosition {
    client.world_spatial().actor_position
}

fn own_motion(client: &Client) -> Option<oteryn_protocol_oteryn::actor_motion::ActorMotion> {
    let entities = client.world_entities()?;
    entities
        .iter()
        .find(|entity| &entity.entity.identity == entities.own_identity())?
        .motion
}

// The archived Tibia 15.30 appearances give ground speed 100 for IDs 409/410.
// Starting speeds 110/111 map to 278/280 in the pacing table. Both quotient
// durations round up to 400 ms on the 50 ms beat.
const MARBLE_STEP_MS: u32 = 400;

fn verify_step_duration(forecast: u32, receipt: u32, motion: u32) -> TestResult {
    if forecast != MARBLE_STEP_MS || receipt != forecast || motion != forecast {
        return Err(format!(
            "M01 STEP pacing expected={MARBLE_STEP_MS} forecast={forecast} receipt={receipt} motion={motion}"
        )
        .into());
    }
    Ok(())
}

async fn step_once(
    client: &mut Client,
    direction: StepDirection,
    expected: ActorPosition,
) -> TestResult {
    let start = position(client);
    let forecast_index = match direction {
        StepDirection::North => 0,
        StepDirection::East => 1,
        StepDirection::South => 2,
        StepDirection::West => 3,
        _ => return Err("M01 requires a cardinal STEP".into()),
    };
    let before = own_motion(client).ok_or("M01 STEP forecast absent")?;
    let forecast = before.prewalk_ms[forecast_index];
    let outcome =
        harness_support::route_step_observed(client, direction, tile(start)?, tile(expected)?)
            .await?;
    let committed = own_motion(client).ok_or("M01 STEP motion absent")?;
    verify_step_duration(forecast, outcome.step_wait_ms, committed.step_duration_ms)?;
    if committed.translation_revision <= before.translation_revision {
        return Err(format!(
            "M01 STEP translation revision did not advance: {}->{}",
            before.translation_revision, committed.translation_revision
        )
        .into());
    }
    expect_path(
        client,
        "STEP",
        start,
        outcome.result_server_sequence,
        &[expected],
        None,
    )
    .await?;
    evidence(&format!(
        "M01_CHECK step-motion PASS command_id={} server_sequence={} duration_ms={forecast} translation_revision={}",
        outcome.command_id, outcome.result_server_sequence, committed.translation_revision
    ));
    Ok(())
}

async fn observe(
    client: &mut Client,
    label: &str,
    condition: impl Fn(&Client) -> bool,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while !condition(client) {
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("M01 {label} not observed at {:?}", position(client)).into());
        }
        client.service_liveness(Duration::from_millis(10)).await?;
    }
    Ok(())
}

fn landing_is_causal(sequence: u64, boundary: u64, peer_seen: bool) -> bool {
    sequence > boundary && peer_seen
}

async fn expect_path(
    client: &mut Client,
    label: &str,
    start: ActorPosition,
    receipt_sequence: u64,
    landings: &[ActorPosition],
    peer_landing: Option<(
        oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
        ActorPosition,
    )>,
) -> TestResult<Vec<u64>> {
    use oteryn_dev_client::native_session::SessionEvent;
    let mut deadline = tokio::time::Instant::now() + LANDING_DEADLINE;
    let mut sequences = Vec::with_capacity(landings.len());
    let mut previous = start;
    let mut remaining = landings;
    let mut peer_seen = peer_landing.is_none();
    loop {
        for event in checked_events(client, label, false)? {
            let (sequence, at) = match event {
                SessionEvent::WorldSpatial(delta) => {
                    if delta.value.actor_position != previous {
                        return Err(format!("M01 {label} legacy spatial displacement").into());
                    }
                    continue;
                }
                SessionEvent::WorldSpatialEntities(delta) => {
                    if let Some((identity, expected)) = peer_landing {
                        peer_seen |= delta.server_sequence > receipt_sequence
                            && delta.value.update.iter().any(|entity| {
                                entity.entity == identity && entity.position == expected
                            });
                    }
                    (delta.server_sequence, delta.value.actor_position)
                }
                _ => continue,
            };
            if at == previous {
                continue;
            }
            if !landing_is_causal(sequence, receipt_sequence, peer_seen) {
                return Err(format!("M01 {label} premature landing {at:?} sequence={sequence} cutoff={receipt_sequence} peer_seen={peer_seen}").into());
            }
            let Some((expected, rest)) = remaining.split_first() else {
                return Err(format!("M01 {label} moved beyond the expected path to {at:?}").into());
            };
            if &at != expected {
                return Err(
                    format!("M01 {label} expected landing {expected:?}, observed {at:?}").into(),
                );
            }
            sequences.push(sequence);
            previous = at;
            remaining = rest;
            deadline = tokio::time::Instant::now() + LANDING_DEADLINE;
        }
        if remaining.is_empty() {
            return Ok(sequences);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(
                format!("M01 {label} did not reach {remaining:?} from {previous:?}").into(),
            );
        }
        client.service_liveness(Duration::from_millis(10)).await?;
    }
}

fn is_no_way(event: &oteryn_dev_client::native_session::SessionEvent) -> bool {
    use oteryn_dev_client::native_session::SessionEvent;
    use oteryn_protocol_oteryn::tutorial_notices::TutorialNotice;
    matches!(event, SessionEvent::TutorialNotice(delta)
        if matches!(&delta.value, TutorialNotice::StatusText(text) if text == "There is no way."))
}

fn checked_events(
    client: &mut Client,
    label: &str,
    allow_initial_capacity: bool,
) -> TestResult<Vec<oteryn_dev_client::native_session::SessionEvent>> {
    use oteryn_dev_client::native_session::SessionEvent;
    use oteryn_protocol_oteryn::npc_service;
    if !client.session_mut().take_duplicate_outcomes().is_empty() {
        return Err(format!("M01 {label}: duplicate command reply").into());
    }
    let events = client.take_events();
    for event in &events {
        if is_no_way(event) {
            return Err(format!("M01 {label}: There is no way.").into());
        }
        let domain = event.domain_id();
        if harness_support::is_custody_domain(domain)
            || matches!(
                domain,
                npc_service::STATE_DOMAIN_NPC_CONVERSATION
                    | npc_service::STATE_DOMAIN_NPC_TRADE_WINDOW
            )
        {
            return Err(format!("M01 {label}: unexpected domain {domain}").into());
        }
        match event {
            SessionEvent::AchievementEarned(delta) => {
                return Err(format!(
                    "M01 {label}: unexpected achievement at {}",
                    delta.server_sequence
                )
                .into());
            }
            SessionEvent::InventoryCapacity(delta) if !allow_initial_capacity => {
                return Err(format!(
                    "M01 {label}: unexpected capacity {:?} at {}",
                    delta.value, delta.server_sequence
                )
                .into());
            }
            _ => {}
        }
    }
    Ok(events)
}

async fn initial_capacity(
    client: &mut Client,
    expected: ActorPosition,
    committed: oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity,
) -> TestResult {
    use oteryn_dev_client::native_session::SessionEvent;
    // Initial advisory capacity is refreshed every five seconds and can be
    // deferred by the durability holder. No movement command has been sent.
    // The first push after the admission snapshots carries the capacity.
    let first_sequence = client
        .last_server_sequence()
        .checked_add(1)
        .ok_or("M01 capacity sequence overflow")?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    loop {
        let mut capacity = None;
        for event in checked_events(client, "admission", true)? {
            match event {
                SessionEvent::InventoryCapacity(delta) => {
                    if capacity.replace(delta).is_some() {
                        return Err("M01 duplicate initial inventory capacity".into());
                    }
                }
                SessionEvent::WorldSpatial(delta) if delta.value.actor_position != expected => {
                    return Err("M01 movement during admission".into());
                }
                SessionEvent::WorldSpatialEntities(delta)
                    if delta.value.actor_position != expected =>
                {
                    return Err("M01 movement during admission".into());
                }
                _ => {}
            }
        }
        if let Some(capacity) = capacity {
            let mut assertions = harness_support::CapacityAssertions::capacity_baseline(
                client.session_mut().selected_capabilities(),
                committed,
                first_sequence,
            )?;
            assertions.observe_capacity(capacity.value, capacity.server_sequence, &mut None)?;
            evidence(&format!(
                "M01_CHECK initial-capacity PASS total={} free={} server_sequence={}",
                capacity.value.capacity, capacity.value.free, capacity.server_sequence
            ));
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("M01 initial inventory capacity publication missing".into());
        }
        client.service_liveness(Duration::from_millis(10)).await?;
    }
}

fn assert_stationary(
    client: &mut Client,
    label: &str,
    expected: ActorPosition,
    facing: Option<StepDirection>,
) -> TestResult {
    use oteryn_dev_client::native_session::SessionEvent;
    let own = client
        .world_entities()
        .map(|entities| *entities.own_identity());
    for event in checked_events(client, label, false)? {
        let at = match event {
            SessionEvent::WorldSpatial(delta) => delta.value.actor_position,
            SessionEvent::WorldSpatialEntities(delta) => {
                if let Some(facing) = facing {
                    for entity in delta.value.enter.iter().chain(&delta.value.update) {
                        if Some(entity.entity.identity) == own {
                            require_facing(label, facing, actor_direction(entity.detail))?;
                        }
                    }
                }
                delta.value.actor_position
            }
            _ => continue,
        };
        if at != expected {
            return Err(format!("M01 {label} translated to {at:?}").into());
        }
    }
    if position(client) != expected {
        return Err(format!("M01 {label} translated to {:?}", position(client)).into());
    }
    if let Some(facing) = facing {
        require_facing(label, facing, own_facing(client))?;
    }
    Ok(())
}

fn require_facing(
    label: &str,
    expected: StepDirection,
    observed: Option<StepDirection>,
) -> TestResult {
    if observed != Some(expected) {
        return Err(
            format!("M01 {label} expected facing {expected:?}, observed {observed:?}").into(),
        );
    }
    Ok(())
}

fn own_facing(client: &Client) -> Option<StepDirection> {
    let entities = client.world_entities()?;
    actor_direction(
        entities
            .iter()
            .find(|entity| &entity.entity.identity == entities.own_identity())?
            .detail,
    )
}

fn actor_direction(
    detail: oteryn_protocol_oteryn::world_spatial_entities::EntityDetail,
) -> Option<StepDirection> {
    use oteryn_protocol_oteryn::world_spatial_entities::EntityDetail;
    match detail {
        EntityDetail::Actor { direction, .. } | EntityDetail::ActorWithIcons { direction, .. } => {
            Some(direction)
        }
        _ => None,
    }
}

async fn expect_turn(
    client: &mut Client,
    at: ActorPosition,
    before: StepDirection,
    expected: StepDirection,
    boundary: u64,
) -> TestResult {
    use oteryn_dev_client::native_session::SessionEvent;
    let own = *client
        .world_entities()
        .ok_or("M01 own entity view absent")?
        .own_identity();
    let deadline = tokio::time::Instant::now() + LANDING_DEADLINE;
    loop {
        let mut observed = false;
        for event in checked_events(client, "TURN", false)? {
            match event {
                SessionEvent::WorldSpatial(delta) if delta.value.actor_position != at => {
                    return Err("M01 TURN translated in legacy delta".into());
                }
                SessionEvent::WorldSpatialEntities(delta) => {
                    if delta.value.actor_position != at {
                        return Err("M01 TURN translated".into());
                    }
                    for entity in delta
                        .value
                        .update
                        .iter()
                        .filter(|entity| entity.entity.identity == own)
                    {
                        let direction = actor_direction(entity.detail)
                            .ok_or("M01 TURN own actor detail absent")?;
                        if !observed && direction == before && delta.server_sequence <= boundary {
                            continue;
                        }
                        if direction != expected || delta.server_sequence <= boundary {
                            return Err(format!("M01 TURN expected {expected:?} after {boundary}, observed {direction:?} at {}", delta.server_sequence).into());
                        }
                        observed = true;
                    }
                }
                _ => {}
            }
        }
        if observed {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("M01 TURN {expected:?} entity update absent").into());
        }
        client.service_liveness(Duration::from_millis(10)).await?;
    }
}

fn verify_follow_state(
    result: &GatedCommandResult,
    expected: Option<oteryn_protocol_oteryn::world_spatial_entities::EntityRef>,
) -> TestResult {
    let observed = oteryn_protocol_oteryn::attack::decode_attack_target_intent(&result.payload)
        .map_err(|error| format!("M01 FOLLOW_STATE decode: {error:?}"))?;
    if result.status != CommandStatus::Accepted || observed != expected {
        return Err(format!(
            "M01 FOLLOW_STATE sequence={} status={:?} expected={expected:?} observed={observed:?}",
            result.server_sequence, result.status
        )
        .into());
    }
    Ok(())
}

async fn assert_follow_state(
    client: &mut Client,
    expected: Option<oteryn_protocol_oteryn::world_spatial_entities::EntityRef>,
) -> TestResult {
    let result = client
        .session_mut()
        .gated_command(
            oteryn_protocol_oteryn::actor_spell::CAPABILITY_ACTOR_LIVE_STATE_V1,
            COMMAND_TYPE_FOLLOW_STATE,
            &[],
        )
        .await?;
    verify_follow_state(&result, expected)
}

async fn carried_items(
    database: &mut sqlx::PgConnection,
    character: &[u8; 16],
) -> TestResult<String> {
    // Carried custody is bounded by the backpack tree and equipment limits.
    let query = sqlx::query_scalar(
        "WITH RECURSIVE
         roots AS (
             SELECT item_instance_id, world_id, NULL::uuid AS parent, NULL::numeric AS ordinal
             FROM game_item_container_slots WHERE character_id=encode($1,'hex')::uuid
             UNION ALL
             SELECT item_instance_id, world_id, NULL, slot::numeric
             FROM game_character_equipment_slots WHERE character_id=encode($1,'hex')::uuid
         ), edges AS (
             SELECT item_instance_id, world_id, parent_item_instance_id, placement_ordinal
             FROM game_item_container_entries WHERE character_id=encode($1,'hex')::uuid
             UNION ALL
             SELECT item_instance_id, world_id, parent_item_instance_id, placement_ordinal
             FROM game_item_nested_entries
         ), carried AS (
             SELECT * FROM roots
             UNION
             SELECT e.* FROM carried c JOIN edges e
             ON e.world_id=c.world_id AND e.parent_item_instance_id=c.item_instance_id
         )
         SELECT COALESCE(jsonb_agg(jsonb_build_array(c.parent,c.ordinal,to_jsonb(i))
             ORDER BY i.item_instance_id), '[]')::text
         FROM carried c JOIN game_item_instances i USING (item_instance_id, world_id)",
    )
    .bind(character.as_slice())
    .fetch_one(database);
    Ok(tokio::time::timeout(LANDING_DEADLINE, query)
        .await
        .map_err(|_| "M01 carried custody read deadline")??)
}

async fn committed_capacity(
    database: &mut sqlx::PgConnection,
    character: &[u8; 16],
    custody: &str,
) -> TestResult<oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity> {
    use crate::content::ReferenceItemField::Known;
    use crate::content::native_gameplay::ItemProfilesDocument;
    let (level, vocation): (i64, String) = tokio::time::timeout(
        LANDING_DEADLINE,
        sqlx::query_as(
            "SELECT p.level, COALESCE(b.vocation, 'none')
             FROM game_character_progression_state p
             LEFT JOIN game_character_build_state b USING (character_id)
             WHERE p.character_id=encode($1,'hex')::uuid",
        )
        .bind(character.as_slice())
        .fetch_one(database),
    )
    .await
    .map_err(|_| "M01 capacity build read deadline")??;
    // Global's 600 oz starting profile. Keep the fixture level and vocation
    // explicit and derive the free amount from committed items and pinned
    // reference weights, without calling the game's capacity projection.
    if !matches!((level, vocation.as_str()), (1, "sorcerer") | (2, "none")) {
        return Err(
            format!("M01 unexpected capacity fixture level={level} vocation={vocation}").into(),
        );
    }
    let profiles: ItemProfilesDocument = serde_json::from_slice(
        &native_input()?
            .item_profiles
            .as_ref()
            .ok_or("M01 item profiles absent")?
            .bytes,
    )?;
    let items: Vec<serde_json::Value> = serde_json::from_str(custody)?;
    let mut carried = 0_u64;
    for item in items {
        let item = &item[2];
        let profile = profiles
            .records
            .iter()
            .find(|profile| {
                let definition = &profile.production_definition;
                item["definition_family"].as_str() == Some(&definition.family)
                    && item["definition_production_key"].as_str()
                        == Some(&definition.production_key)
                    && item["definition_revision_ref"].as_str() == Some(&definition.revision_ref)
            })
            .ok_or_else(|| {
                format!(
                    "M01 no pinned weight for {}",
                    item["definition_production_key"]
                )
            })?;
        let Known(physical) = &profile.semantics.physical else {
            return Err("M01 carried item lacks pinned physical data".into());
        };
        let Known(weight) = physical.weight else {
            return Err("M01 carried item lacks a pinned weight".into());
        };
        let quantity = item["quantity"]
            .as_u64()
            .ok_or("M01 carried quantity absent")?;
        carried = u64::from(weight)
            .checked_mul(quantity)
            .and_then(|item_weight| carried.checked_add(item_weight))
            .ok_or("M01 carried weight overflow")?;
    }
    let capacity = 60_000_u32;
    let free = capacity
        .checked_sub(u32::try_from(carried)?)
        .ok_or("M01 fixture exceeds Global starting capacity")?;
    Ok(oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity { capacity, free })
}

fn server_evidence_fields<'a>(line: &'a str, event: &str) -> Option<&'a str> {
    let (_, fields) = line.split_once(event)?;
    let fields = fields.strip_prefix(' ')?;
    if let Some(trace) = fields.strip_prefix("trace=") {
        return trace.split_once(' ').map(|(_, fields)| fields);
    }
    Some(fields)
}

// Server commits are timed on one monotonic clock. Wire receipt order alone
// cannot distinguish paced landings from a burst of already committed moves.
#[cfg(test)]
fn verify_commit_pacing(log: &str, session: &str, landings: &[i32]) -> TestResult {
    let session = format!("session={session}");
    if let Some(failure) = log.lines().find(|line| {
        [
            "event=qualification_target_step_refused",
            "event=qualification_target_replan",
        ]
        .into_iter()
        .filter_map(|event| server_evidence_fields(line, event))
        .any(|fields| {
            fields
                .strip_prefix(&session)
                .is_some_and(|rest| rest.starts_with(' '))
        })
    }) {
        return Err(format!("M01 internal target step refused or replanned: {failure}").into());
    }
    let mut commits = log.lines().filter_map(|line| {
        let fields = server_evidence_fields(line, "event=qualification_tile_commit")?;
        fields.strip_prefix(&session)?.strip_prefix(' ')
    });
    // Only this uninterrupted click-to-walk leg has no intervening client action.
    let walk = landings
        .windows(4)
        .position(|tiles| tiles == [32235, 32234, 32233, 32232]);
    // The reference's 50 ms server beat is the maximum scheduling allowance.
    const SERVER_BEAT_US: u64 = 50_000;
    let mut previous = None;
    for (index, y) in landings.iter().enumerate() {
        let fields = commits.next().ok_or("M01 missing server movement commit")?;
        let [at, duration, x, committed_y, floor] =
            fields.split_whitespace().collect::<Vec<_>>()[..]
        else {
            return Err("M01 malformed server movement commit".into());
        };
        if x != "x=32369" || committed_y != format!("y={y}") || floor != "floor=7" {
            return Err(format!("M01 wrong server movement commit for y={y}: {fields}").into());
        }
        let at: u64 = at
            .strip_prefix("at_us=")
            .ok_or("M01 missing commit time")?
            .parse()?;
        let duration: u64 = duration
            .strip_prefix("duration_us=")
            .ok_or("M01 missing committed duration")?
            .parse()?;
        if duration != u64::from(MARBLE_STEP_MS) * 1_000 {
            return Err(format!(
                "M01 committed duration {duration} us at y={y} differs from Global marble cadence of {MARBLE_STEP_MS} ms"
            )
            .into());
        }
        if let Some((last, delay)) = previous
            && at.checked_sub(last).is_none_or(|elapsed| elapsed < delay)
        {
            return Err(format!("M01 early server movement commit at y={y}: last_us={last} required_us={delay} observed_us={at}").into());
        }
        if let Some((last, delay)) = previous
            && walk.is_some_and(|first| (first + 1..first + 4).contains(&index))
            && at - last > delay + SERVER_BEAT_US
        {
            return Err(format!(
                "M01 late uninterrupted autowalk commit at y={y}: previous_us={last} observed_us={at} elapsed_us={} maximum_us={}",
                at - last, delay + SERVER_BEAT_US,
            ).into());
        }
        previous = Some((at, duration));
    }
    if commits.next().is_some() {
        return Err("M01 extra server movement commit".into());
    }
    Ok(())
}

#[cfg(test)]
fn verify_walk_cancellation(log: &str, session: &str, command_id: u64) -> TestResult {
    let prefix = format!("session={session} command_id={command_id} ");
    let mut matches = log.lines().filter_map(|line| {
        server_evidence_fields(line, "event=qualification_walk_cancel")?.strip_prefix(&prefix)
    });
    if matches.next()
        != Some(
            "x=32369 y=32234 floor=7 goal_x=32369 goal_y=32232 goal_floor=7 remaining=2 cleared=true",
        )
        || matches.next().is_some()
    {
        return Err(
            format!("M01 Stop {command_id} did not clear the exact active autowalk").into(),
        );
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>, scenario: &str) -> TestResult {
    // Untouched Characters: what earlier rows walked, looted or built cannot change this row.
    let (accounts, characters) = super::character_prep::dedicated_slots(
        clients,
        &[
            (0, "NODE_BOOT_M01_PEER_ACCOUNT"),
            (1, "NODE_BOOT_M01_WALKER_ACCOUNT"),
        ],
    )
    .await?;
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let mut client = connect_world(clients, 0x6d).await?;
    let capture = Capture::start(&client, scenario)?;
    if position(&client) != temple(0) {
        return Err(format!("M01 town entry {:?}", position(&client)).into());
    }
    let inventory = client
        .inventory()
        .ok_or("M01 initial inventory absent")?
        .clone();
    let mut database =
        tokio::time::timeout(LANDING_DEADLINE, sqlx::PgConnection::connect(clients.url))
            .await
            .map_err(|_| "M01 custody verification database connect deadline")??;
    let custody = carried_items(&mut database, &clients.characters[1]).await?;
    let capacity = committed_capacity(&mut database, &clients.characters[1], &custody).await?;
    initial_capacity(&mut client, temple(0), capacity).await?;
    step_once(&mut client, StepDirection::North, temple(1)).await?;
    step_once(&mut client, StepDirection::North, temple(2)).await?;
    evidence("M01_CHECK step PASS landed=32369,32237,7 then 32369,32236,7");
    let receipt_sequence = capture
        .command(&mut client, "autowalk", TargetMoveIntent::Walk(temple(6)))
        .await?;
    let walk_landings = expect_path(
        &mut client,
        "autowalk arrival",
        temple(2),
        receipt_sequence,
        &[temple(3), temple(4), temple(5), temple(6)],
        None,
    )
    .await?;
    let walk_log = std::fs::read_to_string(required("NODE_BOOT_CAST_EVIDENCE_LOG")?)?;
    verify_commit_pacing(
        &walk_log,
        &capture.session,
        &[32237, 32236, 32235, 32234, 32233, 32232],
    )?;
    capture.walk_landings(&mut client, &walk_landings)?;
    evidence("M01_CHECK autowalk PASS landed=32369,32232,7");

    let receipt_sequence = capture
        .command(
            &mut client,
            "return-walk",
            TargetMoveIntent::Walk(temple(3)),
        )
        .await?;
    expect_path(
        &mut client,
        "return walk arrival",
        temple(6),
        receipt_sequence,
        &[temple(5), temple(4), temple(3)],
        None,
    )
    .await?;
    evidence("M01_CHECK return-walk PASS landed=32369,32235,7");

    let receipt_sequence = capture
        .command(
            &mut client,
            "interrupt-walk",
            TargetMoveIntent::Walk(temple(6)),
        )
        .await?;
    expect_path(
        &mut client,
        "active route intermediate landing",
        temple(3),
        receipt_sequence,
        &[temple(4)],
        None,
    )
    .await?;
    let stop_command_id = client.session_mut().next_command_id();
    capture
        .command(&mut client, "stop", TargetMoveIntent::Stop)
        .await?;
    let stopped = temple(4);
    let deadline = tokio::time::Instant::now() + LANDING_DEADLINE;
    while tokio::time::Instant::now() < deadline {
        client.service_liveness(Duration::from_millis(10)).await?;
        assert_stationary(&mut client, "stop", stopped, None)?;
    }
    evidence("M01_CHECK stop PASS intermediate=32369,32234,7");

    for (name, facing) in [
        ("turn-east", StepDirection::East),
        ("turn-south", StepDirection::South),
        ("turn-west", StepDirection::West),
        ("turn-north", StepDirection::North),
    ] {
        let before = own_facing(&client).ok_or("M01 facing pre-state absent")?;
        if before == facing {
            return Err(format!("M01 {name} had no facing transition").into());
        }
        let boundary = capture
            .command(&mut client, name, TargetMoveIntent::Turn(facing))
            .await?;
        expect_turn(&mut client, stopped, before, facing, boundary).await?;
        evidence(&format!(
            "M01_CHECK {name} PASS facing={facing:?} position={stopped:?}"
        ));
    }

    let mut peer = super::mp::observations::while_servicing_liveness(
        connect_character(clients, 0x6e, 0),
        async || {
            client.service_liveness(Duration::from_millis(25)).await?;
            assert_stationary(
                &mut client,
                "after TURN",
                stopped,
                Some(StepDirection::North),
            )
        },
    )
    .await??;
    if position(&peer) != temple(0) {
        return Err(format!("M01 peer town entry {:?}", position(&peer)).into());
    }
    super::mp::observations::while_servicing_liveness(
        async {
            let custody = carried_items(&mut database, &clients.characters[0]).await?;
            let expected =
                committed_capacity(&mut database, &clients.characters[0], &custody).await?;
            initial_capacity(&mut peer, temple(0), expected).await
        },
        async || {
            client.service_liveness(Duration::from_millis(25)).await?;
            assert_stationary(
                &mut client,
                "before peer STEP",
                stopped,
                Some(StepDirection::North),
            )
        },
    )
    .await??;
    step_once(&mut peer, StepDirection::North, temple(1)).await?;
    evidence("M01_CHECK peer-step-north PASS landed=32369,32237,7");
    let entities = peer.world_entities().ok_or("M01 peer entity view")?;
    let target = entities
        .iter()
        .find(|entity| &entity.entity.identity == entities.own_identity())
        .ok_or("M01 peer identity absent")?
        .entity;
    observe(&mut client, "visible follow target", |client| {
        client
            .world_entities()
            .and_then(|entities| entities.get(&target))
            .is_some_and(|entity| entity.position == temple(1))
    })
    .await?;
    assert_stationary(
        &mut client,
        "before FOLLOW",
        stopped,
        Some(StepDirection::North),
    )?;
    evidence("M01_CHECK final-facing PASS north_through_peer_admission=true");
    let receipt_sequence = capture
        .command(&mut client, "follow", TargetMoveIntent::Follow(target))
        .await?;
    expect_path(
        &mut client,
        "initial pursuit",
        temple(4),
        receipt_sequence,
        &[temple(3), temple(2)],
        None,
    )
    .await?;
    evidence("M01_CHECK initial-follow PASS landed=32369,32236,7");

    client.service_liveness(Duration::from_millis(25)).await?;
    assert_stationary(&mut client, "before peer STEP", temple(2), None)?;
    let before_peer_step = client.last_server_sequence();
    step_once(&mut peer, StepDirection::South, temple(0)).await?;
    evidence("M01_CHECK peer-step-south PASS landed=32369,32238,7");
    expect_path(
        &mut client,
        "pursuit of moved peer",
        temple(2),
        before_peer_step,
        &[temple(1)],
        Some((target, temple(0))),
    )
    .await?;
    evidence("M01_CHECK continued-follow PASS landed=32369,32237,7");

    assert_follow_state(&mut client, Some(target)).await?;
    capture
        .command(&mut client, "stop-follow", TargetMoveIntent::Stop)
        .await?;
    assert_follow_state(&mut client, None).await?;
    evidence("M01_CHECK follow-state PASS active_before_stop=true cleared_after_stop=true");
    let peer_destination = ActorPosition {
        y: 32239,
        ..temple(0)
    };
    step_once(&mut peer, StepDirection::South, peer_destination).await?;
    let deadline = tokio::time::Instant::now() + LANDING_DEADLINE;
    let mut peer_seen = false;
    while tokio::time::Instant::now() < deadline {
        client.service_liveness(Duration::from_millis(10)).await?;
        assert_stationary(&mut client, "stop FOLLOW", temple(1), None)?;
        peer_seen |= client
            .world_entities()
            .and_then(|entities| entities.get(&target))
            .is_some_and(|entity| entity.position == peer_destination);
    }
    if !peer_seen {
        return Err("M01 stopped FOLLOW did not observe peer move".into());
    }
    evidence("M01_CHECK stop-follow PASS peer_moved=true follower_stationary=true");

    let saved = temple(1);
    if position(&client) != saved {
        return Err(format!(
            "M01 pre-logout expected {saved:?}, got {:?}",
            position(&client)
        )
        .into());
    }
    let server_log = std::fs::read_to_string(required("NODE_BOOT_CAST_EVIDENCE_LOG")?)?;
    verify_commit_pacing(
        &server_log,
        &capture.session,
        &[
            32237, 32236, 32235, 32234, 32233, 32232, 32233, 32234, 32235, 32234, 32235, 32236,
            32237,
        ],
    )?;
    verify_commit_pacing(
        &server_log,
        &uuid_text(peer.join_snapshot().game_session_id.as_bytes()),
        &[32237, 32238, 32239],
    )?;
    verify_walk_cancellation(&server_log, &capture.session, stop_command_id)?;
    evidence("M01_CHECK server-pacing PASS all-committed-landings-spaced");
    evidence("M01_CHECK autowalk-cancellation PASS exact-active-route-cleared");
    let client_session = client.join_snapshot().game_session_id;
    if client.inventory() != Some(&inventory) {
        return Err("M01 movement changed the inventory".into());
    }
    tokio::time::timeout(
        LANDING_DEADLINE,
        harness_support::asserted_logout(&mut client, clients.url),
    )
    .await
    .map_err(|_| "M01 asserted logout deadline")??;
    assert_stationary(&mut client, "through logout receipt", saved, None)?;
    drop(client);
    evidence(
        "M01_CHECK logout-commit PASS terminal_before_local_close=true control_loss=false tls_close_notify=true trailing_frames=0",
    );
    let mut relog = connect_world(clients, 0x6f).await?;
    if relog.join_snapshot().game_session_id == client_session || position(&relog) != saved {
        return Err(format!("M01 relog expected {saved:?}, got {:?}", position(&relog)).into());
    }
    if relog.inventory() != Some(&inventory) {
        return Err("M01 inventory changed across logout and relog".into());
    }
    initial_capacity(&mut relog, saved, capacity).await?;
    let last_position = sqlx::query_as::<_, (i32, i32, i16)>(
        "SELECT tile_x, tile_y, tile_floor FROM game_character_last_positions
         WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid",
    )
    .bind(clients.characters[1].as_slice())
    .bind(clients.world.as_slice())
    .fetch_one(&mut database);
    let persisted = tokio::time::timeout(LANDING_DEADLINE, last_position).await??;
    if persisted != (saved.x, saved.y, -saved.floor) {
        return Err(
            format!("M01 saved position expected {saved:?}, PostgreSQL has {persisted:?}").into(),
        );
    }
    if carried_items(&mut database, &clients.characters[1]).await? != custody {
        return Err("M01 carried item custody changed across logout and relog".into());
    }
    evidence(&format!("M01_CHECK relog PASS position={saved:?}"));
    capture.finish()
}

#[cfg(test)]
#[test]
fn m01_rejects_consistent_but_wrong_marble_duration() -> TestResult {
    verify_step_duration(400, 400, 400)?;
    assert!(verify_step_duration(550, 550, 550).is_err());
    let old_commits = concat!(
        "event=qualification_tile_commit session=ours at_us=0 duration_us=550000 x=32369 y=32237 floor=7\n",
        "event=qualification_tile_commit session=ours at_us=550000 duration_us=550000 x=32369 y=32236 floor=7",
    );
    assert!(verify_commit_pacing(old_commits, "ours", &[32237, 32236]).is_err());
    Ok(())
}

#[cfg(test)]
#[test]
fn m01_rejects_hidden_internal_step_refusals() -> TestResult {
    let commits = concat!(
        "event=qualification_tile_commit session=ours at_us=0 duration_us=400000 x=32369 y=32237 floor=7\n",
        "event=qualification_tile_commit session=ours at_us=400000 duration_us=400000 x=32369 y=32236 floor=7\n",
        "event=qualification_tile_commit session=ours at_us=800000 duration_us=400000 x=32369 y=32235 floor=7",
    );
    verify_commit_pacing(commits, "ours", &[32237, 32236, 32235])?;
    for event in [
        "event=qualification_target_step_refused trace=connection session=ours command_id=3 server_sequence=20 target=autowalk direction=North from_x=32369 from_y=32236 floor=7 disposition=Blocked",
        "event=qualification_target_step_refused trace=connection session=ours command_id=3 server_sequence=20 target=follow direction=North from_x=32369 from_y=32236 floor=7 disposition=Rejected",
        "event=qualification_target_replan trace=connection session=ours command_id=3 server_sequence=20 reason=deferred_route",
        "event=qualification_target_replan trace=connection session=ours command_id=3 server_sequence=20 reason=missing_follow_continuation",
    ] {
        let log = format!("{event}\n{commits}");
        let error = verify_commit_pacing(&log, "ours", &[32237, 32236, 32235])
            .err()
            .ok_or("M01 accepted a hidden internal step refusal or replan")?;
        assert!(error.to_string().contains(event));
        let other = event.replace("session=ours ", "session=ours-other ");
        verify_commit_pacing(
            &format!("{other}\n{commits}"),
            "ours",
            &[32237, 32236, 32235],
        )?;
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn m01_rejects_matching_but_impossible_duration() -> TestResult {
    verify_step_duration(400, 400, 400)?;
    assert!(verify_step_duration(1, 1, 1).is_err());
    assert!(verify_step_duration(400, 400, 1).is_err());
    let commits = |duration| {
        format!(
            "event=qualification_tile_commit session=ours at_us=0 duration_us={duration} x=32369 y=32237 floor=7\n\
         event=qualification_tile_commit session=ours at_us={duration} duration_us={duration} x=32369 y=32236 floor=7"
        )
    };
    verify_commit_pacing(&commits(400_000), "ours", &[32237, 32236])?;
    assert!(verify_commit_pacing(&commits(1_000), "ours", &[32237, 32236]).is_err());
    Ok(())
}

#[cfg(test)]
#[test]
fn m01_rejects_commit_hidden_by_delayed_handler_completion() -> TestResult {
    let log = concat!(
        "event=qualification_tile_commit session=ours at_us=0 duration_us=400000 x=32369 y=32237 floor=7\n",
        "event=qualification_movement_commit session=ours at_us=0 duration_us=400000 x=32369 y=32237 floor=7\n",
        "event=qualification_tile_commit session=ours at_us=350000 duration_us=400000 x=32369 y=32236 floor=7\n",
        "event=qualification_movement_commit session=ours at_us=400000 duration_us=400000 x=32369 y=32236 floor=7",
    );
    assert!(verify_commit_pacing(log, "ours", &[32237, 32236]).is_err());
    let completion_only = log
        .lines()
        .filter(|line| line.contains("event=qualification_movement_commit "))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(verify_commit_pacing(&completion_only, "ours", &[32237, 32236]).is_err());
    Ok(())
}

#[cfg(test)]
#[test]
fn m01_rejects_immediate_step_and_burst_autowalk_commits() -> TestResult {
    let landings = [32237, 32236, 32235, 32234, 32233, 32232];
    let evidence = |times: [u64; 6]| {
        landings.into_iter().zip(times).map(|(y, at)| format!(
            "event=qualification_tile_commit trace=connection session=ours at_us={at} duration_us=400000 x=32369 y={y} floor=7"
        )).collect::<Vec<_>>().join("\n")
    };
    verify_commit_pacing(
        &evidence([0, 400000, 800000, 1200000, 1600000, 2000000]),
        "ours",
        &landings,
    )?;
    let early_step = evidence([0, 399999, 800000, 1200000, 1600000, 2000000]);
    assert!(verify_commit_pacing(&early_step, "ours", &landings).is_err());
    let burst_walk = evidence([0, 400000, 800000, 800000, 800000, 800000]);
    assert!(verify_commit_pacing(&burst_walk, "ours", &landings).is_err());
    Ok(())
}

#[cfg(test)]
#[test]
fn m01_rejects_overlong_uninterrupted_autowalk() -> TestResult {
    let landings = [32235, 32234, 32233, 32232, 32233];
    let evidence = |times: [u64; 5]| {
        landings.into_iter().zip(times).map(|(y, at)| format!(
            "event=qualification_tile_commit session=ours at_us={at} duration_us=400000 x=32369 y={y} floor=7"
        )).collect::<Vec<_>>().join("\n")
    };
    verify_commit_pacing(
        &evidence([0, 450000, 850000, 1250000, 2500000]),
        "ours",
        &landings,
    )?;
    for late in [450001, 953022, 1122707] {
        let log = evidence([0, 400000, 400000 + late, 800000 + late, 2300000]);
        let error = verify_commit_pacing(&log, "ours", &landings)
            .err()
            .ok_or("M01 accepted a late uninterrupted autowalk commit")?;
        assert!(
            error
                .to_string()
                .contains("late uninterrupted autowalk commit at y=32233")
        );
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn m01_rejects_noop_stop_after_route_expiry() -> TestResult {
    let proof = "event=qualification_walk_cancel trace=connection session=ours command_id=8 x=32369 y=32234 floor=7 goal_x=32369 goal_y=32232 goal_floor=7 remaining=2 cleared=true";
    verify_walk_cancellation(proof, "ours", 8)?;
    assert!(verify_walk_cancellation("", "ours", 8).is_err());
    assert!(
        verify_walk_cancellation(&proof.replace("remaining=2", "remaining=0"), "ours", 8).is_err()
    );
    assert!(
        verify_walk_cancellation(&proof.replace("cleared=true", "cleared=false"), "ours", 8)
            .is_err()
    );
    assert!(verify_walk_cancellation(proof, "ours", 9).is_err());
    Ok(())
}

#[test]
fn m01_rejects_early_and_unwitnessed_landings() {
    assert!(!landing_is_causal(9, 10, true));
    assert!(!landing_is_causal(10, 10, true));
    assert!(!landing_is_causal(11, 10, false));
    assert!(landing_is_causal(11, 10, true));
}

#[test]
fn m01_path_abort_is_a_failure_even_without_translation() {
    use oteryn_dev_client::native_session::{AppliedDelta, SessionEvent};
    use oteryn_protocol_oteryn::tutorial_notices::TutorialNotice;
    assert!(is_no_way(&SessionEvent::TutorialNotice(AppliedDelta {
        server_sequence: 20,
        base_revision: 0,
        new_revision: 1,
        value: TutorialNotice::StatusText("There is no way.".into()),
    })));
}

#[test]
fn m01_follow_state_rejects_ended_route_and_noop_stop() -> TestResult {
    use oteryn_protocol_oteryn::{
        attack::encode_attack_target_intent, world_spatial_entities::EntityRef,
    };
    let target = EntityRef {
        identity: [7; 16],
        generation: 3,
    };
    let inactive = GatedCommandResult {
        command_id: 1,
        server_sequence: 2,
        status: CommandStatus::Accepted,
        payload: vec![],
    };
    let active = GatedCommandResult {
        command_id: 2,
        server_sequence: 3,
        status: CommandStatus::Accepted,
        payload: encode_attack_target_intent(Some(&target))
            .map_err(|error| format!("{error:?}"))?,
    };
    assert!(verify_follow_state(&inactive, Some(target)).is_err());
    assert!(verify_follow_state(&active, None).is_err());
    verify_follow_state(&active, Some(target))?;
    verify_follow_state(&inactive, None)
}

#[test]
fn m01_rejects_facing_reversion_and_uncommitted_logout() -> TestResult {
    assert!(
        require_facing(
            "after TURN",
            StepDirection::North,
            Some(StepDirection::South)
        )
        .is_err()
    );
    assert!(harness_support::require_logout_commit(None).is_err());
    assert!(harness_support::require_logout_commit(Some(false)).is_err());
    harness_support::require_logout_commit(Some(true))
}
