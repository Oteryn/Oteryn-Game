//! Client replay capture M09 — fishing and skinning/gathering yield actions.
//!
//! Concrete player scenario derived from the M09 matrix/re-audit row and the shared
//! inventory-delta seam used by fishing and skinning/gathering yields:
//! 1. Admit the node-boot Character and BUY a fishing rod (3483) and one worm (3492).
//! 2. Walk beside authored water and send native USE-WITH until `Committed`; assert one worm
//!    consumed, one fish (3578) minted, and the rod retained, then capture the applied payload.
//! 3. With the bait spent, assert USE-WITH returns `NothingToUse` without changing fish or rod
//!    custody. The full M09 journey separately covers the skinning producer of this same payload.
use super::*;
use oteryn_dev_client::DevClientSession;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::num::NonZeroU32;

#[path = "q01_native_item_use.rs"]
mod q01_native_item_use;

const ACTIONS: &[&str] = &[
    "player-acquired-rod-and-bait",
    "fishing-replies-and-deltas",
    "no-bait-refusal",
    "coin-conversion-receipt",
    "fresh-inventory",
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
                "PASS"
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

fn shoreline(bytes: &[u8], start: TilePos) -> TestResult<BTreeMap<TilePos, MapObject>> {
    let mut shore = BTreeMap::new();
    oteryn_world_bundle::bundle::visit(bytes, |manifest, sector| {
        for tile in sector.tiles {
            let at = TilePos {
                x: tile.x,
                y: tile.y,
                floor: sector.floor,
            };
            if !map_journey::in_town(at, start) {
                continue;
            }
            let Some(item) = tile.items.iter().rev().find(|item| item.depth == 0) else {
                continue;
            };
            let key = &manifest.palette[item.palette as usize].key;
            if !oteryn_gameplay_items::fishing::is_water(key) {
                continue;
            }
            let Some(appearance) = crate::map::palette_appearance(key) else {
                continue;
            };
            for dx in -1..=1 {
                for dy in -1..=1 {
                    if let (Some(x), Some(y)) =
                        (at.x.checked_add_signed(dx), at.y.checked_add_signed(dy))
                    {
                        shore
                            .entry(TilePos {
                                x,
                                y,
                                floor: at.floor,
                            })
                            .or_insert(MapObject { at, appearance });
                    }
                }
            }
        }
        Ok(())
    })?;
    Ok(shore)
}

async fn buy_tackle(
    client: &mut DevClientSession,
    seller: TilePos,
    index: &crate::content::item_ref::ItemDefinitionIndex,
) -> TestResult<[NonZeroU32; 2]> {
    use oteryn_dev_client::client_runtime::npc_shop as shop;
    use oteryn_gameplay_items::fishing::{FISHING_ROD, WORM};
    use oteryn_protocol_oteryn::npc_service as npc;

    let supplies = [reference(index, 3483)?, reference(index, 3492)?];
    if supplies.iter().any(|&wanted| units(client, wanted) != 0) {
        return Err("step 1 expected an inventory without fishing supplies before BUY".into());
    }
    let actor = client
        .world_entities()
        .and_then(|entities| {
            entities.iter().find(|entry| {
                entry.kind == oteryn_dev_client::EntityKind::Npc
                    && tile(entry.position).ok() == Some(seller)
            })
        })
        .map(|entry| entry.entity)
        .ok_or("step 1 Gorn not visible in the fresh shop admission")?;
    let talk = async |client: &mut DevClientSession, text: &str, domain| -> TestResult<_> {
        let reply = shop::talk(
            client.session_mut(),
            &npc::NpcTalkIntent {
                npc_actor: actor,
                text: text.into(),
            },
        )
        .await
        .map_err(|error| format!("step 1 Gorn {text} command: {error}"))?;
        if reply != npc::NpcIntentDisposition::Ok {
            return Err(format!("step 1 Gorn {text} reply={reply:?}").into());
        }
        Ok(client
            .session_mut()
            .read_gated_delta(domain, 1)
            .await
            .map_err(|error| format!("step 1 Gorn {text} delta: {error}"))?)
    };
    let greeting = talk(client, "hi", npc::STATE_DOMAIN_NPC_CONVERSATION).await?;
    if npc::decode_npc_conversation(&greeting.payload)
        .map_err(|error| format!("step 1 dialogue frame: {error:?}"))?
        .open
        .is_none()
    {
        return Err("step 1 greeting delta did not open dialogue".into());
    }
    let opened = talk(client, "trade", npc::STATE_DOMAIN_NPC_TRADE_WINDOW).await?;
    let window = qualification_npc_trade_window(&opened.payload, client.selected_capabilities())
        .map_err(|error| format!("step 1 trade frame: {error:?}"))?;
    let revision = window.open.ok_or("step 1 trade closed")?.1;
    for (key, wanted) in [FISHING_ROD, WORM].into_iter().zip(supplies) {
        let (offer_index, offer) = window
            .offers
            .iter()
            .enumerate()
            .find(|(_, offer)| {
                offer.side == npc::NpcTradeSide::Buy && offer.item_definition_ref == wanted.get()
            })
            .ok_or_else(|| format!("step 1 BUY offer missing for {key}"))?;
        if offer.count != 1 {
            return Err(format!("step 1 expected a single-unit offer for {key}").into());
        }
        let reply = shop::buy(
            client.session_mut(),
            &npc::NpcTradeIntent {
                npc_actor: actor,
                catalogue_revision: revision,
                offer_index: u32::try_from(offer_index)?,
                side: offer.side,
                quantity: 1,
                expected_unit_price: offer.unit_price,
            },
        )
        .await
        .map_err(|error| format!("step 1 Gorn BUY {key} command: {error}"))?;
        if reply != npc::NpcIntentDisposition::Ok {
            return Err(format!(
                "step 1 BUY {key} reply={reply:?} price={}",
                offer.unit_price
            )
            .into());
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while units(client, wanted) == 0 {
            client
                .session_mut()
                .wait_for_events(deadline.saturating_duration_since(tokio::time::Instant::now()))
                .await
                .map_err(|error| format!("step 1 Gorn BUY {key} inventory: {error}"))?;
        }
        if units(client, wanted) != 1 {
            return Err(format!("step 1 BUY {key} did not produce exactly one unit").into());
        }
    }
    Ok(supplies)
}

async fn journey(row: &mut Row, clients: &SeamClients<'_>) -> TestResult {
    let bytes = fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes.clone(),
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let index = provisioning::item_index()?;
    let coins = q01_native_item_use::coin_journey(row, clients, &index).await;
    if let Err(error) = &coins {
        evidence(&format!("M09_COIN_GAP {error}"));
    }
    let fishing = fishing_journey(row, clients, &bytes, world, &index).await;
    if let Err(error) = &fishing {
        evidence(&format!("M09_FISHING_GAP {error}"));
    }
    coins.and(fishing)
}

async fn fishing_journey(
    row: &mut Row,
    clients: &SeamClients<'_>,
    bytes: &[u8],
    world: &BundleWorld,
    index: &crate::content::item_ref::ItemDefinitionIndex,
) -> TestResult {
    q01_native_item_use::fund(clients, index, q01_native_item_use::FISHING_CHARACTER).await?;
    let catalogue = crate::qualification::authored_trade_catalogue()?;
    let offers = catalogue["records"]
        .as_array()
        .and_then(|records| {
            records
                .iter()
                .map(|record| &record["declaration"])
                .find(|declaration| declaration["identity"]["key"] == "oteryn:service.trade.gorn")
        })
        .and_then(|declaration| declaration["offers"].as_array())
        .ok_or("step 1 Gorn trade catalogue absent")?;
    for key in [
        oteryn_gameplay_items::fishing::FISHING_ROD,
        oteryn_gameplay_items::fishing::WORM,
    ] {
        if !offers
            .iter()
            .any(|offer| offer["item"]["key"] == key && offer["direction"] == "SellToPlayer")
        {
            return Err(format!("step 1 Gorn has no authored BUY offer for {key}").into());
        }
    }
    let metadata = oteryn_world_bundle::bundle::visit(bytes, |_, _| Ok(()))?;
    let gorn = metadata
        .npcs
        .npcs
        .iter()
        .find(|npc| npc.key == "oteryn:npc.gorn")
        .and_then(|npc| npc.placements.first())
        .ok_or("step 1 Gorn is missing from the served bundle")?;
    let seller = TilePos {
        x: gorn.x,
        y: gorn.y,
        floor: gorn.floor,
    };
    let start = world.start();
    let path = route(world, start, |at| {
        at != seller
            && at.floor == seller.floor
            && at.x.abs_diff(seller.x).max(at.y.abs_diff(seller.y)) <= 1
    })
    .ok_or("step 1 no walkable tile beside Gorn")?;
    let adjacent = path
        .iter()
        .try_fold(start, |at, &step| destination(world, at, step))
        .ok_or("step 1 could not resolve the shop approach")?;
    q01_native_item_use::place_buyer(clients, adjacent).await?;
    let mut client = connect_world(clients, 0xb9)
        .await
        .map_err(|error| format!("step 1 admission beside Gorn: {error}"))?;
    if tile(client.world_spatial().actor_position)? != adjacent {
        return Err("step 1 shop placement did not survive admission".into());
    }
    let [rod_ref, worm_ref] = buy_tackle(&mut client, seller, index).await?;
    let fish_ref = reference(index, 3578)?;
    row.pass(
        "player-acquired-rod-and-bait",
        (units(&client, rod_ref), units(&client, worm_ref)),
    );

    let start = tile(client.world_spatial().actor_position)?;
    let shore = shoreline(bytes, start)?;
    let path = route(world, start, |at| shore.contains_key(&at))
        .ok_or("step 2 no reachable authored fishing water")?;
    walk(&mut client, world, &path).await?;
    let water = *shore
        .get(&tile(client.world_spatial().actor_position)?)
        .ok_or("step 2 final position is not beside the planned water")?;
    q01_native_item_use::logout(client.session_mut()).await?;
    drop(client);
    q01_native_item_use::journey(row, clients, water, [rod_ref, worm_ref, fish_ref]).await
}
