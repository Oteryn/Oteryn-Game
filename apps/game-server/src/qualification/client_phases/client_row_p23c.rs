//! Capture modern Weekly and Bounty replies for the production client consumer.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::{logout::LogoutResult, task_board as wire};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::Connection;

pub(super) async fn exchange(
    client: &mut DevClientSession,
    action: u8,
    selection: u16,
) -> TestResult<(wire::full::Reply, Value)> {
    let request = wire::full::encode_request(&wire::full::Request {
        action,
        selection,
        race: String::new(),
    })
    .map_err(|error| format!("Task Board request: {error:?}"))?;
    let result = client
        .session_mut()
        .gated_command(
            wire::CAPABILITY_TASK_BOARD_V1,
            wire::COMMAND_TYPE_TASK_BOARD,
            &request,
        )
        .await?;
    if result.status != CommandStatus::Accepted {
        return Err(format!("Task Board action={action} command_id={} server_sequence={} result={:?}", result.command_id, result.server_sequence, result.status).into());
    }
    let reply = wire::full::decode_reply(&result.payload)
        .map_err(|error| format!("Task Board action={action} reply={error:?}"))?;
    if reply.refusal != 0 {
        evidence(&format!("REFUSAL action={action} code={} command_id={} server_sequence={}",
            reply.refusal, result.command_id, result.server_sequence));
    }
    let capture = json!({
        "request": request,
        "capability": wire::CAPABILITY_TASK_BOARD_V1,
        "kind": wire::COMMAND_TYPE_TASK_BOARD,
        "command": result.command_id,
        "sequence": result.server_sequence,
        "status": format!("{:?}", result.status),
        "payload": result.payload,
    });
    Ok((reply, capture))
}

async fn capture_exchange(
    client: &mut DevClientSession,
    action: u8,
) -> TestResult<(wire::full::Reply, Value)> {
    let previous = client.last_server_sequence();
    client.session_mut().begin_sequenced_capture();
    let result = exchange(client, action, 0).await;
    let frames = client.session_mut().finish_sequenced_capture();
    let (reply, mut command) = result?;
    command["before"] = json!(previous);
    command["frames"] = json!(frames);
    command["session"] = json!(uuid_text(client.join_snapshot().game_session_id.as_bytes()));
    Ok((reply, command))
}

pub(super) fn check_collateral_event(event: oteryn_dev_client::SessionEvent) -> TestResult {
    use oteryn_dev_client::SessionEvent;
    if matches!(event, SessionEvent::Inventory(_) | SessionEvent::ContainerViews(_)
        | SessionEvent::OpenContainer(_) | SessionEvent::InventoryCapacity(_)) {
        return Err(format!("unexpected Task Board item or capacity publication: {event:?}").into());
    }
    Ok(())
}

pub(super) fn check_collateral(client: &mut DevClientSession) -> TestResult {
    for event in client.take_events() {
        check_collateral_event(event)?;
    }
    let duplicate = client.session_mut().take_duplicate_outcomes();
    if !duplicate.is_empty() {
        return Err(format!("unexpected Task Board duplicate outcomes: {duplicate:?}").into());
    }
    Ok(())
}

pub(super) async fn asserted_board_logout(client: &mut DevClientSession, url: &str) -> TestResult {
    let mut connection = sqlx::PgConnection::connect(url).await?;
    let session = client.join_snapshot().game_session_id;
    let result = client.session_mut().logout().await?;
    if result.status != CommandStatus::Accepted || result.result != Some(LogoutResult::Accepted) {
        return Err(format!("step=asserted-logout observed={result:?}").into());
    }
    let released: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM game_durability_reconnect_sessions
         WHERE game_session_id=encode($1,'hex')::uuid AND session_state=3
           AND current_transport_ref IS NULL)",
    ).bind(session.as_bytes().as_slice()).fetch_one(&mut connection).await?;
    if !released {
        return Err(format!("release absent at logout acknowledgement: {session:?} {result:?}").into());
    }
    check_collateral(client)?;
    let command = result.command_id;
    let sequence = result.result_server_sequence;
    client.session_mut().drain_through_logout(result).await?;
    evidence(&format!("ASSERTED_LOGOUT session={session:?} command_id={command} server_sequence={sequence} tls=close_notify"));
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct DurableBoard {
    pub body: Value,
    pub tracks: Vec<(String, i64)>,
    pub tokens: i64,
}

