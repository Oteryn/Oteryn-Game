//! W19c.client and W15c.client: NPC journeys through the production dialogue panel. The character
//! is placed next to the authored NPC by the saved-position fixture; talking, buying and using go
//! through the client's commands and every shown line and quantity comes from the server's deltas.
use super::client_row_i17::{hex, write_capture};
use super::client_row_s14a::{ensure, hex_or_dash, logout, report};
use super::*;
use oteryn_dev_client::client_runtime::npc_shop as shop;
use oteryn_dev_client::client_runtime::world_interaction::{Action, Command, Target, send};
use oteryn_dev_client::client_ui::inventory::InventoryPanel;
use oteryn_dev_client::client_ui::npc_dialogue::{
    self as dialogue, DialoguePanel, intent_feedback,
};
use oteryn_dev_client::{DevClientSession, EntityRef};
use oteryn_protocol_oteryn::npc_service as wire;

const STAN: &str = "oteryn:npc.stan";
const GRIZZLY: &str = "oteryn:npc.grizzly_adams";
const TRUMPET: u32 = 6572;
const PLAYED_TRUMPET: u32 = 6573;

/// Walk within speech range of the authored placement and return the visible NPC.
async fn approach(
    client: &mut DevClientSession,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
    key: &str,
) -> TestResult<EntityRef> {
    let npc = npcs
        .npcs
        .iter()
        .find(|npc| npc.key == key)
        .ok_or_else(|| format!("step=approach;observed=no-npc-{key}"))?;
    let path = route(world, tile(client.world_spatial().actor_position)?, |at| {
        npc.placements
            .iter()
            .any(|p| p.floor == at.floor && at.x.abs_diff(p.x).max(at.y.abs_diff(p.y)) <= 3)
    })
    .ok_or_else(|| format!("step=approach;observed=no-route-to-{key}"))?;
    walk(client, world, &path).await?;
    client
        .world_entities()
        .and_then(|entities| {
            entities.iter().find(|entity| {
                entity.kind == oteryn_dev_client::EntityKind::Npc
                    && npc.placements.iter().any(|p| {
                        entity.position.x == i32::from(p.x)
                            && entity.position.y == i32::from(p.y)
                            && entity.position.floor == -i16::from(p.floor)
                    })
            })
        })
        .map(|entity| entity.entity)
        .ok_or_else(|| format!("step=approach;observed={key}-not-visible").into())
}

/// One talk through the panel. With `conversation`, the server's next conversation delta is
/// applied; a rate-limited talk is sent again until the deadline.
/// Capture: `talk <text> <disposition> <conversation payload> <panel text>`.
async fn say(
    client: &mut DevClientSession,
    panel: &mut DialoguePanel,
    actor: EntityRef,
    text: &str,
    conversation: bool,
    log: &mut String,
) -> TestResult<String> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let reply = loop {
        let intent = dialogue::request(panel, actor, text)
            .ok_or_else(|| format!("step=say-{text};observed=panel-built-no-command"))?;
        let payload = wire::encode_npc_talk_intent(&intent)
            .map_err(|error| format!("step=say-{text};encode={error:?}"))?;
        let reply = client
            .session_mut()
            .gated_command(
                wire::CAPABILITY_NPC_SERVICE_V1,
                wire::COMMAND_TYPE_NPC_TALK_INTENT,
                &payload,
            )
            .await?;
        let disposition = wire::decode_npc_intent_result(&reply.payload)
            .map_err(|error| format!("step=say-{text};decode={error:?}"))?;
        panel.result(disposition);
        if disposition == wire::NpcIntentDisposition::RateLimited
            && tokio::time::Instant::now() < deadline
        {
            client.service_liveness(Duration::from_millis(50)).await?;
            continue;
        }
        ensure(
            reply.status == CommandStatus::Accepted
                && disposition == wire::NpcIntentDisposition::Ok,
            text,
            (reply.status, disposition),
        )?;
        break reply;
    };
    let mut payload = Vec::new();
    if conversation {
        loop {
            let delta = client
                .session_mut()
                .read_gated_delta(wire::STATE_DOMAIN_NPC_CONVERSATION, 1)
                .await?;
            if delta.server_sequence > reply.server_sequence {
                let decoded = wire::decode_npc_conversation(&delta.payload)
                    .map_err(|error| format!("step=say-{text};conversation={error:?}"))?;
                panel.apply(decoded);
                payload = delta.payload;
                break;
            }
        }
    }
    let shown = dialogue::panel_text(panel);
    log.push_str(&format!(
        "talk {} Ok {} {}\n",
        hex(text.as_bytes()),
        hex_or_dash(&payload),
        hex_or_dash(shown.as_bytes())
    ));
    Ok(shown)
}

/// `inv <handle:appearance:definition:count:subtype;...> <panel text>`
pub(super) fn record_inventory(log: &mut String, panel: &InventoryPanel) {
    let rows: String = panel
        .rows()
        .iter()
        .map(|item| {
            format!(
                "{}:{}:{}:{}:{};",
                item.handle,
                item.appearance_id,
                item.item_definition_ref,
                item.count,
                item.sub_type
            )
        })
        .collect();
    log.push_str(&format!(
        "inv {} {}\n",
        if rows.is_empty() { "-" } else { &rows },
        hex_or_dash(panel.text().as_bytes())
    ));
}

