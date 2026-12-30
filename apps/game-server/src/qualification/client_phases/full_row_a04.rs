//! A04: item observations and refusals through the node-boot player's session.
use super::*;
use oteryn_dev_client::{
    DevClientSession,
    native_session::{GatedCommandResult, item_movement::MoveRequest},
};
use oteryn_protocol_oteryn::{
    container_tree as tree, item_look as look,
    item_view::{self as items, ItemEntry, ItemHandle, ItemMoveDestination as To, ItemMoveOutcome},
    refusal_detail::split_command_refusal_detail,
    world_object::UseDisposition,
};
use std::num::NonZeroU32;

const ROW: &str = "A04.full";

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(660), verdict::observe(journey(clients)))
            .await;
    let (status, detail) = match result {
        Ok(Ok(())) => ("PASS", "item-observations-and-refusals".into()),
        Ok(Err(error)) => ("FAIL", error.to_string()),
        Err(_) => ("FAIL", "journey-timeout".into()),
    };
    evidence(&format!(
        "e2e_all scenario=A04.full status={status} seconds={:.3} evidence={}",
        started.elapsed().as_secs_f64(),
        detail.split_whitespace().collect::<Vec<_>>().join("-")
    ));
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    character_prep::declare_seeded(
        ROW,
        "130 gold coins (3031), 1 unlit torch (2920), 1 present (2856), 5 small fragments (46625), 1 parchment (2814), 1 basket (2855), 1 stone skin amulet (3081), 2 meat (3577)",
        "controlled stack quantities and a torch for real MOVE, LOOK, USE, and Supply Stash actions",
    );
    let mut client = character_prep::connect_world_with_items(
        clients,
        0xa4,
        &[
            (3031, 100),
            (2920, 1),
            (2856, 1),
            (46625, 5),
            (2814, 1),
            (2855, 1),
            (3081, 1),
            (3577, 2),
        ],
    )
    .await?;
    // The fixture endpoint allows at most 100 units per definition per grant.
    character_prep::grant_item(&client, 3031, 30).await?;
    harness_support::seed_logout(&mut client).await?;
    drop(client);
    let mut client = connect_world(clients, 0xa4).await?;
    let mut failures = Vec::new();
    let mut record = |step, result: TestResult| match result {
        Ok(()) => evidence(&format!("A04_CHECK step={step} status=PASS")),
        Err(error) => {
            evidence(&format!(
                "A04_CHECK step={step} status=FAIL observed={error}"
            ));
            failures.push(step);
        }
    };
    record(
        "open-non-container",
        bounded(open_non_container(&mut client)).await,
    );
    record("drop-part-of-stack", bounded(drop_part(&mut client)).await);
    record(
        "look-at-nearby-stack",
        bounded(near_stack(&mut client)).await,
    );
    record(
        "look-at-distant-stack",
        bounded(far_stack(&mut client, clients)).await,
    );
    record("top-up-past-maximum", bounded(top_up(&mut client)).await);
    record(
        "light-torch",
        bounded(torch_transition(&mut client, 2920, 2921)).await,
    );
    record(
        "extinguish-torch",
        bounded(torch_transition(&mut client, 2921, 2920)).await,
    );
    record(
        "read-inscription-attribution",
        bounded(inscription(&mut client)).await,
    );
    record(
        "inspect-equipped-charges",
        bounded(inspect_charges(&mut client)).await,
    );
    record(
        "open-container-too-far",
        bounded(open_too_far(&mut client, clients)).await,
    );
    record(
        "withdraw-chosen-stash-count",
        bounded_for(60, withdraw_from_stash(&mut client, clients)).await,
    );
    record(
        "eat-food-two-bags-deep",
        bounded(nested_food(&mut client)).await,
    );
    record("logout", bounded(logout(&mut client, clients)).await);
    record(
        "seventeenth-view-refused",
        bounded_for(90, view_limit(clients)).await,
    );
    corpse_steps(clients, &mut record).await;
    if !failures.is_empty() {
        return Err(format!("failed-steps={}", failures.join(",")).into());
    }
    Ok(())
}

async fn bounded(step: impl Future<Output = TestResult>) -> TestResult {
    bounded_for(23, step).await
}

/// A step that also walks to the depot or enters the World again needs its own bound.
async fn bounded_for(seconds: u64, step: impl Future<Output = TestResult>) -> TestResult {
    tokio::time::timeout(Duration::from_secs(seconds), step)
        .await
        .map_err(|_| "step timed out")?
}

async fn logout(client: &mut DevClientSession, clients: &SeamClients<'_>) -> TestResult {
    harness_support::asserted_logout(client, clients.url).await?;
    Ok(())
}

fn reference(id: u32) -> TestResult<NonZeroU32> {
    provisioning::item_reference(&provisioning::item_index()?, id)
}

