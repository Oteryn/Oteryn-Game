//! S10 player scenario, derived from the S10 matrix/audit row and its native owners
//! (`paid_travel.rs`, `npc_actor.rs`, `npc_voice.rs`, and `npc_trade_command.rs`):
//!
//! 1. Walk from the admitted position to an authored paid-travel NPC, using the Thais dock
//!    ladder when boarding Captain Bluebear's ship. Say `hi`, send a
//!    destination keyword, and assert the accepted command replies and quoted fare.
//! 2. Send `yes` without enough carried money and assert the NPC's insufficient-funds
//!    refusal, with no relocation or inventory delta.
//! 3. Provision the fare after the refusal; repeat
//!    `hi`, destination, `yes`, then assert “Set the sails!”, an inventory delta, and the
//!    authoritative spatial relocation to the authored arrival.
//! 4. Relog at the exact paid arrival and verify the fare burn before walking.
//! 5. Observe Rashid at the independent Wednesday anchor and check that he leaves on Thursday.
//!    Request trade before completing the quest and verify that the shop stays closed.
//!
use super::*;
use oteryn_dev_client::{DevClientSession, EntityKind, SessionEvent};
use oteryn_protocol_oteryn::npc_service as wire;

const BLUEBEAR: &str = "oteryn:npc.captain_bluebear";
const THAIS_DOCK_LADDER: TilePos = TilePos {
    x: 32321,
    y: 32211,
    floor: -7,
};
const THAIS_DOCK_LANDING: TilePos = TilePos {
    x: 32321,
    y: 32212,
    floor: -6,
};
const THAIS_DOCK_LADDER_APPEARANCE: u16 = 1948;

// Crystal 201189f8 data-global/npc/rashid.lua:261.
pub(super) const RASHID_TRADE_REPLY: &str = "Take all the time you need to decide what you want!";
// Clyde's tavern, Port Hope. Keep the oracle independent of the server scheduler.
const WEDNESDAY_RASHID: (u16, u16, i8) = (32577, 32753, -7);
const PORT_HOPE_QUOTE: &str = "Do you seek a passage to Port Hope for 160 gold?";
// The admitted travel dialogue publishes this exact greeting. Global text is unverified.
const BLUEBEAR_GREETING: &str = "Greetings, I am Captain Bluebear.";
const GLOBAL_RASHID_GREETING: &str = "Ah, a customer! Be greeted, Rashid Qualification!";
const GLOBAL_RASHID_TRADE: &str = "Of course, old friend. You can also browse only armor, legs, shields, helmets, boots, weapons, enchanted weapons, jewelry or miscellaneous stuff.";
const GLOBAL_RASHID_REFUSAL: &str = "Sorry, but you do not belong to my exclusive customers. I have to make sure that I can trust in the quality of your wares.";
const FARE: u64 = 160;
const ARRIVAL: ActorPosition = ActorPosition {
    x: 32527,
    y: 32784,
    floor: 6,
};

const ACTIONS: &[&str] = &[
    "quote",
    "refusal",
    "return-to-captain",
    "travel",
    "fresh-admission",
    "weekday-rotation",
    "rashid-refusal",
    "rashid-gate",
];

fn gap(attempted: &[&str]) -> Option<&'static str> {
    ACTIONS.get(attempted.len()).copied()
}

struct Row {
    started: std::time::Instant,
    attempted: Vec<&'static str>,
}

impl Row {
    fn new() -> Self {
        Self {
            started: std::time::Instant::now(),
            attempted: Vec::new(),
        }
    }
    fn step(&mut self, name: &'static str, observed: impl std::fmt::Debug) {
        self.attempted.push(name);
        evidence(&format!(
            "S10_CHECK step={name} status=PASS observed={observed:?}"
        ));
    }
    fn finish(self, result: TestResult) {
        let status = if result.is_ok() && self.attempted == ACTIONS {
            "PASS"
        } else {
            "FAIL"
        };
        if result.is_ok() && status == "FAIL" {
            evidence(&format!(
                "S10_GAP status=FAIL step={} observed=missing-required-observation",
                gap(&self.attempted).unwrap_or("journey")
            ));
        }
        if let Err(error) = &result {
            evidence(&format!(
                "S10_GAP status=FAIL step={} attempted={:?} observed={error}",
                gap(&self.attempted).unwrap_or("cleanup"),
                self.attempted
            ));
        }
        evidence(&format!(
            "e2e_all scenario=S10.full status={status} seconds={:.3}",
            self.started.elapsed().as_secs_f64()
        ));
    }
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut row = Row::new();
    let result = verdict::indexed_timeout(
        Duration::from_secs(360),
        verdict::observe(journey(&mut row, clients)),
    )
    .await;
    row.finish(match result { Ok(result) => result, Err(_) => Err("step deadline: no server reply within 360s; need the server to complete the pending NPC/travel command".into()) });
}

