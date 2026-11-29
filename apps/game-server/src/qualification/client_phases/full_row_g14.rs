//! G14 server modal dialog query and answer (capability 450, commands 736 and 737).
//! 1. Admit the node-boot character and query the pending modal: the server notice dialog must
//!    be offered (the node-boot configuration supplies the notice text).
//! 2. A repeat query returns the same dialog while it is pending.
//! 3. An answer carrying another dialog identity is refused and the dialog stays pending.
//! 4. Answer Acknowledge: the reply echoes the answer, a later query returns no dialog,
//!    and the identical answer replayed is acknowledged without re-opening the dialog.
//!
//! Verify connection isolation on relog and use the real house-bed skill selector.

use super::*;
use oteryn_dev_client::{DevClientSession, SessionEvent};
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::server_modal as wire;

pub(super) async fn run_packet(clients: &SeamClients<'_>, world: &BundleWorld) {
    let started = std::time::Instant::now();
    let result = verdict::indexed_timeout(
        Duration::from_secs(90),
        verdict::observe(journey(clients, world)),
    )
    .await;
    let (status, detail) = match result {
        Ok(Ok(())) => (
            "PASS",
            "login-notice-isolated-bed-cancel-and-terminal-sleep".to_owned(),
        ),
        Ok(Err(error)) => ("FAIL", compact(&error.to_string())),
        Err(_) => ("FAIL", "step=journey-observed=timeout".to_owned()),
    };
    if status == "PASS" {
        evidence("e2e_capture scenario=G14.client status=CAPTURED");
    }
    evidence(&format!(
        "e2e_all scenario=G14.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

fn compact(value: &str) -> String {
    let joined = value.split_whitespace().collect::<Vec<_>>().join("-");
    joined.chars().take(400).collect()
}

fn gate(client: &DevClientSession, capability: u32) -> TestResult {
    if client.selected_capabilities().contains(&capability) {
        return Ok(());
    }
    Err(format!(
        "step=admit observed=capability-{capability}-not-selected needed=capability-{capability}-selected"
    )
    .into())
}

async fn send(
    client: &mut DevClientSession,
    capability: u32,
    command: u32,
    payload: &[u8],
) -> TestResult<(CommandStatus, Vec<u8>)> {
    gate(client, capability)?;
    let reply = client
        .session_mut()
        .gated_command(capability, command, payload)
        .await?;
    if reply.status != CommandStatus::Accepted {
        evidence(&format!(
            "G14_REFUSAL command_type={command} command_id={} server_sequence={} status={:?} payload={:?}",
            reply.command_id, reply.server_sequence, reply.status, reply.payload
        ));
    }
    Ok((reply.status, reply.payload))
}

async fn accepted(
    client: &mut DevClientSession,
    capability: u32,
    command: u32,
    payload: &[u8],
) -> TestResult<Vec<u8>> {
    let (status, payload) = send(client, capability, command, payload).await?;
    require_mechanic_acceptance(status, &format!("G14 command {command}"))?;
    Ok(payload)
}

fn require_refusal(
    status: CommandStatus,
    payload: &[u8],
    expected: wire::AnswerRefusal,
) -> TestResult {
    if status != CommandStatus::Rejected || wire::AnswerRefusal::decode(payload) != Ok(expected) {
        return Err(
            format!("G14 expected modal refusal {expected:?}: {status:?} {payload:?}").into(),
        );
    }
    Ok(())
}

async fn finish(client: &mut DevClientSession, clients: &SeamClients<'_>) -> TestResult {
    harness_support::asserted_logout(client, clients.url).await?;
    Ok(())
}

const CAPABILITY: u32 = wire::CAPABILITY_SERVER_MODAL_V1;

async fn query(client: &mut DevClientSession) -> TestResult<wire::Reply> {
    let payload = accepted(
        client,
        CAPABILITY,
        wire::COMMAND_TYPE_SERVER_MODAL_QUERY,
        &[],
    )
    .await?;
    decode_reply(input_selected(client), &payload)
}

fn input_selected(client: &DevClientSession) -> bool {
    client
        .selected_capabilities()
        .contains(&wire::input::CAPABILITY_SERVER_MODAL_INPUT_V1)
}

fn decode_reply(selected: bool, payload: &[u8]) -> TestResult<wire::Reply> {
    let (reply, input) = if selected {
        wire::input::decode_reply_with_input(payload)
    } else {
        wire::Reply::decode(payload).map(|reply| (reply, None))
    }
    .map_err(|error| format!("step=query observed=decode-{error}"))?;
    if input.is_some() {
        return Err(
            "step=query observed=dialog-requires-input needed=real-input-value-prerequisite".into(),
        );
    }
    Ok(reply)
}

fn answer(selected: bool, dialog_id: u32, button_id: u8) -> TestResult<Vec<u8>> {
    let answer = wire::Answer {
        dialog_id,
        button_id,
        choice_id: None,
    };
    if selected {
        Ok(wire::input::InputAnswer {
            answer,
            value: None,
            dont_show_again: false,
        }
        .encode()?)
    } else {
        Ok(answer.encode()?)
    }
}

const ACKNOWLEDGE: u8 = 1;
const CANCEL: u8 = 2;

fn require_notice(
    reply: wire::Reply,
    defaults_selected: bool,
    expected_motd: &str,
) -> TestResult<wire::Dialog> {
    let wire::Reply::Dialog(dialog) = reply else {
        return Err("step=query observed=no-dialog needed=non-empty-server-motd".into());
    };
    if dialog.title != "Server notice" || dialog.message != expected_motd {
        return Err("step=query observed=unexpected-dialog needed=configured-server-motd".into());
    }
    if dialog.buttons.is_empty() {
        return Err("step=query observed=dialog-without-buttons".into());
    }
    if !dialog
        .buttons
        .iter()
        .map(|(id, label)| (*id, label.as_str()))
        .eq([(ACKNOWLEDGE, "Acknowledge"), (CANCEL, "Cancel")])
        || dialog.default_button != defaults_selected.then_some(ACKNOWLEDGE)
        || dialog.cancel_button != Some(CANCEL)
        || !dialog.choices.is_empty()
        || dialog.image.is_some()
    {
        return Err(
            "step=query observed=unexpected-notice-controls needed=exact-notice-descriptor".into(),
        );
    }
    Ok(dialog)
}

fn require_modal_capabilities(client: &DevClientSession) -> TestResult {
    gate(client, CAPABILITY)?;
    gate(client, wire::input::CAPABILITY_SERVER_MODAL_INPUT_V1)?;
    gate(client, wire::CAPABILITY_SERVER_MODAL_DEFAULTS_V1)
}

async fn body(client: &mut DevClientSession, expected_motd: &str) -> TestResult<u32> {
    require_modal_capabilities(client)?;
    let dialog = require_notice(query(client).await?, true, expected_motd)?;
    match query(client).await? {
        wire::Reply::Dialog(again) if again == dialog => {}
        other => return Err(format!("step=repeat observed={other:?}").into()),
    }
    let selected = input_selected(client);
    let wrong_id = dialog.id.checked_add(1).unwrap_or(1);
    let wrong = answer(selected, wrong_id, ACKNOWLEDGE)?;
    let (status, payload) = send(
        client,
        CAPABILITY,
        wire::COMMAND_TYPE_SERVER_MODAL_ANSWER,
        &wrong,
    )
    .await?;
    require_refusal(status, &payload, wire::AnswerRefusal::StaleDialog)?;
    match query(client).await? {
        wire::Reply::Dialog(still) if still == dialog => {}
        other => return Err(format!("step=wrong-answer observed=dialog-changed:{other:?}").into()),
    }
    let right = answer(selected, dialog.id, ACKNOWLEDGE)?;
    let expected_answer = wire::Answer {
        dialog_id: dialog.id,
        button_id: ACKNOWLEDGE,
        choice_id: None,
    };
    let payload = accepted(
        client,
        CAPABILITY,
        wire::COMMAND_TYPE_SERVER_MODAL_ANSWER,
        &right,
    )
    .await?;
    match decode_reply(selected, &payload) {
        Ok(wire::Reply::Answered(given)) if given == expected_answer => {}
        other => return Err(format!("step=answer observed={other:?}").into()),
    }
    if !matches!(query(client).await?, wire::Reply::None) {
        return Err("step=cleared observed=dialog-still-pending".into());
    }
    let payload = accepted(
        client,
        CAPABILITY,
        wire::COMMAND_TYPE_SERVER_MODAL_ANSWER,
        &right,
    )
    .await?;
    match decode_reply(selected, &payload) {
        Ok(wire::Reply::Answered(given)) if given == expected_answer => {}
        other => return Err(format!("step=replay observed={other:?}").into()),
    }
    if !matches!(query(client).await?, wire::Reply::None) {
        return Err("step=replay observed=dialog-reopened".into());
    }
    let changed = answer(selected, dialog.id, CANCEL)?;
    let (status, payload) = send(
        client,
        CAPABILITY,
        wire::COMMAND_TYPE_SERVER_MODAL_ANSWER,
        &changed,
    )
    .await?;
    require_refusal(status, &payload, wire::AnswerRefusal::ChangedAnswer)?;
    if !matches!(query(client).await?, wire::Reply::None) {
        return Err("step=changed-replay observed=dialog-reopened".into());
    }
    Ok(dialog.id)
}

async fn cancel_after_relogin(
    client: &mut DevClientSession,
    prior_id: u32,
    expected_motd: &str,
) -> TestResult {
    require_modal_capabilities(client)?;
    let stale = answer(true, prior_id, ACKNOWLEDGE)?;
    let (status, payload) = send(
        client,
        CAPABILITY,
        wire::COMMAND_TYPE_SERVER_MODAL_ANSWER,
        &stale,
    )
    .await?;
    require_refusal(status, &payload, wire::AnswerRefusal::StaleDialog)?;
    let dialog = require_notice(query(client).await?, true, expected_motd)?;
    if dialog.id == prior_id {
        return Err("step=relogin observed=stale-dialog-id".into());
    }
    let (status, payload) = send(
        client,
        CAPABILITY,
        wire::COMMAND_TYPE_SERVER_MODAL_ANSWER,
        &stale,
    )
    .await?;
    require_refusal(status, &payload, wire::AnswerRefusal::StaleDialog)?;
    match query(client).await? {
        wire::Reply::Dialog(still) if still == dialog => {}
        other => {
            return Err(format!("step=relogin-pending observed=dialog-changed:{other:?}").into());
        }
    }
    let cancel = answer(true, dialog.id, CANCEL)?;
    let payload = accepted(
        client,
        CAPABILITY,
        wire::COMMAND_TYPE_SERVER_MODAL_ANSWER,
        &cancel,
    )
    .await?;
    let expected = wire::Answer {
        dialog_id: dialog.id,
        button_id: CANCEL,
        choice_id: None,
    };
    if decode_reply(true, &payload)? != wire::Reply::Answered(expected) {
        return Err("step=cancel observed=wrong-acknowledgement".into());
    }
    if !matches!(query(client).await?, wire::Reply::None) {
        return Err("step=cancel observed=dialog-still-pending".into());
    }
    Ok(())
}

// Authored solid contact for oteryn:npc.aruda. The live placement identity
// observed in both runs was 3f207235-b09d-36bd-bc1f-f927b2d5159a.
const ARUDA_TILE: TilePos = TilePos {
    x: 32368,
    y: 32214,
    floor: -7,
};

async fn journey(clients: &SeamClients<'_>, world: &BundleWorld) -> TestResult {
    let expected_motd = std::env::var("NODE_BOOT_SERVER_MOTD")?;
    if expected_motd.is_empty() {
        return Err("step=fixture observed=empty-configured-server-motd".into());
    }
    let mut client = connect_world(clients, 0x76).await?;
    let from = tile(client.world_spatial().actor_position)?;
    let outcome = verdict::observe(body(&mut client, &expected_motd)).await;
    let closed = verdict::observe(finish(&mut client, clients)).await;
    let prior_id = outcome?;
    closed?;
    drop(client);
    let plan = full_row_c10::plan_bed(world, from)?;
    let path = route_avoiding(world, from, |at| at == plan.entrance, |at| at != ARUDA_TILE)
        .ok_or("G14 bed house entrance is unreachable")?;
    let mut client = connect_world(clients, 0x76).await?;
    if tile(client.world_spatial().actor_position)? != from {
        return Err("G14 relog start differs from the planned bed route".into());
    }
    cancel_after_relogin(&mut client, prior_id, &expected_motd).await?;
    let slept = bed_modal(&mut client, clients, world, plan, &path).await?;
    drop(client);

    let mut client = connect_world(clients, 0x76).await?;
    if client.join_snapshot().game_session_id.as_bytes() == &slept.session {
        return Err("G14 expected a new session after terminal sleep".into());
    }
    let notice = require_notice(query(&mut client).await?, true, &expected_motd)?;
    if notice.id == slept.dialog {
        return Err("G14 terminal dialog identity survived relog".into());
    }
    slept.verify_after_relog(clients).await?;
    finish(&mut client, clients).await
}

// TibiaWiki Training School documents bed-based offline training and the skill
// pairs. Crystal 201189f8 game.cpp:261-272 supplies the exact dialog copy and order.
const BED_CHOICES: [(u8, &str); 6] = [
    (4, "Axe Fighting and Shielding"),
    (2, "Club Fighting and Shielding"),
    (5, "Distance Fighting and Shielding"),
    (1, "Fist Fighting and Shielding"),
    (6, "Magic Level and Shielding"),
    (3, "Sword Fighting and Shielding"),
];

struct BedReceipt {
    session: [u8; 16],
    dialog: u32,
    binding: serde_json::Value,
    command: u64,
}

impl BedReceipt {
    async fn verify_after_relog(&self, clients: &SeamClients<'_>) -> TestResult {
        use sqlx::Connection as _;
        let mut db = sqlx::PgConnection::connect(clients.url).await?;
        let rows = bed_receipts(&mut db, &self.session).await?;
        if rows != [(self.command.to_string(), self.binding.clone())] {
            return Err(format!("G14 terminal receipt changed on relog: {rows:?}").into());
        }
        Ok(())
    }
}

async fn bed_receipts(
    db: &mut sqlx::PgConnection,
    session: &[u8; 16],
) -> TestResult<Vec<(String, serde_json::Value)>> {
    Ok(sqlx::query_as(
        "SELECT command_id::text, binding FROM game_house_bed_sleep_receipts
         WHERE game_session_id=encode($1,'hex')::uuid ORDER BY command_id LIMIT 2",
    )
    .bind(session.as_slice())
    .fetch_all(db)
    .await?)
}

async fn assert_house_transfer(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    house: &str,
) -> TestResult {
    use oteryn_dev_client::client_runtime::house_transfer as transfer;
    use sqlx::Connection as _;

    let source = *client.join_snapshot().game_session_id.as_bytes();
    let character = &clients.characters[1];
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let baseline: (String, i64) = sqlx::query_as(
        "SELECT g.lease_generation::text,
                (SELECT count(*) FROM game_house_transfer_receipts
                 WHERE source_game_session_id = g.holder_game_session_id)
         FROM game_durability_admission_character_guards g
         JOIN game_durability_reconnect_sessions s
           ON s.game_session_id = g.holder_game_session_id
         WHERE g.character_id = $1::uuid AND g.holder_game_session_id = $2::uuid
           AND s.world_id = $3::uuid AND s.runtime_scope_channel_id = $4::uuid
           AND s.session_state = 2",
    )
    .bind(uuid_text(character))
    .bind(uuid_text(&source))
    .bind(uuid_text(&clients.world))
    .bind(uuid_text(&clients.channel))
    .fetch_one(&mut db)
    .await?;
    if baseline.1 != 0 {
        return Err("G14 source already has a house-transfer receipt".into());
    }
    let next_lease = baseline
        .0
        .parse::<u64>()?
        .checked_add(1)
        .ok_or("G14 lease overflow")?;
    let payload = transfer::encode_house_transfer_intent(&transfer::HouseTransferIntent {
        exit: false,
        house: house.to_owned(),
    })
    .map_err(|error| format!("G14 house-transfer intent: {error:?}"))?;
    gate(client, transfer::CAPABILITY_HOUSE_TRANSFER_V1)?;
    let reply = client
        .session_mut()
        .gated_command(
            transfer::CAPABILITY_HOUSE_TRANSFER_V1,
            transfer::COMMAND_TYPE_HOUSE_TRANSFER,
            &payload,
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!(
            "G14 house-transfer refusal command={} sequence={} status={:?} payload={:?}",
            reply.command_id, reply.server_sequence, reply.status, reply.payload
        )
        .into());
    }
    let ack = transfer::decode_house_transfer_ack(&reply.payload)
        .map_err(|error| format!("G14 house-transfer acknowledgement: {error:?}"))?;
    let position = client.world_spatial().actor_position;
    if ack.house.as_deref() != Some(house)
        || ack.world != clients.world
        || ack.channel != clients.channel
        || ack.session == source
        || &ack.session != client.join_snapshot().game_session_id.as_bytes()
        || ack.lease_generation != next_lease
        || ack.connection_generation != 1
        || ack.position != [position.x, position.y, i32::from(position.floor)]
    {
        return Err(format!(
            "G14 house-transfer acknowledgement does not bind the expected handoff: {ack:?}"
        )
        .into());
    }

    let receipts: (i64, i64) = sqlx::query_as(
        "SELECT count(*), count(*) FILTER (WHERE
            r.direction=1 AND r.state=2 AND r.command_id=$2::text::numeric
            AND r.transfer_id=$3::uuid AND r.destination_game_session_id=$4::uuid
            AND r.house_key=$5 AND r.acknowledgement=$6 AND r.character_id=$7::uuid
            AND r.world_id=$8::uuid AND r.origin_channel_id=$9::uuid
            AND r.source_character_lease_generation=$10::text::numeric
            AND s.character_id=r.character_id AND s.account_id=r.account_id
            AND s.session_state=3 AND s.current_transport_ref IS NULL
            AND d.character_id=r.character_id AND d.account_id=r.account_id
            AND d.runtime_scope_house_key=r.house_key AND d.runtime_scope_world_id=r.world_id
            AND d.scope_ownership_generation=r.destination_scope_generation
            AND d.character_lease_generation=$11::text::numeric AND d.session_state=2
            AND d.current_generation=1 AND d.current_transport_ref IS NOT NULL
            AND r.tile_x=$12 AND r.tile_y=$13 AND r.tile_floor=$14
            AND g.holder_game_session_id=d.game_session_id AND g.lease_generation=d.character_lease_generation)
         FROM game_house_transfer_receipts r
         JOIN game_durability_reconnect_sessions s ON s.game_session_id=r.source_game_session_id
         LEFT JOIN game_durability_reconnect_sessions d ON d.game_session_id=r.destination_game_session_id
         LEFT JOIN game_durability_admission_character_guards g ON g.character_id=r.character_id
         WHERE r.source_game_session_id=$1::uuid",
    )
    .bind(uuid_text(&source))
    .bind(reply.command_id.to_string())
    .bind(uuid_text(&ack.transfer))
    .bind(uuid_text(&ack.session))
    .bind(house)
    .bind(&reply.payload)
    .bind(uuid_text(character))
    .bind(uuid_text(&clients.world))
    .bind(uuid_text(&clients.channel))
    .bind(&baseline.0)
    .bind(next_lease.to_string())
    .bind(position.x)
    .bind(position.y)
    .bind(position.floor)
    .fetch_one(&mut db)
    .await?;
    if receipts != (1, 1) {
        return Err(format!(
            "G14 expected one committed transfer and a matching durable owner, got {receipts:?}"
        )
        .into());
    }
    evidence(&format!(
        "G14_TRANSFER command={} sequence={} transfer={} lease={next_lease}",
        reply.command_id,
        reply.server_sequence,
        uuid_text(&ack.transfer)
    ));
    Ok(())
}

async fn bed_modal(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    plan: full_row_c10::BedPlan,
    path: &[StepDirection],
) -> TestResult<BedReceipt> {
    use oteryn_protocol_oteryn::world_map::{MapDefinition, MapOrigin};
    use sqlx::Connection as _;

    let captures = std::path::PathBuf::from(required("E2E_ALL_CAPTURE_DIR")?);
    let probe = captures.join("g14-capture-setup");
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)?;
    drop(file);
    std::fs::remove_file(probe)?;
    evidence("G14_CAPTURE_SETUP status=READY");

    walk_exact(client, world, path, |at| at == plan.entrance).await?;
    if let Err(error) = assert_house_transfer(client, clients, &plan.key).await {
        evidence("e2e_all scenario=G14.client status=FAIL cause=house-transfer");
        return Err(format!("step=house-transfer {error}").into());
    }
    let from = tile(client.world_spatial().actor_position)?;
    let in_house = |at| world.facts().house_id(at) == Some(plan.house);
    if !in_house(from) {
        return Err("G14 house handoff landed outside the planned house".into());
    }
    let path = route_avoiding(
        world,
        from,
        |at| {
            at.floor == plan.bed.floor && at.x.abs_diff(plan.bed.x) + at.y.abs_diff(plan.bed.y) == 1
        },
        in_house,
    )
    .ok_or("G14 bed is unreachable inside the planned house")?;
    walk_exact(client, world, &path, |at| {
        in_house(at)
            && at.floor == plan.bed.floor
            && at.x.abs_diff(plan.bed.x) + at.y.abs_diff(plan.bed.y) == 1
    })
    .await?;
    require_modal_capabilities(client)?;
    let opt_in = captured_modal(
        client,
        &captures,
        "opt-in",
        wire::COMMAND_TYPE_SERVER_MODAL_QUERY,
        wire::QUERY_WITH_TERMINAL_REPLY,
    )
    .await?;
    if decode_reply(true, &opt_in)? != wire::Reply::None {
        return Err("G14 expected an empty modal queue before using the bed".into());
    }
    let position = spatial_basis::current(client)?.position(plan.bed);
    let map = client
        .session_mut()
        .world_map_snapshot()
        .ok_or("G14 missing live house map")?;
    let bed = map
        .tiles
        .iter()
        .find(|entry| entry.position == position)
        .and_then(|entry| {
            entry
                .items
                .iter()
                .find(|item| item.definition == MapDefinition::Item(plan.definition))
        })
        .ok_or("G14 planned bed is absent from the live map")?;
    let MapOrigin::BaseOrdinal {
        ordinal,
        object_revision,
    } = bed.origin
    else {
        return Err("G14 expected a static bed placement and revision".into());
    };
    if ordinal != plan.ordinal {
        return Err("G14 live bed does not match the authored stack ordinal".into());
    }
    let target = full_row_c10::fixed_bed_target(
        plan.bed,
        map.header.bundle_digest,
        ordinal,
        object_revision,
    )?;
    let inventory = client.inventory().cloned();
    let containers = client.session_mut().container_views().cloned();
    client.take_events();
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let session = *client.join_snapshot().game_session_id.as_bytes();
    if !bed_receipts(&mut db, &session).await?.is_empty() {
        return Err("G14 bed selection started with a sleep receipt".into());
    }
    let dialog = open_bed(client, &target, &captures, "dialog").await?;
    let cancel = answer(true, dialog.id, CANCEL)?;
    let bytes = captured_modal(
        client,
        &captures,
        "cancel",
        wire::COMMAND_TYPE_SERVER_MODAL_ANSWER,
        &cancel,
    )
    .await?;
    if decode_reply(true, &bytes)?
        != wire::Reply::Answered(wire::Answer {
            dialog_id: dialog.id,
            button_id: CANCEL,
            choice_id: None,
        })
        || decode_reply(
            true,
            &captured_modal(
                client,
                &captures,
                "cleared",
                wire::COMMAND_TYPE_SERVER_MODAL_QUERY,
                wire::QUERY_WITH_TERMINAL_REPLY,
            )
            .await?,
        )? != wire::Reply::None
    {
        return Err("G14 cancel must acknowledge the same bed dialog and leave play active".into());
    }
    if !bed_receipts(&mut db, &session).await?.is_empty() {
        return Err("G14 cancelling a modal created a sleep receipt".into());
    }
    evidence(&format!(
        "G14_BED_CANCEL dialog={} position={position:?}",
        dialog.id
    ));

    let selected = open_bed(client, &target, &captures, "selection").await?;
    if selected.id == dialog.id {
        return Err("G14 using the bed again reused a cleared dialog identity".into());
    }
    let expected = wire::Answer {
        dialog_id: selected.id,
        button_id: ACKNOWLEDGE,
        choice_id: Some(6),
    };
    let payload = wire::input::InputAnswer {
        answer: expected,
        value: None,
        dont_show_again: false,
    }
    .encode()?;
    let result = capture_modal_result(
        client,
        &captures,
        "slept",
        wire::COMMAND_TYPE_SERVER_MODAL_ANSWER,
        &payload,
    )
    .await?;
    if decode_reply(true, &result.payload)? != wire::Reply::AnsweredAndLoggedOut(expected) {
        return Err(
            format!("G14 sleep did not return the exact terminal reply: {result:?}").into(),
        );
    }
    harness_support::assert_session_released(&mut db, &session).await?;
    client
        .session_mut()
        .drain_terminal_reply(result.server_sequence)
        .await?;
    if client.inventory().cloned() != inventory
        || client.session_mut().container_views().cloned() != containers
        || client.take_events().iter().any(|event| {
            matches!(
                event,
                SessionEvent::Inventory(_)
                    | SessionEvent::ContainerViews(_)
                    | SessionEvent::OpenContainer(_)
            )
        })
        || !client.session_mut().take_duplicate_outcomes().is_empty()
    {
        return Err("G14 bed modal caused a collateral custody update or duplicate result".into());
    }

    let rows = bed_receipts(&mut db, &session).await?;
    let [(receipt_command, binding)] = rows.as_slice() else {
        return Err(format!("G14 expected exactly one sleep receipt: {rows:?}").into());
    };
    let bed_z = -i32::from(plan.bed.floor);
    if receipt_command != &result.command_id.to_string()
        || binding[0] != uuid_text(&clients.characters[1])
        || binding[1] != uuid_text(&clients.world)
        || binding[2] != plan.key
        || binding[7] != plan.bed.x
        || binding[8] != plan.bed.y
        || binding[9] != bed_z
        || binding[11] != 6
    {
        return Err(format!(
            "G14 sleep receipt binding differs from the selected skill and placement: {binding:?}"
        )
        .into());
    }
    evidence(&format!(
        "G14_BED_SLEEP dialog={} command_id={} server_sequence={} tls=close_notify",
        selected.id, result.command_id, result.server_sequence
    ));
    Ok(BedReceipt {
        session,
        dialog: selected.id,
        binding: binding.clone(),
        command: result.command_id,
    })
}

