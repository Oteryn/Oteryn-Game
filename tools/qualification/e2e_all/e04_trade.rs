// E04's client commands, used against both a live connection and its recorded wire.
use oteryn_client_runtime::player_trade::{PlayerTradeCommand, PlayerTradeResponse, send};
use oteryn_client_ui::player_trade::{PlayerTradePanel, apply_result};
use oteryn_protocol_oteryn::{
    CommandStatus, GameSessionId,
    item_view::{CharacterInventory, ItemEntry},
    logout::LogoutResult,
    player_trade::{Intent, ResultCode, STATE_DOMAIN_PLAYER_TRADE, State},
    world_spatial_entities::EntityRef,
};
use oteryn_session::{Session, SessionStream};
use std::time::Duration;

pub type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;
/// Wire slot (0 for a direct entry, 10 for the main backpack), definition, quantity, subtype.
pub type Inventory = Vec<[u32; 4]>;
// Pinned rope i3003 semantics in content/items/definitions/items-17000-17499.json
// and the near-look formatting in crates/gameplay/items/src/look.rs.
pub const LOOK: &str = "You see rope.\nIt weighs 18.00 oz.";

pub fn inventory<S: SessionStream>(client: &Session<S>) -> Result<Inventory> {
    fn row(slot: u32, item: &ItemEntry) -> [u32; 4] {
        [
            slot,
            item.item_definition_ref.get(),
            item.count.get(),
            item.sub_type,
        ]
    }
    let inventory: &CharacterInventory = client.inventory().ok_or("missing inventory")?;
    let mut rows = vec![row(
        10,
        inventory.main_backpack.as_ref().ok_or("missing backpack")?,
    )];
    rows.extend(inventory.entries.iter().map(|item| row(0, item)));
    rows.extend(
        inventory
            .equipment
            .iter()
            .map(|entry| row(entry.slot as u32, &entry.item)),
    );
    rows.sort_unstable();
    Ok(rows)
}

pub fn require(ok: bool, detail: impl std::fmt::Display) -> Result {
    if !ok {
        return Err(detail.to_string().into());
    }
    Ok(())
}

fn own<S: SessionStream>(client: &Session<S>) -> Result<EntityRef> {
    let entities = client.world_entities().ok_or("missing entities")?;
    Ok(entities
        .iter()
        .find(|entry| &entry.entity.identity == entities.own_identity())
        .ok_or("missing own actor")?
        .entity)
}

fn carried<S: SessionStream>(client: &Session<S>, item: u32) -> Result<ItemEntry> {
    client
        .inventory()
        .and_then(|inventory| {
            inventory.entries.iter().find(|entry| {
                entry.item_definition_ref.get() == item
                    && entry.count.get() == 1
                    && entry.sub_type == 0
            })
        })
        .copied()
        .ok_or_else(|| format!("missing single carried item {item}").into())
}

async fn command<S: SessionStream>(
    client: &mut Session<S>,
    intent: Intent,
) -> Result<PlayerTradeResponse> {
    let command = PlayerTradeCommand::new(intent).ok_or("trade intent")?;
    Ok(send(client, &command).await?)
}

fn applied(
    reply: &PlayerTradeResponse,
    expected: ResultCode,
    phase: u8,
    reason: u8,
) -> Result<State> {
    require(
        reply.status == CommandStatus::Accepted && reply.result == expected,
        format_args!("trade expected {expected:?}, got {reply:?}"),
    )?;
    let mut panel = PlayerTradePanel {
        selected: true,
        pending: true,
        ..Default::default()
    };
    apply_result(&mut panel, reply);
    require(
        !panel.pending
            && panel
                .state
                .as_ref()
                .is_some_and(|s| (s.phase, s.reason) == (phase, reason)),
        format_args!(
            "trade panel expected phase {phase} reason {reason}, got {:?}",
            panel.state
        ),
    )?;
    panel
        .state
        .ok_or_else(|| "missing applied trade state".into())
}

