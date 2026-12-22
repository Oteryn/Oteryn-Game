//! W05d.client, W08.client and W21.client: the query panels. Every command is built by the
//! production panel (the refusal case alters only the payload), every reply is applied by it, and
//! the shown state is compared with the server's own durable rows.
use super::client_row_i17::{hex, write_capture};
use super::client_row_s14a::{ensure, hex_or_dash, logout, report};
use super::full_row_w21::{Room, fight, published_room, require_context};
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::client_runtime::boss_difficulty::Reply;
use oteryn_dev_client::client_runtime::raw_feature::{self, FeatureCommand, GatedCommandResult};
use oteryn_dev_client::client_ui::animus_mastery::{self as animus, AnimusPanel};
use oteryn_dev_client::client_ui::boss_difficulty::{self as boss, BossDifficultyPanel, Intent};
use oteryn_dev_client::client_ui::world_event::{self as event, WorldEventPanel};
use oteryn_protocol_oteryn::activity_scope::ActivityScope;
use oteryn_protocol_oteryn::animus_mastery as animus_wire;
use oteryn_protocol_oteryn::boss_difficulty as difficulty;
use oteryn_protocol_oteryn::boss_encounter as encounter;
use sqlx::Connection;

/// `<op> <status> <reply payload> <panel text after the reply>`
fn record(log: &mut String, op: &str, reply: &GatedCommandResult, text: &str) {
    log.push_str(&format!(
        "{op} {:?} {} {}\n",
        reply.status,
        hex_or_dash(&reply.payload),
        hex(text.as_bytes())
    ));
}

fn selected(client: &DevClientSession, capability: u32) -> bool {
    client.selected_capabilities().contains(&capability)
}

// W05d

async fn query_event(
    client: &mut DevClientSession,
    panel: &mut WorldEventPanel,
    payload: &[u8],
    log: &mut String,
    op: &str,
) -> TestResult<(CommandStatus, String)> {
    let mut command = event::request(panel).ok_or("step=event;observed=panel-built-no-command")?;
    if !payload.is_empty() {
        command.payload = payload.to_vec();
    }
    let reply = raw_feature::send(client.session_mut(), &command).await?;
    event::apply_result(panel, &reply);
    let text = event::panel_text(panel);
    record(log, op, &reply, &text);
    Ok((reply.status, text))
}

async fn world_event(clients: &SeamClients<'_>) -> TestResult<String> {
    let mut client = connect_world(clients, 0x39).await?;
    let mut panel = WorldEventPanel {
        selected: selected(&client, 53),
        open: true,
        ..Default::default()
    };
    ensure(panel.selected, "capability", "needed=capability-53")?;
    let mut log = String::new();
    let (status, shown) = query_event(&mut client, &mut panel, &[], &mut log, "query").await?;
    let (active, announcement, epoch) = super::full_row_w05d::durable(clients).await?;
    let active = active.unwrap_or(false);
    let announced = if active {
        announcement.unwrap_or_default()
    } else {
        "No active world event".to_owned()
    };
    let expected = format!("World event\r\n{announced}\r\nReset epoch: {epoch}");
    ensure(
        status == CommandStatus::Accepted && shown == expected,
        "shown-event",
        (&shown, &expected),
    )?;
    let (status, refused) = query_event(&mut client, &mut panel, &[1], &mut log, "refused").await?;
    ensure(
        status == CommandStatus::Rejected && refused == "The server refused the world-event query",
        "refusal",
        (status, &refused),
    )?;
    logout(&mut client).await?;
    drop(client);
    let mut fresh = connect_world(clients, 0x3a).await?;
    let (_, again) = query_event(&mut fresh, &mut panel, &[], &mut log, "fresh").await?;
    ensure(again == expected, "fresh-admission", &again)?;
    logout(&mut fresh).await?;
    write_capture("w05d-exchanges.txt", &log)?;
    if active {
        Ok(format!("epoch={epoch};event={announced}"))
    } else {
        Err(format!(
            "needed:seasonal-event-active-in-the-calendar-for-the-run-date;proven=panel-shows-inactive-epoch={epoch}-and-refusal"
        )
        .into())
    }
}

pub(super) async fn run_w05d(clients: &SeamClients<'_>) {
    report("W05d.client", 120, world_event(clients)).await;
}

// W08