fn check_closed_window(window: &wire::NpcTradeWindow) -> TestResult {
    if window.open.is_some() || !window.offers.is_empty() {
        return Err("S10 locked trade has an open shop or retained offers".into());
    }
    Ok(())
}

fn assert_shop_closed(client: &mut DevClientSession) -> TestResult {
    let session = client.session_mut();
    let snapshot = session
        .gated_snapshot(wire::STATE_DOMAIN_NPC_TRADE_WINDOW)
        .ok_or("S10 missing shop window snapshot")?;
    let details =
        session.is_selected(oteryn_protocol_oteryn::trade_details::CAPABILITY_TRADE_DETAILS_V1);
    let window = wire::decode_npc_trade_window_for(&snapshot.payload, details)
        .map_err(|error| format!("S10 invalid shop window: {error:?}"))?;
    check_closed_window(&window)
}

type Inventory = oteryn_protocol_oteryn::item_view::CharacterInventory;

fn remove_fare_coins(inventory: &mut Inventory, coins: &[u32; 3]) {
    inventory
        .entries
        .retain(|entry| !coins.contains(&entry.item_definition_ref.get()));
}

fn check_fare_delta(before: &Inventory, after: &Inventory, coins: &[u32; 3]) -> TestResult {
    let gold = |inventory: &Inventory| -> u64 {
        inventory
            .entries
            .iter()
            .map(|entry| {
                coins
                    .iter()
                    .zip([1_u64, 100, 10_000])
                    .find(|(id, _)| **id == entry.item_definition_ref.get())
                    .map_or(0, |(_, value)| value * u64::from(entry.count.get()))
            })
            .sum()
    };
    let mut unchanged_before = before.clone();
    let mut unchanged_after = after.clone();
    remove_fare_coins(&mut unchanged_before, coins);
    remove_fare_coins(&mut unchanged_after, coins);
    if gold(before).checked_sub(FARE) != Some(gold(after)) || unchanged_before != unchanged_after {
        return Err(
            "S10 paid inventory delta must burn exactly 160 gold and preserve every non-fare item"
                .into(),
        );
    }
    Ok(())
}

fn check_travel_frame_order(debit: Option<u64>, relocation: u64) -> TestResult {
    if !debit.is_some_and(|sequence| sequence < relocation) {
        return Err("S10 relocation arrived before the command's complete fare debit".into());
    }
    Ok(())
}

