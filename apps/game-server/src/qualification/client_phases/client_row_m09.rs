//! Client replay capture M09 — fishing and skinning/gathering yield actions.
//!
//! Concrete player scenario derived from the M09 matrix/re-audit row and the shared
//! inventory-delta seam used by fishing and skinning/gathering yields:
//! 1. Admit the node-boot Character and BUY a fishing rod (3483) and worms (3492).
//! 2. Walk beside authored water and send one native USE-WITH and require `Committed`; assert one worm
//!    consumed, one fish (3578) minted, and the rod retained, then capture the applied payload.
//! 3. Require zero remaining bait and assert USE-WITH returns `NothingToUse` without changing fish or rod
//!    custody. The full M09 journey separately covers the skinning producer of this same payload.
use super::full_row_m09::walk;
use super::*;
use oteryn_dev_client::{DevClientSession, ItemEntry};
use oteryn_protocol_oteryn::world_map::{MapOrigin, MapViewHeader};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, WorldObjectTarget, decode_use_result,
};
use std::collections::BTreeSet;
use std::fs;
use std::num::NonZeroU32;

const ACTIONS: &[&str] = &[
    "player-acquired-rod-and-bait",
    "fishing-replies-and-deltas",
    "no-bait-refusal",
    "fresh-admission-durable-custody",
];

struct Row {
    passed: BTreeSet<&'static str>,
    started: std::time::Instant,
}

impl Row {
    fn new() -> Self {
        Self {
            passed: BTreeSet::new(),
            started: std::time::Instant::now(),
        }
    }
    fn pass(&mut self, action: &'static str, observed: impl std::fmt::Debug) {
        if ACTIONS.contains(&action) && self.passed.insert(action) {
            evidence(&format!("M09_CHECK {action} PASS observed={observed:?}"));
        }
    }
    fn finish(self, result: TestResult) {
        for action in ACTIONS {
            if !self.passed.contains(action) {
                evidence(&format!("M09_CHECK {action} FAIL assertion-not-completed"));
            }
        }
        if let Err(error) = &result {
            evidence(&format!("M09_GAP {error}"));
        }
        evidence(&format!(
            "e2e_all scenario=M09.client status={} seconds={:.3}",
            if result.is_ok() && ACTIONS.iter().all(|a| self.passed.contains(a)) {
                "CAPTURED"
            } else {
                "FAIL"
            },
            self.started.elapsed().as_secs_f64()
        ));
    }
}

#[derive(Clone, Copy, Debug)]
struct MapObject {
    at: TilePos,
    ordinal: u8,
    appearance: u16,
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut row = Row::new();
    let result = verdict::indexed_timeout(Duration::from_secs(600), journey(&mut row, clients))
        .await
        .unwrap_or_else(|_| {
            Err("step deadline: M09 journey exceeded 600s; last server reply unavailable".into())
        });
    row.finish(result);
}

fn reference(
    index: &crate::content::item_ref::ItemDefinitionIndex,
    id: u32,
) -> TestResult<NonZeroU32> {
    provisioning::item_reference(index, id)
}

fn units(client: &DevClientSession, wanted: NonZeroU32) -> u64 {
    client.inventory().map_or(0, |inventory| {
        inventory
            .entries
            .iter()
            .chain(inventory.main_backpack.iter())
            .chain(inventory.equipment.iter().map(|entry| &entry.item))
            .filter(|entry| entry.item_definition_ref == wanted)
            .map(|entry| u64::from(entry.count.get()))
            .sum()
    })
}

fn carried(client: &DevClientSession, wanted: NonZeroU32) -> Option<ItemEntry> {
    client
        .inventory()?
        .entries
        .iter()
        .find(|entry| entry.item_definition_ref == wanted)
        .copied()
}

async fn settle(client: &mut DevClientSession) -> TestResult {
    client.service_liveness(Duration::from_millis(50)).await?;
    client.take_events();
    Ok(())
}