/// Send the panel's page request; `payload` replaces the panel's own bytes for the refusal case.
async fn query_animus(
    client: &mut DevClientSession,
    panel: &mut AnimusPanel,
    payload: Option<&[u8]>,
    log: &mut String,
    op: &str,
) -> TestResult<(CommandStatus, bool, String)> {
    let built = animus::request(panel, animus::Intent::Refresh)
        .ok_or("step=animus;observed=panel-built-no-command")?;
    let (capability, kind) = if panel.xp_selected {
        (
            animus_wire::CAPABILITY_ANIMUS_MASTERY_XP_V1,
            animus_wire::COMMAND_TYPE_ANIMUS_MASTERY_XP_QUERY,
        )
    } else {
        (
            animus_wire::CAPABILITY_ANIMUS_MASTERY_V1,
            animus_wire::COMMAND_TYPE_ANIMUS_MASTERY_QUERY,
        )
    };
    let command = FeatureCommand {
        capability,
        kind,
        payload: payload.map_or(built, <[u8]>::to_vec),
    };
    let reply = raw_feature::send(client.session_mut(), &command).await?;
    let accepted = matches!(
        reply.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    );
    let applied = panel.finish(accepted, &reply.payload);
    let text = animus::panel_text(panel);
    record(log, op, &reply, &text);
    Ok((reply.status, applied, text))
}

async fn durable_species(clients: &SeamClients<'_>) -> TestResult<Vec<String>> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let mut species: Vec<String> = sqlx::query_scalar(
        "SELECT species_key FROM game_character_animus_masteries \
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(clients.characters[1].as_slice())
    .fetch_all(&mut database)
    .await?;
    database.close().await?;
    species.sort();
    Ok(species)
}

async fn animus_mastery(clients: &SeamClients<'_>) -> TestResult<String> {
    let mut client = connect_world(clients, 0x3b).await?;
    let mut panel = AnimusPanel {
        selected: selected(&client, animus_wire::CAPABILITY_ANIMUS_MASTERY_V1),
        xp_selected: selected(&client, animus_wire::CAPABILITY_ANIMUS_MASTERY_XP_V1),
        open: true,
        ..Default::default()
    };
    ensure(panel.selected, "capability", "needed=capability-168")?;
    let mut log = format!("panel {}\n", u8::from(panel.xp_selected));
    let (status, applied, shown) =
        query_animus(&mut client, &mut panel, None, &mut log, "page").await?;
    ensure(applied, "page", (status, &shown))?;
    let species = durable_species(clients).await?;
    let mut keys = panel.keys.clone();
    keys.sort();
    ensure(
        usize::from(panel.total) == species.len()
            && keys.iter().all(|key| species.contains(key))
            && shown.contains(&format!("Completed species: {}\r\n", species.len())),
        "durable-page",
        (&shown, &species),
    )?;
    let (status, applied, refused) = query_animus(
        &mut client,
        &mut panel,
        Some(&[0, 0, 0, 0]),
        &mut log,
        "refused",
    )
    .await?;
    ensure(
        status == CommandStatus::Rejected
            && !applied
            && refused == format!("{shown}Animus request refused; refresh to try again"),
        "refusal",
        (status, &refused),
    )?;
    logout(&mut client).await?;
    drop(client);
    let mut fresh = connect_world(clients, 0x3c).await?;
    let (_, applied, again) = query_animus(&mut fresh, &mut panel, None, &mut log, "fresh").await?;
    ensure(applied && again == shown, "fresh-admission", &again)?;
    logout(&mut fresh).await?;
    write_capture("w08-exchanges.txt", &log)?;
    Err(format!(
        "needed:player-earned-Soulpit-completion-and-a-kill-of-that-species-for-the-XP-multiplier;proven=page-total-{}-refusal-and-relog",
        species.len()
    )
    .into())
}

pub(super) async fn run_w08(clients: &SeamClients<'_>) {
    report("W08.client", 120, animus_mastery(clients)).await;
}

// W21

/// Send one panel command and apply its reply, whether or not the server accepted it.
async fn exchange(
    client: &mut DevClientSession,
    panel: &mut BossDifficultyPanel,
    command: Option<FeatureCommand>,
    log: &mut String,
    op: &str,
) -> TestResult<(CommandStatus, bool)> {
    let command = command.ok_or_else(|| format!("step={op};observed=panel-built-no-command"))?;
    let reply = raw_feature::send(client.session_mut(), &command).await?;
    let applied = boss::apply_result(panel, &reply);
    record(log, op, &reply, &boss::panel_text(panel));
    Ok((reply.status, applied))
}

