//! I17a-d client rows: hotkey equipment presses over TLS, a fresh admission as the durable
//! check, and a replay of the captured server bytes through the native client session.
//!
//! The rows share one dedicated Paladin, the only vocation that may wear a quiver. Each row
//! seeds only the Items it lacks, so the rows run alone or in any order.
use super::*;
use oteryn_dev_client::native_session::{Admission, Session, SessionStream};
use oteryn_dev_client::{
    CharacterInventory, ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome as Out, WireCapture,
};
use oteryn_protocol_oteryn::{hotkey_equip as wire, item_view, logout::LogoutResult};
use std::num::NonZeroU32;

const HELMET: u32 = 3355;
const BAG: u32 = 2853;
const SHIELD: u32 = 3412;
const BOW: u32 = 3350;
const QUIVER: u32 = 35562;
const ARROW: u32 = 3447;
const AMULET: u32 = 3572;
const RING: u32 = 3004;
/// Presses that may commit before one lands inside the 200 ms jewelry delay.
const DELAY_PRESSES: usize = 20;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Row {
    Carried,
    Toggle,
    Hands,
    Jewelry,
}

impl Row {
    fn scenario(self) -> &'static str {
        match self {
            Self::Carried => "I17a.client",
            Self::Toggle => "I17b.client",
            Self::Hands => "I17c.client",
            Self::Jewelry => "I17d.client",
        }
    }

    /// The Items the row needs, with the least quantity of each.
    fn items(self) -> &'static [(u32, u32)] {
        match self {
            Self::Carried => &[(BAG, 1), (HELMET, 1)],
            Self::Toggle => &[(HELMET, 1)],
            Self::Hands => &[(BOW, 1), (SHIELD, 1), (ARROW, 10), (QUIVER, 1)],
            Self::Jewelry => &[(RING, 1), (AMULET, 1)],
        }
    }

    /// The durable slot codes that must be empty when the row starts.
    fn slots(self) -> &'static [u8] {
        match self {
            Self::Carried | Self::Toggle => &[1],
            Self::Hands => &[5, 6],
            Self::Jewelry => &[7, 8],
        }
    }

    fn capture_file(self) -> &'static str {
        match self {
            Self::Carried => "i17a-presses.txt",
            Self::Toggle => "i17b-presses.txt",
            Self::Hands => "i17c-presses.txt",
            Self::Jewelry => "i17d-presses.txt",
        }
    }
}

/// One observed state change. `definition` and `outcome` are absent for the manual move of
/// the helmet into the bag.
#[derive(Clone, PartialEq, Eq)]
struct Step {
    press: Option<(NonZeroU32, Out)>,
    after: CharacterInventory,
}

struct Played {
    start: CharacterInventory,
    steps: Vec<Step>,
}

pub(super) async fn run_row(clients: &SeamClients<'_>, row: Row) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(300), verdict::observe(journey(clients, row)))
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

pub(super) fn reference(id: u32) -> TestResult<NonZeroU32> {
    provisioning::item_reference(&provisioning::item_index()?, id)
}

pub(super) fn worn(inventory: &CharacterInventory, definition: NonZeroU32) -> Option<item_view::EquipmentSlot> {
    inventory
        .equipment
        .iter()
        .find(|entry| entry.item.item_definition_ref == definition)
        .map(|entry| entry.slot)
}

pub(super) fn carried(inventory: &CharacterInventory, definition: NonZeroU32) -> u64 {
    inventory
        .entries
        .iter()
        .filter(|item| item.item_definition_ref == definition)
        .map(|item| u64::from(item.count.get()))
        .sum()
}

/// Definitions and quantities without the per-session item handles.
pub(super) fn custody(inventory: &CharacterInventory) -> (BTreeMap<u8, u32>, BTreeMap<u32, u64>) {
    let mut entries = BTreeMap::new();
    for item in &inventory.entries {
        *entries.entry(item.item_definition_ref.get()).or_default() += u64::from(item.count.get());
    }
    let equipment = inventory
        .equipment
        .iter()
        .map(|entry| (entry.slot as u8, entry.item.item_definition_ref.get()))
        .collect();
    (equipment, entries)
}

pub(super) fn current<S: SessionStream>(session: &Session<S>) -> TestResult<CharacterInventory> {
    Ok(session.inventory().cloned().ok_or("inventory snapshot absent")?)
}

/// Read frames until the inventory satisfies `reached`. The reads depend only on received
/// content, so the replay consumes the same frames.
pub(super) async fn until<S: SessionStream>(
    session: &mut Session<S>,
    step: &str,
    reached: impl Fn(&CharacterInventory) -> bool,
) -> TestResult<CharacterInventory> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(6);
    loop {
        session.take_events();
        let inventory = current(session)?;
        if reached(&inventory) {
            return Ok(inventory);
        }
        tokio::time::timeout_at(deadline, session.service_idle_frame())
            .await
            .map_err(|_| {
                format!("step={step};observed=inventory-timeout:{:?}", custody(&inventory))
            })??;
    }
}