fn objects(bytes: &[u8]) -> TestResult<Vec<MapObject>> {
    let mut found = Vec::new();
    oteryn_world_bundle::bundle::visit(bytes, |manifest, sector| {
        for tile in sector.tiles {
            for (ordinal, item) in tile.items.iter().filter(|item| item.depth == 0).enumerate() {
                if let Some(appearance) =
                    crate::map::palette_appearance(&manifest.palette[item.palette as usize].key)
                {
                    found.push(MapObject {
                        at: TilePos {
                            x: tile.x,
                            y: tile.y,
                            floor: sector.floor,
                        },
                        ordinal: u8::try_from(ordinal)
                            .map_err(|_| oteryn_world_bundle::Error::Limit("M09 ordinal".into()))?,
                        appearance,
                    });
                }
            }
        }
        Ok(())
    })?;
    found.sort_by_key(|object| (object.at, object.ordinal));
    Ok(found)
}

fn target(world: &BundleWorld, object: MapObject) -> TestResult<WorldObjectTarget> {
    let key =
        crate::map::view::placement_key(object.at, object.ordinal).ok_or("M09 placement key")?;
    let mut placement = world.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    Ok(WorldObjectTarget {
        placement,
        expected_revision: 0,
    })
}

async fn use_on(
    client: &mut DevClientSession,
    source: oteryn_protocol_oteryn::item_view::ItemHandle,
    target: MapUseTarget,
) -> TestResult<(CommandStatus, UseDisposition)> {
    use oteryn_dev_client::client_runtime::{item_use, world_interaction::Target};
    let target = match target {
        MapUseTarget::Object(object) => Target::Object(object),
        MapUseTarget::Item(item) => Target::Item(item),
    };
    let payload = item_use::use_with_payload(source, &target)?;
    let reply = client.session_mut().world_context_use(&payload).await?;
    evidence(&format!(
        "M09_USE command_id={} server_sequence={} status={:?}",
        reply.command_id, reply.server_sequence, reply.status,
    ));
    let disposition = decode_use_result(&reply.payload)
        .map_err(|error| format!("M09 USE-WITH reply status={:?}: {error:?}", reply.status))?;
    Ok((reply.status, disposition))
}