async fn open_bed(
    client: &mut DevClientSession,
    target: &oteryn_protocol_oteryn::world_object::WorldObjectTarget,
    captures: &std::path::Path,
    phase: &str,
) -> TestResult<wire::Dialog> {
    use oteryn_protocol_oteryn::world_object::UseDisposition;
    let use_reply = client
        .use_object(&target.placement, target.expected_revision)
        .await?;
    if use_reply.status != CommandStatus::Accepted
        || use_reply.disposition != UseDisposition::BedChooseSkill
    {
        return Err(format!("G14 bed USE expected BedChooseSkill: {use_reply:?}").into());
    }
    let wire::Reply::Dialog(dialog) = decode_reply(
        true,
        &captured_modal(
            client,
            captures,
            phase,
            wire::COMMAND_TYPE_SERVER_MODAL_QUERY,
            wire::QUERY_WITH_TERMINAL_REPLY,
        )
        .await?,
    )?
    else {
        return Err("G14 bed USE did not publish a skill modal".into());
    };
    if dialog.title != "Choose a Skill"
        || dialog.message != "Please choose a skill for offline training:"
        || !dialog
            .choices
            .iter()
            .map(|(id, text)| (*id, text.as_str()))
            .eq(BED_CHOICES)
        || !dialog
            .buttons
            .iter()
            .map(|(id, text)| (*id, text.as_str()))
            .eq([(1, "Okay"), (2, "Cancel")])
        || dialog.default_button != Some(1)
        || dialog.cancel_button != Some(2)
        || dialog.image.is_some()
    {
        return Err(format!("G14 unexpected bed skill descriptor: {dialog:?}").into());
    }
    Ok(dialog)
}