async fn peer<S: SessionStream>(client: &mut Session<S>) -> Result<State> {
    client
        .read_gated_delta(STATE_DOMAIN_PLAYER_TRADE, 1)
        .await?;
    client
        .player_trade_state()
        .ok_or_else(|| "missing peer trade state".into())
}

/// The owner publishes the running transfer before its settlement, so the peer
/// may be shown one Transferring state first.
async fn settlement<S: SessionStream>(client: &mut Session<S>) -> Result<State> {
    let state = peer(client).await?;
    if state.phase == 3 {
        return peer(client).await;
    }
    Ok(state)
}

async fn open<S: SessionStream>(
    a: &mut Session<S>,
    b: &mut Session<S>,
    [give, take]: [u32; 2],
) -> Result<[u8; 16]> {
    let offer = Intent::Offer {
        partner: own(b)?,
        item: carried(a, give)?.handle.get(),
    };
    let initiator = own(a)?;
    let counter = Intent::Offer {
        partner: initiator,
        item: carried(b, take)?.handle.get(),
    };
    let reply = command(a, offer).await?;
    let state = applied(&reply, ResultCode::Offered, 1, 0)?;
    require(
        state.trade_id.is_none(),
        "initial offer already had a paired ID",
    )?;
    let seen = |state: &State| {
        state.phase == 1 && state.trade_id.is_none() && state.partner == Some(initiator)
    };
    if !b.player_trade_state().as_ref().is_some_and(seen) {
        require(seen(&peer(b).await?), "peer did not see the initial offer")?;
    }
    let reply = command(b, counter).await?;
    let state = applied(&reply, ResultCode::Offered, 2, 0)?;
    let trade_id = state.trade_id.ok_or("missing paired trade ID")?;
    for (state, [own_item, other_item]) in [(peer(a).await?, [give, take]), (state, [take, give])] {
        require(
            state.trade_id == Some(trade_id) && state.phase == 2 && state.accepted == [false; 2],
            "both panels must show the same READY trade",
        )?;
        for (offer, definition) in [(state.own, own_item), (state.counter, other_item)] {
            require(
                offer.is_some_and(|item| {
                    (item.definition, item.count, item.sub_type) == (definition, 1, 0)
                }),
                format_args!("trade panel did not show one item {definition}"),
            )?;
        }
    }
    Ok(trade_id)
}

fn check_inventory<S: SessionStream>(
    client: &Session<S>,
    expected: &Inventory,
    step: &str,
) -> Result {
    let actual = inventory(client)?;
    require(
        actual == *expected,
        format_args!("{step}: expected {expected:?}, got {actual:?}"),
    )
}

async fn wait_inventory<S: SessionStream>(client: &mut Session<S>, expected: &Inventory) -> Result {
    tokio::time::timeout(Duration::from_secs(8), async {
        while inventory(client)? != *expected {
            client.wait_for_events(Duration::from_secs(8)).await?;
        }
        Ok::<_, Box<dyn std::error::Error>>(())
    })
    .await
    .map_err(|_| "trade inventory did not reach expected custody")??;
    Ok(())
}

fn swap(before: &[Inventory; 2], [give, take]: [u32; 2]) -> Result<[Inventory; 2]> {
    let mut after = before.clone();
    let [a, b] = &mut after;
    for (rows, from, to) in [(a, give, take), (b, take, give)] {
        let index = rows
            .iter()
            .position(|row| *row == [0, from, 1, 0])
            .ok_or("oracle lacks offered item")?;
        rows[index] = [0, to, 1, 0];
        rows.sort_unstable();
    }
    Ok(after)
}

async fn first_accept<S: SessionStream>(
    who: &mut Session<S>,
    other: &mut Session<S>,
    trade_id: [u8; 16],
) -> Result {
    let accepted = command(who, Intent::Accept { trade_id }).await?;
    let state = applied(&accepted, ResultCode::Accepted, 2, 0)?;
    require(
        state.accepted == [true, false],
        "first accept did not arm the trade",
    )?;
    require(
        peer(other).await?.accepted == [false, true],
        "peer did not see first accept",
    )
}