fn carried(client: &DevClientSession, definition: NonZeroU32) -> TestResult<ItemEntry> {
    client
        .inventory()
        .ok_or("inventory absent")?
        .entries
        .iter()
        .find(|item| item.item_definition_ref == definition)
        .copied()
        .ok_or_else(|| format!("carried definition {definition} absent").into())
}

fn quantity(client: &DevClientSession, definition: NonZeroU32) -> Option<u32> {
    Some(
        client
            .inventory()?
            .entries
            .iter()
            .filter(|item| item.item_definition_ref == definition)
            .map(|item| item.count.get())
            .sum(),
    )
}

async fn view_command(
    client: &mut DevClientSession,
    intent: tree::ContainerViewIntent,
) -> TestResult<tree::ContainerViewOutcome> {
    let payload =
        tree::encode_container_view_intent(&intent).map_err(|error| format!("{error:?}"))?;
    let reply = character_prep::command_unless_busy(
        client,
        tree::CAPABILITY_CONTAINER_TREE_V1,
        tree::COMMAND_TYPE_CONTAINER_VIEW_INTENT,
        &payload,
    )
    .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("container command: {reply:?}").into());
    }
    tree::decode_container_view_result(&reply.payload).map_err(|error| format!("{error:?}").into())
}

async fn open(
    client: &mut DevClientSession,
    handle: ItemHandle,
) -> TestResult<tree::ContainerViewOutcome> {
    view_command(
        client,
        tree::ContainerViewIntent::Open {
            handle,
            replace_view: None,
        },
    )
    .await
}

async fn open_non_container(client: &mut DevClientSession) -> TestResult {
    let handle = carried(client, reference(3031)?)?.handle;
    let before = client.session_mut().container_views().cloned();
    let outcome = open(client, handle).await?;
    // Read-only Look drains any pushes queued behind the open result.
    item_text(client, handle).await?;
    if outcome != tree::ContainerViewOutcome::NotAContainer
        || client.session_mut().container_views() != before.as_ref()
    {
        return Err(format!("expected NotAContainer and unchanged views: {outcome:?}").into());
    }
    Ok(())
}

pub(super) async fn item_text(
    client: &mut DevClientSession,
    handle: ItemHandle,
) -> TestResult<String> {
    let payload = look::encode_item_look_intent(look::ItemLookIntent {
        target: look::ItemLookTarget::Item(handle),
    })
    .map_err(|error| format!("{error:?}"))?;
    let reply = character_prep::command_unless_busy(
        client,
        look::ITEM_LOOK_CAPABILITY_ID.ok_or("Look capability absent")?,
        look::ITEM_LOOK_COMMAND_ID.ok_or("Look command absent")?,
        &payload,
    )
    .await?;
    match (reply.status, look::decode_item_look_result(&reply.payload)) {
        (CommandStatus::Accepted, Ok(look::ItemLookResult::Text(text))) => Ok(text),
        observed => Err(format!("Look did not return text: {observed:?}").into()),
    }
}

fn own_tile(client: &DevClientSession) -> TestResult<TilePos> {
    tile(client.world_spatial().actor_position)
}

async fn drop_part(client: &mut DevClientSession) -> TestResult {
    let coins = reference(3031)?;
    let source = client
        .inventory()
        .ok_or("inventory absent")?
        .entries
        .iter()
        .filter(|item| item.item_definition_ref == coins && item.count.get() > 3)
        .min_by_key(|item| item.count)
        .copied()
        .ok_or("no coin stack to split")?;
    let before = quantity(client, coins).ok_or("coin quantity absent")?;
    let part = 3;
    if source.count.get() <= part {
        return Err(format!("fixture needs a stack larger than {part}: {source:?}").into());
    }
    let ActorPosition { x, y, floor } = client.world_spatial().actor_position;
    counted_move(
        client,
        source.handle,
        To::Ground(items::WorldTilePosition { x, y, floor }),
        part,
    )
    .await?;
    character_prep::await_state(client, "three coin debit", |client, _| {
        (quantity(client, coins) == Some(before - part)).then_some(())
    })
    .await?;
    let ground =
        full_e2ef3::full_e2ef3_e2ei_b::visible_item(client, own_tile(client)?, 3031).await?;
    if ground.count != part {
        return Err(format!("ground stack expected {part}, observed {ground:?}").into());
    }
    Ok(())
}

