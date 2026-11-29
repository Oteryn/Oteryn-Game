//! I18b: move the starter rope between the backpack and the actor's browsed tile.
use super::*;
use oteryn_dev_client::{DevClientSession, SessionEvent};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(240), verdict::observe(journey(clients)))
            .await;
    let (status, detail) = match result {
        Ok(Ok(detail)) => ("PASS", token(&detail)),
        Ok(Err(error)) => ("FAIL", token(&error.to_string())),
        Err(_) => ("FAIL", "step=journey;observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario=I18b.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

fn token(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join("-")
}

fn quantities(client: &DevClientSession) -> TestResult<BTreeMap<u32, u64>> {
    let mut values = BTreeMap::new();
    for item in &client
        .inventory()
        .ok_or("inventory snapshot absent")?
        .entries
    {
        *values.entry(item.item_definition_ref.get()).or_default() += u64::from(item.count.get());
    }
    Ok(values)
}

fn quantity(client: &DevClientSession, reference: std::num::NonZeroU32) -> TestResult<u64> {
    Ok(*quantities(client)?.get(&reference.get()).unwrap_or(&0))
}

fn verify_no_item_changes(events: Vec<SessionEvent>) -> TestResult {
    for event in events {
        match event {
            SessionEvent::Inventory(_)
            | SessionEvent::ContainerViews(_)
            | SessionEvent::OpenContainer(_) => {
                return Err(format!("unexpected item publication {event:?}").into());
            }
            SessionEvent::GatedSnapshotReplaced(ref delta)
                if matches!(
                    delta.value.domain_id,
                    tree::STATE_DOMAIN_CONTAINER_VIEWS
                        | oteryn_protocol_oteryn::item_view::STATE_DOMAIN_CHARACTER_INVENTORY
                ) =>
            {
                return Err(format!("unexpected item replacement {event:?}").into());
            }
            _ => {}
        }
    }
    Ok(())
}

use oteryn_dev_client::native_session::item_movement::MoveRequest;
use oteryn_protocol_oteryn::{
    CommandStatus, browse_field as browse, container_tree as tree,
    item_view::{ItemEntry, ItemMoveDestination, ItemMoveOutcome, WorldTilePosition},
};
use std::num::NonZeroU32;

fn view_revision(client: &mut DevClientSession) -> TestResult<u64> {
    Ok(client
        .session_mut()
        .gated_snapshot(tree::STATE_DOMAIN_CONTAINER_VIEWS)
        .ok_or("container views snapshot absent")?
        .revision)
}

type ViewsDelta = oteryn_dev_client::native_session::AppliedDelta<tree::ContainerViews>;

#[derive(Default)]
struct TransferEvidence {
    views: Option<ViewsDelta>,
    inventory: bool,
}

impl TransferEvidence {
    fn observe(
        &mut self,
        event: SessionEvent,
        before: u64,
        after_sequence: u64,
        expected: Option<(NonZeroU32, u64, &Inventory)>,
    ) -> TestResult {
        match event {
            SessionEvent::OpenContainer(delta) => {
                return Err(format!("unexpected open container change {delta:?}").into());
            }
            SessionEvent::GatedSnapshotReplaced(replacement)
                if matches!(
                    replacement.value.domain_id,
                    tree::STATE_DOMAIN_CONTAINER_VIEWS
                        | oteryn_protocol_oteryn::item_view::STATE_DOMAIN_CHARACTER_INVENTORY
                ) =>
            {
                return Err("replacement snapshot cannot prove I18b delta".into());
            }

            SessionEvent::ContainerViews(delta) => {
                if delta.base_revision != before
                    || delta.new_revision <= before
                    || delta.server_sequence <= after_sequence
                    || self.views.is_some()
                {
                    return Err(format!("unexpected I18b container views delta {delta:?}").into());
                }
                self.views = Some(delta);
            }
            SessionEvent::Inventory(delta) if delta.server_sequence > after_sequence => {
                if let Some((rope, count, inventory)) = expected {
                    verify_transfer_inventory(inventory, &delta.value, rope)?;
                    let observed: u64 = delta
                        .value
                        .entries
                        .iter()
                        .filter(|entry| entry.item_definition_ref == rope)
                        .map(|entry| u64::from(entry.count.get()))
                        .sum();
                    if observed != count {
                        return Err(format!(
                            "I18b inventory delta expected {count} rope, observed {observed}"
                        )
                        .into());
                    }
                    if self.inventory {
                        return Err("duplicate inventory publication".into());
                    }
                    self.inventory = true;
                } else {
                    return Err("unexplained inventory publication".into());
                }
            }
            _ => {}
        }
        Ok(())
    }
}

async fn fresh_views(
    client: &mut DevClientSession,
    before: u64,
    after_sequence: u64,
    expected: Option<(NonZeroU32, u64, &Inventory)>,
) -> TestResult<ViewsDelta> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut observed = TransferEvidence::default();
    loop {
        for event in client.take_events() {
            observed.observe(event, before, after_sequence, expected)?;
        }
        if (expected.is_none() || observed.inventory)
            && let Some(delta) = observed.views.take()
        {
            if view_revision(client)? != delta.new_revision
                || client.session_mut().container_views() != Some(&delta.value)
                || expected
                    .is_some_and(|(rope, count, _)| quantity(client, rope).ok() != Some(count))
            {
                return Err("I18b cached state diverged from the observed deltas".into());
            }
            return Ok(delta);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("required I18b container views or inventory delta absent".into());
        }
        client.service_liveness(Duration::from_millis(20)).await?;
    }
}

fn action_boundary(client: &mut DevClientSession) -> TestResult<(u64, u64)> {
    verify_no_item_changes(client.take_events())?;
    Ok((view_revision(client)?, client.last_server_sequence()))
}

async fn browse_open(
    client: &mut DevClientSession,
    at: WorldTilePosition,
) -> TestResult<(tree::ContainerView, ViewsDelta)> {
    let prior = transfer_views_before(client)?;
    if prior
        .views
        .iter()
        .any(|view| view.browse.is_some_and(|page| page.position == at))
    {
        return Err("step=browse-prestate observed=own-tile-view-already-open".into());
    }
    let (before, sequence) = action_boundary(client)?;
    let payload =
        browse::encode_browse_field_intent(&browse::BrowseFieldIntent::Open { position: at })
            .map_err(|error| format!("step=browse-encode observed={error:?}"))?;
    let reply = client
        .session_mut()
        .gated_command(
            browse::CAPABILITY_BROWSE_FIELD_V1,
            browse::COMMAND_TYPE_BROWSE_FIELD_INTENT,
            &payload,
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        evidence(&format!(
            "I18B_BROWSE_REFUSAL command_id={} server_sequence={} status={:?}",
            reply.command_id, reply.server_sequence, reply.status
        ));
    }
    let outcome = tree::decode_container_view_result(&reply.payload)
        .map_err(|error| format!("step=browse-result observed={error:?}"))?;
    if reply.status != CommandStatus::Accepted || outcome != tree::ContainerViewOutcome::Opened {
        return Err(format!("step=browse-open observed={:?}/{outcome:?}", reply.status).into());
    }
    let delta = fresh_views(client, before, sequence, None).await?;
    let view = delta
        .value
        .views
        .iter()
        .find(|view| view.browse.is_some_and(|page| page.position == at))
        .cloned()
        .ok_or("step=browse-open observed=own-tile-view-absent")?;
    let mut remaining = delta.value.clone();
    remaining
        .views
        .retain(|candidate| candidate.view_id != view.view_id);
    if remaining != prior || delta.value.views.len() != prior.views.len() + 1 {
        return Err("opening browse changed unrelated views".into());
    }
    Ok((view, delta))
}

async fn browse_close(client: &mut DevClientSession, view_id: u8) -> TestResult {
    let mut expected = transfer_views_before(client)?;
    let before_count = expected.views.len();
    expected.views.retain(|view| view.view_id != view_id);
    if expected.views.len() + 1 != before_count {
        return Err("expected one issued browse view before close".into());
    }
    let (before, sequence) = action_boundary(client)?;
    let command_id = client.session_mut().next_command_id();
    let outcome = client
        .session_mut()
        .container_view(tree::ContainerViewIntent::Close { view_id })
        .await?;
    if outcome != Some(tree::ContainerViewOutcome::Closed) {
        evidence(&format!(
            "I18B_BROWSE_CLOSE_REFUSAL command_id={command_id} server_sequence={} outcome={outcome:?}",
            client.last_server_sequence()
        ));
    }
    if outcome != Some(tree::ContainerViewOutcome::Closed)
        || fresh_views(client, before, sequence, None).await?.value != expected
    {
        return Err(
            format!("step=browse-close observed={outcome:?} or collateral view change").into(),
        );
    }
    Ok(())
}

fn verify_stack_order(actual: &[NonZeroU32], expected: &[NonZeroU32]) -> TestResult {
    if actual != expected {
        return Err(
            format!("step=browse-stack-order expected={expected:?} observed={actual:?}").into(),
        );
    }
    Ok(())
}

fn verify_initial_browse_order(
    field: &tree::ContainerView,
    rope: NonZeroU32,
    shovel: NonZeroU32,
) -> TestResult {
    // TibiaWiki Browse Field lists the lowest item first. The rope was
    // placed first on the physical tile, followed by the shovel.
    let expected = [rope, shovel];
    let actual: Vec<_> = field
        .entries
        .iter()
        .map(|entry| entry.item_definition_ref)
        .filter(|id| *id == rope || *id == shovel)
        .collect();
    verify_stack_order(&actual, &expected)
}

fn rope_on_tile(
    view: &tree::ContainerView,
    at: WorldTilePosition,
    rope: NonZeroU32,
    expected: usize,
) -> TestResult<Option<ItemEntry>> {
    let page = view.browse.ok_or("expected browse metadata")?;
    if page.position != at || page.index != 0 || usize::from(page.total) != view.entries.len() {
        return Err(format!("expected complete own-tile browse, observed {page:?}").into());
    }
    let mut matches = view
        .entries
        .iter()
        .filter(|entry| entry.item_definition_ref == rope);
    let first = matches.next().copied();
    if usize::from(first.is_some()) != expected
        || first.is_some_and(|entry| entry.count.get() != 1)
        || matches.next().is_some()
    {
        return Err(format!("step=browse-rope observed={first:?};expected={expected}").into());
    }
    Ok(first)
}

async fn move_rope(
    client: &mut DevClientSession,
    entry: ItemEntry,
    destination: ItemMoveDestination,
    expected: ItemMoveOutcome,
) -> TestResult {
    let command_id = client.session_mut().next_command_id();
    let result = client
        .session_mut()
        .move_item_counted(MoveRequest {
            source: entry.handle,
            destination,
            count: None,
        })
        .await
        .map_err(|error| format!("step=move destination={destination:?} error={error}"))?;
    if result.outcome != ItemMoveOutcome::Moved {
        evidence(&format!(
            "I18B_MOVE_REFUSAL command_id={command_id} server_sequence={} outcome={:?} detail={:?}",
            client.last_server_sequence(),
            result.outcome,
            result.detail
        ));
    }
    let detail = (expected == ItemMoveOutcome::NotSupported)
        .then_some(oteryn_dev_client::native_session::item_movement::RefusalDetail::NotPossible);
    if result.outcome != expected || result.detail != detail {
        return Err(format!(
            "step=move destination={destination:?} observed={:?}/{:?};expected={expected:?}/{detail:?}",
            result.outcome, result.detail
        )
        .into());
    }
    Ok(())
}

fn carried_rope(client: &DevClientSession, rope: NonZeroU32) -> TestResult<ItemEntry> {
    if quantity(client, rope)? != 1 {
        return Err("expected exactly one starter rope in the main backpack".into());
    }
    client
        .inventory()
        .and_then(|inventory| {
            inventory
                .entries
                .iter()
                .find(|entry| entry.item_definition_ref == rope)
        })
        .copied()
        .ok_or_else(|| "starter rope absent".into())
}

type Inventory = oteryn_dev_client::native_session::CharacterInventory;

fn same_unrelated_entries(before: &[ItemEntry], after: &[ItemEntry], moved: NonZeroU32) -> bool {
    before
        .iter()
        .filter(|entry| entry.item_definition_ref != moved)
        .eq(after
            .iter()
            .filter(|entry| entry.item_definition_ref != moved))
}

fn verify_transfer_inventory(
    before: &Inventory,
    after: &Inventory,
    moved: NonZeroU32,
) -> TestResult {
    if before.main_backpack != after.main_backpack
        || before.equipment != after.equipment
        || !same_unrelated_entries(&before.entries, &after.entries, moved)
    {
        return Err("transfer changed unrelated backpack, inventory entries, or equipment".into());
    }
    Ok(())
}

fn verify_relog_inventory(before: &Inventory, after: &Inventory, moved: NonZeroU32) -> TestResult {
    fn without_handles(mut inventory: Inventory, moved: NonZeroU32) -> Inventory {
        inventory.entries.retain_mut(|entry| {
            entry.handle = std::num::NonZeroU64::MIN;
            entry.item_definition_ref != moved
        });
        inventory.entries.sort_by_key(|item| {
            (
                item.item_definition_ref,
                item.count,
                item.sub_type,
                item.appearance_id,
            )
        });
        if let Some(backpack) = &mut inventory.main_backpack {
            backpack.handle = std::num::NonZeroU64::MIN;
        }
        for item in &mut inventory.equipment {
            item.item.handle = std::num::NonZeroU64::MIN;
        }
        inventory
    }
    if without_handles(before.clone(), moved) != without_handles(after.clone(), moved) {
        return Err("fresh admission changed unrelated inventory".into());
    }
    Ok(())
}

fn verify_transfer_tile(
    before: &[ItemEntry],
    after: &[ItemEntry],
    moved: NonZeroU32,
) -> TestResult {
    if !same_unrelated_entries(before, after, moved) {
        return Err("transfer changed unrelated tile entries".into());
    }
    Ok(())
}

fn transfer_views_before(client: &mut DevClientSession) -> TestResult<tree::ContainerViews> {
    client
        .session_mut()
        .container_views()
        .cloned()
        .ok_or_else(|| "transfer views absent before move".into())
}

fn verify_transfer_views(
    before: &tree::ContainerViews,
    after: &tree::ContainerViews,
    field: &tree::ContainerView,
    moved: NonZeroU32,
) -> TestResult {
    let mut expected = before.clone();
    let old = expected
        .views
        .iter_mut()
        .find(|view| {
            view.view_id == field.view_id && view.container_handle == field.container_handle
        })
        .ok_or("browse source view absent")?;
    let new = after
        .views
        .iter()
        .find(|view| {
            view.view_id == field.view_id && view.container_handle == field.container_handle
        })
        .ok_or("browse destination view absent")?;
    verify_transfer_tile(&old.entries, &new.entries, moved)?;
    old.entries.clone_from(&new.entries);
    if let (Some(old_page), Some(new_page)) = (&mut old.browse, new.browse) {
        old_page.total = new_page.total;
    }
    if expected != *after {
        return Err("transfer changed unrelated views or browse metadata".into());
    }
    Ok(())
}

async fn drop_rope(
    client: &mut DevClientSession,
    field: &tree::ContainerView,
    at: WorldTilePosition,
    rope: NonZeroU32,
) -> TestResult<(ItemEntry, ViewsDelta)> {
    let inventory = client
        .inventory()
        .ok_or("inventory absent before transfer")?
        .clone();
    let views_before = transfer_views_before(client)?;
    let (before, sequence) = action_boundary(client)?;
    let entry = carried_rope(client, rope)?;
    move_rope(
        client,
        entry,
        ItemMoveDestination::Ground(at),
        ItemMoveOutcome::Moved,
    )
    .await?;
    let delta = fresh_views(client, before, sequence, Some((rope, 0, &inventory))).await?;
    verify_transfer_inventory(
        &inventory,
        client
            .inventory()
            .ok_or("inventory absent after transfer")?,
        rope,
    )?;
    let view = delta
        .value
        .views
        .iter()
        .find(|view| view.view_id == field.view_id)
        .ok_or("browse view disappeared after ground drop")?;
    verify_transfer_views(&views_before, &delta.value, field, rope)?;
    let item = rope_on_tile(view, at, rope, 1)?.ok_or("dropped item absent")?;
    if item.appearance_id != entry.appearance_id || item.sub_type != entry.sub_type {
        return Err(format!(
            "the dropped item changed appearance or subtype: {entry:?} -> {item:?}"
        )
        .into());
    }
    Ok((item, delta))
}

async fn pick_up_rope(
    client: &mut DevClientSession,
    field: &tree::ContainerView,
    at: WorldTilePosition,
    rope: NonZeroU32,
    entry: ItemEntry,
) -> TestResult<ViewsDelta> {
    if quantity(client, rope)? != 0 {
        return Err("step=pickup-prestate observed=rope-already-carried".into());
    }
    let inventory = client
        .inventory()
        .ok_or("inventory absent before transfer")?
        .clone();
    let views_before = transfer_views_before(client)?;
    let (before, sequence) = action_boundary(client)?;
    move_rope(
        client,
        entry,
        ItemMoveDestination::MainBackpack,
        ItemMoveOutcome::Moved,
    )
    .await?;
    let delta = fresh_views(client, before, sequence, Some((rope, 1, &inventory))).await?;
    verify_transfer_inventory(
        &inventory,
        client
            .inventory()
            .ok_or("inventory absent after transfer")?,
        rope,
    )?;
    let view = delta
        .value
        .views
        .iter()
        .find(|view| view.view_id == field.view_id)
        .ok_or("browse view disappeared after pickup")?;
    verify_transfer_views(&views_before, &delta.value, field, rope)?;
    rope_on_tile(view, at, rope, 0)?;
    let carried = carried_rope(client, rope)?;
    if carried.appearance_id != entry.appearance_id || carried.sub_type != entry.sub_type {
        return Err(format!(
            "the picked up item changed appearance or subtype: {entry:?} -> {carried:?}"
        )
        .into());
    }
    Ok(delta)
}

// Store the untouched server domain payload. Session metadata stays outside the wire bytes.
fn capture_view(
    client: &mut DevClientSession,
    phase: &str,
    delta: &ViewsDelta,
    view_id: u8,
    rope: NonZeroU32,
) -> TestResult {
    use std::io::Write;

    let root =
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("fresh I18b capture directory required")?;
    let root = Path::new(&root);
    let run = root
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("capture run name")?;
    let id = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let sequence = delta.server_sequence;
    let selected = client.selected_capabilities();
    let house = u8::from(selected.contains(&tree::CAPABILITY_HOUSE_CONTAINER_CAPACITY_V2));
    let appearances = u8::from(
        selected.contains(&oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_APPEARANCE_V1),
    );
    let snapshot = client
        .session_mut()
        .gated_snapshot(tree::STATE_DOMAIN_CONTAINER_VIEWS)
        .ok_or("capture container views absent")?;
    if snapshot.revision != delta.new_revision {
        return Err("capture payload revision diverged from I18b delta".into());
    }
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(root.join(format!("i18b-{phase}.bin")))?;
    writeln!(
        file,
        "{run} {id} {sequence} {} {} {view_id} {rope} {house} {appearances}",
        delta.base_revision, delta.new_revision
    )?;
    file.write_all(&snapshot.payload)?;
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
struct RefusalState {
    inventory: oteryn_dev_client::native_session::CharacterInventory,
    views: tree::ContainerViews,
}

impl RefusalState {
    fn read(client: &mut DevClientSession) -> TestResult<Self> {
        Ok(Self {
            inventory: client
                .inventory()
                .cloned()
                .ok_or("refusal inventory absent")?,
            views: client
                .session_mut()
                .container_views()
                .cloned()
                .ok_or("refusal views absent")?,
        })
    }

    fn verify(&self, after: &Self, events: Vec<SessionEvent>) -> TestResult {
        if self != after
            || events.into_iter().any(|event| match event {
                SessionEvent::Inventory(_)
                | SessionEvent::ContainerViews(_)
                | SessionEvent::OpenContainer(_) => true,
                SessionEvent::GatedSnapshotReplaced(delta) => matches!(
                    delta.value.domain_id,
                    tree::STATE_DOMAIN_CONTAINER_VIEWS
                        | oteryn_protocol_oteryn::item_view::STATE_DOMAIN_CHARACTER_INVENTORY
                ),
                _ => false,
            })
        {
            return Err("step=locked-browse-refusal observed=state-changed".into());
        }
        Ok(())
    }
}

async fn refuse_field_move(
    client: &mut DevClientSession,
    entry: ItemEntry,
    destination: ItemMoveDestination,
) -> TestResult {
    use oteryn_protocol_oteryn::item_look as look;

    let before = RefusalState::read(client)?;
    verify_no_item_changes(client.take_events())?;
    move_rope(client, entry, destination, ItemMoveOutcome::NotSupported).await?;
    // A subsequent read-only command consumes queued pushes from the refused move.
    let payload = look::encode_item_look_intent(look::ItemLookIntent {
        target: look::ItemLookTarget::Item(entry.handle),
    })
    .map_err(|error| format!("refusal Look request: {error:?}"))?;
    let reply = client
        .session_mut()
        .gated_command(
            look::ITEM_LOOK_CAPABILITY_ID.ok_or("Look capability absent")?,
            look::ITEM_LOOK_COMMAND_ID.ok_or("Look command absent")?,
            &payload,
        )
        .await?;
    if reply.status != CommandStatus::Accepted
        || !matches!(
            look::decode_item_look_result(&reply.payload),
            Ok(look::ItemLookResult::Text(text)) if !text.is_empty()
        )
    {
        return Err(format!("refusal Look barrier failed: {:?}", reply.status).into());
    }
    before.verify(&RefusalState::read(client)?, client.take_events())
}

fn reorder_destination(
    view: &tree::ContainerView,
    rope: ItemEntry,
    other: ItemEntry,
) -> TestResult<ItemMoveDestination> {
    let target = view
        .entries
        .windows(2)
        .position(|pair| rope != other && pair == [rope, other])
        .map(|source| source + 1)
        .ok_or("step=browse-stack-order expected=rope-before-shovel")?;
    Ok(ItemMoveDestination::Container(
        view.container_handle,
        Some(u32::try_from(target)?),
    ))
}

async fn capture_drag_inventory(
    client: &DevClientSession,
    delta: &ViewsDelta,
    wire: &Arc<Mutex<oteryn_dev_client::WireCapture>>,
    character: &[u8; 16],
) -> TestResult {
    use oteryn_dev_client::native_session::read_frame;
    use oteryn_protocol_oteryn::{
        MessageType, decode_state_delta, decode_wire_envelope, item_view,
    };
    use std::io::Write;

    let Some(root) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return Err("I18b requires a fresh capture directory".into());
    };
    let bytes = wire
        .lock()
        .map_err(|_| std::io::Error::other("wire capture lock poisoned"))?
        .server
        .clone();
    let mut unread = bytes.as_slice();
    let mut inventory = None;
    while !unread.is_empty() {
        let frame = read_frame(&mut unread).await?;
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::StateDelta {
            let state = decode_state_delta(envelope.payload())?;
            if state.domain_id == item_view::STATE_DOMAIN_CHARACTER_INVENTORY {
                inventory = Some(state.payload.to_vec());
            }
        }
    }
    let inventory = inventory.ok_or("live inventory delta absent from TLS capture")?;
    let root = Path::new(&root);
    let run = root
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("capture run name")?;
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(root.join("i18b-drag-inventory.bin"))?;
    writeln!(
        file,
        "{run} {session} {} {}",
        delta.server_sequence,
        bytes.len()
    )?;
    file.write_all(character)?;
    file.write_all(&inventory)?;
    Ok(())
}

fn capture_transcript(wire: &Arc<Mutex<oteryn_dev_client::WireCapture>>) -> TestResult {
    use std::io::Write;

    let root = std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("capture directory required")?;
    let wire = wire
        .lock()
        .map_err(|_| std::io::Error::other("wire capture lock poisoned"))?;
    for (file, bytes) in [
        ("i18b-server.bin", &wire.server),
        ("i18b-commands.bin", &wire.commands),
    ] {
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(Path::new(&root).join(file))?
            .write_all(bytes)?;
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq, sqlx::FromRow)]
struct DurableItem {
    id: String,
    definition: String,
    revision: String,
    count: i64,
    location: String,
}

async fn durable_items(
    database: &mut sqlx::PgConnection,
    clients: &SeamClients<'_>,
    at: WorldTilePosition,
    moved_items: &[String],
) -> TestResult<Vec<DurableItem>> {
    let mut position = at.x.to_be_bytes().to_vec();
    position.extend_from_slice(&at.y.to_be_bytes());
    // The client sends non-negative Global floors. PostgreSQL stores native map floors.
    position.extend_from_slice(&(-at.floor).to_be_bytes());
    Ok(sqlx::query_as(
        "WITH RECURSIVE carried(item_instance_id, location) AS (
             SELECT item_instance_id, 'backpack'::text FROM game_item_container_slots
              WHERE character_id = encode($1, 'hex')::uuid
             UNION ALL
             SELECT item_instance_id, 'equipment:' || slot FROM game_character_equipment_slots
              WHERE character_id = encode($1, 'hex')::uuid
             UNION ALL
             SELECT item_instance_id, 'main:' || parent_item_instance_id || ':' || placement_ordinal
               FROM game_item_container_entries WHERE character_id = encode($1, 'hex')::uuid
             UNION ALL
             SELECT entry.item_instance_id, 'nested:' || entry.parent_item_instance_id || ':' || entry.placement_ordinal
               FROM game_item_nested_entries entry JOIN carried parent
                 ON parent.item_instance_id = entry.parent_item_instance_id
         )
         SELECT item_instance_id::text AS id, definition_production_key AS definition,
                definition_revision_ref AS revision, quantity AS count, location
           FROM carried JOIN game_item_instances USING (item_instance_id)
         UNION ALL
         SELECT item_instance_id::text, item.definition_production_key, item.definition_revision_ref,
                item.quantity, CASE WHEN ground.world_id = encode($2, 'hex')::uuid
                  AND ground.channel_id = encode($3, 'hex')::uuid AND ground.spatial_position = $4
                 THEN 'target-ground'
                 ELSE 'ground:' || ground.world_id || ':' || ground.channel_id || ':' || encode(ground.spatial_position, 'hex') END
           FROM game_item_ground_locations ground JOIN game_item_instances item USING (item_instance_id)
          WHERE (ground.world_id = encode($2, 'hex')::uuid
             AND ground.channel_id = encode($3, 'hex')::uuid
             AND ground.spatial_position = $4)
             OR item_instance_id::text = ANY($5)
         ORDER BY id",
    )
    .bind(clients.characters[1].as_slice())
    .bind(clients.world.as_slice())
    .bind(clients.channel.as_slice())
    .bind(position)
    .bind(moved_items)
    .fetch_all(database)
    .await?)
}