async fn act(
    client: &mut DevClientSession,
    panel: &mut BossDifficultyPanel,
    intent: Intent,
    log: &mut String,
    op: &str,
) -> TestResult<Reply> {
    let command = boss::request(panel, intent);
    let (status, applied) = exchange(client, panel, command, log, op).await?;
    ensure(applied, op, (status, &panel.feedback))?;
    panel
        .reply
        .clone()
        .ok_or_else(|| format!("step={op};observed=no-reply").into())
}

/// An unknown boss is refused and the panel says so.
async fn refuse_unknown_boss(
    client: &mut DevClientSession,
    panel: &mut BossDifficultyPanel,
    log: &mut String,
) -> TestResult {
    panel.boss_key = "oteryn:creature.rat".to_owned();
    let command = boss::request(panel, Intent::Open);
    let (status, _) = exchange(client, panel, command, log, "open").await?;
    let text = boss::panel_text(panel);
    ensure(
        matches!(panel.reply, Some(Reply::Refused { .. }))
            || (status == CommandStatus::Rejected
                && text.ends_with("The server refused the difficulty action")),
        "unknown-boss-refusal",
        (status, &panel.reply, &text),
    )
}

async fn victory(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    database: &mut sqlx::PgConnection,
    panel: &mut BossDifficultyPanel,
    room: &Room,
    log: &mut String,
) -> TestResult<u16> {
    let origin = client.join_snapshot().game_session_id;
    let lever = FeatureCommand {
        capability: encounter::CAPABILITY_BOSS_ENCOUNTER_V1,
        kind: encounter::COMMAND_TYPE_BOSS_LEVER,
        payload: encounter::encode_boss_key(&room.boss)
            .map_err(|error| format!("step=lever-encode;observed={error:?}"))?,
    };
    let (status, applied) = exchange(client, panel, Some(lever), log, "lever").await?;
    ensure(applied, "lever", (status, &panel.feedback))?;
    let Some(Reply::Window {
        context,
        boss_key,
        personal_highest,
        unlocked_max: chosen,
        maximum_difficulty,
        ..
    }) = panel.reply.clone()
    else {
        return Err(format!("step=lever-window;observed={:?}", panel.reply).into());
    };
    ensure(
        boss_key == room.boss
            && maximum_difficulty == room.maximum
            && chosen > 0
            && chosen == personal_highest.saturating_add(1).min(room.maximum),
        "lever-window",
        &panel.reply,
    )?;
    let shown = boss::panel_text(panel);
    ensure(
        shown.contains(&format!(
            "Unlocked difficulty: {chosen} / {maximum_difficulty}"
        )),
        "shown-window",
        &shown,
    )?;
    if chosen < maximum_difficulty {
        panel.difficulty = chosen + 1;
        let command = boss::request(panel, Intent::Preview);
        exchange(client, panel, command, log, "locked").await?;
        let text = boss::panel_text(panel);
        ensure(
            text.ends_with("You have not unlocked this difficulty")
                && panel.context == Some(context),
            "locked-difficulty-refusal",
            &text,
        )?;
        require_context_open(database, context).await?;
    }
    panel.difficulty = chosen;
    let preview = act(client, panel, Intent::Preview, log, "preview").await?;
    ensure(
        matches!(preview, Reply::Window { context: id, selected_difficulty, .. }
            if id == context && selected_difficulty == chosen),
        "preview",
        &preview,
    )?;
    require_context(database, context, chosen, false).await?;
    let start = act(client, panel, Intent::Start, log, "start").await?;
    ensure(start == (Reply::Closed { context }), "start", &start)?;
    require_context(database, context, chosen, true).await?;
    let entry = tokio::time::Instant::now() + Duration::from_secs(10);
    let instance = loop {
        if let Some(scope) = client.session_mut().activity_scope() {
            match scope.scope {
                ActivityScope::Instance { world, instance }
                    if world == clients.world && scope.source_session == *origin.as_bytes() =>
                {
                    break instance;
                }
                _ => return Err(format!("step=instance-barrier;observed={scope:?}").into()),
            }
        }
        if tokio::time::Instant::now() >= entry {
            return Err("step=instance-barrier;observed=timeout".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    };
    let inside = client.join_snapshot().game_session_id;
    fight(client, database, room, instance, chosen).await?;
    let back = tokio::time::Instant::now() + Duration::from_secs(90);
    verdict::Harness::global().bounded_wait(back, "w21-client-boss-return");
    while client.join_snapshot().game_session_id == inside {
        if tokio::time::Instant::now() >= back {
            return Err("step=return;observed=no-channel-barrier-after-victory".into());
        }
        client.service_liveness(Duration::from_millis(100)).await?;
        client.take_events();
    }
    Ok(chosen)
}

async fn require_context_open(database: &mut sqlx::PgConnection, context: [u8; 16]) -> TestResult {
    let closed: bool = sqlx::query_scalar(
        "SELECT closed FROM game_boss_difficulty_contexts \
         WHERE context_id = encode($1, 'hex')::uuid",
    )
    .bind(context.as_slice())
    .fetch_one(database)
    .await?;
    ensure(!closed, "locked-difficulty-keeps-context-open", closed)
}

pub(super) async fn boss_difficulty(
    clients: &SeamClients<'_>,
    fixture: &mut character_prep::PositionFixture,
) -> TestResult<String> {
    let mut client =
        connect_world_with_capability(clients, 0x3d, difficulty::CAPABILITY_BOSS_DIFFICULTY_V1)
            .await?;
    let mut panel = BossDifficultyPanel {
        selected: selected(&client, difficulty::CAPABILITY_BOSS_DIFFICULTY_V1),
        pity_selected: selected(&client, difficulty::CAPABILITY_BOSS_DIFFICULTY_PITY_V1),
        open: true,
        ..Default::default()
    };
    ensure(panel.selected, "capability", "needed=capability-225")?;
    let mut log = format!("panel {}\n", u8::from(panel.pity_selected));
    refuse_unknown_boss(&mut client, &mut panel, &mut log).await?;
    let world = load_world(
        std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?,
        &serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let room = match published_room(clients, &mut database, world).await {
        Ok(room) => room,
        Err(error) => {
            logout(&mut client).await?;
            write_capture("w21-exchanges.txt", &log)?;
            return Err(format!(
                "needed:published-reachable-solo-boss-room-with-a-difficulty-profile;proven=unknown-boss-refusal-shown;observed={error}"
            )
            .into());
        }
    };
    // The levelled, armed Knight starts next to the lever, as W21.full declares.
    logout(&mut client).await?;
    drop(client);
    let mut knight = client_row_w10::provision_boss_knight(clients, 1).await?;
    fixture
        .relocate(clients, &mut knight, room.start, "difficulty-boss-lever")
        .await?;
    full_e2ef5::player_logout(&mut knight).await?;
    drop(knight);
    wait_character_released(clients, 1).await?;
    let mut client =
        connect_world_with_capability(clients, 0x3f, difficulty::CAPABILITY_BOSS_DIFFICULTY_V1)
            .await?;
    let path = route(world, tile(client.world_spatial().actor_position)?, |at| {
        room.levers.contains(&at)
    })
    .ok_or("step=lever-route;observed=no-route-from-fixture-start")?;
    walk(&mut client, world, &path).await?;
    let chosen = victory(
        &mut client,
        clients,
        &mut database,
        &mut panel,
        &room,
        &mut log,
    )
    .await?;
    logout(&mut client).await?;
    drop(client);
    let mut fresh = connect_world(clients, 0x3e).await?;
    panel.boss_key.clone_from(&room.boss);
    panel.pity_selected = selected(&fresh, difficulty::CAPABILITY_BOSS_DIFFICULTY_PITY_V1);
    let reopened = act(&mut fresh, &mut panel, Intent::Open, &mut log, "open").await?;
    ensure(
        matches!(&reopened, Reply::Window { boss_key, personal_highest, unlocked_max, .. }
            if *boss_key == room.boss
                && *personal_highest == chosen
                && *unlocked_max == chosen.saturating_add(1).min(room.maximum)),
        "fresh-progress",
        &reopened,
    )?;
    act(&mut fresh, &mut panel, Intent::Cancel, &mut log, "cancel").await?;
    database.close().await?;
    logout(&mut fresh).await?;
    write_capture("w21-exchanges.txt", &log)?;
    Ok(format!(
        "difficulty={chosen};victory-and-fresh-progress-shown"
    ))
}
