//! I18a-c and I19 client rows: Browse Field and the enchanted ruby recipes over TLS, a fresh
//! admission as the durable check, and a replay of the captured server bytes through the
//! native client session. The rows share the dedicated character of the I17 client rows.
use super::client_row_i17::{
    carried, current, custody, hex, inventory_hex, logout, reference, until, write_capture,
};
use super::*;
use oteryn_dev_client::native_session::{Admission, Session, SessionStream};
use oteryn_dev_client::{
    CharacterInventory, ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome, WireCapture,
};
use oteryn_protocol_oteryn::item_view::{ItemHandle, WorldTilePosition};
use oteryn_protocol_oteryn::world_object as object;
use oteryn_protocol_oteryn::{browse_field as browse, container_tree as tree};
use std::num::NonZeroU32;

const AMULET: u32 = 3572;
const RING: u32 = 3004;
const BASKET: u32 = 2855;
const RUBY: u32 = 676;
/// `(target, output)` of the two enchanted ruby recipes.
const RECIPES: [(u32, u32); 2] = [(8077, 8078), (9020, 9019)];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Row {
    /// I18a: browse a distant tile; the server walks the actor there first.
    Walk,
    /// I18b: drag out of and drop back onto the browsed tile.
    Transfer,
    /// I18c: open a container from the browsed tile and move up again.
    Parent,
    /// I19: both ruby recipes.
    Recipes,
}

impl Row {
    fn scenario(self) -> &'static str {
        match self {
            Self::Walk => "I18a.client",
            Self::Transfer => "I18b.client",
            Self::Parent => "I18c.client",
            Self::Recipes => "I19.client",
        }
    }

    /// The Items the row needs, with the least quantity of each.
    fn items(self) -> &'static [(u32, u32)] {
        match self {
            Self::Walk => &[(AMULET, 1)],
            Self::Transfer => &[(RING, 1)],
            Self::Parent => &[(BASKET, 1)],
            Self::Recipes => &[(RUBY, 2), (8077, 1), (9020, 1)],
        }
    }

    fn capture_file(self) -> &'static str {
        match self {
            Self::Walk => "i18a-states.txt",
            Self::Transfer => "i18b-states.txt",
            Self::Parent => "i18c-states.txt",
            Self::Recipes => "i19-states.txt",
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
struct State {
    inventory: CharacterInventory,
    views: tree::ContainerViews,
    actor: WorldTilePosition,
}

pub(super) async fn run_row(clients: &SeamClients<'_>, row: Row) {
    let started = std::time::Instant::now();
    let result = verdict::indexed_timeout(
        Duration::from_secs(300),
        verdict::observe(journey(clients, row)),
    )
    .await;
    let (status, detail) = match result {
        Ok(Ok(detail)) => ("PASS", detail),
        Ok(Err(error)) => ("FAIL", error.to_string()),
        Err(_) => ("FAIL", "step=journey;observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario={} status={status} seconds={:.3} evidence={}",
        row.scenario(),
        started.elapsed().as_secs_f64(),
        detail.split_whitespace().collect::<Vec<_>>().join("-")
    ));
}

fn position<S: SessionStream>(session: &Session<S>) -> WorldTilePosition {
    let at = session.world_spatial().actor_position;
    WorldTilePosition {
        x: at.x,
        y: at.y,
        floor: at.floor,
    }
}

fn distance(from: WorldTilePosition, to: WorldTilePosition) -> u32 {
    if from.floor != to.floor {
        return u32::MAX;
    }
    from.x.abs_diff(to.x).max(from.y.abs_diff(to.y))
}

fn state<S: SessionStream>(session: &Session<S>) -> TestResult<State> {
    Ok(State {
        inventory: current(session)?,
        views: session
            .container_views()
            .cloned()
            .ok_or("container views absent")?,
        actor: position(session),
    })
}

fn field(views: &tree::ContainerViews, at: WorldTilePosition) -> Option<&tree::ContainerView> {
    views
        .views
        .iter()
        .find(|view| view.browse.is_some_and(|page| page.position == at))
}

fn listed(view: &tree::ContainerView, definition: NonZeroU32) -> Option<ItemHandle> {
    view.entries
        .iter()
        .find(|entry| entry.item_definition_ref == definition)
        .map(|entry| entry.handle)
}

fn carried_handle(
    inventory: &CharacterInventory,
    definition: NonZeroU32,
) -> TestResult<ItemHandle> {
    Ok(inventory
        .entries
        .iter()
        .find(|entry| entry.item_definition_ref == definition)
        .map(|entry| entry.handle)
        .ok_or("the row's Item is not carried")?)
}

/// Read frames until the session state satisfies `reached`; the reads depend only on content,
/// so the replay consumes the same frames.
async fn until_state<S: SessionStream>(
    session: &mut Session<S>,
    step: &str,
    reached: impl Fn(&State) -> bool,
) -> TestResult<State> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(6);
    loop {
        session.take_events();
        let now = state(session)?;
        if reached(&now) {
            return Ok(now);
        }
        tokio::time::timeout_at(deadline, session.service_idle_frame())
            .await
            .map_err(|_| {
                format!(
                    "step={step};observed=state-timeout:{:?}:{:?}",
                    custody(&now.inventory),
                    now.views
                )
            })??;
    }
}