async fn buy(
    client: &mut DevClientSession,
    world: &BundleWorld,
    index: &crate::content::item_ref::ItemDefinitionIndex,
    key: &str,
    count: u32,
) -> TestResult<(NonZeroU32, u64)> {
    use oteryn_dev_client::client_runtime::npc_shop as shop;
    use oteryn_protocol_oteryn::npc_service as npc;
    let revision = index
        .revision(key)
        .ok_or_else(|| format!("step 1 content definition absent: {key}"))?;
    let wanted = index
        .definition_ref("Item", key, revision)
        .ok_or("step 1 definition reference absent")?;
    if units(client, wanted) != 0 {
        return Err(format!(
            "step 1 BUY {key} was not run: observed existing inventory count={}",
            units(client, wanted)
        )
        .into());
    }
    const VENDOR: &str = "gorn";
    let name = VENDOR;
    let metadata = oteryn_world_bundle::bundle::visit(
        &fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?,
        |_, _| Ok(()),
    )?;
    let vendor = metadata
        .npcs
        .npcs
        .iter()
        .find(|npc| npc.key == "oteryn:npc.gorn")
        .ok_or("M09 pinned vendor Gorn absent from bundle")?;
    let path = route(world, tile(client.world_spatial().actor_position)?, |at| {
        vendor
            .placements
            .iter()
            .any(|p| p.floor == at.floor && p.x.abs_diff(at.x).max(p.y.abs_diff(at.y)) <= 3)
    })
    .ok_or("M09 pinned vendor Gorn unreachable")?;
    {
        walk(client, world, &path).await?;
        let actor = client
            .world_entities()
            .and_then(|entities| {
                entities.iter().find(|entry| {
                    entry.kind == oteryn_dev_client::EntityKind::Npc
                        && entry
                            .display_name
                            .as_ref()
                            .and_then(|value| value.as_str().ok())
                            .is_some_and(|value| full_row_m09::vendor_name_matches(value, name))
                        && vendor.placements.iter().any(|p| {
                            entry.position
                                == ActorPosition {
                                    x: i32::from(p.x),
                                    y: i32::from(p.y),
                                    floor: -i16::from(p.floor),
                                }
                        })
                })
            })
            .map(|entry| entry.entity)
            .ok_or("step 1 vendor actor missing after walk")?;
        for text in ["hi", "trade"] {
            let reply = shop::talk(
                client.session_mut(),
                &npc::NpcTalkIntent {
                    npc_actor: actor,
                    text: text.into(),
                },
            )
            .await?;
            if reply != npc::NpcIntentDisposition::Ok {
                return Err(format!("step 1 NPC {name} {text} reply={reply:?}").into());
            }
            let domain = if text == "hi" {
                npc::STATE_DOMAIN_NPC_CONVERSATION
            } else {
                npc::STATE_DOMAIN_NPC_TRADE_WINDOW
            };
            let delta = client.session_mut().read_gated_delta(domain, 1).await?;
            if text == "hi" {
                if npc::decode_npc_conversation(&delta.payload)
                    .map_err(|e| format!("step 1 dialogue frame: {e:?}"))?
                    .open
                    .is_none_or(|(reported, _)| reported != actor)
                {
                    return Err("step 1 greeting delta did not open dialogue".into());
                }
                continue;
            }
            let window = npc::decode_npc_trade_window(&delta.payload)
                .map_err(|e| format!("step 1 trade frame: {e:?}"))?;
            if window.open.is_none_or(|(reported, _)| reported != actor) {
                return Err("step 1 trade window has the wrong vendor identity".into());
            }
            let (offer_index, offer) = window
                .offers
                .iter()
                .enumerate()
                .find(|(_, offer)| {
                    offer.side == npc::NpcTradeSide::Buy
                        && offer.item_definition_ref == wanted.get()
                })
                .ok_or("step 1 BUY offer absent")?;
            // TibiaWiki (Fandom), Fishing Rod and Worm item pages, July 2025 revisions.
            let expected_unit_price = match key {
                "oteryn:item.tibia.i3483" => 150,
                "oteryn:item.tibia.i3492" => 1,
                _ => return Err(format!("step 1 BUY has no Global price for {key}").into()),
            };
            if offer.unit_price != expected_unit_price || offer.count != 1 {
                return Err(
                    format!("step 1 BUY offer does not match Global: {key} {offer:?}").into(),
                );
            }
            let quantity = count;
            let before = units(client, wanted);
            if key == "oteryn:item.tibia.i3483" {
                client.session_mut().begin_qualification_capture();
            }
            let gold = full_e2ef7::player_gold(client).await?;
            let command_id = client.session_mut().next_command_id();
            let reply = shop::buy(
                client.session_mut(),
                &npc::NpcTradeIntent {
                    npc_actor: actor,
                    catalogue_revision: window.open.ok_or("step 1 trade closed")?.1,
                    offer_index: u32::try_from(offer_index)?,
                    side: offer.side,
                    quantity,
                    expected_unit_price,
                },
            )
            .await?;
            evidence(&format!(
                "M09_BUY command_id={command_id} server_sequence={} disposition={reply:?}",
                client.last_server_sequence(),
            ));
            if reply != npc::NpcIntentDisposition::Ok {
                return Err(format!(
                    "step 1 BUY {key} reply={reply:?}; before={before}; price={}",
                    offer.unit_price
                )
                .into());
            }
            settle(client).await?;
            if client.session_mut().inventory_npc_purchase_command_ids() != [command_id] {
                return Err(
                    format!("M09 missing exact purchase attribution for BUY {command_id}").into(),
                );
            }
            let after_gold = full_e2ef7::player_gold(client).await?;
            if gold.checked_sub(u64::from(expected_unit_price) * u64::from(quantity))
                != Some(after_gold)
            {
                return Err(format!("step 1 BUY gold debit mismatch: {gold}->{after_gold}").into());
            }
            if units(client, wanted) != u64::from(count) {
                return Err(format!(
                    "step 1 BUY delta missing for {key}: before={before} after={}",
                    units(client, wanted)
                )
                .into());
            }
            return Ok((wanted, command_id));
        }
    }
    Err(format!("step 1 no served NPC offer for {key}").into())
}