async fn counted_move(
    client: &mut DevClientSession,
    source: ItemHandle,
    destination: To,
    count: u32,
) -> TestResult {
    let request = MoveRequest {
        source,
        destination,
        count: Some(count),
    };
    let until = tokio::time::Instant::now() + Duration::from_secs(15);
    loop {
        client.session_mut().capture_command_result();
        let moved = client.session_mut().move_item_counted(request).await?;
        let frame = client
            .session_mut()
            .take_command_result_capture()
            .ok_or("counted MOVE result frame was not retained")?;
        let (_, reply) = GatedCommandResult::decode_wire_frame(&frame)?;
        if character_prep::is_busy_refusal(reply.status, &reply.payload)
            && tokio::time::Instant::now() < until
        {
            client.service_liveness(Duration::from_millis(250)).await?;
            continue;
        }
        if reply.status != CommandStatus::Accepted || moved.outcome != ItemMoveOutcome::Moved {
            return Err(format!("counted MOVE: {moved:?} {reply:?}").into());
        }
        return Ok(());
    }
}

async fn near_stack(client: &mut DevClientSession) -> TestResult {
    let ground =
        full_e2ef3::full_e2ef3_e2ei_b::visible_item(client, own_tile(client)?, 3031).await?;
    let text = item_text(client, ground_handle(ground)?).await?;
    // The pinned gold coin definition weighs one centi-ounce. The counted drop requested three.
    if !text.starts_with("You see 3 gold coins") || !text.contains("0.03 oz.") {
        return Err(format!("near stack count/combined weight: {text:?}").into());
    }
    Ok(())
}

async fn far_stack(client: &mut DevClientSession, clients: &SeamClients<'_>) -> TestResult {
    let world = open_world(std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?, clients)?;
    let from = own_tile(client)?;
    walk_two_tiles(client, world, from).await?;
    let ground = full_e2ef3::full_e2ef3_e2ei_b::visible_item(client, from, 3031).await?;
    let text = item_text(client, ground_handle(ground)?).await?;
    if !text.starts_with("You see 3 gold coins") || text.contains(" oz.") {
        return Err(format!("distant Look must show count and omit weight: {text:?}").into());
    }
    Ok(())
}

fn ground_handle(ground: oteryn_protocol_oteryn::world_map::MapItem) -> TestResult<ItemHandle> {
    match ground.origin {
        oteryn_protocol_oteryn::world_map::MapOrigin::Handle(handle) => Ok(handle),
        other => Err(format!("ground item needs a server handle: {other:?}").into()),
    }
}

async fn walk_two_tiles(
    client: &mut DevClientSession,
    world: &BundleWorld,
    from: TilePos,
) -> TestResult {
    let occupied = visible_blocking_tiles(client);
    let path = route_avoiding(
        world,
        from,
        |at| at.floor == from.floor && at.x.abs_diff(from.x).max(at.y.abs_diff(from.y)) == 2,
        |at| !occupied.contains(&at),
    )
    .ok_or("no route two tiles from the item")?;
    walk(client, world, &path).await?;
    let at = own_tile(client)?;
    if at.floor != from.floor || at.x.abs_diff(from.x).max(at.y.abs_diff(from.y)) != 2 {
        return Err(format!("needs distance two, arrived at {at:?}").into());
    }
    Ok(())
}

async fn open_too_far(client: &mut DevClientSession, clients: &SeamClients<'_>) -> TestResult {
    let world = open_world(std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?, clients)?;
    let from = own_tile(client)?;
    let actor = client.world_spatial().actor_position;
    let basket = carried(client, reference(2855)?)?;
    let (dropped, _, _) = character_prep::move_item_unless_busy(
        client,
        &items::ItemMoveIntent {
            source: basket.handle,
            destination: To::Ground(items::WorldTilePosition {
                x: actor.x,
                y: actor.y,
                floor: actor.floor,
            }),
        },
    )
    .await?;
    if dropped.outcome != ItemMoveOutcome::Moved {
        return Err(format!("could not put empty basket on the field: {dropped:?}").into());
    }
    walk_two_tiles(client, world, from).await?;
    let ground = full_e2ef3::full_e2ef3_e2ei_b::visible_item(client, from, 2855).await?;
    let handle = ground_handle(ground)?;
    let before = client.session_mut().container_views().cloned();
    let outcome = open(client, handle).await?;
    item_text(client, handle).await?;
    let correct = outcome == tree::ContainerViewOutcome::TooFar
        && client.session_mut().container_views() == before.as_ref();
    let occupied = visible_blocking_tiles(client);
    let back = route_avoiding(
        world,
        own_tile(client)?,
        |at| at == from,
        |at| !occupied.contains(&at),
    )
    .ok_or("cannot return to the basket")?;
    walk(client, world, &back).await?;
    let ground = full_e2ef3::full_e2ef3_e2ei_b::visible_item(client, from, 2855).await?;
    let (restored, _, _) = character_prep::move_item_unless_busy(
        client,
        &items::ItemMoveIntent {
            source: ground_handle(ground)?,
            destination: To::MainBackpack,
        },
    )
    .await?;
    if !correct || restored.outcome != ItemMoveOutcome::Moved {
        return Err(format!("distance two expected TooFar and unchanged views; observed {outcome:?}; pickup={restored:?}").into());
    }
    Ok(())
}