fn quantity(panel: &InventoryPanel, reference: std::num::NonZeroU32) -> u64 {
    panel
        .rows()
        .iter()
        .filter(|item| item.item_definition_ref == reference)
        .map(|item| u64::from(item.count.get()))
        .sum()
}

async fn wait_quantity(
    client: &mut DevClientSession,
    panel: &mut InventoryPanel,
    reference: std::num::NonZeroU32,
    expected: u64,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        panel.apply(client.inventory().cloned());
        if quantity(panel, reference) == expected {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "step=inventory-delta;definition={reference};expected={expected};observed={}",
                quantity(panel, reference)
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(20)).await?;
        client.take_events();
    }
}

struct Loaded {
    world: &'static BundleWorld,
    npcs: oteryn_world_bundle::npc::Table,
}

fn loaded(clients: &SeamClients<'_>) -> TestResult<Loaded> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    Ok(Loaded {
        world,
        npcs: metadata.npcs,
    })
}

async fn trumpet(clients: &SeamClients<'_>, mut client: DevClientSession) -> TestResult<String> {
    let loaded = loaded(clients)?;
    let index = provisioning::item_index()?;
    let trumpet = provisioning::item_reference(&index, TRUMPET)?;
    let played = provisioning::item_reference(&index, PLAYED_TRUMPET)?;
    // Two platinum coins pay the 80 gold price whatever the character carried before.
    character_prep::grant_items(&client, &[(3035, 2)]).await?;
    logout(&mut client).await?;
    drop(client);
    let mut client = connect_character(clients, 0x41, 1).await?;
    let actor = approach(&mut client, loaded.world, &loaded.npcs, STAN).await?;
    let mut panel = DialoguePanel {
        selected: true,
        ..Default::default()
    };
    let mut bag = InventoryPanel::default();
    bag.apply(client.inventory().cloned());
    let base = quantity(&bag, trumpet);
    let played_base = quantity(&bag, played);
    let mut log = String::new();
    record_inventory(&mut log, &bag);
    say(&mut client, &mut panel, actor, "hi", true, &mut log).await?;
    ensure(!panel.lines.is_empty(), "greeting", &panel.lines)?;
    say(&mut client, &mut panel, actor, "trade", false, &mut log).await?;
    let delta = client
        .session_mut()
        .read_gated_delta(wire::STATE_DOMAIN_NPC_TRADE_WINDOW, 1)
        .await?;
    let window = qualification_npc_trade_window(&delta.payload, client.selected_capabilities())
        .map_err(|error| format!("step=trade-window;decode={error:?}"))?;
    let (offer_index, offer) = window
        .offers
        .iter()
        .enumerate()
        .find(|(_, offer)| {
            offer.side == wire::NpcTradeSide::Buy && offer.item_definition_ref == trumpet.get()
        })
        .ok_or("step=trade-window;observed=trumpet-offer-absent")?;
    let mut intent = wire::NpcTradeIntent {
        npc_actor: actor,
        catalogue_revision: window.open.ok_or("step=trade-window;observed=closed")?.1,
        offer_index: u32::try_from(offer_index)?,
        side: offer.side,
        quantity: 1,
        expected_unit_price: offer.unit_price + 1,
    };
    // Refusal: a price the server never quoted buys nothing.
    let refused = shop::buy(client.session_mut(), &intent).await?;
    ensure(
        refused != wire::NpcIntentDisposition::Ok,
        "wrong-price-refusal",
        refused,
    )?;
    client.service_liveness(Duration::from_millis(100)).await?;
    bag.apply(client.inventory().cloned());
    ensure(
        quantity(&bag, trumpet) == base,
        "refused-buy-credited",
        quantity(&bag, trumpet),
    )?;
    log.push_str(&format!(
        "buy {refused:?} {}\n",
        hex(intent_feedback(refused).as_bytes())
    ));
    intent.expected_unit_price = offer.unit_price;
    let bought = shop::buy(client.session_mut(), &intent).await?;
    ensure(bought == wire::NpcIntentDisposition::Ok, "buy", bought)?;
    log.push_str(&format!(
        "buy {bought:?} {}\n",
        hex(intent_feedback(bought).as_bytes())
    ));
    wait_quantity(
        &mut client,
        &mut bag,
        trumpet,
        base + u64::from(offer.count),
    )
    .await?;
    record_inventory(&mut log, &bag);
    let handle = bag
        .rows()
        .iter()
        .find(|item| item.item_definition_ref == trumpet)
        .map(|item| item.handle)
        .ok_or("step=use;observed=no-trumpet-handle")?;
    let held = quantity(&bag, trumpet);
    let command = Command {
        target: Target::Item(handle),
        action: Action::Use,
        selection: None,
    };
    let feedback = send(client.session_mut(), &command).await?;
    ensure(feedback == "Use: completed", "use", &feedback)?;
    log.push_str(&format!("use {}\n", hex(feedback.as_bytes())));
    // The trumpet becomes the played one, then the server's decay restores it.
    wait_quantity(&mut client, &mut bag, played, played_base + 1).await?;
    record_inventory(&mut log, &bag);
    wait_quantity(&mut client, &mut bag, trumpet, held).await?;
    wait_quantity(&mut client, &mut bag, played, played_base).await?;
    record_inventory(&mut log, &bag);
    logout(&mut client).await?;
    let mut fresh = connect_world(clients, 0x43).await?;
    bag.apply(fresh.inventory().cloned());
    ensure(
        quantity(&bag, trumpet) == held && quantity(&bag, played) == played_base,
        "fresh-admission",
        (quantity(&bag, trumpet), quantity(&bag, played)),
    )?;
    logout(&mut fresh).await?;
    write_capture("w19c-exchanges.txt", &log)?;
    Ok("trumpet-bought-played-decayed-and-wrong-price-refused".to_owned())
}