fn publish_capture(
    root: &Path,
    client: &mut DevClientSession,
    commands: [u64; 4],
    map: MapViewHeader,
    fresh_appearance: u16,
    definitions: [NonZeroU32; 3],
) -> TestResult {
    use sha2::{Digest, Sha256};
    use std::io::Write;

    let frames = client
        .session_mut()
        .finish_qualification_capture()
        .ok_or("M09 capture was not started")?;
    if frames.is_empty() {
        return Err("M09 raw capture is empty".into());
    }
    let session = client.join_snapshot().game_session_id;
    let mut capture = b"M09W2".to_vec();
    capture.extend(session.as_bytes());
    capture.extend(map.content_generation);
    capture.extend(map.bundle_digest);
    capture.extend(map.reset_epoch.to_be_bytes());
    capture.extend(map.origin.x.to_be_bytes());
    capture.extend(map.origin.y.to_be_bytes());
    capture.extend(map.origin.floor.to_be_bytes());
    capture.extend(map.first_visible_floor.to_be_bytes());
    capture.extend(fresh_appearance.to_be_bytes());
    let [_, _, catch_command, refusal_command] = commands;
    for value in commands {
        capture.extend(value.to_be_bytes());
    }
    for definition in definitions {
        capture.extend(definition.get().to_be_bytes());
    }
    for frame in frames {
        capture.extend(u32::try_from(frame.len())?.to_be_bytes());
        capture.extend(frame);
    }
    let digest = Sha256::digest(&capture)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(root.join("m09-wire.bin"))?;
    file.write_all(&capture)?;
    evidence(&format!(
        "M09_CAPTURE sha256={digest} session={} catch_command={catch_command} refusal_command={refusal_command}",
        uuid_text(session.as_bytes()),
    ));
    Ok(())
}

// Crystal Global water pairing (fallback for numeric appearances). Global Fishing
// documents one fish per tile and the transition to depleted water.
fn spent_water(appearance: u16) -> Option<u16> {
    match appearance {
        4597..=4602 => Some(appearance + 12),
        629..=634 => Some(appearance + 4180),
        _ => None,
    }
}

fn target_publication(
    event: &oteryn_dev_client::SessionEvent,
    object: MapObject,
) -> Option<(MapViewHeader, u16, u64)> {
    let oteryn_dev_client::SessionEvent::WorldMap(delta) = event else {
        return None;
    };
    let position = ActorPosition {
        x: i32::from(object.at.x),
        y: i32::from(object.at.y),
        floor: -i16::from(object.at.floor),
    };
    delta
        .value
        .tiles
        .iter()
        .find(|tile| tile.position == position)?
        .items
        .iter()
        .find_map(|item| match item.origin {
            MapOrigin::BaseOrdinal {
                ordinal,
                object_revision,
            } if ordinal == object.ordinal => {
                Some((delta.value.header, item.appearance_id, object_revision))
            }
            _ => None,
        })
}

fn require_depletion(
    events: &[oteryn_dev_client::SessionEvent],
    object: MapObject,
) -> TestResult<MapViewHeader> {
    let mut publications = events
        .iter()
        .filter_map(|event| target_publication(event, object));
    let (header, appearance, revision) = publications
        .next()
        .ok_or("M09 catch had no depletion publication for the caught tile")?;
    if spent_water(object.appearance) != Some(appearance)
        || revision != 1
        || publications.next().is_some()
    {
        return Err("M09 caught tile did not make exactly one fresh-to-depleted transition".into());
    }
    Ok(header)
}