async fn top_up(client: &mut DevClientSession) -> TestResult {
    let coins = reference(3031)?;
    let bag = carried(client, reference(2856)?)?.handle;
    let before = quantity(client, coins).ok_or("coin inventory absent")?;
    let first = client
        .inventory()
        .and_then(|inventory| {
            inventory
                .entries
                .iter()
                .find(|item| item.item_definition_ref == coins && item.count.get() >= 90)
        })
        .copied()
        .ok_or("top-up fixture needs at least 90 coins in one stack")?;
    if before < 110 || open(client, bag).await? != tree::ContainerViewOutcome::Opened {
        return Err("top-up fixture needs an empty present and at least 110 carried coins".into());
    }
    counted_move(client, first.handle, To::Container(bag, None), 90).await?;
    character_prep::await_state(client, "first 90 coins in present", |client, _| {
        let view = client
            .session_mut()
            .container_views()?
            .views
            .iter()
            .find(|view| view.container_handle == bag)?;
        (view.entries.len() == 1
            && view.entries[0].item_definition_ref == coins
            && view.entries[0].count.get() == 90)
            .then_some(())
    })
    .await?;
    let second = client
        .inventory()
        .and_then(|inventory| {
            inventory
                .entries
                .iter()
                .find(|item| item.item_definition_ref == coins && item.count.get() >= 20)
        })
        .copied()
        .ok_or("top-up fixture needs another stack of at least 20 coins")?;
    counted_move(client, second.handle, To::Container(bag, None), 20).await?;
    // Gold coins cap at 100 per stack. Twenty into a stack of 90 leaves a second stack of ten.
    character_prep::await_state(
        client,
        "capped 100 and remainder 10 with exact debit",
        |client, _| {
            if quantity(client, coins) != Some(before - 110) {
                return None;
            }
            let view = client
                .session_mut()
                .container_views()?
                .views
                .iter()
                .find(|view| view.container_handle == bag)?;
            let mut counts: Vec<_> = view
                .entries
                .iter()
                .filter(|item| item.item_definition_ref == coins)
                .map(|item| item.count.get())
                .collect();
            counts.sort_unstable();
            (counts == [10, 100]).then_some(())
        },
    )
    .await
}

pub(super) async fn torch_transition(
    client: &mut DevClientSession,
    from: u32,
    to: u32,
) -> TestResult {
    let (from, to) = (reference(from)?, reference(to)?);
    let handle = carried(client, from)?.handle;
    let before = quantity(client, from).ok_or("source torch quantity absent")?;
    let destination = quantity(client, to).ok_or("destination torch quantity absent")?;
    let (_, disposition, _) =
        character_prep::use_item_unless_busy(client, handle, Duration::from_secs(15)).await?;
    if disposition != UseDisposition::Committed {
        return Err(format!("torch USE: {disposition:?}").into());
    }
    character_prep::await_state(client, "torch appearance transition", |client, _| {
        (quantity(client, from) == Some(before - 1)
            && quantity(client, to) == Some(destination + 1))
        .then_some(())
    })
    .await
}

async fn view_limit(clients: &SeamClients<'_>) -> TestResult {
    character_prep::declare_seeded(
        ROW,
        "16 presents (2856) in addition to the first",
        "distinct containers for the sixteen-view limit",
    );
    let mut client = connect_world(clients, 0xa4).await?;
    let bag = carried(&client, reference(2856)?)?.handle;
    // The starter backpack has 20 slots. Lay the loose kit on the ground before adding 16
    // presents. No later step needs it.
    let ActorPosition { x, y, floor } = client.world_spatial().actor_position;
    while let Some(entry) = client.inventory().and_then(|inventory| {
        (inventory.entries.len() > 1)
            .then(|| {
                inventory
                    .entries
                    .iter()
                    .copied()
                    .find(|entry| entry.handle != bag)
            })
            .flatten()
    }) {
        let (reply, _, _) = character_prep::move_item_unless_busy(
            &mut client,
            &items::ItemMoveIntent {
                source: entry.handle,
                destination: To::Ground(items::WorldTilePosition { x, y, floor }),
            },
        )
        .await?;
        if reply.outcome != ItemMoveOutcome::Moved {
            return Err(format!("making room for present fixture: {reply:?}").into());
        }
        character_prep::await_state(&mut client, "kit laid on the ground", |client, _| {
            client
                .inventory()
                .filter(|inventory| {
                    inventory
                        .entries
                        .iter()
                        .all(|item| item.handle != entry.handle)
                })
                .map(|_| ())
        })
        .await?;
    }
    character_prep::grant_item(&client, 2856, 16).await?;
    harness_support::seed_logout(&mut client).await?;
    drop(client);
    let mut client = connect_world(clients, 0xa4).await?;
    let observed = simultaneous_views(&mut client).await;
    let released = logout(&mut client, clients).await;
    observed.and(released)
}