async fn expect(
    client: &mut DevClientSession,
    panel: &mut DialoguePanel,
    actor: EntityRef,
    text: &str,
    line: &str,
    log: &mut String,
) -> TestResult {
    say(client, panel, actor, text, true, log).await?;
    ensure(panel.lines == [line], text, &panel.lines)
}

async fn tasks(clients: &SeamClients<'_>, mut client: DevClientSession) -> TestResult<String> {
    const MEMBER: &str =
        "Welcome back! Ask me about tasks, status, promotion, bosses or special tasks.";
    const POINTS: &str = "You have 0 Paw and Fur points. Your rank is Member.";
    const NO_TASK: &str = "You have not started any task yet.";
    let loaded = loaded(clients)?;
    let actor = approach(&mut client, loaded.world, &loaded.npcs, GRIZZLY).await?;
    let mut panel = DialoguePanel {
        selected: true,
        ..Default::default()
    };
    let mut log = String::new();
    expect(
        &mut client,
        &mut panel,
        actor,
        "hi",
        "Would you like to join the Paw and Fur - Hunting Elite?",
        &mut log,
    )
    .await?;
    expect(
        &mut client,
        &mut panel,
        actor,
        "join",
        "Welcome to the Paw and Fur - Hunting Elite! Ask me for a task.",
        &mut log,
    )
    .await?;
    expect(&mut client, &mut panel, actor, "hi", MEMBER, &mut log).await?;
    expect(&mut client, &mut panel, actor, "points", POINTS, &mut log).await?;
    expect(&mut client, &mut panel, actor, "status", NO_TASK, &mut log).await?;
    say(&mut client, &mut panel, actor, "Apes", true, &mut log).await?;
    let first = panel.lines.join("|");
    let started = first == "Hunt 300 Apes. Do you want to start this task? Say yes or no.";
    ensure(
        started
            || first == "This task requires Premium."
            || first == "That task is outside your level range.",
        "task-offer",
        &first,
    )?;
    let status = if started {
        expect(
            &mut client,
            &mut panel,
            actor,
            "yes",
            "Happy hunting! Return here when your task is complete.",
            &mut log,
        )
        .await?;
        expect(
            &mut client,
            &mut panel,
            actor,
            "Apes",
            "You have already accepted or completed that task.",
            &mut log,
        )
        .await?;
        "Apes: 0/300"
    } else {
        NO_TASK
    };
    expect(&mut client, &mut panel, actor, "status", status, &mut log).await?;
    logout(&mut client).await?;
    drop(client);
    let mut fresh = connect_character(clients, 0x44, 1).await?;
    let actor = approach(&mut fresh, loaded.world, &loaded.npcs, GRIZZLY).await?;
    expect(&mut fresh, &mut panel, actor, "hi", MEMBER, &mut log).await?;
    expect(&mut fresh, &mut panel, actor, "status", status, &mut log).await?;
    logout(&mut fresh).await?;
    write_capture("w15c-exchanges.txt", &log)?;
    if started {
        Ok("joined-task-accepted-repeat-refused-and-durable".to_owned())
    } else {
        Err(format!(
            "needed:premium-character-inside-the-Apes-level-range;proven=join-refusal-and-relog;observed={first}"
        )
        .into())
    }
}

pub(super) async fn run_w19c(
    clients: &SeamClients<'_>,
    fixture: &mut character_prep::PositionFixture,
) {
    report(
        "W19c.client",
        200,
        character_prep::from_npc_fixture(
            clients,
            fixture,
            STAN,
            Duration::from_secs(180),
            async |client| trumpet(clients, client).await,
        ),
    )
    .await;
}

pub(super) async fn run_w15c(
    clients: &SeamClients<'_>,
    fixture: &mut character_prep::PositionFixture,
) {
    report(
        "W15c.client",
        200,
        character_prep::from_npc_fixture(
            clients,
            fixture,
            GRIZZLY,
            Duration::from_secs(180),
            async |client| tasks(clients, client).await,
        ),
    )
    .await;
}