async fn journey(row: &mut Row, clients: &SeamClients<'_>) -> TestResult {
    let capture_root = std::path::PathBuf::from(required("E2E_ALL_CAPTURE_DIR")?);
    if capture_root.join("m09-wire.bin").exists() {
        return Err("M09 capture path already exists".into());
    }
    let bytes = fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes.clone(),
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let index = provisioning::item_index()?;
    let mut client = connect_world(clients, 0xb9).await?;
    full_e2ef7::earn_gold(&mut client, world, 151).await?;
    let (rod_ref, rod_buy) = buy(&mut client, world, &index, "oteryn:item.tibia.i3483", 1).await?;
    let (worm_ref, bait_buy) =
        buy(&mut client, world, &index, "oteryn:item.tibia.i3492", 1).await?;
    let fish_ref = reference(&index, 3578)?;
    let gold_after_buy = full_e2ef7::player_balances(&mut client).await?;
    row.pass(
        "player-acquired-rod-and-bait",
        (units(&client, rod_ref), units(&client, worm_ref)),
    );

    let start = tile(client.world_spatial().actor_position)?;
    let water = objects(&bytes)?
        .into_iter()
        .filter(|object| spent_water(object.appearance).is_some())
        .filter_map(|object| {
            route(world, start, |at| {
                at.floor == object.at.floor
                    && world
                        .base()
                        .tile(at.x, at.y, at.floor)
                        .is_some_and(|tile| !tile.protection_zone())
                    && at.x.abs_diff(object.at.x).max(at.y.abs_diff(object.at.y)) <= 1
            })
            .map(|path| (path, object))
        })
        .min_by_key(|(path, object)| (path.len(), object.at, object.ordinal))
        .ok_or("step 2 no reachable authored fishing water")?;
    walk(&mut client, world, &water.0).await?;
    let rod = carried(&client, rod_ref).ok_or("step 2 rod not directly carried")?;
    let worms = units(&client, worm_ref);
    let fish = units(&client, fish_ref);
    let selected = target(world, water.1)?;
    let before = client.inventory().cloned();
    let mut caught = None;
    for _ in 0..64 {
        let command = client.session_mut().next_command_id();
        client.take_events();
        let result = use_on(
            &mut client,
            rod.handle,
            MapUseTarget::Object(selected.clone()),
        )
        .await?;
        client.service_liveness(Duration::from_millis(50)).await?;
        let events = client.take_events();
        match result {
            (CommandStatus::Accepted, UseDisposition::Committed) => {
                let header = require_depletion(&events, water.1)?;
                if events
                    .iter()
                    .filter(|event| matches!(event, oteryn_dev_client::SessionEvent::Inventory(_)))
                    .count()
                    != 1
                {
                    return Err("M09 catch did not publish exactly one inventory update".into());
                }
                caught = Some((command, result, header));
                break;
            }
            (CommandStatus::Accepted, UseDisposition::NothingToUse)
                if client.inventory() == before.as_ref()
                    && !events.iter().any(|event| {
                        matches!(event, oteryn_dev_client::SessionEvent::Inventory(_))
                            || target_publication(event, water.1).is_some()
                    }) =>
            {
                evidence(&format!("M09_MISS command_id={command}"))
            }
            _ => return Err(format!("M09 invalid fishing attempt {command}: {result:?}").into()),
        }
    }
    let (catch_command, committed, map) = caught.ok_or("M09 exceeded 64 legal fishing misses")?;
    if committed != (CommandStatus::Accepted, UseDisposition::Committed)
        || units(&client, worm_ref).checked_add(1) != Some(worms)
        || fish.checked_add(1) != Some(units(&client, fish_ref))
    {
        return Err(format!(
            "step 2 fishing reply/delta mismatch: {committed:?}; worms={worms}->{}; fish={fish}->{}",
            units(&client, worm_ref), units(&client, fish_ref),
        ).into());
    }
    if units(&client, rod_ref) != 1 {
        return Err("step 2 committed fishing consumed rod".into());
    }
    row.pass("fishing-replies-and-deltas", committed);

    if units(&client, worm_ref) != 0 {
        return Err("step 3 no-bait refusal requires zero worms after the asserted catch".into());
    }
    let fish = units(&client, fish_ref);
    let casting_tile = tile(client.world_spatial().actor_position)?;
    let fresh_control = objects(&bytes)?
        .into_iter()
        .filter(|object| {
            spent_water(object.appearance).is_some()
                && (object.at, object.ordinal) != (water.1.at, water.1.ordinal)
                && object.at.floor == casting_tile.floor
                && casting_tile
                    .x
                    .abs_diff(object.at.x)
                    .max(casting_tile.y.abs_diff(object.at.y))
                    <= 1
        })
        .min_by_key(|object| (object.at, object.ordinal))
        .ok_or("M09 pinned fishing route has no separate fresh no-bait control")?;
    let refusal_command = client.session_mut().next_command_id();
    let before_refusal = client.inventory().cloned();
    let refusal = use_on(
        &mut client,
        rod.handle,
        MapUseTarget::Object(target(world, fresh_control)?),
    )
    .await?;
    client.service_liveness(Duration::from_millis(50)).await?;
    full_row_m09::inventory_publication(&mut client, false).await?;
    if refusal != (CommandStatus::Accepted, UseDisposition::NothingToUse)
        || client.inventory() != before_refusal.as_ref()
        || units(&client, fish_ref) != fish
        || units(&client, rod_ref) != 1
    {
        return Err(format!("step 3 no-bait refusal mismatch: reply={refusal:?}").into());
    }
    row.pass("no-bait-refusal", refusal);
    publish_capture(
        &capture_root,
        &mut client,
        [rod_buy, bait_buy, catch_command, refusal_command],
        map,
        water.1.appearance,
        [rod_ref, worm_ref, fish_ref],
    )?;
    let durable =
        full_row_m09::logout_and_relog_with_gold(client, clients, Some(gold_after_buy)).await?;
    row.pass("fresh-admission-durable-custody", durable);

    Ok(())
}