async fn simultaneous_views(client: &mut DevClientSession) -> TestResult {
    let present = reference(2856)?;
    let handles: Vec<_> = client
        .inventory()
        .ok_or("inventory absent")?
        .entries
        .iter()
        .filter(|item| item.item_definition_ref == present)
        .map(|item| item.handle)
        .take(17)
        .collect();
    if handles.len() != 17 {
        return Err(format!("expected 17 present handles, observed {}", handles.len()).into());
    }
    // Container-tree V1 serves at most sixteen concurrent views.
    let mut window = tokio::time::Instant::now();
    for (index, &handle) in handles[..16].iter().enumerate() {
        if index == 8 {
            // BAGS0-RL-04 allows only ten view commands per sliding second.
            // Service the live connection until the first batch has aged out.
            while tokio::time::Instant::now() < window + Duration::from_secs(1) {
                client.service_liveness(Duration::from_millis(50)).await?;
            }
        }
        let outcome = open(client, handle).await?;
        window = tokio::time::Instant::now();
        if outcome != tree::ContainerViewOutcome::Opened {
            return Err(format!("opening one of first 16 views: {outcome:?}").into());
        }
    }
    let before = character_prep::await_state(client, "16 separate present views", |client, _| {
        client
            .session_mut()
            .container_views()
            .filter(|views| {
                views.views.len() == 16
                    && handles[..16].iter().all(|handle| {
                        views
                            .views
                            .iter()
                            .any(|view| view.container_handle == *handle)
                    })
            })
            .cloned()
    })
    .await?;
    let outcome = open(client, handles[16]).await?;
    item_text(client, handles[16]).await?;
    if outcome != tree::ContainerViewOutcome::TooManyViews
        || client.session_mut().container_views() != Some(&before)
    {
        return Err(format!(
            "seventeenth open expected TooManyViews with unchanged views: {outcome:?}"
        )
        .into());
    }
    Ok(())
}

/// Opens one bag. It may still settle after a move, so the player clicks it again.
async fn open_settled(
    client: &mut DevClientSession,
    bag: items::ItemHandle,
) -> TestResult<oteryn_protocol_oteryn::container_tree::ContainerView> {
    let mut clicks = 1;
    loop {
        match full_e2ef3::e2ei_a::open_container(client, bag).await {
            Err(error) if clicks < 5 && error.to_string().contains("Stale") => {
                clicks += 1;
                client.service_liveness(Duration::from_millis(500)).await?;
            }
            opened => return opened,
        }
    }
}

async fn nested_food(client: &mut DevClientSession) -> TestResult {
    let present = carried(client, reference(2856)?)?.handle;
    let basket = carried(client, reference(2855)?)?.handle;
    let meat = reference(3577)?;
    let stack = carried(client, meat)?;
    if stack.count.get() < 2 {
        return Err("nested food fixture needs at least two units in one stack".into());
    }
    for (source, parent) in [(stack.handle, basket), (basket, present)] {
        let (moved, _, _) = character_prep::move_item_unless_busy(
            client,
            &items::ItemMoveIntent {
                source,
                destination: To::Container(parent, None),
            },
        )
        .await?;
        if moved.outcome != ItemMoveOutcome::Moved {
            return Err(format!("move {source} into {parent} for nested meal: {moved:?}").into());
        }
    }
    // The player opens the present first and then the basket seen inside it.
    let outer = open_settled(client, present).await?;
    // A bag that moved into another one can have a new handle, so the player clicks what is shown.
    let inner = reference(2855)?;
    let basket = outer
        .entries
        .iter()
        .find(|entry| entry.item_definition_ref == inner)
        .map(|entry| entry.handle)
        .ok_or_else(|| format!("the opened present should show the basket: {outer:?}"))?;
    let view = open_settled(client, basket).await?;
    let stack = view
        .entries
        .iter()
        .copied()
        .find(|entry| entry.item_definition_ref == meat && entry.count == stack.count)
        .filter(|_| view.parent_handle == Some(present))
        .ok_or_else(|| format!("two-deep basket should contain the staged meat stack: {view:?}"))?;
    let (_, disposition, _) =
        character_prep::use_item_unless_busy(client, stack.handle, Duration::from_secs(15)).await?;
    if disposition != UseDisposition::Committed {
        return Err(format!("use nested meat: {disposition:?}").into());
    }
    character_prep::await_state(
        client,
        "one unit debited in the same nested basket",
        |client, _| {
            let view = client
                .session_mut()
                .container_views()?
                .views
                .iter()
                .find(|view| view.container_handle == basket)?;
            (view.parent_handle == Some(present)
                && view.entries.iter().any(|entry| {
                    entry.handle == stack.handle
                        && entry.item_definition_ref == meat
                        && entry.count.get() == stack.count.get() - 1
                }))
            .then_some(())
        },
    )
    .await
}