async fn talk(
    client: &mut DevClientSession,
    npc: oteryn_dev_client::EntityRef,
    text: &str,
    state: wire::NpcConversationState,
    expected: &str,
    observe_refusal: bool,
) -> TestResult<(Vec<String>, bool, u64)> {
    let paid = if expected == "Set the sails!" {
        let index = provisioning::item_index()?;
        Some((
            client
                .inventory()
                .ok_or("S10 missing funded inventory")?
                .clone(),
            [
                provisioning::item_reference(&index, 3031)?.get(),
                provisioning::item_reference(&index, 3035)?.get(),
                provisioning::item_reference(&index, 3043)?.get(),
            ],
        ))
    } else {
        None
    };
    client.take_events();
    let payload = wire::encode_npc_talk_intent(&wire::NpcTalkIntent {
        npc_actor: npc,
        text: text.into(),
    })
    .map_err(|error| format!("step talk-{text}: encoder refused: {error:?}"))?;
    let reply = client
        .session_mut()
        .gated_command(
            wire::CAPABILITY_NPC_SERVICE_V1,
            wire::COMMAND_TYPE_NPC_TALK_INTENT,
            &payload,
        )
        .await?;
    let disposition = wire::decode_npc_intent_result(&reply.payload)
        .map_err(|error| format!("step talk-{text}: reply decode: {error:?}"))?;
    if reply.status != CommandStatus::Accepted || disposition != wire::NpcIntentDisposition::Ok {
        return Err(format!("step talk-{text}: observed status={:?} disposition={disposition:?}; need an accepted native NPC reply", reply.status).into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    let mut inventory_changed = false;
    let mut lines = None;
    let mut spatial_changed = false;
    let mut debit_sequence = None;
    let mut relocation_seen = false;
    loop {
        for event in client.take_events() {
            match event {
                SessionEvent::NpcConversation(delta)
                    if delta.server_sequence > reply.server_sequence =>
                {
                    check_dialogue(&delta.value, npc, state, expected)?;
                    lines = Some(delta.value.lines);
                }
                SessionEvent::Inventory(delta) => {
                    inventory_changed = true;
                    if let Some((before, coins)) = &paid {
                        if debit_sequence.is_some()
                            || delta.server_sequence <= reply.server_sequence
                        {
                            return Err(
                                "S10 observed a split or unbound fare inventory update".into()
                            );
                        }
                        check_fare_delta(before, &delta.value, coins)?;
                        debit_sequence = Some(delta.server_sequence);
                    }
                }
                SessionEvent::WorldSpatial(delta) => {
                    spatial_changed = true;
                    if paid.is_some() {
                        check_travel_frame_order(debit_sequence, delta.server_sequence)?;
                        if relocation_seen || delta.value.actor_position != ARRIVAL {
                            return Err("S10 observed a split or unexpected paid relocation".into());
                        }
                        relocation_seen = true;
                    }
                }
                SessionEvent::NpcTradeWindow(delta)
                    if delta.server_sequence > reply.server_sequence
                        && (delta.value.open.is_some() || !delta.value.offers.is_empty()) =>
                {
                    return Err(format!(
                        "step talk-{text}: unexpected shop window {:?}",
                        delta.value.open
                    )
                    .into());
                }
                _ => {}
            }
        }
        if observe_refusal && (inventory_changed || spatial_changed) {
            return Err(format!("step talk-{text}: refusal mutated inventory or position").into());
        }
        if lines.is_some()
            && (paid.is_none() || relocation_seen)
            && (!observe_refusal || tokio::time::Instant::now() >= deadline)
        {
            return Ok((
                lines.take().unwrap_or_default(),
                inventory_changed,
                reply.command_id,
            ));
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("step talk-{text}: accepted at sequence {} but conversation delta timed out; need STATE_DOMAIN_NPC_CONVERSATION", reply.server_sequence).into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
    }
}

fn check_dialogue(
    actual: &wire::NpcConversation,
    npc: oteryn_dev_client::EntityRef,
    state: wire::NpcConversationState,
    expected: &str,
) -> TestResult {
    if actual.open != Some((npc, state)) || actual.lines != [expected] {
        return Err(format!(
            "wrong NPC dialogue: expected actor={npc:?} state={state:?} line={expected:?}, observed={actual:?}",
        ).into());
    }
    Ok(())
}

fn actor_at(
    client: &DevClientSession,
    npc: &oteryn_world_bundle::npc::Npc,
) -> Option<oteryn_dev_client::EntityRef> {
    client
        .world_entities()?
        .iter()
        .find(|entry| {
            entry.kind == EntityKind::Npc
                && npc.placements.iter().any(|p| {
                    let distance = entry
                        .position
                        .x
                        .abs_diff(i32::from(p.x))
                        .max(entry.position.y.abs_diff(i32::from(p.y)));
                    entry.position.floor == -i16::from(p.floor)
                        && if npc.key == "oteryn:npc.rashid" {
                            distance <= 3
                                && entry
                                    .display_name
                                    .as_ref()
                                    .and_then(|name| name.as_str().ok())
                                    == Some("Rashid")
                        } else {
                            distance == 0
                        }
                })
        })
        .map(|entry| entry.entity)
}

pub(super) async fn walk_exact(
    client: &mut DevClientSession,
    world: &BundleWorld,
    path: &[StepDirection],
) -> TestResult {
    let mut path = VecDeque::from(path.to_vec());
    let mut detours = 0;
    while let Some(direction) = path.pop_front() {
        let before = client.world_spatial().actor_position;
        let expected = destination(world, tile(before)?, direction)
            .ok_or("S10 walk: planned step has no authored landing")?;
        let outcome = client.step(direction).await?;
        if outcome.disposition == StepDisposition::Blocked
            && client.world_spatial().actor_position == before
        {
            let occupant = client
                .world_entities()
                .and_then(|entities| {
                    entities
                        .iter()
                        .find(|entry| {
                            matches!(
                                entry.kind,
                                EntityKind::Creature | EntityKind::Npc | EntityKind::Player
                            ) && tile(entry.position).ok() == Some(expected)
                        })
                        .map(|entry| entry.entity)
                })
                .ok_or_else(|| {
                    format!("S10 walk: BLOCKED-SERVER no occupant at {expected:?}: {outcome:?}")
                })?;
            evidence(&format!(
                "S10_WALK blocked={expected:?} occupant={occupant:?} first={outcome:?}"
            ));
            if detours == 8 {
                return Err("S10 walk: verified occupant detour budget exhausted".into());
            }
            detours += 1;
            client.service_liveness(Duration::from_millis(100)).await?;
            let entities = client
                .world_entities()
                .ok_or("S10 walk: missing entity state")?;
            let position = entities
                .get(&occupant)
                .map(|entry| tile(entry.position))
                .transpose()?;
            evidence(&format!(
                "S10_WALK occupant={occupant:?} position={position:?} detour={detours}"
            ));
            if position != Some(expected) {
                path.push_front(direction);
                continue;
            }
            let occupied_tiles: std::collections::BTreeSet<_> = entities
                .iter()
                .filter(|entry| {
                    matches!(
                        entry.kind,
                        EntityKind::Creature | EntityKind::Npc | EntityKind::Player
                    )
                })
                .filter_map(|entry| tile(entry.position).ok())
                .collect();
            let origin = tile(before)?;
            let detour = route_around_occupant(
                origin,
                origin,
                expected,
                &path,
                |at| !occupied_tiles.contains(&at),
                |at, direction| destination(world, at, direction),
            )
            .ok_or_else(|| {
                format!("S10 walk: no route around {occupant:?} at {expected:?} to the same goal")
            })?;
            path = detour.into();
            continue;
        }
        let after = client.world_spatial().actor_position;
        if outcome.disposition != StepDisposition::Moved
            || outcome.world_spatial_delta.is_none()
            || after == before
            || tile(after)? != expected
        {
            return Err(format!("S10 walk: direction={direction:?} from={before:?} expected={expected:?} actual={after:?} outcome={outcome:?}").into());
        }
        verdict::Harness::global().progress("s10-walk");
        if outcome.step_wait_ms != 0 {
            client
                .service_liveness(Duration::from_millis(u64::from(outcome.step_wait_ms)))
                .await?;
        }
        client.take_events();
    }
    Ok(())
}

async fn approach(
    client: &mut DevClientSession,
    world: &crate::map::boot::BundleWorld,
    npc: &oteryn_world_bundle::npc::Npc,
) -> TestResult<oteryn_dev_client::EntityRef> {
    let from = tile(client.world_spatial().actor_position)?;
    board_thais_ship(client, world, from).await?;
    let path = walking_approach(world, tile(client.world_spatial().actor_position)?, npc)
        .ok_or("step approach: Captain Bluebear unreachable from the Thais dock ladder")?;
    walk_exact(client, world, &path).await?;
    actor_at(client, npc).ok_or_else(|| {
        format!(
            "step approach-{}: walked to authored placement but no NPC entity delta was served",
            npc.key
        )
        .into()
    })
}

fn walking_approach(
    world: &BundleWorld,
    from: TilePos,
    npc: &oteryn_world_bundle::npc::Npc,
) -> Option<Vec<StepDirection>> {
    route(world, from, |at| {
        npc.placements
            .iter()
            .any(|p| p.floor == at.floor && at.x.abs_diff(p.x).max(at.y.abs_diff(p.y)) <= 3)
    })
}

fn dock_ladder(world: &BundleWorld, from: TilePos) -> Option<(Vec<StepDirection>, u8)> {
    let ladder = THAIS_DOCK_LADDER;
    let ground = world.base().tile(ladder.x, ladder.y, ladder.floor)?;
    let ordinal = ground
        .depths()
        .iter()
        .filter(|depth| **depth == 0)
        .enumerate()
        .filter_map(|(ordinal, _)| u8::try_from(ordinal).ok())
        .find(|ordinal| ground.appearance(*ordinal) == Some(THAIS_DOCK_LADDER_APPEARANCE))?;
    let path = route(world, from, |at| {
        at.floor == ladder.floor && at.x.abs_diff(ladder.x).max(at.y.abs_diff(ladder.y)) <= 1
    })?;
    Some((path, ordinal))
}

async fn board_thais_ship(
    client: &mut DevClientSession,
    world: &BundleWorld,
    from: TilePos,
) -> TestResult {
    use oteryn_protocol_oteryn::world_object::UseDisposition;
    let ladder = THAIS_DOCK_LADDER;
    let (path, ordinal) =
        dock_ladder(world, from).ok_or("step=dock-ladder need=reachable-authored-Thais-ladder")?;
    walk_exact(client, world, &path).await?;
    let key = crate::map::view::placement_key(ladder, ordinal)
        .ok_or("step=dock-ladder need=placement-key")?;
    let mut placement = world.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let used = client.use_object(&placement, 0).await?;
    if used.status != CommandStatus::Accepted || used.disposition != UseDisposition::Committed {
        return Err(format!("step=dock-ladder need=committed-USE observed={used:?}").into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let landed = tile(client.world_spatial().actor_position)?;
        if landed == THAIS_DOCK_LANDING {
            evidence(&format!(
                "S10_CHECK step=dock-ladder status=PASS landing={landed:?}"
            ));
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "step=dock-ladder need=served-upstairs-landing observed={landed:?}"
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
    }
}

async fn approach_rashid(
    client: &mut DevClientSession,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
) -> TestResult<oteryn_dev_client::EntityRef> {
    let expected = WEDNESDAY_RASHID;
    let mut npc = npcs
        .npcs
        .iter()
        .find(|npc| npc.key == "oteryn:npc.rashid")
        .cloned()
        .ok_or("step=rashid-gate need=authored-Rashid-placement")?;
    npc.placements.retain(|p| (p.x, p.y, p.floor) == expected);
    if npc.placements.len() != 1 {
        return Err(format!(
            "step=rashid-gate need=unique-{}-placement-{expected:?}",
            "Wednesday"
        )
        .into());
    }
    let (x, y, floor) = expected;
    let from = tile(client.world_spatial().actor_position)?;
    // Search the connected tiles of the bounded compiled bundle for inter-town travel.
    let path = find_route(
        from,
        |at| at.floor == floor && at.x.abs_diff(x).max(at.y.abs_diff(y)) <= 3,
        |at, direction| destination(world, at, direction),
    )
    .map_err(|_| {
        format!(
            "step=rashid-gate need=connected-walking-route-to-{}-Rashid-{expected:?}",
            "Wednesday"
        )
    })?;
    // Keep a blocked step's detour goal inside the local route window.
    for segment in path.chunks(64) {
        walk_exact(client, world, segment).await?;
    }
    for _ in 0..8 {
        if !is_wednesday()? {
            return Err("step=rashid-gate observed=weekday-changed-on-route".into());
        }
        let actor = actor_at(client, &npc)
            .ok_or("step=rashid-gate need=live-Rashid-at-weekday-placement")?;
        let visible = client
            .world_entities()
            .ok_or("step=rashid-gate need=live-entities")?;
        if visible
            .iter()
            .filter(|entry| {
                entry.kind == EntityKind::Npc
                    && entry
                        .display_name
                        .as_ref()
                        .and_then(|name| name.as_str().ok())
                        == Some("Rashid")
            })
            .count()
            != 1
        {
            return Err("step=rashid-gate need=exactly-one-live-visible-Rashid".into());
        }
        let live = tile(
            visible
                .get(&actor)
                .ok_or("step=rashid-gate need=live-Rashid-position")?
                .position,
        )?;
        let here = tile(client.world_spatial().actor_position)?;
        if in_talk_range(here, live) {
            return Ok(actor);
        }
        let path = route(world, here, |at| in_talk_range(at, live))
            .ok_or("step=rashid-gate need=route-to-live-Rashid-talk-range")?;
        walk_exact(client, world, &path).await?;
    }
    Err("step=rashid-gate need=Rashid-to-remain-in-talk-range".into())
}

fn in_talk_range(player: TilePos, npc: TilePos) -> bool {
    player.floor == npc.floor
        && u32::from(player.x.abs_diff(npc.x).max(player.y.abs_diff(npc.y)))
            <= oteryn_protocol_oteryn::npc_service::TALK_RANGE_TILES
}

fn inventory_contents(
    client: &DevClientSession,
) -> TestResult<oteryn_protocol_oteryn::item_view::CharacterInventory> {
    let mut inventory = client
        .inventory()
        .ok_or("refusal inventory missing")?
        .clone();
    // Wire handles are scoped to the admission, so compare contents and slots.
    for entry in inventory
        .main_backpack
        .iter_mut()
        .chain(&mut inventory.entries)
    {
        entry.handle = std::num::NonZeroU64::MIN;
    }
    for equipped in &mut inventory.equipment {
        equipped.item.handle = std::num::NonZeroU64::MIN;
    }
    Ok(inventory)
}

fn carried_gold(client: &DevClientSession) -> TestResult<u64> {
    let index = provisioning::item_index()?;
    let coins = [
        (provisioning::item_reference(&index, 3031)?, 1_u64),
        (provisioning::item_reference(&index, 3035)?, 100),
        (provisioning::item_reference(&index, 3043)?, 10_000),
    ];
    Ok(client
        .inventory()
        .ok_or("step inventory: inventory state absent")?
        .entries
        .iter()
        .map(|entry| {
            coins
                .iter()
                .find(|(key, _)| key == &entry.item_definition_ref)
                .map_or(0, |(_, value)| u64::from(entry.count.get()) * value)
        })
        .sum())
}

fn is_wednesday() -> TestResult<bool> {
    let now =
        crate::world_clock::now_utc_ms().ok_or("step rashid-gate: World clock unavailable")?;
    // 1970-01-07 was the first Wednesday after the Unix epoch.
    Ok(now / 86_400_000 % 7 == 6)
}

fn check_weekday_actors(actual: &str, expected: &str) -> TestResult {
    if actual != expected {
        return Err(format!("S10 expected one Rashid at {expected}, observed {actual:?}").into());
    }
    Ok(())
}

async fn verify_weekday_departure(
    client: &mut DevClientSession,
    actor: oteryn_dev_client::EntityRef,
) -> TestResult {
    let path = std::path::PathBuf::from(required("OTERYN_QUALIFICATION_CLOCK_FILE")?);
    let original = std::fs::read_to_string(&path)?;
    let now = crate::world_clock::now_utc_ms().ok_or("S10 missing world clock")?;
    let day = now / 86_400_000;
    let boundary = (day + 1) * 86_400_000;
    let offset = original.trim().parse::<i64>()?;
    let before_boundary = offset
        .checked_add(i64::try_from(boundary - now)?)
        .and_then(|ms| ms.checked_sub(2_000))
        .ok_or("weekday clock offset overflow")?;
    let log = required("NODE_BOOT_CAST_EVIDENCE_LOG")?;
    let initial = std::fs::read_to_string(&log)?;
    let wednesday_prefix = format!("S10_WEEKDAY_RUNTIME day={day} actors=");
    let boot_actors = initial
        .lines()
        .find_map(|line| line.strip_prefix(&wednesday_prefix))
        .ok_or("S10 missing Wednesday runtime population evidence")?;
    check_weekday_actors(boot_actors, "32577,32753,7")?;
    let thursday_prefix = format!("S10_WEEKDAY_RUNTIME day={} actors=", day + 1);
    let temporary = path.with_extension("s10-next");
    let set_offset = |offset: &str| -> TestResult {
        std::fs::write(&temporary, offset)?;
        std::fs::rename(&temporary, &path)?;
        Ok(())
    };
    set_offset(&before_boundary.to_string())?;
    let observed: TestResult = async {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
        loop {
            client.service_liveness(Duration::from_millis(25)).await?;
            let visible = client
                .world_entities()
                .ok_or("weekday entity view missing")?;
            if visible.get(&actor).is_none()
                && !visible.iter().any(|entry| {
                    entry.kind == EntityKind::Npc
                        && entry
                            .display_name
                            .as_ref()
                            .and_then(|name| name.as_str().ok())
                            == Some("Rashid")
                })
            {
                let current = std::fs::read_to_string(&log)?;
                if let Some(actors) = current.get(initial.len()..)
                    .and_then(|new| new.lines().find_map(|line| line.strip_prefix(&thursday_prefix)))
                {
                    check_weekday_actors(actors, "33066,32879,6")?;
                    return Ok(());
                }
            }
            if tokio::time::Instant::now() >= deadline {
                return Err("weekday transition did not prove both Wednesday retirement and Thursday arrival".into());
            }
        }
    }
    .await;
    set_offset(&original)?;
    observed
}

fn check_paid_admission(position: ActorPosition, gold: u64, funded_gold: u64) -> TestResult {
    let expected_gold = funded_gold
        .checked_sub(FARE)
        .ok_or("fare exceeds funding")?;
    if position != ARRIVAL || gold != expected_gold {
        return Err(format!("step fresh-admission: durable state mismatch position={position:?}/{ARRIVAL:?} gold={gold}/{expected_gold}").into());
    }
    Ok(())
}

async fn check_paid_receipt(
    clients: &SeamClients<'_>,
    client: &DevClientSession,
    command: u64,
) -> TestResult {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let session = client.join_snapshot().game_session_id;
    let same_transaction: bool = sqlx::query_scalar(
        "SELECT receipt.created_xact_id = burn.created_xact_id
             AND burn.cause_occurrence_id = receipt.occurrence_id
             AND burn.character_id = receipt.character_id
             AND burn.fee_gold_units = receipt.fare_gold_units
         FROM game_newhaven_travel_receipts receipt
         JOIN game_item_fee_burns burn ON burn.transaction_id = receipt.fee_transaction_id
         WHERE receipt.character_id = encode($1, 'hex')::uuid
           AND receipt.game_session_id = encode($2, 'hex')::uuid
           AND receipt.command_id = $3::text::numeric
           AND receipt.fare_gold_units = 160",
    )
    .bind(clients.characters[0].as_slice())
    .bind(session.as_bytes().as_slice())
    .bind(command.to_string())
    .fetch_one(&mut db)
    .await?;
    if !same_transaction {
        return Err("S10 paid command receipt and fare burn committed separately".into());
    }
    Ok(())
}

async fn journey(row: &mut Row, clients: &SeamClients<'_>) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let dedicated = character_prep::dedicated_character(clients, "NODE_BOOT_Q_S10_ACCOUNT").await?;
    let clients = &dedicated.clients(clients);
    character_prep::declare_seeded("S10.full", "Premium and fare only", "exercise paid travel");
    let mut client = connect_character(clients, 0xf8, 0).await?;
    if !is_wednesday()? {
        return Err("step travel-plan: expected Wednesday UTC".into());
    }
    use wire::NpcConversationState::{Confirming, Open};
    let npc = metadata
        .npcs
        .npcs
        .iter()
        .find(|npc| npc.key == BLUEBEAR)
        .ok_or("step travel-plan: Captain Bluebear missing")?;
    let (key, keyword, fare, arrival) = (BLUEBEAR, "port hope", FARE, ARRIVAL);
    let actor = approach(&mut client, world, npc).await?;
    character_prep::grant_premium(&client).await?;
    evidence("S10_FIXTURE premium=current grants=1");
    talk(&mut client, actor, "hi", Open, BLUEBEAR_GREETING, false).await?;
    let (quote, _, _) = talk(
        &mut client,
        actor,
        keyword,
        Confirming,
        PORT_HOPE_QUOTE,
        false,
    )
    .await?;
    row.step("quote", &quote);
    let before_position = client.world_spatial().actor_position;
    let before_gold = carried_gold(&client)?;
    let before_inventory = inventory_contents(&client)?;
    if before_gold >= fare {
        return Err(format!(
            "step refusal: expected below-fare pre-state, observed {before_gold} >= {fare}"
        )
        .into());
    }
    let (refusal, inventory, _) = talk(
        &mut client,
        actor,
        "yes",
        Open,
        "You don't have enough money.",
        true,
    )
    .await?;
    if refusal != ["You don't have enough money."]
        || inventory
        || carried_gold(&client)? != before_gold
        || client.world_spatial().actor_position != before_position
    {
        return Err(format!("step refusal: observed reply={refusal:?} inventory_delta={inventory} position={:?}; need insufficient-funds refusal without mutation", client.world_spatial().actor_position).into());
    }
    if client.session_mut().logout().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("step refusal: logout refused".into());
    }
    drop(client);
    let mut client = connect_character(clients, 0xf7, 0).await?;
    if inventory_contents(&client)? != before_inventory
        || carried_gold(&client)? != before_gold
        || client.world_spatial().actor_position != before_position
    {
        return Err("step refusal: late mutation persisted across relog".into());
    }
    row.step("refusal", &refusal);
    character_prep::grant_item(&client, 3035, 2).await?;
    if client.session_mut().logout().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("step fare-input: logout refused".into());
    }
    drop(client);
    let mut client = connect_character(clients, 0xfa, 0).await?;
    let funded_gold = carried_gold(&client)?;
    if funded_gold != before_gold + 200 || client.world_spatial().actor_position != before_position
    {
        return Err(format!("step fare-input: expected {} gold at {before_position:?}, observed {funded_gold} at {:?}", before_gold + 200, client.world_spatial().actor_position).into());
    }
    let actor = actor_at(&client, npc).ok_or("step fare-input: Captain Bluebear not visible")?;
    let departure = client.world_spatial().actor_position;
    if departure == arrival {
        return Err("step travel: departure already equals arrival".into());
    }
    row.step("return-to-captain", (key, departure, funded_gold));
    talk(&mut client, actor, "hi", Open, BLUEBEAR_GREETING, false).await?;
    talk(
        &mut client,
        actor,
        keyword,
        Confirming,
        PORT_HOPE_QUOTE,
        false,
    )
    .await?;
    let (travelled, inventory_changed, paid_command) =
        talk(&mut client, actor, "yes", Open, "Set the sails!", false).await?;
    check_paid_receipt(clients, &client, paid_command).await?;
    if !inventory_changed
        || client.world_spatial().actor_position != arrival
        || carried_gold(&client)? + fare != funded_gold
    {
        return Err(format!("step travel: observed reply={travelled:?} position={:?} carried_gold={}; need authored arrival {arrival:?} and atomic fare burn", client.world_spatial().actor_position, carried_gold(&client)?).into());
    }
    row.step("travel", &travelled);
    let saved_gold = funded_gold
        .checked_sub(fare)
        .ok_or("fare exceeds funding")?;
    if client.session_mut().logout().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("step fresh-admission: logout refused".into());
    }
    drop(client);
    let mut fresh = connect_character(clients, 0xf9, 0).await?;
    check_paid_admission(
        fresh.world_spatial().actor_position,
        carried_gold(&fresh)?,
        funded_gold,
    )?;
    row.step("fresh-admission", (arrival, saved_gold));
    let wednesday_actor = approach_rashid(&mut fresh, world, &metadata.npcs).await?;
    verify_weekday_departure(&mut fresh, wednesday_actor).await?;
    row.step("weekday-rotation", wednesday_actor);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    while fresh.world_entities().is_none_or(|entities| {
        !entities.iter().any(|entry| {
            entry.kind == EntityKind::Npc
                && entry
                    .display_name
                    .as_ref()
                    .and_then(|name| name.as_str().ok())
                    == Some("Rashid")
        })
    }) {
        if tokio::time::Instant::now() >= deadline {
            return Err("Rashid did not return after restoring the Wednesday clock".into());
        }
        fresh.service_liveness(Duration::from_millis(25)).await?;
    }
    let fresh_rashid = approach_rashid(&mut fresh, world, &metadata.npcs).await?;
    talk(
        &mut fresh,
        fresh_rashid,
        "hi",
        Open,
        GLOBAL_RASHID_GREETING,
        false,
    )
    .await?;
    assert_shop_closed(&mut fresh)?;
    let (refusal, _, _) = talk(
        &mut fresh,
        fresh_rashid,
        "trade",
        Open,
        GLOBAL_RASHID_REFUSAL,
        true,
    )
    .await?;
    assert_shop_closed(&mut fresh)?;
    row.step("rashid-refusal", refusal);
    Err(format!("step rashid-gate: live Travelling Trader completion required before asserting {GLOBAL_RASHID_TRADE:?}").into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paid_inventory_rejects_nonfare_mutation_at_the_correct_balance() -> TestResult {
        use oteryn_protocol_oteryn::item_view::ItemEntry;
        use std::num::{NonZeroU32, NonZeroU64};
        let stack = |id, count| -> TestResult<ItemEntry> {
            Ok(ItemEntry {
                handle: NonZeroU64::MIN,
                item_definition_ref: NonZeroU32::new(id).ok_or("test item")?,
                count: NonZeroU32::new(count).ok_or("test count")?,
                appearance_id: 0,
                sub_type: 0,
            })
        };
        let before = Inventory {
            entries: vec![stack(1, 250)?, stack(4, 2)?],
            ..Default::default()
        };
        let mut after = Inventory {
            entries: vec![stack(1, 90)?, stack(4, 2)?],
            ..Default::default()
        };
        assert!(check_fare_delta(&before, &after, &[1, 2, 3]).is_ok());
        after.entries[1] = stack(4, 1)?;
        assert!(check_fare_delta(&before, &after, &[1, 2, 3]).is_err());
        Ok(())
    }

    #[test]
    fn thursday_requires_exactly_one_actor_at_aritos_tavern() {
        assert!(check_weekday_actors("33066,32879,6", "33066,32879,6").is_ok());
        assert!(check_weekday_actors("", "33066,32879,6").is_err());
        assert!(check_weekday_actors("33067,32879,6", "33066,32879,6").is_err());
        assert!(check_weekday_actors("33066,32879,6;32577,32753,7", "33066,32879,6").is_err());
    }

    #[test]
    fn paid_frames_reject_relocation_before_complete_debit() {
        assert!(check_travel_frame_order(Some(10), 11).is_ok());
        assert!(check_travel_frame_order(None, 11).is_err());
        assert!(check_travel_frame_order(Some(12), 11).is_err());
        assert!(check_travel_frame_order(Some(11), 11).is_err());
    }

    #[test]
    fn locked_trade_rejects_a_retained_window_without_a_new_delta() {
        let mut window = wire::NpcTradeWindow::default();
        assert!(check_closed_window(&window).is_ok());
        let actor = oteryn_dev_client::EntityRef {
            identity: [1; 16],
            generation: 1,
        };
        window.open = Some((actor, 1));
        assert!(check_closed_window(&window).is_err());
    }

    #[test]
    fn paid_relog_rejects_a_refund_or_a_later_position() {
        assert!(check_paid_admission(ARRIVAL, 90, 250).is_ok());
        assert!(check_paid_admission(ARRIVAL, 250, 250).is_err());
        assert!(
            check_paid_admission(
                ActorPosition {
                    x: ARRIVAL.x + 1,
                    ..ARRIVAL
                },
                90,
                250
            )
            .is_err()
        );
    }

    #[test]
    fn exact_quote_rejects_wrong_actor_state_and_1600_gold() {
        use wire::NpcConversationState::{Confirming, Open};
        let actor = oteryn_dev_client::EntityRef {
            identity: [1; 16],
            generation: 1,
        };
        let other = oteryn_dev_client::EntityRef {
            identity: [2; 16],
            generation: 1,
        };
        let mut delta = wire::NpcConversation {
            open: Some((actor, Confirming)),
            lines: vec![PORT_HOPE_QUOTE.into()],
        };
        assert!(check_dialogue(&delta, actor, Confirming, PORT_HOPE_QUOTE).is_ok());
        assert!(check_dialogue(&delta, other, Confirming, PORT_HOPE_QUOTE).is_err());
        assert!(check_dialogue(&delta, actor, Open, PORT_HOPE_QUOTE).is_err());
        delta.lines = vec![PORT_HOPE_QUOTE.replace("160", "1600")];
        assert!(check_dialogue(&delta, actor, Confirming, PORT_HOPE_QUOTE).is_err());
        delta.lines = vec![RASHID_TRADE_REPLY.into()];
        assert!(check_dialogue(&delta, actor, Confirming, GLOBAL_RASHID_TRADE).is_err());
    }

    #[test]
    fn funded_travel_requires_return_to_the_npc() {
        assert_eq!(gap(&["quote", "refusal"]), Some("return-to-captain"));
        assert_eq!(gap(ACTIONS), None);
    }
}

#[test]
fn npc_wander_requires_range_to_the_live_actor() {
    let player = TilePos {
        x: 100,
        y: 100,
        floor: -7,
    };
    let authored = TilePos { x: 103, ..player };
    let wandered = TilePos { x: 106, ..player };
    assert!(in_talk_range(player, authored));
    assert!(!in_talk_range(player, wandered));
    assert!(in_talk_range(TilePos { x: 102, ..player }, wandered));
    assert!(!in_talk_range(
        TilePos {
            floor: -6,
            ..wandered
        },
        wandered
    ));
}