async fn press<S: SessionStream>(
    session: &mut Session<S>,
    definition: NonZeroU32,
    step: &str,
    wanted: Out,
) -> TestResult {
    let outcome = session.equip_item_definition(definition).await?.outcome;
    if outcome != wanted {
        return Err(format!("step={step};observed={outcome:?};needed={wanted:?}").into());
    }
    Ok(())
}

/// Press until the worn state flips; the backpack holds the other half of the exchange.
async fn toggle<S: SessionStream>(
    session: &mut Session<S>,
    definition: NonZeroU32,
    step: &str,
    slot: Option<item_view::EquipmentSlot>,
) -> TestResult<Step> {
    let before = carried(&current(session)?, definition);
    let expected = match slot {
        Some(_) => before
            .checked_sub(1)
            .ok_or_else(|| format!("step={step};observed=nothing-carried"))?,
        None => before + 1,
    };
    press(session, definition, step, Out::Moved).await?;
    let after = until(session, step, |inventory| {
        worn(inventory, definition) == slot && carried(inventory, definition) == expected
    })
    .await?;
    Ok(Step { press: Some((definition, Out::Moved)), after })
}

async fn play<S: SessionStream>(session: &mut Session<S>, row: Row) -> TestResult<Played> {
    match row {
        Row::Carried => play_carried(session).await,
        Row::Toggle => play_toggle(session).await,
        Row::Hands => play_hands(session).await,
        Row::Jewelry => play_jewelry(session).await,
    }
}

async fn play_carried<S: SessionStream>(session: &mut Session<S>) -> TestResult<Played> {
    use item_view::EquipmentSlot::Head;
    let (helmet, bag) = (reference(HELMET)?, reference(BAG)?);
    let start = current(session)?;
    if carried(&start, helmet) != 1 {
        return Err(format!(
            "step=precondition;observed=helmets:{};needed=one-so-the-bag-holds-the-only-copy",
            carried(&start, helmet)
        )
        .into());
    }
    let mut steps = vec![
        toggle(session, helmet, "equip-from-backpack", Some(Head)).await?,
        toggle(session, helmet, "back-to-backpack", None).await?,
    ];
    let inventory = current(session)?;
    let handle = |definition| {
        inventory
            .entries
            .iter()
            .find(|item| item.item_definition_ref == definition)
            .map(|item| item.handle)
    };
    let intent = ItemMoveIntent {
        source: handle(helmet).ok_or("step=into-bag;observed=no-helmet-handle")?,
        destination: ItemMoveDestination::Container(
            handle(bag).ok_or("step=into-bag;observed=no-bag-handle")?,
            None,
        ),
    };
    let moved = session.move_item(&intent).await?.outcome;
    if moved != Out::Moved {
        return Err(format!("step=into-bag;observed={moved:?};needed=Moved").into());
    }
    let after = until(session, "into-bag", |inventory| carried(inventory, helmet) == 0).await?;
    steps.push(Step { press: None, after });
    // The helmet is now inside the bag only: just the carried selection can find it.
    press(session, helmet, "equip-from-bag", Out::Moved).await?;
    let after = until(session, "equip-from-bag", |inventory| {
        worn(inventory, helmet) == Some(Head) && carried(inventory, helmet) == 0
    })
    .await?;
    steps.push(Step { press: Some((helmet, Out::Moved)), after });
    Ok(Played { start, steps })
}