async fn inspect_charges(client: &mut DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::timed_item as timed;
    let amulet = reference(3081)?;
    let entry = carried(client, amulet)?;
    let (moved, _, _) = character_prep::move_item_unless_busy(
        client,
        &items::ItemMoveIntent {
            source: entry.handle,
            destination: To::Equipment(items::EquipmentSlot::Necklace),
        },
    )
    .await?;
    if moved.outcome != ItemMoveOutcome::Moved {
        return Err(format!("equip stone skin amulet: {moved:?}").into());
    }
    let handle =
        character_prep::await_state(client, "stone skin amulet in necklace slot", |client, _| {
            client
                .inventory()?
                .equipment
                .iter()
                .find(|equipped| {
                    equipped.slot == items::EquipmentSlot::Necklace
                        && equipped.item.item_definition_ref == amulet
                })
                .map(|equipped| equipped.item.handle)
        })
        .await?;
    let result =
        full_row_i05::timed_command(client, timed::TimedAction::Inspect, handle, 0).await?;
    // Pinned Item profile 3081 supplies five charges. No combat occurs in this step.
    if result.disposition != timed::TimedDisposition::Ok || result.charges != Some(5) {
        return Err(format!(
            "fresh equipped stone skin amulet expected five visible charges: {result:?}"
        )
        .into());
    }
    Ok(())
}

async fn inscription(client: &mut DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::{item_inscription as wire, mail};
    use std::time::{SystemTime, UNIX_EPOCH};
    let entities = client
        .world_entities()
        .ok_or("entities absent before writing")?;
    let writer = entities
        .iter()
        .find(|entry| entry.entity.identity == *entities.own_identity())
        .and_then(|entry| entry.display_name)
        .ok_or("own display name missing before writing")?;
    let writer = writer.as_str().map_err(|error| format!("{error:?}"))?;
    let item = carried(client, reference(2814)?)?;
    let text = "A04 parchment inscription.";
    let payload = mail::encode_intent(&mail::MailIntent::WriteText {
        item_handle: item.handle.get(),
        text: text.into(),
    })
    .map_err(|error| format!("{error:?}"))?;
    let now_ms = || -> TestResult<i64> {
        Ok(SystemTime::now()
            .duration_since(UNIX_EPOCH)?
            .as_millis()
            .try_into()?)
    };
    // Node boot and this client share a wall clock. Allow one second of rounding
    // at each boundary when comparing the durable write timestamp.
    let earliest = now_ms()? - 1_000;
    let written = character_prep::command_unless_busy(
        client,
        u32::from(mail::CAPABILITY_MAIL_V1),
        u32::from(mail::COMMAND_TYPE_MAIL),
        &payload,
    )
    .await?;
    if written.status != CommandStatus::Accepted
        || written.payload != [mail::MailOutcome::TextWritten as u8]
    {
        return Err(format!("parchment write: {written:?}").into());
    }
    let latest = now_ms()? + 1_000;
    let payload = wire::Request {
        item_handle: item.handle.get(),
    }
    .encode()
    .ok_or("invalid inscription request")?;
    let result = character_prep::command_unless_busy(
        client,
        wire::CAPABILITY_ITEM_INSCRIPTION_ATTRIBUTION_V1,
        wire::COMMAND_TYPE_ITEM_INSCRIPTION_ATTRIBUTION,
        &payload,
    )
    .await?;
    let read = wire::Reply::decode(&result.payload).ok_or("invalid attributed inscription")?;
    if result.status != CommandStatus::Accepted
        || read.text != text
        || !read.writable
        || read.writer_name.as_deref() != Some(writer)
        || !read
            .written_at_unix_ms
            .is_some_and(|time| (earliest..=latest).contains(&time))
    {
        return Err(format!("inscription expected writer {writer}, submitted text, and timestamp {earliest}..={latest}: {read:?}").into());
    }
    Ok(())
}

fn open_world(bytes: Vec<u8>, clients: &SeamClients<'_>) -> TestResult<&'static BundleWorld> {
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )
}