impl DurableBoard {
    pub(super) fn assert_visible(&self, view: &wire::full::Reply) -> TestResult {
        let track = |name: &str| self.tracks.iter().find(|(key, _)| key == name)
            .map_or(0, |(_, value)| *value);
        let balances = (
            track("oteryn:taskboard/weekly/points"),
            track("oteryn:taskboard/bounty/points"),
            track("oteryn:taskboard/weekly/soulseals"),
            self.tokens,
        );
        if balances != (i64::try_from(view.points)?, i64::try_from(view.bounty_points)?,
            i64::try_from(view.soulseals)?, i64::try_from(view.bounty.rerolls)?) {
            return Err(format!("Task Board durable balances {balances:?} disagree with {view:?}").into());
        }
        let active = &self.body["bounty"]["active"];
        if let Some(task) = &view.bounty.active {
            if active["race"] != json!(task.race)
                || active["required"] != json!(task.required)
                || active["current"] != json!(view.bounty.current)
                || active["experience"] != json!(task.experience)
                || active["points"] != json!(task.points)
                || active["grade"] != json!(task.grade)
                || active["slot"] != json!(view.bounty.selected.checked_sub(1).ok_or("missing active slot")?)
            {
                return Err(format!("Task Board durable active bounty {active} disagrees with {task:?}").into());
            }
        } else if !active.is_null() {
            return Err(format!("unexpected durable active bounty {active}").into());
        }
        Ok(())
    }
}

pub(super) async fn durable_board(clients: &SeamClients<'_>) -> TestResult<DurableBoard> {
    let mut connection = sqlx::PgConnection::connect(clients.url).await?;
    let character = clients.characters[0].as_slice();
    let board = sqlx::query_scalar(
        "SELECT body FROM game_character_task_boards
         WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid",
    ).bind(character).bind(clients.world.as_slice()).fetch_one(&mut connection).await?;
    let tracks = sqlx::query_as(
        "SELECT track_key,value FROM game_character_quest_tracks
         WHERE character_id=encode($1,'hex')::uuid AND track_key LIKE 'oteryn:taskboard/%'
         ORDER BY track_key",
    ).bind(character).fetch_all(&mut connection).await?;
    let tokens: Option<i64> = sqlx::query_scalar(
        "SELECT balance FROM game_character_bounty_reroll_tokens
         WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid",
    ).bind(character).bind(clients.world.as_slice()).fetch_optional(&mut connection).await?;
    Ok(DurableBoard { body: board, tracks, tokens: tokens.unwrap_or_default() })
}

pub(super) async fn connect_seeded(
    clients: &SeamClients<'_>,
    tag: u8,
    row: &str,
) -> TestResult<DevClientSession> {
    use oteryn_protocol_oteryn::cyclopedia_character as general;
    character_prep::declare_seeded(row, "level-8-knight", "Task Board Beginner eligibility");
    let mut client = connect_character(clients, tag, 0).await?;
    let previous = client.join_snapshot().game_session_id;
    request_fixture_control_at(
        "NODE_BOOT_CONTROL_SOCKET",
        uuid_text(previous.as_bytes()),
        "--profile",
        "p23c-knight".into(),
    )
    .await?;
    evidence(&format!("FIXTURE row={row} profile=p23c-knight level=8"));
    // Inspect the precondition session separately from the board's item baseline.
    let _initial_publications = client.take_events();
    asserted_board_logout(&mut client, clients.url).await?;
    drop(client);
    let mut client = connect_character(clients, tag, 0).await?;
    let vocation_selected = general_stats::selected(&client);
    let stats = client
        .session_mut()
        .gated_command(
            general::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
            general::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
            &[1, 0, 0, 1],
        )
        .await?;
    let vocation = general_stats::validate(&stats.payload, vocation_selected)?;
    let level = u32::from_le_bytes(stats.payload[9..13].try_into()?);
    let vitals = client.actor_vitals().ok_or("seeded vitals missing")?;
    if client.join_snapshot().game_session_id == previous
        || stats.status != CommandStatus::Accepted
        || level != 8
        || (vocation_selected && vocation != general::vocation_id("knight"))
        || (vitals.max_health, vitals.max_mana) != (185, 90)
    {
        return Err(format!(
            "step=prepared-stats level={level} vocation={vocation:?} vitals={vitals:?}"
        )
        .into());
    }
    evidence("P23C_CHECK step=prepared-stats level=8 max-health=185 max-mana=90");
    Ok(client)
}