fn restore_to_same_backpack(before: &str, after: &str) -> bool {
    before.rsplit_once(':').map(|(parent, _)| parent)
        == after.rsplit_once(':').map(|(parent, _)| parent)
        && after.starts_with("main:")
}

fn verify_durable_items(
    baseline: &[DurableItem],
    actual: &[DurableItem],
    rope: &str,
    shovel: &str,
    rope_location: &str,
) -> TestResult {
    if baseline.len() != actual.len() {
        return Err(format!(
            "durable item count changed: expected {}, observed {}",
            baseline.len(),
            actual.len()
        )
        .into());
    }
    for (before, after) in baseline.iter().zip(actual) {
        let location_matches = if before.id == rope {
            if rope_location == "target-ground" {
                after.location == rope_location
            } else {
                restore_to_same_backpack(&before.location, &after.location)
            }
        } else if before.id == shovel {
            restore_to_same_backpack(&before.location, &after.location)
        } else {
            after.location == before.location
        };
        if !location_matches
            || before.id != after.id
            || before.definition != after.definition
            || before.revision != after.revision
            || before.count != after.count
        {
            return Err(format!("unexpected durable item change (rope expected at {rope_location}): {before:?} -> {after:?}").into());
        }
    }
    Ok(())
}

fn exact_starter(items: &[DurableItem], definition: &str) -> TestResult<String> {
    let matches: Vec<_> = items
        .iter()
        .filter(|item| item.definition == definition)
        .collect();
    let [item] = matches.as_slice() else {
        return Err(format!("expected a unique durable starter item {definition}").into());
    };
    if item.count != 1 || !item.location.starts_with("main:") {
        return Err(format!("starter item not carried: {item:?}").into());
    }
    Ok(item.id.clone())
}