async fn stash_command(
    client: &mut DevClientSession,
    action: oteryn_protocol_oteryn::stash::StashAction,
    expected: oteryn_protocol_oteryn::stash::StashOutcome,
) -> TestResult<oteryn_protocol_oteryn::stash::StashReply> {
    use oteryn_protocol_oteryn::stash as wire;
    let payload = wire::encode_stash_intent(wire::StashIntent { page: 0, action })
        .map_err(|error| format!("{error:?}"))?;
    let result = character_prep::command_unless_busy(
        client,
        wire::CAPABILITY_STASH_V1,
        wire::COMMAND_TYPE_STASH_INTENT,
        &payload,
    )
    .await?;
    let reply = client.session_mut().decode_stash_reply(&result.payload)?;
    if result.status != CommandStatus::Accepted || reply.outcome != expected {
        return Err(format!(
            "stash {action:?} expected {expected:?}, observed {result:?}/{reply:?}"
        )
        .into());
    }
    Ok(reply)
}

async fn withdraw_from_stash(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
) -> TestResult {
    use oteryn_protocol_oteryn::stash::{
        StashAction as Action, StashOutcome as Outcome, StashReply,
    };
    let world = open_world(std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?, clients)?;
    let occupied = visible_blocking_tiles(client);
    let path = route_avoiding(
        world,
        own_tile(client)?,
        |at| near_locker(world, at),
        |at| !occupied.contains(&at),
    )
    .ok_or("no reachable depot locker")?;
    walk(client, world, &path).await?;
    let fragment = reference(46625)?;
    let asset = carried(client, fragment)?;
    let carried_before = quantity(client, fragment).ok_or("fragment quantity absent")?;
    let fragment_row = |reply: &StashReply| {
        reply
            .rows
            .iter()
            .find(|row| row.definition_key == "oteryn:item.tibia.i46625")
            .map(|row| (row.handle, row.quantity))
    };
    let opened = stash_command(client, Action::Browse, Outcome::Opened).await?;
    let stock_before = fragment_row(&opened).map_or(0, |(_, quantity)| quantity);
    stash_command(client, Action::Stow(asset.handle), Outcome::Committed).await?;
    let stowed = stash_command(client, Action::Browse, Outcome::Opened).await?;
    let (row, stock) = fragment_row(&stowed).ok_or("stowed fragments absent")?;
    let amount = 2;
    if stock != stock_before + asset.count.get() || asset.count.get() <= amount {
        return Err(format!("stash prerequisite expected more than {amount} newly stowed units, observed {stock_before}->{stock}").into());
    }
    let carried_after_stow = carried_before - asset.count.get();
    if quantity(client, fragment) != Some(carried_after_stow) {
        return Err("stowing fragments did not debit the carried stack".into());
    }
    stash_command(client, Action::Withdraw { row, amount }, Outcome::Committed).await?;
    let after = stash_command(client, Action::Browse, Outcome::Opened).await?;
    if fragment_row(&after).map(|(_, count)| count)
        != Some(stock_before + asset.count.get() - amount)
        || quantity(client, fragment) != Some(carried_after_stow + amount)
    {
        return Err(format!(
            "withdraw {amount} did not debit stash and credit backpack: rows={:?}, carried={:?}",
            after.rows,
            quantity(client, fragment)
        )
        .into());
    }
    Ok(())
}

const CORPSE_STEPS: [&str; 4] = [
    "corpse-pickup-refused",
    "corpse-throw-too-far",
    "corpse-throw-blocked",
    "corpse-throw-clear",
];