fn beginner_creatures() -> TestResult<std::collections::BTreeMap<String, u64>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/creatures/definitions");
    let mut eligible = std::collections::BTreeMap::new();
    for entry in std::fs::read_dir(root)? {
        let entry = entry?;
        if !entry
            .file_name()
            .to_string_lossy()
            .starts_with("creatures-")
        {
            continue;
        }
        let data: Value = serde_json::from_reader(std::fs::File::open(entry.path())?)?;
        for record in data["records"]
            .as_array()
            .ok_or("missing creature records")?
        {
            let profile = &record["authoring"]["profile"];
            let details = &profile["details"];
            let stars = details["bestiary"]["stars"].as_u64().or_else(|| {
                match profile["bestiary"]["difficulty"].as_str()? {
                    "harmless" => Some(0),
                    "trivial" => Some(1),
                    _ => None,
                }
            });
            let eligibility = &details["system_eligibility"];
            if !profile["bestiary"].is_null()
                && stars.is_some_and(|stars| stars <= 1)
                && eligibility["prey"].as_bool() == Some(true)
                && eligibility["exclusive_prey"].as_bool() == Some(false)
                && let Some(xp) = profile["experience"].as_u64().filter(|xp| *xp > 0)
            {
                let key = record["definition"]["identity"]["key"]
                    .as_str()
                    .ok_or("missing creature key")?;
                eligible.insert(key.to_owned(), xp);
            }
        }
    }
    Ok(eligible)
}

fn complete_weekly(
    weekly: &wire::full::Weekly,
    eligible: &std::collections::BTreeMap<String, u64>,
) -> bool {
    let races: std::collections::BTreeSet<_> = weekly.kills.iter().map(|task| &task.race).collect();
    let items: std::collections::BTreeSet<_> =
        weekly.deliveries.iter().map(|task| task.item).collect();
    !weekly.expanded
        && weekly.kills.len() == 6
        && races.len() == 6
        && weekly.deliveries.len() == 6
        && items.len() == 6
        && weekly.kills.iter().all(|task| {
            task.current == 0
                && if task.race.is_empty() {
                    task.required == 1000
                } else {
                    eligible.contains_key(&task.race) && (50..=100).contains(&task.required)
                }
        })
        && weekly
            .kills
            .iter()
            .filter(|task| task.race.is_empty())
            .count()
            == 1
        && weekly
            .deliveries
            .iter()
            .all(|task| task.item > 0 && task.required > 0 && !task.delivered)
}

fn complete_offers(
    bounty: &wire::full::Bounty,
    eligible: &std::collections::BTreeMap<String, u64>,
) -> bool {
    let races: std::collections::BTreeSet<_> =
        bounty.offers.iter().map(|offer| &offer.race).collect();
    bounty.difficulty == 0
        && bounty.offers.len() == 3
        && races.len() == 3
        && bounty.offers.iter().all(|offer| {
            if offer.grade > 3
                || offer.elite
                || offer.dust != 0
                || !(50..=100).contains(&offer.required)
            {
                return false;
            }
            let multiplier = 1_u64 << offer.grade;
            offer.points == 3_u32 << offer.grade
                && eligible.get(&offer.race).is_some_and(|xp| {
                    let base = xp * multiplier;
                    offer.experience.is_multiple_of(base)
                        && (30..=50).contains(&(offer.experience / base))
                })
        })
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let directory = Path::new(&required("OTERYN_P23C_CAPTURE_DIR")?).to_path_buf();
    let run = directory
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("invalid capture directory")?;
    let character = character_prep::dedicated_named_character(
        clients,
        "NODE_BOOT_P23C_ACCOUNT",
        Some("Bounty Task Hunter"),
    )
    .await?;
    let clients = &character.clients(clients);
    let mut client = connect_seeded(clients, 0x45, "P23c.client").await?;
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let eligible = beginner_creatures()?;
    let _admission_publications = client.take_events();
    let (initial, query) = capture_exchange(&mut client, 4).await?;
    let (weekly, start) = capture_exchange(&mut client, 5).await?;
    if initial.weekly.started
        || weekly.bounty.state != 0
        || !weekly.bounty.offers.is_empty()
        || weekly.refusal != 0
        || !weekly.weekly.started
        || weekly.weekly.difficulty != 0
        || !complete_weekly(&weekly.weekly, &eligible)
        || weekly.weekly.pending_points != 0
        || weekly.points != initial.points
    {
        return Err(format!("step=weekly-start observed={weekly:?}").into());
    }
    let (opened, open) = capture_exchange(&mut client, 7).await?;
    let offer = opened.bounty.offers.first().ok_or_else(|| {
        format!(
            "step=bounty-open refusal={} state={} offers=0",
            opened.refusal, opened.bounty.state
        )
    })?;
    let (selected, select) = capture_exchange(&mut client, 8).await?;
    if initial.refusal != 0
        || initial.bounty.active.is_some()
        || opened.refusal != 0
        || opened.bounty.state != 1
        || opened.bounty.active.is_some()
        || !complete_offers(&opened.bounty, &eligible)
        || selected.refusal != 0
        || selected.bounty.state != 2
        || selected.bounty.selected != 1
        || selected.bounty.current != 0
        || selected.bounty.active.as_ref() != Some(offer)
        || selected.weekly != weekly.weekly
        || selected.points != initial.points
        || selected.bounty_points != initial.bounty_points
    {
        return Err("step=bounty-select did not activate exactly the first live offer".into());
    }
    let committed = durable_board(clients).await?;
    committed.assert_visible(&selected)?;
    asserted_board_logout(&mut client, clients.url).await?;
    let mut relog = connect_character(clients, 0x46, 0).await?;
    let _admission_publications = relog.take_events();
    let (persisted, _) = exchange(&mut relog, 4, 0).await?;
    let relog_session = uuid_text(relog.join_snapshot().game_session_id.as_bytes());
    let durable_relog = durable_board(clients).await?;
    durable_relog.assert_visible(&persisted)?;
    if session == relog_session || persisted != selected || durable_relog != committed {
        return Err(format!("step=client-relog observed={persisted:?}").into());
    }
    asserted_board_logout(&mut relog, clients.url).await?;
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(directory.join("p23c.json"))?;
    use std::io::Write;
    let body = serde_json::to_vec(&json!({
        "run": run,
        "session": session,
        "commands": [query, start, open, select],
    }))?;
    (&file).write_all(&body)?;
    file.sync_all()?;
    let digest: String = Sha256::digest(&body).iter().map(|byte| format!("{byte:02x}")).collect();
    Ok(format!("{run} sha256={digest}"))

}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(Duration::from_secs(90), verdict::observe(journey(clients)))
        .await
    {
        Ok(Ok(run)) => evidence(&format!(
            "e2e_capture scenario=P23c.client status=CAPTURED run={run}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=P23c.client status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=P23c.client status=FAIL evidence=timeout"),
    }
}