async fn captured_modal(
    client: &mut DevClientSession,
    dir: &std::path::Path,
    phase: &str,
    kind: u32,
    payload: &[u8],
) -> TestResult<Vec<u8>> {
    Ok(capture_modal_result(client, dir, phase, kind, payload)
        .await?
        .payload)
}

async fn capture_modal_result(
    client: &mut DevClientSession,
    dir: &std::path::Path,
    phase: &str,
    kind: u32,
    payload: &[u8],
) -> TestResult<oteryn_dev_client::native_session::GatedCommandResult> {
    use std::io::Write as _;
    let (result, command, reply) = client
        .session_mut()
        .capture_gated_command(CAPABILITY, kind, payload)
        .await?;
    evidence(&format!(
        "G14_CAPTURE phase={phase} command_id={} server_sequence={} status={:?}",
        result.command_id, result.server_sequence, result.status
    ));
    require_mechanic_acceptance(result.status, phase)?;
    for (direction, bytes) in [("send", command), ("recv", reply)] {
        let name = dir.join(format!("g14-{phase}-{direction}.bin"));
        std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(name)?
            .write_all(&bytes)?;
    }
    Ok(result)
}

async fn walk_exact(
    client: &mut DevClientSession,
    world: &BundleWorld,
    path: &[StepDirection],
    reaches_target: impl FnOnce(TilePos) -> bool,
) -> TestResult {
    let start = tile(client.world_spatial().actor_position)?;
    let mut landing = start;
    let mut planned = Vec::with_capacity(path.len());
    for &direction in path {
        landing =
            destination(world, landing, direction).ok_or("G14 route has no planned landing")?;
        if landing == ARUDA_TILE {
            return Err("G14 planned route crosses Aruda's standing tile".into());
        }
        planned.push((direction, landing));
    }
    if !reaches_target(landing) {
        return Err("G14 planned route ends outside its target".into());
    }
    evidence(&format!("G14_ROUTE start={start:?} steps={planned:?}"));
    let basis = spatial_basis::current(client)?;
    for (direction, expected) in planned {
        harness_support::route_step(client, direction, basis.position(expected)).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_missing_notice_and_consistently_wrong_controls() -> TestResult {
        let notice = wire::Dialog {
            id: 7,
            title: "Server notice".into(),
            message: "Welcome to the Crystal Server!".into(),
            choices: Vec::new(),
            buttons: vec![(1, "Acknowledge".into()), (2, "Cancel".into())],
            default_button: Some(1),
            cancel_button: Some(2),
            image: None,
        };
        assert_eq!(
            require_notice(
                wire::Reply::Dialog(notice.clone()),
                true,
                "Welcome to the Crystal Server!"
            )?,
            notice
        );
        assert!(require_notice(wire::Reply::None, true, "Welcome to the Crystal Server!").is_err());
        assert!(
            require_notice(
                wire::Reply::Dialog(notice.clone()),
                true,
                "Distinct configured notice"
            )
            .is_err()
        );
        let mut alternate = notice.clone();
        alternate.message = "Distinct configured notice".into();
        assert_eq!(
            require_notice(
                wire::Reply::Dialog(alternate.clone()),
                true,
                "Distinct configured notice"
            )?,
            alternate
        );
        let mut swapped = notice.clone();
        swapped.buttons.swap(0, 1);
        let mut relabeled = notice.clone();
        relabeled.buttons[0].1 = "OK".into();
        let mut wrong_id = notice.clone();
        wrong_id.buttons[0].0 = 3;
        let mut wrong_default = notice.clone();
        wrong_default.default_button = Some(2);
        let mut wrong_cancel = notice.clone();
        wrong_cancel.cancel_button = Some(1);
        for malformed in [swapped, relabeled, wrong_id, wrong_default, wrong_cancel] {
            assert!(
                require_notice(
                    wire::Reply::Dialog(malformed),
                    true,
                    "Welcome to the Crystal Server!"
                )
                .is_err()
            );
        }
        let mut legacy = notice;
        legacy.default_button = None;
        assert!(
            require_notice(
                wire::Reply::Dialog(legacy.clone()),
                true,
                "Welcome to the Crystal Server!"
            )
            .is_err()
        );
        assert_eq!(
            require_notice(
                wire::Reply::Dialog(legacy.clone()),
                false,
                "Welcome to the Crystal Server!"
            )?,
            legacy
        );
        Ok(())
    }

    #[test]
    fn compact_is_one_bounded_token() {
        assert_eq!(
            compact("step=a  observed=b\nneeded=c"),
            "step=a-observed=b-needed=c"
        );
        assert!(!compact(&"x ".repeat(500)).contains(' '));
        assert!(compact(&"y".repeat(900)).len() <= 400);
    }
    #[test]
    fn selected_modal_roundtrip_and_wrong_identity_are_well_formed() -> TestResult {
        let dialog = wire::Dialog {
            id: 7,
            title: "Notice".into(),
            message: "Real modal codec regression".into(),
            choices: Vec::new(),
            buttons: vec![(1, "OK".into())],
            default_button: None,
            cancel_button: None,
            image: None,
        };
        let bytes = wire::input::encode_dialog_with_input(&dialog, None)?;
        assert_eq!(
            decode_reply(true, &bytes)?,
            wire::Reply::Dialog(dialog.clone())
        );
        assert!(decode_reply(false, &bytes).is_err());
        let legacy = wire::Reply::Dialog(dialog.clone()).encode()?;
        assert_eq!(decode_reply(false, &legacy)?, wire::Reply::Dialog(dialog));
        assert!(decode_reply(true, &legacy).is_err());
        for selected in [false, true] {
            let right = answer(selected, 7, 1)?;
            let wrong = answer(selected, 8, 1)?;
            let right = wire::input::decode_answer_selected(selected, &right)?;
            let wrong = wire::input::decode_answer_selected(selected, &wrong)?;
            assert_eq!((right.answer.dialog_id, wrong.answer.dialog_id), (7, 8));
            assert_eq!(right.answer.button_id, wrong.answer.button_id);
            assert_eq!(right.value, wrong.value);
            assert_eq!(right.dont_show_again, wrong.dont_show_again);
        }
        Ok(())
    }
}