/// Validate the untouched capacity publications against committed fixture input and exact moves.
async fn assert_captured_capacity(
    client: &DevClientSession,
    wire: &Arc<Mutex<oteryn_dev_client::WireCapture>>,
    initial_sequence: u64,
    carried: u64,
    weights: &[i64],
) -> TestResult {
    use harness_support::{CapacityAssertions, CapacityChange};
    use oteryn_dev_client::native_session::read_frame;
    use oteryn_protocol_oteryn::{
        MessageType, decode_command_result, decode_state_delta, decode_wire_envelope,
        inventory_capacity::InventoryCapacity, item_view,
    };

    let (server, commands) = {
        let wire = wire
            .lock()
            .map_err(|_| std::io::Error::other("wire capture lock poisoned"))?;
        (wire.server.clone(), wire.commands.clone())
    };
    let selected = client.selected_capabilities();
    let selection = item_view::ItemMoveSelection {
        equip_drop: selected.contains(&12),
        container_tree: selected.contains(&14),
        world_interaction: selected.contains(&11),
        manual_sort: selected.contains(&510),
    };
    let mut commands = commands.as_slice();
    let mut moves = Vec::new();
    while !commands.is_empty() {
        let frame = read_frame(&mut commands).await?;
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() != MessageType::ClientCommand {
            continue;
        }
        let command = envelope.client_command(envelope.connection_generation())?;
        if command.command_type != item_view::COMMAND_TYPE_ITEM_MOVE_INTENT {
            continue;
        }
        let (request, _) =
            item_view::decode_item_move_intent_with_count_for(command.payload, selection)
                .map_err(|error| format!("captured capacity move: {error:?}"))?;
        if matches!(
            request.destination,
            ItemMoveDestination::Ground(_) | ItemMoveDestination::MainBackpack
        ) {
            moves.push(command.command_id);
        }
    }
    if moves.len() != weights.len() {
        return Err(format!(
            "capacity expected {} item moves, got {moves:?}",
            weights.len()
        )
        .into());
    }
    let mut changes = moves.into_iter().zip(weights.iter().copied()).peekable();
    let capacity = InventoryCapacity::from_carried(60_000, carried).ok_or("capacity baseline")?;
    let mut audit = CapacityAssertions::new(selected, capacity, carried, initial_sequence)?;
    // Capacity is advisory and can coalesce moves between visibility refreshes.
    // Every observed change still needs exact successful command receipts.
    let mut pending: Option<CapacityChange> = None;
    let mut unread = server.as_slice();
    while !unread.is_empty() {
        let frame = read_frame(&mut unread).await?;
        let envelope = decode_wire_envelope(&frame)?;
        match envelope.message_type() {
            MessageType::CommandResult => {
                let result = decode_command_result(envelope.payload())?;
                if changes
                    .peek()
                    .is_some_and(|(id, _)| *id == result.command_id)
                {
                    let (id, weight_delta) = changes.next().ok_or("capacity move binding")?;
                    let change = CapacityChange::from_command(&frame, id, weight_delta)?;
                    pending = Some(match pending {
                        Some(previous) => previous.then(change)?,
                        None => change,
                    });
                }
            }
            MessageType::StateDelta => {
                audit.observe_delta(
                    decode_state_delta(envelope.payload())?,
                    envelope.server_sequence(),
                    &mut pending,
                )?;
            }
            _ => {}
        }
    }
    if changes.next().is_some() {
        return Err("capacity audit missed an asserted move's reply".into());
    }
    audit.require_initial()?;
    evidence(&format!(
        "I18B_CAPACITY initial_sequence={initial_sequence} capacity={} free={} attributed_moves={}",
        capacity.capacity,
        capacity.free,
        weights.len()
    ));
    Ok(())
}