async fn play_toggle<S: SessionStream>(session: &mut Session<S>) -> TestResult<Played> {
    use item_view::EquipmentSlot::Head;
    let helmet = reference(HELMET)?;
    let start = current(session)?;
    let steps = vec![
        toggle(session, helmet, "equip", Some(Head)).await?,
        toggle(session, helmet, "toggle-off", None).await?,
        toggle(session, helmet, "equip-again", Some(Head)).await?,
    ];
    Ok(Played { start, steps })
}

async fn play_hands<S: SessionStream>(session: &mut Session<S>) -> TestResult<Played> {
    let (bow, shield) = (reference(BOW)?, reference(SHIELD)?);
    let (quiver, arrow) = (reference(QUIVER)?, reference(ARROW)?);
    let (weapon, off_hand) = (
        item_view::wire_slot(5).ok_or("weapon slot absent")?,
        item_view::wire_slot(6).ok_or("shield slot absent")?,
    );
    let start = current(session)?;
    let shields = carried(&start, shield);
    let bows = carried(&start, bow);
    let arrows = carried(&start, arrow);
    let mut steps = vec![toggle(session, shield, "equip-shield", Some(off_hand)).await?];

    // The bow needs both hands, so the shield goes back to the backpack in the same receipt.
    press(session, bow, "bow-displaces-shield", Out::Moved).await?;
    let after = until(session, "bow-displaces-shield", |inventory| {
        worn(inventory, bow) == Some(weapon)
            && worn(inventory, shield).is_none()
            && carried(inventory, shield) == shields
            && carried(inventory, bow) + 1 == bows
    })
    .await?;
    steps.push(Step { press: Some((bow, Out::Moved)), after: after.clone() });

    press(session, arrow, "arrow-without-quiver", Out::SlotMismatch).await?;
    if current(session)? != after {
        return Err("step=arrow-without-quiver;observed=inventory-changed".into());
    }
    steps.push(Step { press: Some((arrow, Out::SlotMismatch)), after });

    press(session, shield, "shield-displaces-bow", Out::Moved).await?;
    let after = until(session, "shield-displaces-bow", |inventory| {
        worn(inventory, shield) == Some(off_hand)
            && worn(inventory, bow).is_none()
            && carried(inventory, bow) == bows
            && carried(inventory, shield) + 1 == shields
    })
    .await?;
    steps.push(Step { press: Some((shield, Out::Moved)), after });
    steps.push(toggle(session, shield, "shield-off", None).await?);
    steps.push(toggle(session, bow, "equip-bow", Some(weapon)).await?);
    steps.push(toggle(session, quiver, "equip-quiver", Some(off_hand)).await?);
    if worn(&current(session)?, bow) != Some(weapon) {
        return Err("step=equip-quiver;observed=bow-displaced".into());
    }

    press(session, arrow, "arrows-into-quiver", Out::Moved).await?;
    let after = until(session, "arrows-into-quiver", |inventory| carried(inventory, arrow) == 0)
        .await?;
    if arrows == 0 {
        return Err("step=arrows-into-quiver;observed=no-arrows-seeded".into());
    }
    steps.push(Step { press: Some((arrow, Out::Moved)), after });
    Ok(Played { start, steps })
}

async fn play_jewelry<S: SessionStream>(session: &mut Session<S>) -> TestResult<Played> {
    use item_view::EquipmentSlot::{Necklace, Ring};
    let pieces = [(reference(AMULET)?, Necklace), (reference(RING)?, Ring)];
    let start = current(session)?;
    let mut steps = Vec::new();
    for (definition, slot) in pieces {
        // A press inside the delay is refused and changes nothing. The delay is short, so a
        // slow node may commit a press instead; repeat until one is refused.
        // The first press of each piece must commit: the other piece has its own delay.
        let (mut committed, mut refused) = (false, None);
        for _ in 0..DELAY_PRESSES {
            let before = current(session)?;
            let equipping = worn(&before, definition).is_none();
            let wanted = equipping.then_some(slot);
            let outcome = session.equip_item_definition(definition).await?.outcome;
            match outcome {
                Out::Moved => {
                    let after = until(session, "jewelry-press", |inventory| {
                        worn(inventory, definition) == wanted
                    })
                    .await?;
                    steps.push(Step { press: Some((definition, outcome)), after });
                    committed = true;
                }
                Out::Rejected if committed => {
                    let after = current(session)?;
                    if after != before {
                        return Err("step=jewelry-refusal;observed=inventory-changed".into());
                    }
                    steps.push(Step { press: Some((definition, outcome)), after });
                    refused = Some(equipping);
                    break;
                }
                other => {
                    return Err(format!("step=jewelry-press;observed={other:?}").into());
                }
            }
        }
        let equipping = refused.ok_or_else(|| {
            format!("step=jewelry-delay;observed=no-refusal-in-{DELAY_PRESSES}-presses")
        })?;
        // The same press succeeds once the delay has passed.
        let after = press_after_delay(session, definition).await?;
        if worn(&after, definition) != equipping.then_some(slot) {
            return Err("step=after-delay;observed=wrong-worn-state".into());
        }
        steps.push(Step { press: Some((definition, Out::Moved)), after });
    }
    Ok(Played { start, steps })
}