async fn corpse_steps(
    clients: &SeamClients<'_>,
    record: &mut impl FnMut(&'static str, TestResult),
) {
    let setup = async {
        let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
        let served = crate::qualification::client_world::served_walk(&bytes)?;
        let world = open_world(bytes, clients)?;
        let mut client = connect_world(clients, 0xa4).await?;
        let hunt = full_e2ef3::e2ei_c::Hunt {
            world,
            spawns: &served.spawns,
        };
        let corpse = hunt
            .kill(
                &mut client,
                tokio::time::Instant::now() + Duration::from_secs(150),
                &std::collections::BTreeSet::from(["oteryn:creature.rat"]),
            )
            .await?;
        Ok::<_, Box<dyn std::error::Error>>((world, client, corpse))
    };
    let (world, mut client, (corpse, handle)) =
        match tokio::time::timeout(Duration::from_secs(170), setup).await {
            Ok(Ok(setup)) => setup,
            failed => {
                let reason = match failed {
                    Ok(Err(error)) => format!("rat hunt setup: {error}"),
                    _ => "rat hunt setup timed out".into(),
                };
                for step in CORPSE_STEPS {
                    record(step, Err(reason.clone().into()));
                }
                return;
            }
        };
    for (step, outcome) in CORPSE_STEPS.into_iter().zip([
        ItemMoveOutcome::NotPickupable,
        ItemMoveOutcome::TooFar,
        ItemMoveOutcome::Blocked,
        ItemMoveOutcome::Moved,
    ]) {
        let probe = corpse_move(&mut client, world, corpse, handle, outcome);
        record(
            step,
            tokio::time::timeout(Duration::from_secs(8), probe)
                .await
                .unwrap_or_else(|_| Err("corpse probe timed out".into())),
        );
    }
    let released = tokio::time::timeout(Duration::from_secs(15), async {
        full_row_s15b::retreat_to_protection_zone(&mut client, world).await?;
        logout(&mut client, clients).await
    })
    .await
    .unwrap_or_else(|_| Err("hunt logout timed out".into()));
    record("hunt-logout", released);
}

fn distance(first: TilePos, second: TilePos) -> u16 {
    first.x.abs_diff(second.x).max(first.y.abs_diff(second.y))
}

fn throw_destination(
    world: &BundleWorld,
    from: TilePos,
    actor: TilePos,
    expected: ItemMoveOutcome,
) -> TestResult<TilePos> {
    use crate::map::view::{RoofFacts, compose_tile};
    let clear = |at| {
        compose_tile(world.overlay(), world.facts(), at)
            .is_ok_and(|tile| RoofFacts::of(tile.as_ref()).look_through)
    };
    // Use straight lines so the pinned middle tile suffices to prove obstruction.
    for (dx, dy) in [(1i16, 0i16), (-1, 0), (0, 1), (0, -1)] {
        let at = |steps| {
            Some(TilePos {
                x: from.x.checked_add_signed(dx * steps)?,
                y: from.y.checked_add_signed(dy * steps)?,
                floor: from.floor,
            })
        };
        for steps in [1, 2, 3, 4] {
            let (Some(to), Some(middle)) = (at(steps), at(1)) else {
                continue;
            };
            if !world.enterable(to) || !clear(to) {
                continue;
            }
            let suitable = match expected {
                ItemMoveOutcome::TooFar => {
                    distance(actor, to) == 3 && (1..steps).filter_map(at).all(clear)
                }
                ItemMoveOutcome::Blocked => {
                    steps == 2 && distance(actor, to) <= 2 && !clear(middle)
                }
                ItemMoveOutcome::Moved => steps == 1 && distance(actor, to) <= 2,
                _ => false,
            };
            if suitable {
                return Ok(to);
            }
        }
    }
    Err(format!(
        "no authored straight throw destination for {expected:?} from {from:?}, actor {actor:?}"
    )
    .into())
}

async fn corpse_move(
    client: &mut DevClientSession,
    world: &BundleWorld,
    corpse: oteryn_dev_client::WorldSpatialEntity,
    handle: ItemHandle,
    expected: ItemMoveOutcome,
) -> TestResult {
    let origin = tile(corpse.position)?;
    let (destination, expected_position) = if expected == ItemMoveOutcome::NotPickupable {
        (To::MainBackpack, corpse.position)
    } else {
        let to = throw_destination(world, origin, own_tile(client)?, expected)?;
        let position = full_e2ef3::full_e2ef3_e2ei_b::position(to);
        (
            To::Ground(items::WorldTilePosition {
                x: position.x,
                y: position.y,
                floor: position.floor,
            }),
            if expected == ItemMoveOutcome::Moved {
                position
            } else {
                corpse.position
            },
        )
    };
    let before = client
        .inventory()
        .cloned()
        .ok_or("inventory before corpse MOVE absent")?;
    let (reply, payload, _) = character_prep::move_item_unless_busy(
        client,
        &items::ItemMoveIntent {
            source: handle,
            destination,
        },
    )
    .await?;
    if reply.outcome != expected {
        return Err(format!("{destination:?}: expected {expected:?}, observed {reply:?}").into());
    }
    if expected == ItemMoveOutcome::NotPickupable {
        use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;
        if !matches!(
            split_command_refusal_detail(&payload),
            Ok((_, Some(RefusalDetail::CannotPickup)))
        ) {
            return Err(format!("expected CannotPickup detail, observed {payload:?}").into());
        }
    }
    if expected == ItemMoveOutcome::Moved {
        character_prep::await_state(
            client,
            "corpse arrived at clear destination",
            |client, _| {
                client
                    .world_entities()?
                    .get(&corpse.entity)
                    .filter(|entry| entry.position == expected_position)
                    .map(|_| ())
            },
        )
        .await?;
    } else {
        // Read-only barrier consumes any pushes after the refusal.
        item_text(client, handle).await?;
        if client
            .world_entities()
            .and_then(|entities| entities.get(&corpse.entity))
            .map(|entry| entry.position)
            != Some(expected_position)
        {
            return Err("refused move changed the corpse position".into());
        }
    }
    if client.inventory() != Some(&before) {
        return Err("moving a floor-only corpse changed carried inventory".into());
    }
    Ok(())
}
