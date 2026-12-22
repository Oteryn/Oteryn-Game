//! W06.client, W09.client and W18.client: the battle, inventory and house panels over the live
//! journeys a node boot can run. Each row ends FAIL naming the precondition it cannot reach.
use super::client_row_i17::{hex, write_capture};
use super::client_row_s14a::{ensure, hex_or_dash, logout, report};
use super::client_row_w_npc::record_inventory;
use super::*;
use oteryn_dev_client::client_runtime::house::Action as HouseAction;
use oteryn_dev_client::client_runtime::raw_feature::{self, FeatureCommand};
use oteryn_dev_client::client_runtime::world_interaction::{Action, Command, Target, send};
use oteryn_dev_client::client_ui::battle::{self, BattlePanel};
use oteryn_dev_client::client_ui::house::{self as houses, Panel as HousePanel};
use oteryn_dev_client::client_ui::inventory::InventoryPanel;
use oteryn_dev_client::{DevClientSession, EntityKind, EntityRef, WorldSpatialEntity};
use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
use sqlx::Connection;

const KILLS: usize = 3;
const PORTAL_ITEM: u32 = 54_133;
const DROME_CUBE: u32 = 36_827;
const TOWN_KEY: &str = "oteryn:content.area.city.thais";

fn entities(client: &DevClientSession) -> TestResult<Vec<WorldSpatialEntity>> {
    Ok(client
        .world_entities()
        .ok_or("step=entities;observed=no-entity-frame")?
        .iter()
        .copied()
        .collect())
}

/// Apply the current frame and record what the panel lists, then the target's presence.
/// Capture: `frame <floor>`, `row <kind> <identity> <generation> <health> <x> <y> <floor> <text>`
/// per panel row, then `target <identity> <present|absent>`.
fn record_battle(
    log: &mut String,
    panel: &mut BattlePanel,
    client: &DevClientSession,
    target: EntityRef,
    present: bool,
) -> TestResult {
    let floor = client.world_spatial().actor_position.floor;
    panel.replace_entities(&entities(client)?, Some(floor));
    let listed = panel.rows.iter().any(|row| row.entity == target);
    ensure(listed == present, "battle-target", (present, listed))?;
    log.push_str(&format!("frame {floor}\n"));
    for row in &panel.rows {
        let health = match row.detail {
            oteryn_dev_client::EntityDetail::Actor { health_percent, .. }
            | oteryn_dev_client::EntityDetail::ActorWithIcons { health_percent, .. } => {
                health_percent
            }
            _ => 0,
        };
        log.push_str(&format!(
            "row {:?} {} {} {health} {} {} {} {}\n",
            row.kind,
            hex(&row.entity.identity),
            row.entity.generation,
            row.position.x,
            row.position.y,
            row.position.floor,
            hex(battle::row_text(row).as_bytes())
        ));
    }
    log.push_str(&format!(
        "target {} {}\n",
        hex(&target.identity),
        if present { "present" } else { "absent" }
    ));
    Ok(())
}

// W06