async fn open_field<S: SessionStream>(
    session: &mut Session<S>,
    at: WorldTilePosition,
) -> TestResult<State> {
    let payload =
        browse::encode_browse_field_intent(&browse::BrowseFieldIntent::Open { position: at })
            .map_err(|error| format!("step=browse;observed={error:?}"))?;
    let reply = session
        .gated_command(
            browse::CAPABILITY_BROWSE_FIELD_V1,
            browse::COMMAND_TYPE_BROWSE_FIELD_INTENT,
            &payload,
        )
        .await?;
    let outcome = tree::decode_container_view_result(&reply.payload)
        .map_err(|error| format!("step=browse;observed={error:?}"))?;
    if outcome != tree::ContainerViewOutcome::Opened {
        return Err(format!("step=browse;observed={outcome:?};needed=Opened").into());
    }
    until_state(session, "browse", |now| field(&now.views, at).is_some()).await
}

async fn view<S: SessionStream>(
    session: &mut Session<S>,
    step: &str,
    intent: tree::ContainerViewIntent,
    wanted: tree::ContainerViewOutcome,
) -> TestResult {
    let outcome = session.container_view(intent).await?;
    if outcome != Some(wanted) {
        return Err(format!("step={step};observed={outcome:?};needed={wanted:?}").into());
    }
    Ok(())
}

async fn relocate<S: SessionStream>(
    session: &mut Session<S>,
    step: &str,
    source: ItemHandle,
    destination: ItemMoveDestination,
) -> TestResult {
    let outcome = session
        .move_item(&ItemMoveIntent {
            source,
            destination,
        })
        .await?
        .outcome;
    if outcome != ItemMoveOutcome::Moved {
        return Err(format!("step={step};observed={outcome:?};needed=Moved").into());
    }
    Ok(())
}

/// Take the listed Item into the backpack; the field must stop listing it.
async fn take_listed<S: SessionStream>(
    session: &mut Session<S>,
    at: WorldTilePosition,
    definition: NonZeroU32,
) -> TestResult<State> {
    let before = state(session)?;
    let source = field(&before.views, at)
        .and_then(|view| listed(view, definition))
        .ok_or("step=take;observed=item-not-listed")?;
    let held = carried(&before.inventory, definition);
    relocate(session, "take", source, ItemMoveDestination::MainBackpack).await?;
    until_state(session, "take", |now| {
        carried(&now.inventory, definition) == held + 1
            && field(&now.views, at).is_some_and(|view| listed(view, definition).is_none())
    })
    .await
}

async fn play<S: SessionStream>(
    session: &mut Session<S>,
    row: Row,
    at: WorldTilePosition,
) -> TestResult<Vec<State>> {
    let mut states = vec![state(session)?];
    match row {
        Row::Walk => {
            if distance(position(session), at) < 4 {
                return Err("step=precondition;observed=actor-already-near-the-field".into());
            }
            let opened = open_field(session, at).await?;
            if distance(opened.actor, at) > 1 {
                return Err(format!("step=browse-walk;observed={:?}", opened.actor).into());
            }
            states.push(opened);
            states.push(take_listed(session, at, reference(AMULET)?).await?);
        }
        Row::Transfer => play_transfer(session, at, &mut states).await?,
        Row::Parent => play_parent(session, at, &mut states).await?,
        Row::Recipes => play_recipes(session, &mut states).await?,
    }
    Ok(states)
}

async fn play_transfer<S: SessionStream>(
    session: &mut Session<S>,
    at: WorldTilePosition,
    states: &mut Vec<State>,
) -> TestResult {
    let ring = reference(RING)?;
    let opened = open_field(session, at).await?;
    let open = field(&opened.views, at).ok_or("browse view absent")?;
    if listed(open, ring).is_some() {
        return Err("step=precondition;observed=ring-already-on-the-tile".into());
    }
    let view_id = open.view_id;
    let held = carried(&opened.inventory, ring);
    let source = carried_handle(&opened.inventory, ring)?;
    states.push(opened);
    relocate(session, "drop", source, ItemMoveDestination::Ground(at)).await?;
    states.push(
        until_state(session, "drop", |now| {
            carried(&now.inventory, ring) + 1 == held
                && field(&now.views, at).is_some_and(|view| listed(view, ring).is_some())
        })
        .await?,
    );
    states.push(take_listed(session, at, ring).await?);
    view(
        session,
        "close",
        tree::ContainerViewIntent::Close { view_id },
        tree::ContainerViewOutcome::Closed,
    )
    .await?;
    states.push(until_state(session, "close", |now| field(&now.views, at).is_none()).await?);
    Ok(())
}