// Wiki item weights in centi-ounces. The admission kit uses the committed
// pre-15.12 Gold Coin weight, documented in the Gold Coin article's history.
fn carried_kit_weight(items: &[DurableItem]) -> TestResult<u64> {
    items.iter().try_fold(0, |sum, item| {
        if item.location == "target-ground" || item.location.starts_with("ground:") {
            return Ok(sum);
        }
        let unit = match item.definition.strip_prefix("oteryn:item.tibia.i") {
            Some("2854" | "3003" | "3559") => 1_800,
            Some("21351") => 210,
            Some("3578") => 520,
            Some("3031") => 10,
            Some("266" | "268") => 270,
            Some("3457") => 3_500,
            Some("3355") => 2_200,
            Some("3561") => 2_400,
            Some("21348") => 1_500,
            Some("21400") => 1_400,
            Some("3552") => 900,
            Some("34017") => 500,
            _ => return Err(format!("unreferenced carried item {}", item.definition).into()),
        };
        Ok(sum + unit * u64::try_from(item.count)?)
    })
}

const ROPE_WEIGHT: i64 = 1_800;
const SHOVEL_WEIGHT: i64 = 3_500;

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let rope = provisioning::item_reference(&provisioning::item_index()?, 3003)?;
    let wire = Arc::new(Mutex::new(oteryn_dev_client::WireCapture::default()));
    let mut client = connect_character_with_capture(clients, 0xf2, 1, Some(wire.clone())).await?;
    use sqlx::Connection;

    let initial_session = client.join_snapshot().game_session_id;
    let admission_sequence = client.last_server_sequence() + 1;
    let character = &clients.characters[1];
    let mut database = sqlx::PgConnection::connect(clients.url).await?;

    let position = client.world_spatial().actor_position;
    let at = WorldTilePosition {
        x: position.x,
        y: position.y,
        floor: position.floor,
    };

    let durable_before = durable_items(&mut database, clients, at, &[]).await?;
    let carried = carried_kit_weight(&durable_before)?;
    let durable_rope = exact_starter(&durable_before, "oteryn:item.tibia.i3003")?;
    let durable_shovel = exact_starter(&durable_before, "oteryn:item.tibia.i3457")?;
    let moved_items = [durable_rope.clone(), durable_shovel.clone()];
    let inventory_before = client
        .inventory()
        .cloned()
        .ok_or("starter inventory absent")?;

    evidence(&format!(
        "FIXTURE I18b admission account={} character={} world={} channel={} tile={at:?} starter_kit={durable_before:?} carried_centi_oz={carried}",
        clients.accounts[1],
        uuid_text(character),
        uuid_text(&clients.world),
        uuid_text(&clients.channel),
    ));

    let (field, opened) = browse_open(&mut client, at).await?;
    rope_on_tile(&field, at, rope, 0)?;
    capture_view(&mut client, "before-drop", &opened, field.view_id, rope)?;
    // Global: https://tibia.fandom.com/wiki/Browse_Field (drag out only).
    // The physical tile remains the deposit target.
    let entry = carried_rope(&client, rope)?;
    refuse_field_move(
        &mut client,
        entry,
        ItemMoveDestination::Container(field.container_handle, None),
    )
    .await?;
    let (dropped, drop_delta) = drop_rope(&mut client, &field, at, rope).await?;
    capture_view(&mut client, "after-drop", &drop_delta, field.view_id, rope)?;
    capture_drag_inventory(&client, &drop_delta, &wire, character).await?;
    let pickup_delta = pick_up_rope(&mut client, &field, at, rope, dropped).await?;
    capture_view(
        &mut client,
        "after-pickup",
        &pickup_delta,
        field.view_id,
        rope,
    )?;

    capture_transcript(&wire)?;

    browse_close(&mut client, field.view_id).await?;
    let (field, _) = browse_open(&mut client, at).await?;
    rope_on_tile(&field, at, rope, 0)?;
    let (_, rope_on_ground) = drop_rope(&mut client, &field, at, rope).await?;
    let shovel = provisioning::item_reference(&provisioning::item_index()?, 3457)?;
    let one_item = rope_on_ground
        .value
        .views
        .iter()
        .find(|view| view.view_id == field.view_id)
        .ok_or("pre-reorder field absent")?;
    rope_on_tile(one_item, at, shovel, 0)?;
    let (shovel_on_tile, two_items) = drop_rope(&mut client, &field, at, shovel).await?;
    let populated = two_items
        .value
        .views
        .iter()
        .find(|view| view.view_id == field.view_id)
        .ok_or("reorder field absent")?;
    if !client.selected_capabilities().contains(&510) {
        return Err("I18b reorder requires explicit slot capability".into());
    }
    let current_rope = rope_on_tile(populated, at, rope, 1)?.ok_or("reorder rope absent")?;
    verify_initial_browse_order(populated, rope, shovel)?;
    let destination = reorder_destination(populated, current_rope, shovel_on_tile)?;
    refuse_field_move(&mut client, current_rope, destination).await?;
    browse_close(&mut client, field.view_id).await?;
    let (reopened, _) = browse_open(&mut client, at).await?;
    verify_initial_browse_order(&reopened, rope, shovel)?;
    let reopened_shovel =
        rope_on_tile(&reopened, at, shovel, 1)?.ok_or("reopened shovel absent")?;
    pick_up_rope(&mut client, &reopened, at, shovel, reopened_shovel).await?;
    verify_no_item_changes(client.take_events())?;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    verify_no_item_changes(client.take_events())?;
    assert_captured_capacity(
        &client,
        &wire,
        admission_sequence,
        carried,
        &[
            -ROPE_WEIGHT,
            ROPE_WEIGHT,
            -ROPE_WEIGHT,
            -SHOVEL_WEIGHT,
            SHOVEL_WEIGHT,
        ],
    )
    .await?;
    drop(client);

    let wire = Arc::new(Mutex::new(oteryn_dev_client::WireCapture::default()));
    let mut client = connect_character_with_capture(clients, 0xf2, 1, Some(wire.clone())).await?;
    let admission_sequence = client.last_server_sequence() + 1;
    let ground_session = client.join_snapshot().game_session_id;
    verify_durable_items(
        &durable_before,
        &durable_items(&mut database, clients, at, &moved_items).await?,
        &durable_rope,
        &durable_shovel,
        "target-ground",
    )?;
    verify_relog_inventory(
        &inventory_before,
        client.inventory().ok_or("ground relog inventory absent")?,
        rope,
    )?;
    if ground_session == initial_session || quantity(&client, rope)? != 0 {
        return Err("step=ground-relog observed=unexpected-session-or-carried-rope".into());
    }
    evidence(&format!(
        "I18B_DURABLE_CUSTODY phase=ground rope={durable_rope} tile={at:?}"
    ));
    let (field, _) = browse_open(&mut client, at).await?;
    let persisted = rope_on_tile(&field, at, rope, 1)?.ok_or("ground rope lost after relog")?;
    if (persisted.appearance_id, persisted.sub_type) != (entry.appearance_id, entry.sub_type) {
        return Err(format!(
            "durable ground rope appearance or subtype changed: {entry:?} -> {persisted:?}"
        )
        .into());
    }
    pick_up_rope(&mut client, &field, at, rope, persisted).await?;

    verify_no_item_changes(client.take_events())?;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    verify_no_item_changes(client.take_events())?;
    assert_captured_capacity(
        &client,
        &wire,
        admission_sequence,
        carried
            .checked_sub(ROPE_WEIGHT.unsigned_abs())
            .ok_or("ground carried weight")?,
        &[ROPE_WEIGHT],
    )
    .await?;
    drop(client);
    let wire = Arc::new(Mutex::new(oteryn_dev_client::WireCapture::default()));
    let mut client = connect_character_with_capture(clients, 0xf2, 1, Some(wire.clone())).await?;
    let admission_sequence = client.last_server_sequence() + 1;
    let restored_session = client.join_snapshot().game_session_id;
    verify_durable_items(
        &durable_before,
        &durable_items(&mut database, clients, at, &moved_items).await?,
        &durable_rope,
        &durable_shovel,
        "main:",
    )?;
    verify_relog_inventory(
        &inventory_before,
        client.inventory().ok_or("pickup relog inventory absent")?,
        rope,
    )?;
    if restored_session == ground_session
        || restored_session == initial_session
        || quantity(&client, rope)? != 1
    {
        return Err("step=fresh-admission observed=unexpected-session-or-rope-count".into());
    }
    let restored = carried_rope(&client, rope)?;
    if (restored.appearance_id, restored.sub_type) != (entry.appearance_id, entry.sub_type) {
        return Err(format!(
            "durable carried rope appearance or subtype changed: {entry:?} -> {restored:?}"
        )
        .into());
    }
    evidence(&format!(
        "I18B_DURABLE_CUSTODY phase=restored rope={durable_rope} location=original_backpack"
    ));
    let (field, _) = browse_open(&mut client, at).await?;
    rope_on_tile(&field, at, rope, 0)?;
    verify_no_item_changes(client.take_events())?;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    verify_no_item_changes(client.take_events())?;
    assert_captured_capacity(&client, &wire, admission_sequence, carried, &[]).await?;
    Ok("starter-rope;ground-drop=2;browse-pickup=2;virtual-deposit-refused;occupied-slot-reorder-refused;refusals-preserve-full-inventory-and-views;ground-relog=backpack-0,tile-1;pickup-relog=backpack-1,tile-0".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_dev_client::native_session::{AppliedDelta, GatedSnapshot};

    #[test]
    fn i18b_refusal_rejects_collateral_inventory_and_view_changes() -> TestResult {
        let rope = ItemEntry {
            appearance_id: 0,
            handle: 1.try_into()?,
            item_definition_ref: 1.try_into()?,
            count: 1.try_into()?,
            sub_type: 0,
        };
        let other = ItemEntry {
            handle: 2.try_into()?,
            item_definition_ref: 2.try_into()?,
            ..rope
        };
        let view = tree::ContainerView {
            view_id: 1,
            container_handle: 3.try_into()?,
            parent_handle: None,
            capacity: 30,
            entries: vec![rope, other],
            browse: None,
        };
        let before = RefusalState {
            inventory: oteryn_dev_client::native_session::CharacterInventory {
                entries: vec![rope, other],
                ..Default::default()
            },
            views: tree::ContainerViews {
                views: vec![view.clone()],
            },
        };
        assert_eq!(
            reorder_destination(&view, rope, other)?,
            ItemMoveDestination::Container(view.container_handle, Some(1))
        );
        assert!(reorder_destination(&view, rope, rope).is_err());
        let mut reversed = view.clone();
        reversed.entries.swap(0, 1);
        assert!(reorder_destination(&reversed, rope, other).is_err());
        let bottom_first = [rope.item_definition_ref, other.item_definition_ref];
        verify_stack_order(&bottom_first, &bottom_first)?;
        assert!(verify_stack_order(&[bottom_first[1], bottom_first[0]], &bottom_first).is_err());
        let mut transferred = before.inventory.clone();
        transferred.entries.remove(0);
        verify_transfer_inventory(&before.inventory, &transferred, rope.item_definition_ref)?;
        verify_transfer_tile(&[rope, other], &[other], rope.item_definition_ref)?;
        assert!(verify_transfer_tile(&[rope, other], &[], rope.item_definition_ref).is_err());
        transferred.entries[0].appearance_id += 1;
        assert!(
            verify_transfer_inventory(&before.inventory, &transferred, rope.item_definition_ref)
                .is_err()
        );
        before.verify(&before, Vec::new())?;
        let mut changed_inventory = before.inventory.clone();
        changed_inventory.entries.remove(1);
        let restored = SessionEvent::Inventory(AppliedDelta {
            server_sequence: 20,
            base_revision: 1,
            new_revision: 2,
            value: changed_inventory,
        });
        assert!(before.verify(&before, vec![restored]).is_err());
        let mut changed_views = before.views.clone();
        changed_views.views[0].entries.swap(0, 1);
        let after = RefusalState {
            inventory: before.inventory.clone(),
            views: changed_views,
        };
        assert!(before.verify(&after, Vec::new()).is_err());
        Ok(())
    }

    #[test]
    fn i18b_replacement_with_matching_typed_projection_is_rejected() -> TestResult {
        let typed = SessionEvent::ContainerViews(AppliedDelta {
            server_sequence: 21,
            base_revision: 4,
            new_revision: 5,
            value: tree::ContainerViews::default(),
        });
        let replacement = SessionEvent::GatedSnapshotReplaced(AppliedDelta {
            server_sequence: 21,
            base_revision: 4,
            new_revision: 5,
            value: GatedSnapshot {
                domain_id: tree::STATE_DOMAIN_CONTAINER_VIEWS,
                snapshot_type: 1,
                revision: 5,
                payload: Vec::new(),
            },
        });
        let mut real = TransferEvidence::default();
        real.observe(typed.clone(), 4, 20, None)?;
        assert_eq!(real.views.ok_or("real delta missing")?.server_sequence, 21);
        let mut replaced = TransferEvidence::default();
        let result = [replacement, typed]
            .into_iter()
            .try_for_each(|event| replaced.observe(event, 4, 20, None));
        assert!(result.is_err());
        assert!(replaced.views.is_none());
        Ok(())
    }
}