async fn echo_warden(clients: &SeamClients<'_>) -> TestResult<String> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes.clone(),
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let index = provisioning::item_index()?;
    let portal = provisioning::item_reference(&index, PORTAL_ITEM)?.get();
    let mut client = connect_world(clients, 0x48).await?;
    let mut panel = BattlePanel::default();
    let mut log = String::new();
    let mut portal_seen = false;
    let mut last = None;
    for _ in 0..KILLS {
        travel_to_spawn(&mut client, world, &metadata.spawns, "oteryn:creature.rat").await?;
        let position = client.world_spatial().actor_position;
        // The same choice `hunt` makes: the first adjacent creature of the frame.
        let target = entities(&client)?
            .into_iter()
            .find(|entry| {
                entry.kind == EntityKind::Creature
                    && entry.position.floor == position.floor
                    && entry
                        .position
                        .x
                        .abs_diff(position.x)
                        .max(entry.position.y.abs_diff(position.y))
                        <= 1
            })
            .ok_or("step=hunt;observed=no-adjacent-creature")?
            .entity;
        record_battle(&mut log, &mut panel, &client, target, true)?;
        client_hunt::hunt(&mut client).await?;
        client.service_liveness(Duration::from_millis(200)).await?;
        record_battle(&mut log, &mut panel, &client, target, false)?;
        portal_seen |= client.world_entities().is_some_and(|entities| {
            entities.iter().any(|entry| {
                entry.kind != EntityKind::Corpse
                    && matches!(entry.detail, oteryn_dev_client::EntityDetail::Object { item_definition_ref, .. } | oteryn_dev_client::EntityDetail::ObjectWithAppearance { item_definition_ref, .. } if item_definition_ref == portal)
            })
        });
        last = Some(target);
    }
    // Refusal: the dead creature can no longer be attacked.
    let dead = last.ok_or("step=refusal;observed=no-kill")?;
    let refused = client.session_mut().attack_target(Some(&dead)).await?;
    ensure(
        refused.disposition == AttackIntentDisposition::TargetNotVisible,
        "attack-dead-refusal",
        refused,
    )?;
    logout(&mut client).await?;
    write_capture("w06-exchanges.txt", &log)?;
    let needed = if portal_seen {
        "echo-raid-and-first-species-charm-driver(portal-observed)"
    } else {
        "echo-warden-portal(0.05pct-draw-not-hit);no-deterministic-player-route"
    };
    Err(format!("needed:{needed};proven={KILLS}-kills-shown-and-dead-target-refused").into())
}

pub(super) async fn run_w06(clients: &SeamClients<'_>) {
    report("W06.client", 420, echo_warden(clients)).await;
}

// W09

fn quantity(panel: &InventoryPanel, reference: u32) -> u64 {
    panel
        .rows()
        .iter()
        .filter(|item| item.item_definition_ref.get() == reference)
        .map(|item| u64::from(item.count.get()))
        .sum()
}

async fn drome_cube(clients: &SeamClients<'_>) -> TestResult<String> {
    let index = provisioning::item_index()?;
    let cube = provisioning::item_reference(&index, DROME_CUBE)?;
    let pool: Vec<u32> = (36_723..=36_742)
        .filter_map(|id| provisioning::item_reference(&index, id).ok())
        .map(std::num::NonZeroU32::get)
        .collect();
    let held = |panel: &InventoryPanel| pool.iter().map(|id| quantity(panel, *id)).sum::<u64>();
    let mut client = connect_world(clients, 0x49).await?;
    let mut bag = InventoryPanel::default();
    bag.apply(client.inventory().cloned());
    ensure(
        quantity(&bag, cube.get()) == 0,
        "precondition",
        "character-already-holds-a-drome-cube",
    )?;
    let mut log = String::new();
    record_inventory(&mut log, &bag);
    // Refusal: a cube the character does not carry.
    let missing = Command {
        target: Target::Definition(cube),
        action: Action::Use,
        selection: None,
    };
    let refused = send(client.session_mut(), &missing).await?;
    ensure(
        ["Use refused", "Use: refused", "Use: nothing to use here"].contains(&refused.as_str()),
        "missing-cube-refusal",
        &refused,
    )?;
    log.push_str(&format!("use {}\n", hex(refused.as_bytes())));
    character_prep::grant_items(&client, &[(DROME_CUBE, 1)]).await?;
    logout(&mut client).await?;
    drop(client);
    let mut client = connect_world(clients, 0x4a).await?;
    bag.apply(client.inventory().cloned());
    ensure(quantity(&bag, cube.get()) == 1, "granted-cube", bag.text())?;
    record_inventory(&mut log, &bag);
    let before = held(&bag);
    let handle = bag
        .rows()
        .iter()
        .find(|item| item.item_definition_ref == cube)
        .map(|item| item.handle)
        .ok_or("step=use;observed=no-cube-handle")?;
    let open = Command {
        target: Target::Item(handle),
        action: Action::Use,
        selection: None,
    };
    let feedback = send(client.session_mut(), &open).await?;
    ensure(feedback == "Use: completed", "use-cube", &feedback)?;
    log.push_str(&format!("use {}\n", hex(feedback.as_bytes())));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        bag.apply(client.inventory().cloned());
        if quantity(&bag, cube.get()) == 0 && held(&bag) == before + 1 {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "step=cube-reward;observed=cube-{}-concoctions-{}",
                quantity(&bag, cube.get()),
                held(&bag)
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(20)).await?;
        client.take_events();
    }
    record_inventory(&mut log, &bag);
    logout(&mut client).await?;
    drop(client);
    let mut fresh = connect_world(clients, 0x4b).await?;
    bag.apply(fresh.inventory().cloned());
    ensure(
        quantity(&bag, cube.get()) == 0 && held(&bag) == before + 1,
        "fresh-admission",
        bag.text(),
    )?;
    logout(&mut fresh).await?;
    write_capture("w09-exchanges.txt", &log)?;
    Err("needed:level-300-cooling-caster-and-Kooldown-Aid-profile-for-the-cooldown-reset;proven=missing-cube-refused,cube-opened-into-one-concoction-durable".into())
}