async fn play_parent<S: SessionStream>(
    session: &mut Session<S>,
    at: WorldTilePosition,
    states: &mut Vec<State>,
) -> TestResult {
    let basket = reference(BASKET)?;
    let opened = open_field(session, at).await?;
    let open = field(&opened.views, at).ok_or("browse view absent")?;
    let (view_id, parent) = (open.view_id, open.container_handle);
    let handle = listed(open, basket).ok_or("step=browse;observed=basket-not-listed")?;
    states.push(opened);
    view(
        session,
        "open-basket",
        tree::ContainerViewIntent::Open {
            handle,
            replace_view: Some(view_id),
        },
        tree::ContainerViewOutcome::Opened,
    )
    .await?;
    let inside = until_state(session, "open-basket", |now| {
        now.views
            .views
            .iter()
            .any(|view| view.container_handle == handle && view.parent_handle == Some(parent))
    })
    .await?;
    let view_id = inside
        .views
        .views
        .iter()
        .find(|view| view.container_handle == handle)
        .ok_or("basket view absent")?
        .view_id;
    states.push(inside);
    view(
        session,
        "up",
        tree::ContainerViewIntent::Up { view_id },
        tree::ContainerViewOutcome::Opened,
    )
    .await?;
    states.push(
        until_state(session, "up", |now| {
            field(&now.views, at).is_some_and(|view| listed(view, basket).is_some())
        })
        .await?,
    );
    states.push(take_listed(session, at, basket).await?);
    Ok(())
}

async fn play_recipes<S: SessionStream>(
    session: &mut Session<S>,
    states: &mut Vec<State>,
) -> TestResult {
    let ruby = reference(RUBY)?;
    for (target, output) in RECIPES {
        let (target, output) = (reference(target)?, reference(output)?);
        let before = current(session)?;
        let counts = |inventory: &CharacterInventory| {
            [ruby, target, output].map(|definition| carried(inventory, definition))
        };
        let [rubies, targets, outputs] = counts(&before);
        if rubies == 0 || targets == 0 {
            return Err("step=recipe;observed=input-not-carried".into());
        }
        let wanted = [rubies - 1, targets - 1, outputs + 1];
        let payload = object::encode_item_use_intent(&object::UseIntent {
            target: object::UseTarget::Item(carried_handle(&before, ruby)?),
            use_with: None,
            use_with_map_item: Some(object::MapUseTarget::Item(carried_handle(&before, target)?)),
            use_with_position: None,
        })
        .map_err(|error| format!("step=recipe;observed={error:?}"))?;
        let reply = session.world_context_use(&payload).await?;
        let disposition = session
            .decode_use_receipt(&reply.payload)
            .map(|receipt| receipt.disposition)
            .map_err(|error| format!("step=recipe;observed={error:?}"))?;
        if reply.status != CommandStatus::Accepted
            || disposition != object::UseDisposition::Committed
        {
            return Err(format!("step=recipe;observed={:?}/{disposition:?}", reply.status).into());
        }
        until(session, "recipe", |inventory| counts(inventory) == wanted).await?;
        states.push(state(session)?);
    }
    Ok(())
}

/// Give the character what the row lacks, then put the ground Item and the actor in place.
/// Returns the browsed tile, which is also the tile the row drops its Item on.
async fn seed(clients: &SeamClients<'_>, row: Row) -> TestResult<WorldTilePosition> {
    let mut client = connect_character(clients, 0xe9, 0).await?;
    let inventory = current(client.session_mut())?;
    let mut missing = Vec::new();
    for &(id, least) in row.items() {
        if carried(&inventory, reference(id)?) < u64::from(least) {
            missing.push((id, least));
        }
    }
    // The control socket cannot mint a container; the basket is seeded after logout.
    let (containers, plain): (Vec<_>, Vec<_>) =
        missing.into_iter().partition(|&(id, _)| id == BASKET);
    if !plain.is_empty() {
        character_prep::grant_items(&client, &plain).await?;
    }
    let at = position(client.session_mut());
    logout(client.session_mut()).await?;
    drop(client);
    if !containers.is_empty() {
        character_prep::seed_released_containers(clients, 0, &[BASKET]).await?;
    }
    let on_ground = match row {
        Row::Walk => AMULET,
        Row::Parent => BASKET,
        Row::Transfer | Row::Recipes => return Ok(at),
    };

    let mut client = connect_character(clients, 0xe9, 0).await?;
    if position(client.session_mut()) != at {
        return Err("step=seed;observed=position-not-restored".into());
    }
    let definition = reference(on_ground)?;
    let inventory = current(client.session_mut())?;
    let held = carried(&inventory, definition);
    let source = carried_handle(&inventory, definition)?;
    relocate(
        client.session_mut(),
        "seed-drop",
        source,
        ItemMoveDestination::Ground(at),
    )
    .await?;
    until(client.session_mut(), "seed-drop", |now| {
        carried(now, definition) + 1 == held
    })
    .await?;
    if row == Row::Walk {
        let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
        let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
        let world = load_world(
            bytes,
            &pin,
            WorldId::decode(&clients.world)?,
            ChannelId::decode(&clients.channel)?,
        )?;
        let from = tile(client.world_spatial().actor_position)?;
        let away = route(world, from, |to| {
            to.floor == from.floor && to.x.abs_diff(from.x).max(to.y.abs_diff(from.y)) >= 4
        })
        .ok_or("step=seed;observed=no-route-away-from-the-field")?;
        walk(&mut client, world, &away).await?;
    }
    logout(client.session_mut()).await?;
    Ok(at)
}