/// Repeat a refused jewelry press until it commits.
pub(super) async fn press_after_delay<S: SessionStream>(
    session: &mut Session<S>,
    definition: NonZeroU32,
) -> TestResult<CharacterInventory> {
    let was_worn = worn(&current(session)?, definition).is_some();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        match session.equip_item_definition(definition).await?.outcome {
            Out::Moved => break,
            Out::Rejected if tokio::time::Instant::now() < deadline => {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            other => {
                return Err(format!("step=after-delay;observed={other:?};needed=Moved").into());
            }
        }
    }
    until(session, "after-delay", |inventory| worn(inventory, definition).is_some() != was_worn)
        .await
}

pub(super) async fn logout<S: SessionStream>(session: &mut Session<S>) -> TestResult {
    let outcome = session.logout().await?;
    if outcome.result != Some(LogoutResult::Accepted) {
        return Err(format!("step=logout;observed={outcome:?}").into());
    }
    Ok(())
}

/// Arrows inside this character's quivers, worn or carried: the starter quiver already holds
/// some, and the row wears it only after the baseline. The client snapshot does not show them.
async fn quiver_arrows(clients: &SeamClients<'_>) -> TestResult<i64> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let total = sqlx::query_scalar(
        "SELECT COALESCE(sum(a.quantity),0)::bigint
           FROM (SELECT item_instance_id FROM game_character_equipment_slots
                  WHERE character_id=encode($1,'hex')::uuid
                  UNION
                 SELECT item_instance_id FROM game_item_container_entries
                  WHERE character_id=encode($1,'hex')::uuid) s
           JOIN game_item_instances q ON q.item_instance_id=s.item_instance_id
           JOIN game_item_nested_entries e ON e.parent_item_instance_id=q.item_instance_id
           JOIN game_item_instances a ON a.item_instance_id=e.item_instance_id
          WHERE q.definition_production_key='oteryn:item.tibia.i35562' AND q.lifecycle=1
            AND a.definition_production_key='oteryn:item.tibia.i3447' AND a.lifecycle=1",
    )
    .bind(clients.characters[0].as_slice())
    .fetch_one(&mut database)
    .await?;
    database.close().await?;
    Ok(total)
}