pub(super) async fn run_w09(clients: &SeamClients<'_>) {
    report("W09.client", 200, drome_cube(clients)).await;
}

// W18

async fn house_exchange(
    client: &mut DevClientSession,
    panel: &mut HousePanel,
    command: FeatureCommand,
    log: &mut String,
    op: &str,
) -> TestResult<String> {
    let reply = raw_feature::send(client.session_mut(), &command).await?;
    panel.apply(&command, &reply);
    let text = houses::panel_text(panel);
    log.push_str(&format!(
        "{op} {:?} {} {}\n",
        reply.status,
        hex_or_dash(&reply.payload),
        hex(text.as_bytes())
    ));
    Ok(text)
}

async fn house_auction(clients: &SeamClients<'_>) -> TestResult<String> {
    let auctions = super::full_row_w18::prepare_open_auctions(clients).await?;
    let world = *WorldId::decode(&clients.world)?.as_bytes();
    let mut client = connect_world(clients, 0x4c).await?;
    let mut panel = HousePanel::default();
    panel.admitted(world, client.selected_capabilities());
    ensure(panel.selected, "capability", "needed=capability-49")?;
    panel.town = TOWN_KEY.to_owned();
    let mut log = format!("world {}\n", hex(&world));
    let command = houses::request(&mut panel, None, false)?;
    let shown = house_exchange(&mut client, &mut panel, command, &mut log, "query").await?;
    for key in &auctions {
        ensure(
            panel
                .page
                .rows
                .iter()
                .any(|row| &row.house == key && row.state == 2 && row.ends.is_some())
                && shown.contains(key.as_str()),
            "open-auction-shown",
            key,
        )?;
    }
    let target = auctions
        .first()
        .ok_or("step=bid;observed=no-auction-fixture")?;
    panel.index = panel
        .page
        .rows
        .iter()
        .position(|row| &row.house == target)
        .ok_or("step=bid;observed=auction-row-absent")?;
    // Refusal: a bid the character cannot pay for.
    let command = houses::request(&mut panel, Some(&HouseAction::Bid(1_000_000_000)), false)?;
    log.push_str(&format!("bid {} 1000000000\n", panel.index));
    let refused = house_exchange(&mut client, &mut panel, command, &mut log, "reply").await?;
    ensure(
        panel.feedback.starts_with("The server refused")
            || panel.feedback.starts_with("The bid was"),
        "unaffordable-bid-refusal",
        &panel.feedback,
    )?;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let still_open: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_house_auctions \
         WHERE world_id=encode($1,'hex')::uuid AND house_key=$2 AND NOT settled",
    )
    .bind(world.as_slice())
    .bind(target)
    .fetch_one(&mut database)
    .await?;
    database.close().await?;
    ensure(
        still_open == 1 && refused.contains(target.as_str()),
        "auction-still-open",
        still_open,
    )?;
    logout(&mut client).await?;
    write_capture("w18-exchanges.txt", &log)?;
    Err("needed:player-owned-house-with-a-furnished-podium-for-the-podium-panel;proven=open-auctions-shown-and-unaffordable-bid-refused".into())
}

pub(super) async fn run_w18(clients: &SeamClients<'_>) {
    report("W18.client", 120, house_auction(clients)).await;
}