#[test]
fn m09_depletion_rejects_inventory_only_and_wrong_placement() -> TestResult {
    use oteryn_dev_client::{SessionEvent, native_session::AppliedDelta};
    use oteryn_protocol_oteryn::world_map::{MapDefinition, MapItem, MapTile, WorldMapViewDelta};
    let object = MapObject {
        at: TilePos {
            x: 100,
            y: 101,
            floor: -7,
        },
        ordinal: 0,
        appearance: 4597,
    };
    let at = ActorPosition {
        x: 100,
        y: 101,
        floor: 7,
    };
    let header = MapViewHeader {
        content_generation: [1; 32],
        bundle_digest: [2; 32],
        reset_epoch: 0,
        origin: at,
        first_visible_floor: 7,
    };
    let make = |position, appearance_id, ordinal, object_revision| {
        SessionEvent::WorldMap(AppliedDelta {
            server_sequence: 7,
            base_revision: 1,
            new_revision: 2,
            value: WorldMapViewDelta {
                header,
                cleared: vec![],
                tiles: vec![MapTile {
                    position,
                    more: false,
                    ground_speed: 0,
                    items: vec![MapItem {
                        definition: MapDefinition::Item(NonZeroU32::MIN),
                        count: 1,
                        sub_type: 0,
                        appearance_id,
                        origin: MapOrigin::BaseOrdinal {
                            ordinal,
                            object_revision,
                        },
                    }],
                }],
            },
        })
    };
    assert!(require_depletion(&[], object).is_err());
    assert!(require_depletion(&[make(at, 4597, 0, 1)], object).is_err());
    assert!(require_depletion(&[make(at, 4609, 1, 1)], object).is_err());
    assert!(require_depletion(&[make(at, 4609, 0, 0)], object).is_err());
    assert!(require_depletion(&[make(at, 4609, 0, 1), make(at, 4609, 0, 1)], object).is_err());
    assert_eq!(require_depletion(&[make(at, 4609, 0, 1)], object)?, header);
    Ok(())
}