#[test]
fn p23c_rejects_incomplete_boards_and_wrong_offer_terms() -> TestResult {
    let eligible = beginner_creatures()?;
    let races: Vec<_> = eligible.iter().take(5).collect();
    assert_eq!(races.len(), 5);
    let mut weekly = wire::full::Weekly {
        started: true,
        difficulty: 0,
        expanded: false,
        multiplier: 1,
        kill_experience: 0,
        delivery_experience: 0,
        pending_points: 0,
        pending_soulseals: 0,
        kills: races
            .iter()
            .map(|(race, _)| wire::full::KillTask {
                race: (*race).clone(),
                required: 50,
                current: 0,
            })
            .chain([wire::full::KillTask {
                race: String::new(),
                required: 1000,
                current: 0,
            }])
            .collect(),
        deliveries: (1..=6)
            .map(|item| wire::full::DeliveryTask {
                item,
                required: 5,
                current: 0,
                delivered: false,
            })
            .collect(),
    };
    assert!(complete_weekly(&weekly, &eligible));
    weekly.deliveries.clear();
    assert!(!complete_weekly(&weekly, &eligible));
    let mut bounty = wire::full::Bounty {
        elite: false,
        state: 1,
        difficulty: 0,
        selected: 0,
        current: 0,
        rerolls: 0,
        daily_reroll_at: 0,
        active: None,
        lists: vec![],
        offers: races
            .iter()
            .take(3)
            .map(|(race, xp)| wire::full::BountyOffer {
                elite: false,
                dust: 0,
                race: (*race).clone(),
                required: 50,
                experience: **xp * 60,
                points: 6,
                grade: 1,
            })
            .collect(),
    };
    assert!(complete_offers(&bounty, &eligible));
    let offer = bounty.offers[2].clone();
    for invalid in [
        wire::full::BountyOffer {
            points: 3,
            ..offer.clone()
        },
        wire::full::BountyOffer {
            required: 49,
            ..offer.clone()
        },
        wire::full::BountyOffer {
            experience: 1,
            ..offer.clone()
        },
        wire::full::BountyOffer {
            race: "oteryn:creature.absent".into(),
            ..offer.clone()
        },
    ] {
        bounty.offers[2] = invalid;
        assert!(!complete_offers(&bounty, &eligible));
    }
    bounty.offers.pop();
    assert!(!complete_offers(&bounty, &eligible));
    Ok(())
}