async fn seed(clients: &SeamClients<'_>, row: Row) -> TestResult {
    let mut client = connect_character(clients, 0xe8, 0).await?;
    let occupied = client
        .inventory()
        .ok_or("inventory snapshot absent")?
        .equipment
        .iter()
        .filter(|entry| {
            row.slots().iter().any(|&code| item_view::wire_slot(code) == Some(entry.slot))
        })
        .map(|entry| entry.item.item_definition_ref)
        .collect::<Vec<_>>();
    for definition in occupied {
        press_after_delay(client.session_mut(), definition).await?;
    }
    let inventory = current(client.session_mut())?;
    let mut missing = Vec::new();
    for &(id, least) in row.items() {
        let definition = reference(id)?;
        if carried(&inventory, definition) < u64::from(least) {
            missing.push((id, least));
        }
    }
    // The control socket cannot mint a container; those are seeded after logout.
    let (containers, plain): (Vec<_>, Vec<_>) = missing
        .into_iter()
        .partition(|&(id, _)| matches!(id, BAG | QUIVER));
    if !plain.is_empty() {
        character_prep::grant_items(&client, &plain).await?;
    }
    logout(client.session_mut()).await?;
    drop(client);
    if !containers.is_empty() {
        let ids = containers.iter().map(|&(id, _)| id).collect::<Vec<_>>();
        character_prep::seed_released_containers(clients, 0, &ids).await?;
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>, row: Row) -> TestResult<String> {
    let identity = character_prep::dedicated_character(clients, "NODE_BOOT_I17_ACCOUNT").await?;
    let clients = &identity.clients(clients);
    character_prep::declare_seeded(
        row.scenario(),
        "the Items the row equips",
        "buying them is not the mechanic under test",
    );
    seed(clients, row).await?;
    let quivered = quiver_arrows(clients).await?;

    let capture = WireCapture::default();
    let mut live = connect_character_observed(clients, 0xe8, 0, Some(capture.clone())).await?;
    for capability in [
        wire::CAPABILITY_HOTKEY_EQUIP_V1,
        wire::CAPABILITY_HOTKEY_EQUIP_CARRIED_V1,
    ] {
        if !live.selected_capabilities().contains(&capability) {
            return Err(format!("step=admission;needed:capability-{capability}").into());
        }
    }
    let session_id = live.join_snapshot().game_session_id;
    let played = play(live.session_mut(), row).await?;
    // Freeze the admission and command bytes before logout emits more frames.
    let captured = capture.take().await?;
    logout(live.session_mut()).await?;
    drop(live);

    let last = played.steps.last().ok_or("no step was played")?;
    let mut fresh = connect_character(clients, 0xe8, 0).await?;
    let reloaded = fresh.inventory().cloned().ok_or("fresh inventory absent")?;
    let other_session = fresh.join_snapshot().game_session_id != session_id;
    logout(fresh.session_mut()).await?;
    if !other_session || custody(&reloaded) != custody(&last.after) {
        return Err(format!(
            "step=fresh-admission;observed={:?};needed={:?}",
            custody(&reloaded),
            custody(&last.after)
        )
        .into());
    }
    if row == Row::Hands {
        let arrows = i64::try_from(carried(&played.start, reference(ARROW)?))?;
        let held = quiver_arrows(clients).await? - quivered;
        if held != arrows {
            return Err(format!("step=quiver-credit;observed={held};needed={arrows}").into());
        }
    }

    let replayed = harness_support::replay_production_path(
        &captured.server,
        &captured.client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: crate::foundation::CharacterId::decode(&clients.characters[0])?,
            admission_material: b"i17-wire-replay",
            client_build_id: "oteryn-dev-client/world-qualification",
            supported_capabilities: oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES,
            deadline: Duration::from_secs(20),
        },
        async |session| play(session, row).await,
    )
    .await?;
    if replayed.start != played.start || replayed.steps != played.steps {
        return Err("step=replay;observed=different-client-state".into());
    }
    export(row, &played)?;
    let uncovered = if row == Row::Jewelry { ";not-covered=feared-gate" } else { "" };
    Ok(format!("steps={};durable=pass;replay=pass{uncovered}", played.steps.len()))
}

/// The inventory's wire encoding without the per-session appearances.
pub(super) fn inventory_hex(inventory: &CharacterInventory) -> TestResult<String> {
    let bytes = item_view::encode_character_inventory_with_equip_drop(inventory, true)
        .map_err(|error| format!("inventory encode: {error:?}"))?;
    Ok(hex(&bytes))
}

pub(super) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Write one evidence file when the run collects captures.
pub(super) fn write_capture(name: &str, text: &str) -> TestResult {
    use std::io::Write;
    let Some(directory) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return Ok(());
    };
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(Path::new(&directory).join(name))?
        .write_all(text.as_bytes())?;
    Ok(())
}

/// `start <inventory>`, then `press <definition> <outcome> <inventory>` or `move <inventory>`
/// per step, with the inventory as the hex of its wire encoding.
fn export(row: Row, played: &Played) -> TestResult {
    let mut text = String::new();
    for &(id, _) in row.items() {
        text.push_str(&format!("item {id} {}\n", reference(id)?));
    }
    text.push_str(&format!("start {}\n", inventory_hex(&played.start)?));
    for step in &played.steps {
        match step.press {
            Some((definition, outcome)) => text.push_str(&format!(
                "press {definition} {} {}\n",
                outcome as u8,
                inventory_hex(&step.after)?
            )),
            None => text.push_str(&format!("move {}\n", inventory_hex(&step.after)?)),
        }
    }
    write_capture(row.capture_file(), &text)
}