pub async fn logout<S: SessionStream>(client: &mut Session<S>) -> Result {
    let id = client.next_command_id();
    let reply = client.logout().await?;
    require(
        reply.command_id == id
            && client.next_command_id() == id + 1
            && reply.result == Some(LogoutResult::Accepted),
        format_args!("one accepted logout required: {reply:?}"),
    )
}

/// The two orders allowed by the server owner are one commit or terminal cancellation.
/// Any other accept or logout frame fails the journey. Reconnect both peers for the final check.
pub async fn trade<S: SessionStream>(
    a: &mut Session<S>,
    b: &mut Session<S>,
    carried_refs: [u32; 2],
    before: &[Inventory; 2],
    race: bool,
) -> Result<([Inventory; 2], i64)> {
    check_inventory(a, &before[0], "initial A")?;
    check_inventory(b, &before[1], "initial B")?;
    let id = open(a, b, carried_refs).await?;
    let reply = command(
        a,
        Intent::Look {
            trade_id: id,
            counter_offer: false,
        },
    )
    .await?;
    let state = applied(&reply, ResultCode::Offered, 2, 0)?;
    require(
        state.trade_id == Some(id) && state.look == LOOK,
        format_args!("authored rope look differs: {:?}", state.look),
    )?;

    let cancelled = command(a, Intent::Cancel).await?;
    applied(&cancelled, ResultCode::Cancelled, 4, 2)?;
    let closed = peer(b).await?;
    require(
        (closed.phase, closed.reason) == (4, 2),
        "peer missed explicit cancel",
    )?;
    check_inventory(a, &before[0], "cancel A")?;
    check_inventory(b, &before[1], "cancel B")?;

    let id2 = open(a, b, carried_refs).await?;
    require(id != id2, "reopen reused a cancelled trade ID")?;
    first_accept(a, b, id2).await?;
    let reply = command(b, Intent::Accept { trade_id: id2 }).await?;
    applied(&reply, ResultCode::Completed, 4, 1)?;
    let closed = settlement(a).await?;
    require(
        (closed.phase, closed.reason) == (4, 1),
        format_args!(
            "peer missed settlement, got phase {} reason {:?}",
            closed.phase, closed.reason
        ),
    )?;
    let swapped = swap(before, carried_refs)?;
    wait_inventory(a, &swapped[0]).await?;
    wait_inventory(b, &swapped[1]).await?;

    if !race {
        logout(a).await?;
        logout(b).await?;
        return Ok((swapped, 1));
    }

    let [give, take] = carried_refs;
    let raced = open(a, b, [take, give]).await?;
    require(
        raced != id && raced != id2,
        "race reused a previous trade ID",
    )?;
    first_accept(b, a, raced).await?;
    let (released, reply) = tokio::join!(logout(b), command(a, Intent::Accept { trade_id: raced }));
    released?;
    let reply = reply?;
    let (expected, receipts) = match reply.result {
        ResultCode::Completed => {
            applied(&reply, ResultCode::Completed, 4, 1)?;
            (before.clone(), 2)
        }
        ResultCode::Stale | ResultCode::Cancelled => {
            require(
                reply.status == CommandStatus::Accepted,
                "race returned an unaccepted command",
            )?;
            // The closing delta can arrive before the stale receipt, or after it.
            let mut state = a.player_trade_state().ok_or("race trade state missing")?;
            if state.phase != 4 {
                state = peer(a).await?;
            }
            require(
                state.phase == 4
                    && (state.reason == 2
                        || (reply.result == ResultCode::Stale && state.reason == 4)),
                "logout did not close the open trade",
            )?;
            (swapped, 1)
        }
        other => return Err(format!("unexpected final accept during logout: {other:?}").into()),
    };
    wait_inventory(a, &expected[0]).await?;
    logout(a).await?;
    Ok((expected, receipts))
}

pub fn fresh<S: SessionStream>(
    client: &Session<S>,
    previous: GameSessionId,
    expected: &Inventory,
) -> Result {
    require(
        client.join_snapshot().game_session_id != previous,
        "relog reused the old session",
    )?;
    check_inventory(client, expected, "fresh inventory")
}
