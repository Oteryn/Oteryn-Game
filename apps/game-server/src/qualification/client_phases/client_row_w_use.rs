//! W07.client, W19b.client, W19d.client and W19e.client: the player-visible part of rows whose
//! Items a node boot cannot supply. The production client command `Use` by definition is sent for
//! each missing Item, the returned feedback is what the panel shows, and the inventory must be
//! unchanged, also after a fresh admission. Each row then ends FAIL naming the precondition.
use super::client_row_i17::{hex, write_capture};
use super::client_row_s14a::{ensure, logout, report};
use super::*;
use oteryn_dev_client::client_runtime::world_interaction::{Action, Command, Target, send};
use oteryn_dev_client::client_ui::inventory::InventoryPanel;
use oteryn_dev_client::client_ui::world_interaction::menu::State as ContextState;

const REFUSED: [&str; 3] = ["Use refused", "Use: refused", "Use: nothing to use here"];

fn held(panel: &InventoryPanel) -> Vec<(u32, u32)> {
    let mut held: Vec<(u32, u32)> = panel
        .rows()
        .iter()
        .map(|item| (item.item_definition_ref.get(), item.count.get()))
        .collect();
    held.sort_unstable();
    held
}

/// `item <handle> <appearance> <definition> <count> <subtype>` for every row the panel shows.
fn rows_text(panel: &InventoryPanel) -> String {
    panel
        .rows()
        .iter()
        .map(|item| {
            format!(
                "item {} {} {} {} {}\n",
                item.handle,
                item.appearance_id,
                item.item_definition_ref,
                item.count,
                item.sub_type
            )
        })
        .collect()
}

async fn refused_uses(
    clients: &SeamClients<'_>,
    capture: &str,
    tag: u8,
    items: &[u32],
) -> TestResult<String> {
    let mut client = connect_world(clients, tag).await?;
    let index = provisioning::item_index()?;
    let mut panel = InventoryPanel::default();
    panel.apply(client.inventory().cloned());
    ensure(
        panel.inventory.is_some(),
        "inventory",
        "needed=inventory-snapshot",
    )?;
    let before = held(&panel);
    let shown = panel.text();
    let mut log = rows_text(&panel);
    let mut feedbacks = Vec::new();
    for id in items {
        let reference = provisioning::item_reference(&index, *id)?;
        ensure(
            before.iter().all(|(held, _)| *held != reference.get()),
            "precondition",
            format!("item-{id}-is-held;the-refusal-probe-needs-it-absent"),
        )?;
        let command = Command {
            target: Target::Definition(reference),
            action: Action::Use,
            selection: None,
        };
        let feedback = send(client.session_mut(), &command).await?;
        ensure(REFUSED.contains(&feedback.as_str()), "use", (id, &feedback))?;
        let mut context = ContextState::default();
        let now = std::time::Instant::now();
        context.set_feedback(feedback.clone(), now);
        ensure(context.feedback(now) == Some(feedback.clone()), "shown", id)?;
        client.service_liveness(Duration::from_millis(100)).await?;
        panel.apply(client.inventory().cloned());
        ensure(
            held(&panel) == before && panel.text() == shown,
            "unchanged",
            id,
        )?;
        log.push_str(&format!(
            "press {reference} {} {}\n",
            hex(feedback.as_bytes()),
            hex(panel.text().as_bytes())
        ));
        feedbacks.push(format!("{id}={feedback}"));
    }
    logout(&mut client).await?;
    drop(client);
    let mut fresh = connect_world(clients, tag.wrapping_add(1)).await?;
    panel.apply(fresh.inventory().cloned());
    ensure(held(&panel) == before, "durable-inventory", held(&panel))?;
    logout(&mut fresh).await?;
    write_capture(capture, &log)?;
    Ok(feedbacks.join(";"))
}

async fn blocked(
    clients: &SeamClients<'_>,
    capture: &str,
    tag: u8,
    items: &[u32],
    needed: &str,
) -> TestResult<String> {
    let observed = refused_uses(clients, capture, tag, items).await?;
    Err(format!("needed:{needed};proven={observed}").into())
}

/// W07: the Soul Core and the Soul Prism.
pub(super) async fn run_w07(clients: &SeamClients<'_>) {
    report(
        "W07.client",
        120,
        blocked(
            clients,
            "w07-exchanges.txt",
            0x31,
            &[49163, 49164],
            "level-8-character,soul-core-item-and-soulpit-obelisk-in-the-lobby",
        ),
    )
    .await;
}

/// W19b: ice flower seeds.
pub(super) async fn run_w19b(clients: &SeamClients<'_>) {
    report(
        "W19b.client",
        120,
        blocked(
            clients,
            "w19b-exchanges.txt",
            0x33,
            &[13844],
            "ice-flower-seeds-13844-from-the-thawing-day-harvest-25pct-roll",
        ),
    )
    .await;
}

/// W19d: the addon doll and the afflicted outfit Item.
pub(super) async fn run_w19d(clients: &SeamClients<'_>) {
    report(
        "W19d.client",
        120,
        blocked(
            clients,
            "w19d-exchanges.txt",
            0x35,
            &[6579, 12551],
            "outfit-item-6579-or-12551;no-npc-seller;high-level-drops-only",
        ),
    )
    .await;
}

/// W19e: the lottery ticket and the rust remover.
pub(super) async fn run_w19e(clients: &SeamClients<'_>) {
    report(
        "W19e.client",
        120,
        blocked(
            clients,
            "w19e-exchanges.txt",
            0x37,
            &[5957, 9016],
            "lottery-ticket-5957-or-rust-remover-9016;no-seller-or-reachable-loot",
        ),
    )
    .await;
}