async fn journey(clients: &SeamClients<'_>, row: Row) -> TestResult<String> {
    let identity = character_prep::dedicated_character(clients, "NODE_BOOT_I17_ACCOUNT").await?;
    let clients = &identity.clients(clients);
    character_prep::declare_seeded(
        row.scenario(),
        "the Items the row uses",
        "buying or looting them is not the mechanic under test",
    );
    let at = seed(clients, row).await?;

    let capture = WireCapture::default();
    let mut live = connect_character_observed(clients, 0xe9, 0, Some(capture.clone())).await?;
    if !live
        .selected_capabilities()
        .contains(&browse::CAPABILITY_BROWSE_FIELD_V1)
    {
        return Err("step=admission;needed:capability-230".into());
    }
    let session_id = live.join_snapshot().game_session_id;
    let played = play(live.session_mut(), row, at).await?;
    // Freeze the admission and command bytes before logout emits more frames.
    let captured = capture.take().await?;
    logout(live.session_mut()).await?;
    drop(live);

    let last = played.last().ok_or("no state was played")?;
    let mut fresh = connect_character(clients, 0xe9, 0).await?;
    let reloaded = state(fresh.session_mut())?;
    let other_session = fresh.join_snapshot().game_session_id != session_id;
    logout(fresh.session_mut()).await?;
    if !other_session
        || custody(&reloaded.inventory) != custody(&last.inventory)
        || reloaded.actor != last.actor
    {
        return Err(format!(
            "step=fresh-admission;observed={:?}@{:?};needed={:?}@{:?}",
            custody(&reloaded.inventory),
            reloaded.actor,
            custody(&last.inventory),
            last.actor
        )
        .into());
    }

    let replayed = harness_support::replay_production_path(
        &captured.server,
        &captured.client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: crate::foundation::CharacterId::decode(&clients.characters[0])?,
            admission_material: b"i18-wire-replay",
            client_build_id: "oteryn-dev-client/world-qualification",
            supported_capabilities: oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES,
            deadline: Duration::from_secs(20),
        },
        async |session| play(session, row, at).await,
    )
    .await?;
    if replayed != played {
        return Err("step=replay;observed=different-client-state".into());
    }
    export(row, at, &played)?;
    Ok(format!("states={};durable=pass;replay=pass", played.len()))
}

/// `item <id> <reference>` lines, `field <x> <y> <floor>`, then one
/// `state <actor x> <actor y> <actor floor> <views> <inventory>` line per observed state.
/// The views and the inventory are the hex of their wire encodings; `-` is an empty one.
fn export(row: Row, at: WorldTilePosition, played: &[State]) -> TestResult {
    let mut text = String::new();
    let outputs = RECIPES.iter().map(|&(_, output)| output);
    let ids = row.items().iter().map(|&(id, _)| id);
    for id in ids.chain(outputs.filter(|_| row == Row::Recipes)) {
        text.push_str(&format!("item {id} {}\n", reference(id)?));
    }
    text.push_str(&format!("field {} {} {}\n", at.x, at.y, at.floor));
    for state in played {
        let views = tree::encode_container_views_for(&state.views, true)
            .map_err(|error| format!("container views encode: {error:?}"))?;
        let views = if views.is_empty() {
            "-".to_owned()
        } else {
            hex(&views)
        };
        text.push_str(&format!(
            "state {} {} {} {views} {}\n",
            state.actor.x,
            state.actor.y,
            state.actor.floor,
            inventory_hex(&state.inventory)?
        ));
    }
    write_capture(row.capture_file(), &text)
}
