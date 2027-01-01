//! E2EF4: real-world economy/social probes, with fail-closed full-row evidence.
//! No clock overrides or invented wire handles. Declared fixtures (`declare_seeded`): Premium, the
//! E03 coins, converters and last charge, the S01 meeting place, the S03 opposing guild, the S09
//! idle place and the S18 speakers.
use super::*;
use oteryn_dev_client::{DevClientSession, EntityRef};

use verdict::Row;

#[path = "full_e2ef4_idle.rs"]
mod idle;

// Detail stays on the GAP lines, separate from the report's single-token evidence field.
// A failure is never turned into MISSING-SERVER merely because this journey is unfinished.
const EVIDENCE: &str = "source:apps/game-server/src/qualification/client_phases/full_e2ef4.rs:1";

const E01: &[&str] = &[
    "greet",
    "look",
    "buy",
    "sell",
    "sell-all",
    "deposit",
    "withdraw",
    "transfer",
    "relog-inventory-bank",
];
const E03: &[&str] = &[
    "gold-up",
    "platinum-down",
    "platinum-up",
    "crystal-down",
    "converter-charge",
    "converter-retirement",
    "magic-toggle",
    "magic-tick",
    "relog-coins-charges",
];
const E04: &[&str] = &[
    "request",
    "look",
    "accept",
    "cancel",
    "logout-race",
    "relog-custody",
];
const E05: &[&str] = &[
    "browse",
    "create",
    "cancel",
    "accept",
    "history",
    "relog-settlement",
];
const E07: &[&str] = &["depot", "inbox", "stow", "chosen-withdraw", "relog-custody"];
const S01: &[&str] = &[
    "invite",
    "join",
    "leadership",
    "shared-xp-toggle",
    "shared-xp-split",
    "leave",
];
const S03: &[&str] = &[
    "guild",
    "ranks",
    "motd",
    "chat",
    "bank",
    "wars",
    "relog-guild-bank",
];
const S09: &[&str] = &[
    "pz-logout",
    "fight-refusal",
    "nologout",
    "idle-warning",
    "idle-removal",
    "gameplay-resets-idle",
    "relog-position",
];
const S18: &[&str] = &[
    "say",
    "whisper",
    "yell",
    "range",
    "yell-level-premium",
    "mute",
    "fresh-login",
];

/// Reports every row as failed when the journey could not start.
pub(super) fn fail_rows(error: &(dyn std::error::Error + 'static)) {
    for (id, actions) in [
        ("E01", E01),
        ("E03", E03),
        ("E04", E04),
        ("E05", E05),
        ("E07", E07),
        ("S01", S01),
        ("S03", S03),
        ("S09", S09),
        ("S18", S18),
    ] {
        Row::new("E2EF4", id, actions)
            .evidence(EVIDENCE, EVIDENCE)
            .gap_lines()
            .finish(&Err(verdict::not_started("journey-started", error)));
    }
}

/// S03 disbands two guilds, which the guild job removes in one of its minute passes.
fn journey_budget(id: &str) -> Duration {
    Duration::from_secs(if id == "S03" { 240 + 130 } else { 240 })
}

/// Every row reports its own verdict. The result covers only the fixture left
/// behind: a missing recovery admission or a failed walk back to the entry tile.
pub(super) async fn run(
    client: &mut Option<DevClientSession>,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
    spawns: &oteryn_world_bundle::spawn::Table,
    rat_xp: i64,
) -> TestResult {
    let mut previous_session = client
        .as_ref()
        .map(|active| active.join_snapshot().game_session_id);
    // Each row reports even when another row has missing content or a refused command.
    // Socket waits are bounded; a timed-out session is not evidence of server absence.
    macro_rules! row {
        // The walk to the row's start (`locker`: the depot locker, `town`: the entry tile) is
        // travel outside the journey budget, as E01's walk to Sam is; each walked tile is
        // progress, so a stalled walk ends on the no-progress watchdog.
        (travel $to:ident, $id:literal, $actions:ident, $journey:ident $(, $arg:expr)*) => {{
            let mut row = Row::new("E2EF4", $id, $actions).evidence(EVIDENCE, EVIDENCE).gap_lines();
            let watch = row.watch();
            let result = if let Err(error) =
                recover_primary(client, clients, world, &mut previous_session, $id).await
            {
                Err(error)
            } else if let Some(active) = client.as_mut() {
                let mut arrived = false;
                let walked = watch
                    .travel(
                        concat!($id, " walk to ", stringify!($to), " stalled;remaining-assertions-unproven"),
                        async {
                            let walked = $to(active, world).await;
                            arrived = true;
                            walked
                        },
                    )
                    .await;
                if !arrived {
                    // An interrupted command or frame cannot be resumed by another row.
                    previous_session = Some(active.join_snapshot().game_session_id);
                    *client = None;
                    walked
                } else if walked.is_err() {
                    walked
                } else {
                    row!(@journey $id, client, row, watch, active, previous_session, $journey $(, $arg)*)
                }
            } else {
                Err("F4 primary session missing".into())
            };
            finish_row(client, &mut previous_session, row, result).await;
        }};
        (@journey $id:literal, $client:ident, $row:ident, $watch:ident, $active:ident, $previous:ident, $journey:ident $(, $arg:expr)*) => {{
            let mut completed = false;
            let result = $watch
                .bound(
                    journey_budget($id),
                    "native-journey-deadline;remaining-assertions-unproven",
                    async {
                        let result = $journey(&mut $row, $active $(, $arg)*).await;
                        completed = true;
                        result
                    },
                )
                .await;
            if !completed {
                // An interrupted command or frame cannot be resumed by another row.
                $previous = Some($active.join_snapshot().game_session_id);
                *$client = None;
            }
            result
        }};
        ($id:literal, $actions:ident, $journey:ident $(, $arg:expr)*) => {{
            let mut row = Row::new("E2EF4", $id, $actions).evidence(EVIDENCE, EVIDENCE).gap_lines();
            let watch = row.watch();
            let result = if let Err(error) =
                recover_primary(client, clients, world, &mut previous_session, $id).await
            {
                Err(error)
            } else if let Some(active) = client.as_mut() {
                row!(@journey $id, client, row, watch, active, previous_session, $journey $(, $arg)*)
            } else {
                Err("F4 primary session missing".into())
            };
            finish_row(client, &mut previous_session, row, result).await;
        }};
    }
    {
        let mut row = Row::new("E2EF4", "E01", E01)
            .evidence(EVIDENCE, EVIDENCE)
            .gap_lines();
        let result = if let Some(active) = client.as_mut() {
            let (result, completed) = shop_row(&mut row, active, clients, world, npcs).await;
            if !completed {
                // An interrupted command or frame cannot be resumed by another row.
                previous_session = Some(active.join_snapshot().game_session_id);
                *client = None;
            }
            result
        } else {
            Err("recovery admission unavailable: prior session closed; Platform-issued grant input is absent; source:apps/game-server/src/qualification.rs:2720".into())
        };
        finish_row(client, &mut previous_session, row, result).await;
    }
    // S09's idle character waits out the real 15 and 16 minutes beside the other rows.
    let idle = idle::start(clients, world).await;
    row!("E03", E03, coins, clients);
    row!(travel town, "E04", E04, trade, clients, world, spawns);
    row!(travel locker, "E05", E05, market, clients, world, npcs, spawns);
    row!(travel stocked_locker, "E07", E07, storage, clients, world, npcs, spawns);
    row!(travel town, "S01", S01, party, clients, world, spawns, rat_xp);
    row!(travel locker, "S03", S03, guild, clients, world, npcs);
    row!("S18", S18, speech, clients, world);
    // Last, so that the rows above fill the idle time.
    let idle = idle::settled(client, &mut previous_session, idle).await;
    row!("S09", S09, logout, clients, world, spawns, idle);
    recover_primary(client, clients, world, &mut previous_session, "lifecycle")
        .await
        .map_err(|error| format!("lifecycle recovery admission: {error}"))?;
    let client = client
        .as_mut()
        .ok_or("journey deadline closed the connection; final logout unproven")?;
    // Restore the entry position expected by the pre-existing world phases.
    town(client, world)
        .await
        .map_err(|error| format!("return: {error}").into())
}

// Use an ordinary fresh admission, including its terminal-release gate, so the next row can run.
async fn recover_primary(
    client: &mut Option<DevClientSession>,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    previous: &mut Option<oteryn_protocol_oteryn::GameSessionId>,
    row: &str,
) -> TestResult {
    if client.is_none() {
        let predecessor = previous.ok_or("F4 recovery has no predecessor session")?;
        let fresh = connect_world(clients, 0x89).await?;
        let session = fresh.join_snapshot().game_session_id;
        let replaced = tokio::time::timeout(Duration::from_secs(2), async {
            let mut db = sqlx::PgConnection::connect(clients.url).await?;
            sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS (
                     SELECT 1 FROM game_durability_reconnect_sessions old
                     JOIN game_durability_reconnect_sessions new USING (world_id, account_id, character_id)
                     WHERE old.game_session_id = encode($1,'hex')::uuid
                       AND new.game_session_id = encode($2,'hex')::uuid
                       AND new.character_id = encode($3,'hex')::uuid
                       AND new.world_id = encode($4,'hex')::uuid
                       AND old.session_state = 3 AND new.session_state <> 3
                       AND new.character_lease_generation > old.character_lease_generation
                 )",
            )
            .bind(predecessor.as_bytes().as_slice())
            .bind(session.as_bytes().as_slice())
            .bind(clients.characters[1].as_slice())
            .bind(clients.world.as_slice())
            .fetch_one(&mut db)
            .await
        })
        .await??;
        if !replaced {
            return Err(
                "F4 recovery did not advance the interrupted character's lease generation".into(),
            );
        }
        evidence(&format!(
            "E2EF4_OBSERVATION {row} recovery=fresh-reference-admission lease_generation=advanced"
        ));
        *client = Some(fresh);
    }
    restage_lost_primary(client, clients, world, row).await?;
    *previous = client
        .as_ref()
        .map(|active| active.join_snapshot().game_session_id);
    Ok(())
}

/// The last finished row failed, so its character may stand anywhere, in a fight or dead.
static ROW_FAILED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// An earlier row's death leaves the character dead or at its home temple, beyond any town
/// route. That row's verdict is already recorded, so stage the entry tile for this one.
async fn restage_lost_primary(
    client: &mut Option<DevClientSession>,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    row: &str,
) -> TestResult {
    let Some(active) = client.as_mut() else {
        return Ok(());
    };
    let from = tile(active.world_spatial().actor_position)?;
    let vitals = active.actor_vitals().copied();
    let dead =
        vitals.is_some_and(|vitals| vitals.health == 0 || vitals.death_occurrence_id.is_some());
    // The client can miss its own death for as long as the server cannot settle it.
    let after_failure = ROW_FAILED.swap(false, std::sync::atomic::Ordering::Relaxed);
    if !dead && !after_failure && town_return_route(world, from).is_some() {
        return Ok(());
    }
    evidence(&format!(
        "E2EF4_OBSERVATION {row} restage=entry-tile from={from:?} dead={dead} after_failure={after_failure} vitals={vitals:?}"
    ));
    let entry = spatial_basis::current(active)?.position(TOWN);
    // The server can refuse a dead character's logout; closing the connection releases it too.
    if let Err(error) = super::fixture_logout_retrying_busy(active).await {
        evidence(&format!("E2EF4_OBSERVATION {row} restage-logout: {error}"));
    }
    *client = None;
    reset_core_fixture_position(clients, entry).await?;
    *client = Some(connect_world(clients, 0x89).await?);
    Ok(())
}

fn own(client: &DevClientSession) -> TestResult<EntityRef> {
    let entities = client.world_entities().ok_or("native entities absent")?;
    entities
        .iter()
        .find(|entity| &entity.entity.identity == entities.own_identity())
        .map(|entity| entity.entity)
        .ok_or_else(|| "native own actor absent".into())
}

async fn approach_position(
    client: &mut DevClientSession,
    other: TilePos,
    world: &BundleWorld,
) -> TestResult {
    let purpose = format!("peer approach to a tile adjacent to {other:?}");
    f4_walk_to(client, world, &purpose, |at| {
        at != other
            && at.floor == other.floor
            && at.x.abs_diff(other.x).max(at.y.abs_diff(other.y)) <= 1
    })
    .await
}

fn inventory_units(client: &DevClientSession) -> TestResult<BTreeMap<u32, u64>> {
    let inventory = client.inventory().ok_or("native inventory absent")?;
    let mut units = BTreeMap::new();
    for item in inventory
        .entries
        .iter()
        .chain(inventory.main_backpack.iter())
        .chain(inventory.equipment.iter().map(|e| &e.item))
    {
        *units.entry(item.item_definition_ref.get()).or_default() += u64::from(item.count.get());
    }
    Ok(units)
}

async fn wait_inventory(
    client: &mut DevClientSession,
    expected: &BTreeMap<u32, u64>,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let observed = inventory_units(client)?;
        if &observed == expected {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            let differs = |a: &BTreeMap<u32, u64>, b: &BTreeMap<u32, u64>| -> Vec<(u32, u64)> {
                a.iter()
                    .filter(|(id, count)| b.get(id) != Some(count))
                    .map(|(id, count)| (*id, *count))
                    .collect()
            };
            return Err(format!(
                "native-inventory-quantity-deadline: session={:?} expected={:?} observed={:?}",
                client.join_snapshot().game_session_id,
                differs(expected, &observed),
                differs(&observed, expected),
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(20)).await?;
        client.take_events();
    }
}

async fn relog(client: &mut DevClientSession, clients: &SeamClients<'_>) -> TestResult {
    let old = client.join_snapshot().game_session_id;
    let (result, logout, attempts, busy_timed_out) = super::logout_once(client).await?;
    if result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("durability-check logout refused: {logout}; attempts={attempts}; busy_timed_out={busy_timed_out}").into());
    }
    *client = connect_character(clients, 0x85, 1).await?;
    if client.join_snapshot().game_session_id == old {
        return Err("fresh-login reused old session".into());
    }
    Ok(())
}

async fn locker(client: &mut DevClientSession, world: &BundleWorld) -> TestResult {
    // A failed hunt can leave the character below the town, where no STEP route reaches a locker.
    if tile(client.world_spatial().actor_position)?.floor != TOWN.floor {
        town(client, world).await?;
    }
    f4_walk_to(client, world, "depot locker", |at| near_locker(world, at)).await
}

/// The depot locker, with two units of a ware the stash takes: it refuses coins, and a rat
/// leaves one cheese at most.
async fn stocked_locker(client: &mut DevClientSession, world: &BundleWorld) -> TestResult {
    let meat = provisioning::item_reference(&provisioning::item_index()?, STASH_WARE)?;
    if stash_stack(client, meat).is_none() {
        let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
        let metadata = crate::qualification::client_world::served_walk(&bytes)?;
        // The pinned Frodo trade charges five gold per meat.
        super::full_row_c02::earn_gold(client, world, &metadata.spawns, 10).await?;
        super::full_row_c09::buy_meat(client, world, meat, 2).await?;
    }
    locker(client, world).await
}

const STASH_WARE: u32 = 3577;

fn stash_stack(
    client: &DevClientSession,
    ware: std::num::NonZeroU32,
) -> Option<oteryn_protocol_oteryn::item_view::ItemEntry> {
    client.inventory().and_then(|inventory| {
        inventory
            .entries
            .iter()
            .find(|item| item.item_definition_ref == ware && item.count.get() >= 2)
            .copied()
    })
}

async fn f4_walk_to(
    client: &mut DevClientSession,
    world: &BundleWorld,
    purpose: &str,
    goal: impl Fn(TilePos) -> bool,
) -> TestResult {
    let from = tile(client.world_spatial().actor_position)?;
    // Stay in this town: the temple teleports reach another town's nearer depot, where the
    // later rows have no spawn route.
    // Frodo's inn, where a row buys meat, is behind a door.
    let path = town_actions::town_action_route(world, from, goal, false)
        .ok_or_else(|| format!("F4 {purpose}: no route from {from:?}"))?;
    walk_town_actions(client, world, &path).await
}

/// Returns to the entry tile shared by the town journeys.
async fn town(client: &mut DevClientSession, world: &BundleWorld) -> TestResult {
    let from = tile(client.world_spatial().actor_position)?;
    let path = town_return_route(world, from)
        .ok_or_else(|| format!("E2EF4 town route unavailable from {from:?}"))?;
    walk_town_actions(client, world, &path).await?;
    let arrived = tile(client.world_spatial().actor_position)?;
    if arrived != TOWN {
        return Err(format!("E2EF4 town return reached {arrived:?} from {from:?}").into());
    }
    Ok(())
}

fn town_return_route(world: &BundleWorld, from: TilePos) -> Option<Vec<TownAction>> {
    // A rat hunt can leave the character below the town's STEP routes.
    rat_followup_route(world, from, |at| at == TOWN)
}

/// Sam's authored wander radius: `oteryn:behavior.npc.sam` movement.wander.radius_tiles in
/// content/behaviors/behaviors-02500-02999.json. He is seldom on his placement tile.
const SAM_WANDER_RADIUS: u32 = 2;

/// E01 walks from the entry tile to Sam and back as travel, outside the 90 s journey budget:
/// at level 1 the walk to Sam alone took 87.6 s of it on main (node boot run 44884398508).
/// Each walked tile is progress, so a stalled walk still ends on the no-progress watchdog.
/// Returns the row result and whether the connection is still usable.
async fn shop_row(
    row: &mut Row,
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
) -> (TestResult, bool) {
    let watch = row.watch();
    let entry = match tile(client.world_spatial().actor_position) {
        Ok(entry) => entry,
        Err(error) => return (Err(error), false),
    };
    let mut arrived = false;
    let actor = watch
        .travel(
            "E01 walk to Sam stalled;remaining-assertions-unproven",
            async {
                let actor = approach_sam(client, world, npcs).await;
                arrived = true;
                actor
            },
        )
        .await;
    if !arrived {
        return (actor.map(|_| ()), false);
    }
    let mut completed = false;
    let result = match actor {
        Ok(actor) => {
            watch
                .bound(
                    Duration::from_secs(90),
                    "native-journey-deadline;remaining-assertions-unproven",
                    async {
                        let result = shop(row, client, actor).await;
                        completed = true;
                        result
                    },
                )
                .await
        }
        Err(error) => {
            completed = true;
            Err(error)
        }
    };
    if !completed {
        return (result, false);
    }
    let result = match result {
        Ok(()) => {
            let mut arrived = false;
            let banker = watch
                .travel(
                    "E01 walk to the bank stalled;remaining-assertions-unproven",
                    async {
                        let banker = approach_banker(client, world, npcs).await;
                        arrived = true;
                        banker
                    },
                )
                .await;
            if !arrived {
                return (banker.map(|_| ()), false);
            }
            match banker {
                Ok(_) => {
                    let mut completed = false;
                    let result = watch
                        .bound(
                            Duration::from_secs(90),
                            "native-journey-deadline;remaining-assertions-unproven",
                            async {
                                let result = bank(row, client, clients, world, npcs).await;
                                completed = true;
                                result
                            },
                        )
                        .await;
                    if !completed {
                        return (result, false);
                    }
                    result
                }
                Err(error) => Err(error),
            }
        }
        Err(error) => Err(error),
    };
    // The rows after E01 start on the entry tile, as they did before Sam was reachable.
    let back = watch
        .travel("E01 return walk stalled", async {
            let path = route(world, tile(client.world_spatial().actor_position)?, |at| {
                at == entry
            })
            .ok_or("E01 return route unavailable")?;
            walk(client, world, &path).await?;
            if tile(client.world_spatial().actor_position)? != entry {
                return Err("E01 return did not reach the entry tile".into());
            }
            Ok(())
        })
        .await;
    if let Err(error) = &back {
        evidence(&format!("E2EF4_GAP E01 return {error}"));
    }
    let reusable = back.is_ok();
    (result.and(back), reusable)
}

pub(super) async fn approach_sam(
    client: &mut DevClientSession,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
) -> TestResult<EntityRef> {
    let basis = spatial_basis::current(client)?;
    let npc = npcs
        .npcs
        .iter()
        .find(|npc| npc.key == "oteryn:npc.sam")
        .ok_or("content:oteryn:npc.sam absent")?;
    // Next to the placement, Sam stays within TALK_RANGE_TILES (4) while he wanders.
    let path = route(world, tile(client.world_spatial().actor_position)?, |at| {
        npc.placements
            .iter()
            .any(|p| p.floor == at.floor && at.x.abs_diff(p.x).max(at.y.abs_diff(p.y)) <= 1)
    })
    .ok_or("content:oteryn:npc.sam unreachable")?;
    walk(client, world, &path).await?;
    let entities = client.world_entities().ok_or("native entities absent")?;
    let near: Vec<_> = entities
        .iter()
        .filter(|entity| {
            entity.kind == oteryn_dev_client::EntityKind::Npc
                && npc.placements.iter().any(|p| {
                    entity.position.floor == basis.floor(p.floor)
                        && entity.position.x.abs_diff(i32::from(p.x)) <= SAM_WANDER_RADIUS
                        && entity.position.y.abs_diff(i32::from(p.y)) <= SAM_WANDER_RADIUS
                })
        })
        .collect();
    let named: Vec<_> = near
        .iter()
        .copied()
        .filter(|entity| {
            entity
                .display_name
                .as_ref()
                .is_some_and(|name| name.as_str().is_ok_and(|name| name == "Sam"))
        })
        .collect();
    match (near.as_slice(), named.as_slice()) {
        ([sam], _) | (_, [sam]) => Ok(sam.entity),
        ([], _) => Err("Sam actor not visible within his authored wander radius".into()),
        _ => Err(format!(
            "{} NPC actors within Sam's wander radius and none uniquely named Sam",
            near.len()
        )
        .into()),
    }
}

async fn shop(row: &mut Row, client: &mut DevClientSession, actor: EntityRef) -> TestResult {
    use oteryn_dev_client::client_runtime::npc_shop as runtime;
    use oteryn_protocol_oteryn::{npc_service as wire, npc_shop as shop};
    let greeting = super::client_row_e01::talk(client, actor, "hi", None).await?;
    if greeting.open.map(|(npc, _)| npc) != Some(actor) {
        return Err("greet: Sam did not open the native conversation".into());
    }
    row.pass("greet", "native-conversation-open-for-Sam");
    let window_payload = super::client_row_e01::open_trade(client, actor).await?;
    let window = qualification_npc_trade_window(&window_payload, client.selected_capabilities())
        .map_err(|e| format!("shop window: {e:?}"))?;
    if window.open.map(|(npc, _)| npc) != Some(actor) {
        return Err("trade window did not open for Sam".into());
    }
    let (index, offer) = window
        .offers
        .iter()
        .enumerate()
        .filter(|(_, o)| o.side == wire::NpcTradeSide::Buy)
        .min_by_key(|(_, offer)| {
            let reversible = window.offers.iter().any(|candidate| {
                candidate.side == wire::NpcTradeSide::Sell
                    && candidate.item_definition_ref == offer.item_definition_ref
            });
            (!reversible, offer.unit_price)
        })
        .ok_or("Sam has no buy offer")?;
    let result = runtime::send(
        client.session_mut(),
        &runtime::NpcShopCommand(shop::NpcShopIntent {
            npc_actor: actor,
            catalogue_revision: window.open.ok_or("trade window closed")?.1,
            offer_index: u32::try_from(index)?,
            side: offer.side,
            action: shop::NpcShopAction::Look,
            expected_unit_price: offer.unit_price,
        }),
    )
    .await?;
    let looked = result.result.ok_or("shop look returned no result")?;
    let definitions = provisioning::item_index()?;
    let (key, revision) = definitions
        .definition_at(
            std::num::NonZeroU32::new(offer.item_definition_ref).ok_or("empty item definition")?,
        )
        .ok_or("shop item missing from the pinned index")?;
    let profiles: crate::content::native_gameplay::ItemProfilesDocument = serde_json::from_slice(
        &native_input()?
            .item_profiles
            .as_ref()
            .ok_or("pinned item profiles absent")?
            .bytes,
    )?;
    let profile = profiles
        .records
        .iter()
        .find(|record| {
            record.production_definition.production_key == key
                && record.production_definition.revision_ref == revision
        })
        .ok_or("shop item profile absent")?;
    // NPC Shop Look describes an item at distance one (npc_shop.rs).
    let count = std::num::NonZeroU32::new(offer.count).ok_or("empty shop offer")?;
    let expected = oteryn_gameplay_items::look::item_text(&profile.semantics, count, 1)
        .ok_or("pinned item profile has no look description")?;
    if looked.disposition != wire::NpcIntentDisposition::Ok
        || looked.look_text.is_empty()
        || looked.look_text != expected
    {
        return Err(format!("shop look for {key}: expected {expected:?}, got {looked:?}").into());
    }
    row.pass("look", "native-offer-description-matches-pinned-item");
    let sell = window.offers.iter().enumerate().find(|(_, candidate)| {
        candidate.side == wire::NpcTradeSide::Sell
            && candidate.item_definition_ref == offer.item_definition_ref
    });
    let revision = window.open.ok_or("trade window closed")?.1;
    let definition = offer.item_definition_ref;
    let before = inventory_units(client)?;
    let quantity = if sell.is_some() { 2 } else { 1 };
    let purchase = wire::NpcTradeIntent {
        npc_actor: actor,
        catalogue_revision: revision,
        offer_index: u32::try_from(index)?,
        side: offer.side,
        quantity: 1,
        expected_unit_price: offer.unit_price,
    };
    let payload = wire::encode_npc_trade_intent(&purchase)
        .map_err(|error| format!("buy intent encoding: {error:?}"))?;
    // Sam's cheapest reversible offer can be a non-stackable weapon.
    for unit in 1..=quantity {
        let reply = client
            .session_mut()
            .settled_reply(
                wire::CAPABILITY_NPC_SERVICE_V1,
                wire::COMMAND_TYPE_NPC_TRADE_INTENT,
                &payload,
            )
            .await?;
        let disposition = wire::decode_npc_intent_result(&reply.payload);
        if reply.status != CommandStatus::Accepted
            || disposition != Ok(wire::NpcIntentDisposition::Ok)
        {
            return Err(format!(
                "buy: Sam refused status={:?} disposition={disposition:?} unit={unit}/{quantity} offer_index={index} definition={definition} unit_price={}",
                reply.status, offer.unit_price
            ).into());
        }
    }
    let after_buy = wait_shop_delta(
        client,
        &before,
        definition,
        i64::from(quantity),
        -i64::from(offer.unit_price) * i64::from(quantity),
    )
    .await?;
    row.pass("buy", "exact-item-increase-and-gold-debit");
    let Some((sell_index, sell)) = sell else {
        return Err("sell: Sam has no purchase quote for the bought item; need a reachable buyer for this definition; source:crates/gameplay/dispatch-npc/src/gameplay_transport/npc_trade_command.rs:150".into());
    };
    let result = runtime::buy(
        client.session_mut(),
        &wire::NpcTradeIntent {
            npc_actor: actor,
            catalogue_revision: revision,
            offer_index: u32::try_from(sell_index)?,
            side: sell.side,
            quantity: 1,
            expected_unit_price: sell.unit_price,
        },
    )
    .await?;
    if result != wire::NpcIntentDisposition::Ok {
        return Err(format!("sell: Sam refused {result:?}").into());
    }
    let after_sell = wait_shop_delta(
        client,
        &after_buy,
        definition,
        -1,
        i64::from(sell.unit_price),
    )
    .await?;
    row.pass("sell", "exact-item-decrease-and-gold-credit");
    let remaining = after_sell.get(&definition).copied().unwrap_or_default();
    let result = runtime::send(
        client.session_mut(),
        &runtime::NpcShopCommand(shop::NpcShopIntent {
            npc_actor: actor,
            catalogue_revision: revision,
            offer_index: u32::try_from(sell_index)?,
            side: sell.side,
            action: shop::NpcShopAction::SellAll,
            expected_unit_price: sell.unit_price,
        }),
    )
    .await?;
    if !result
        .result
        .is_some_and(|r| r.disposition == wire::NpcIntentDisposition::Ok)
    {
        return Err("sell-all: Sam refused the remaining carried quantity".into());
    }
    let remaining = i64::try_from(remaining)?;
    wait_shop_delta(
        client,
        &after_sell,
        definition,
        -remaining,
        remaining
            .checked_mul(i64::from(sell.unit_price))
            .ok_or("sell-all gold overflow")?,
    )
    .await?;
    row.pass("sell-all", "all-carried-units-sold-and-exact-gold-credit");
    let entities = client
        .world_entities()
        .ok_or("farewell: own entity snapshot absent")?;
    let player = entities
        .iter()
        .find(|entry| &entry.entity.identity == entities.own_identity())
        .and_then(|entry| entry.display_name.as_ref())
        .ok_or("farewell: own display name absent")?
        .as_str()
        .map_err(|error| format!("farewell player name: {error:?}"))?;
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
    let book = npc_sweep::talk_book(&content)?;
    let sam = book
        .get("oteryn:npc.sam")
        .ok_or("farewell: Sam's authored dialogue absent")?;
    let expected = sam.render_source_text(sam.farewell(), player);
    let farewell = npc_lookup::say_goodbye(client, actor).await?;
    if farewell != [expected.as_str()] {
        return Err(
            format!("farewell after trade: expected {expected:?}, got {farewell:?}").into(),
        );
    }

    Ok(())
}

/// The Thais banker Naji is the authored Bank service a starter character can walk to.
fn naji(npcs: &oteryn_world_bundle::npc::Table) -> TestResult<&oteryn_world_bundle::npc::Npc> {
    Ok(npcs
        .npcs
        .iter()
        .find(|npc| npc.key == "oteryn:npc.naji")
        .ok_or("content:oteryn:npc.naji absent")?)
}

async fn approach_banker(
    client: &mut DevClientSession,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
) -> TestResult<EntityRef> {
    super::client_row_e02::approach(client, world, naji(npcs)?).await
}

/// Greets the banker where he is now. He walks about and can leave the talking range after the
/// last step or during another command, so only that refusal leads to a new approach.
async fn greet_banker(
    client: &mut DevClientSession,
    world: &BundleWorld,
    banker: &oteryn_world_bundle::npc::Npc,
) -> TestResult<EntityRef> {
    let mut attempt = 1;
    loop {
        let actor = super::client_row_e02::approach(client, world, banker).await?;
        match super::client_row_e01::talk(client, actor, "hi", None).await {
            Ok(_) => return Ok(actor),
            Err(error) if attempt < 3 && error.to_string().contains("NotInRange") => {
                evidence(&format!(
                    "E2EF4_OBSERVATION banker approach={attempt} repeated after={error}"
                ));
                attempt += 1;
            }
            Err(error) => return Err(error),
        }
    }
}

/// Asks the banker for one operation, checks his exact prompt and answer, and confirms it.
async fn bank_dialogue(
    client: &mut DevClientSession,
    banker: EntityRef,
    request: &str,
    prompt: &str,
    answer: &str,
) -> TestResult {
    for (text, expected) in [(request, prompt), ("yes", answer)] {
        let reply = super::client_row_e01::talk(client, banker, text, None).await?;
        if reply.lines != [expected] {
            return Err(format!(
                "bank said {:?} to {text:?}, expected {expected:?}",
                reply.lines
            )
            .into());
        }
    }
    Ok(())
}

/// Moves the earned gold through the Bank and checks purse, own balance and recipient balance.
async fn bank(
    row: &mut Row,
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
) -> TestResult {
    use super::full_row_e06::bank_balance;
    use sqlx::Connection as _;
    let friend: String = {
        let mut database = sqlx::PgConnection::connect(clients.url).await?;
        sqlx::query_scalar(
            "SELECT name FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(clients.characters[0].as_slice())
        .fetch_one(&mut database)
        .await?
    };
    let own_before = bank_balance(clients, 1).await?;
    let friend_before = bank_balance(clients, 0).await?;
    let purse = inventory_units(client)?;
    let naji = naji(npcs)?;
    let banker = greet_banker(client, world, naji)
        .await
        .map_err(|error| format!("deposit: {error}"))?;
    bank_dialogue(
        client,
        banker,
        "deposit 10 gold",
        "Do you want to deposit 10 gold?",
        "You have deposited 10 gold.",
    )
    .await
    .map_err(|error| format!("deposit: {error}"))?;
    let purse = wait_shop_delta(client, &purse, 0, 0, -10).await?;
    let balance = bank_balance(clients, 1).await?;
    if balance != own_before + 10 {
        return Err(format!("deposit: balance {own_before} -> {balance}, expected +10").into());
    }
    row.pass("deposit", "exact-purse-debit-and-balance-credit");
    bank_dialogue(
        client,
        banker,
        "withdraw 5 gold",
        "Do you want to withdraw 5 gold?",
        "You have withdrawn 5 gold.",
    )
    .await
    .map_err(|error| format!("withdraw: {error}"))?;
    let purse = wait_shop_delta(client, &purse, 0, 0, 5).await?;
    let balance = bank_balance(clients, 1).await?;
    if balance != own_before + 5 {
        return Err(format!("withdraw: balance {balance}, expected {own_before} + 5").into());
    }
    row.pass("withdraw", "exact-balance-debit-and-purse-credit");
    bank_dialogue(
        client,
        banker,
        &format!("transfer 3 gold to {friend}"),
        &format!("Do you want to transfer 3 gold to {friend}?"),
        &format!("Very well. You have transferred 3 gold to {friend}."),
    )
    .await
    .map_err(|error| format!("transfer: {error}"))?;
    let balances = (
        bank_balance(clients, 1).await?,
        bank_balance(clients, 0).await?,
    );
    if balances != (own_before + 2, friend_before + 3) {
        return Err(format!(
            "transfer: balances {balances:?}, expected {:?}",
            (own_before + 2, friend_before + 3)
        )
        .into());
    }
    row.pass("transfer", "exact-sender-debit-and-recipient-credit");
    relog(client, clients)
        .await
        .map_err(|error| format!("relog-inventory-bank: {error}"))?;
    wait_inventory(client, &purse)
        .await
        .map_err(|error| format!("relog-inventory-bank: {error}"))?;
    // The banker, not only the store, must report the balance to the new session.
    let banker = greet_banker(client, world, naji)
        .await
        .map_err(|error| format!("relog-inventory-bank: {error}"))?;
    let reply = super::client_row_e01::talk(client, banker, "balance", None).await?;
    let expected = format!("Your account balance is {} gold.", own_before + 2);
    if reply.lines != [expected.as_str()] {
        return Err(format!(
            "relog-inventory-bank: banker said {:?}, expected {expected:?}",
            reply.lines
        )
        .into());
    }
    row.pass(
        "relog-inventory-bank",
        "fresh-session-same-purse-and-quoted-balance",
    );
    Ok(())
}

fn quantity_delta(before: u64, after: u64, expected: i64) -> bool {
    i128::from(after) - i128::from(before) == i128::from(expected)
}

async fn wait_shop_delta(
    client: &mut DevClientSession,
    before: &BTreeMap<u32, u64>,
    definition: u32,
    items: i64,
    gold: i64,
) -> TestResult<BTreeMap<u32, u64>> {
    let definitions = provisioning::item_index()?;
    let coin_refs = [3031, 3035, 3043].map(|id| provisioning::item_reference(&definitions, id));
    let [gold_ref, platinum_ref, crystal_ref] = coin_refs;
    let refs = [gold_ref?.get(), platinum_ref?.get(), crystal_ref?.get()];
    let value = |inventory: &BTreeMap<u32, u64>| -> u64 {
        refs.into_iter()
            .zip([1, 100, 10_000])
            .map(|(reference, rate)| inventory.get(&reference).copied().unwrap_or_default() * rate)
            .sum()
    };
    let count =
        |inventory: &BTreeMap<u32, u64>| inventory.get(&definition).copied().unwrap_or_default();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let after = inventory_units(client)?;
        if quantity_delta(count(before), count(&after), items)
            && quantity_delta(value(before), value(&after), gold)
        {
            return Ok(after);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("trade inventory delta expected-items={items} expected-gold={gold}; items={}->{} gold={}->{}", count(before), count(&after), value(before), value(&after)).into());
        }
        client.service_liveness(Duration::from_millis(20)).await?;
        client.take_events();
    }
}

type CoinCounts = [u64; 3];

const COIN_STEPS: [([u64; 3], [u64; 3]); 4] = [
    ([100, 0, 0], [0, 1, 0]),
    ([0, 1, 0], [100, 0, 0]),
    ([0, 100, 0], [0, 0, 1]),
    ([0, 0, 1], [0, 100, 0]),
];

fn exchange_counts(
    before: CoinCounts,
    (input, output): (CoinCounts, CoinCounts),
) -> Option<CoinCounts> {
    let mut after = before;
    for (count, (removed, added)) in after.iter_mut().zip(input.into_iter().zip(output)) {
        *count = count.checked_sub(removed)?.checked_add(added)?;
    }
    Some(after)
}

async fn coins(
    row: &mut Row,
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
) -> TestResult {
    use super::client_row_e02::{backpack_coins, coin_refs, wait_coins};
    let refs = coin_refs()?;
    let held = backpack_coins(client, refs)?;
    character_prep::declare_seeded(
        "E03",
        "100-gold-coins,100-platinum-coins,gold-converter-23722,magic-gold-converter-28525",
        "rat loot pays a few gold coins a kill and only the Store sells the converters; every exchange is played",
    );
    character_prep::grant_items(
        client,
        &[
            (3031, 100),
            (3035, 100),
            (GOLD_CONVERTER, 1),
            (MAGIC_CONVERTER, 1),
        ],
    )
    .await?;
    // A fixture item shows in the next admission, not in the open session.
    relog(client, clients).await?;
    wait_coins(
        client,
        refs,
        [held[0] + 100, held[1] + 100, held[2]],
        "seeded-coins",
    )
    .await?;
    let mut before = backpack_coins(client, refs)?;
    let sources = [refs[0], refs[1], refs[1], refs[2]];
    for (((step, plan), source), quantity) in E03
        .iter()
        .zip(COIN_STEPS)
        .zip(sources)
        .zip([100, 1, 100, 1])
    {
        let item = client.inventory().and_then(|inventory| {
            inventory.entries.iter().find(|item| {
                item.item_definition_ref == source
                    && match *step {
                        "platinum-down" => item.count.get() < 100,
                        "crystal-down" => item.count.get() >= quantity,
                        _ => item.count.get() == quantity,
                    }
            })
        }).copied().ok_or_else(|| format!(
            "{step}: need an eligible earned backpack stack definition={source}; observed={before:?}; source:crates/gameplay/economy/src/coin_exchange.rs:132"
        ))?;
        let expected = exchange_counts(before, plan)
            .ok_or("coin use denomination delta exceeds observed backpack counts")?;
        coin_use(
            client,
            step,
            &oteryn_protocol_oteryn::world_object::encode_use_item_intent(item.handle),
        )
        .await?;
        wait_coins(client, refs, expected, step).await?;
        row.pass(step, "exact-backpack-coin-delta");
        before = expected;
    }
    relog(client, clients).await?;
    wait_coins(client, refs, before, "relog-coins").await?;
    let before = gold_converter(row, client, clients, refs, before).await?;
    magic_converter(row, client, clients, refs, before).await
}

const GOLD_CONVERTER: u32 = 23722;
const MAGIC_CONVERTER: u32 = 28525;
const MAGIC_CONVERTER_ACTIVE: u32 = 28526;
/// What a converter holds that was never used (gold_converter.lua, magic_gold_converter.lua).
const CONVERTER_CHARGES: i64 = 500;

/// One coin or converter USE that must commit; only a busy answer is repeated.
async fn coin_use(client: &mut DevClientSession, step: &str, payload: &[u8]) -> TestResult {
    let (reply, disposition) = super::full_e2ef3::use_unless_busy(client, payload)
        .await
        .map_err(|error| format!("{step}: {error}"))?;
    if reply.status != oteryn_protocol_oteryn::CommandStatus::Accepted
        || disposition != oteryn_protocol_oteryn::world_object::UseDisposition::Committed
    {
        return Err(format!(
            "{step}: use refused {disposition:?} status={:?} payload={:?}",
            reply.status, reply.payload
        )
        .into());
    }
    Ok(())
}

/// The one carried backpack stack of `id` that `admits` its count.
fn carried_entry(
    client: &DevClientSession,
    id: u32,
    admits: impl Fn(u32) -> bool,
) -> TestResult<Option<oteryn_protocol_oteryn::item_view::ItemEntry>> {
    let reference = provisioning::item_reference(&provisioning::item_index()?, id)?;
    Ok(client.inventory().and_then(|inventory| {
        inventory
            .entries
            .iter()
            .find(|entry| entry.item_definition_ref == reference && admits(entry.count.get()))
            .copied()
    }))
}

/// Uses the gold converter on a carried coin stack.
async fn convert(
    client: &mut DevClientSession,
    step: &str,
    coin: u32,
    admits: impl Fn(u32) -> bool,
) -> TestResult {
    use oteryn_protocol_oteryn::world_object::{
        MapUseTarget, UseIntent, UseTarget, encode_item_use_intent,
    };
    let converter = carried_entry(client, GOLD_CONVERTER, |_| true)?
        .ok_or_else(|| format!("{step}: gold converter absent from the backpack"))?;
    let stack = carried_entry(client, coin, admits)?
        .ok_or_else(|| format!("{step}: no eligible stack of coin {coin}"))?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(converter.handle),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Item(stack.handle)),
        use_with_position: None,
    })
    .map_err(|error| format!("{step}: USE intent: {error:?}"))?;
    coin_use(client, step, &payload).await
}

/// The instance and charges of the backpack Item `id`, from the database: no frame carries a
/// converter's charges. An Item without a charge row was never used and is full.
async fn converter_charges(
    clients: &SeamClients<'_>,
    id: u32,
) -> TestResult<Option<(Vec<u8>, i64)>> {
    use sqlx::Connection as _;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let held = sqlx::query_as(
        "SELECT decode(replace(i.item_instance_id::text,'-',''),'hex'),
                COALESCE(t.charges::bigint,$4)
         FROM game_item_container_slots s
         JOIN game_item_container_entries e ON e.parent_item_instance_id=s.item_instance_id
         JOIN game_item_instances i ON i.item_instance_id=e.item_instance_id
         LEFT JOIN game_item_timed_states t ON t.item_instance_id=i.item_instance_id
         WHERE s.character_id=encode($1,'hex')::uuid AND s.world_id=encode($2,'hex')::uuid
           AND i.definition_production_key=$3 AND i.lifecycle=1",
    )
    .bind(clients.characters[1].as_slice())
    .bind(clients.world.as_slice())
    .bind(format!("oteryn:item.tibia.i{id}"))
    .bind(CONVERTER_CHARGES)
    .fetch_optional(&mut database)
    .await?;
    database.close().await?;
    Ok(held)
}

/// Leaves one charge in the converter of the released row character. Playing the other 498
/// conversions costs more than any row budget.
async fn seed_last_charge(clients: &SeamClients<'_>, converter: &[u8]) -> TestResult {
    use sqlx::Connection as _;
    wait_character_released(clients, 1).await?;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let mut tx = database.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let seeded = sqlx::query(
        "UPDATE game_item_timed_states SET charges=1
         WHERE item_instance_id=encode($1,'hex')::uuid AND charges>1",
    )
    .bind(converter)
    .execute(&mut *tx)
    .await?;
    if seeded.rows_affected() != 1 {
        return Err(format!(
            "last charge seeded on {} converters",
            seeded.rows_affected()
        )
        .into());
    }
    tx.commit().await?;
    database.close().await?;
    Ok(())
}

/// One conversion spends one charge; the conversion of the last charge burns the converter.
async fn gold_converter(
    row: &mut Row,
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    refs: [std::num::NonZeroU32; 3],
    before: CoinCounts,
) -> TestResult<CoinCounts> {
    use super::client_row_e02::wait_coins;
    let (converter, charges) = converter_charges(clients, GOLD_CONVERTER)
        .await?
        .ok_or("converter-charge: granted gold converter absent from custody")?;
    if charges != CONVERTER_CHARGES {
        return Err(format!("converter-charge: unused converter holds {charges} charges").into());
    }
    let expected = exchange_counts(before, COIN_STEPS[0])
        .ok_or("converter-charge: no 100 gold coins to convert")?;
    convert(client, "converter-charge", 3031, |count| count == 100).await?;
    wait_coins(client, refs, expected, "converter-charge").await?;
    let spent = converter_charges(clients, GOLD_CONVERTER).await?;
    if spent != Some((converter.clone(), CONVERTER_CHARGES - 1)) {
        return Err(format!(
            "converter-charge: expected {} charges on {converter:02x?}, observed={spent:02x?}",
            CONVERTER_CHARGES - 1
        )
        .into());
    }
    row.pass(
        "converter-charge",
        "exact-coin-delta-and-one-of-500-charges-spent",
    );

    character_prep::declare_seeded(
        "E03",
        "one-charge-left-on-the-used-gold-converter",
        "498 more conversions exceed the row budget; the last one is played",
    );
    let (result, logout, attempts, _) = super::logout_once(client).await?;
    if result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(
            format!("converter-retirement: logout refused: {logout}; attempts={attempts}").into(),
        );
    }
    seed_last_charge(clients, &converter).await?;
    *client = connect_character(clients, 0x85, 1).await?;
    wait_coins(client, refs, expected, "converter-retirement-relog").await?;
    let after = exchange_counts(expected, COIN_STEPS[1])
        .ok_or("converter-retirement: no platinum coin to convert")?;
    // A stack of 100 platinum would become one crystal coin; any other gives 100 gold.
    convert(client, "converter-retirement", 3035, |count| count < 100).await?;
    wait_coins(client, refs, after, "converter-retirement").await?;
    let kept = converter_charges(clients, GOLD_CONVERTER).await?;
    if kept.is_some() || carried_entry(client, GOLD_CONVERTER, |_| true)?.is_some() {
        return Err(
            format!("converter-retirement: spent converter still carried: {kept:02x?}").into(),
        );
    }
    row.pass(
        "converter-retirement",
        "last-charge-converted-and-burned-the-converter",
    );
    Ok(after)
}

/// Waits until the backpack shows `id`, the other state of a switched magic converter.
async fn wait_carried(client: &mut DevClientSession, id: u32, step: &str) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    while carried_entry(client, id, |_| true)?.is_none() {
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("{step}: committed switch never showed item {id}").into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
        client.take_events();
    }
    Ok(())
}

async fn switch_magic(client: &mut DevClientSession, from: u32, to: u32, step: &str) -> TestResult {
    let converter = carried_entry(client, from, |_| true)?
        .ok_or_else(|| format!("{step}: magic gold converter {from} absent"))?;
    coin_use(
        client,
        step,
        &oteryn_protocol_oteryn::world_object::encode_use_item_intent(converter.handle),
    )
    .await?;
    wait_carried(client, to, step).await
}

/// The upgrades `(gold, platinum)` that lead from `before` to `after`, if only upgrades did.
fn magic_upgrades(before: CoinCounts, after: CoinCounts) -> Option<(u64, u64)> {
    let gold = before[0].checked_sub(after[0])?;
    let platinum = after[2].checked_sub(before[2])?;
    let upgrades = gold / 100;
    (gold % 100 == 0 && before[1] + upgrades == after[1] + 100 * platinum)
        .then_some((upgrades, platinum))
}

/// The switched-on converter upgrades each carried stack of 100 by itself, one charge each.
async fn magic_converter(
    row: &mut Row,
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    refs: [std::num::NonZeroU32; 3],
    before: CoinCounts,
) -> TestResult {
    use super::client_row_e02::{backpack_coins, wait_coins};
    let (converter, _) = converter_charges(clients, MAGIC_CONVERTER)
        .await?
        .ok_or("magic-toggle: granted magic gold converter absent from custody")?;
    switch_magic(
        client,
        MAGIC_CONVERTER,
        MAGIC_CONVERTER_ACTIVE,
        "magic-toggle",
    )
    .await?;
    // The server's item clock runs once a second and upgrades one stack a pass.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    let settled = loop {
        let coins = backpack_coins(client, refs)?;
        let pending = [3031, 3035]
            .into_iter()
            .map(|coin| carried_entry(client, coin, |count| count == 100))
            .collect::<TestResult<Vec<_>>>()?
            .into_iter()
            .flatten()
            .count();
        if pending == 0 {
            break coins;
        }
        if tokio::time::Instant::now() >= deadline {
            // Charges already spent mean the upgrade committed and this client was not told.
            let stored = converter_charges(clients, MAGIC_CONVERTER_ACTIVE).await?;
            return Err(format!("magic-tick: {pending} stacks of 100 still shown: before={before:?} shown={coins:?} stored-converter={stored:02x?}; source:crates/gameplay/dispatch-items/src/gameplay_transport/coin_use.rs:235").into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
        client.take_events();
    };
    let (gold, platinum) = magic_upgrades(before, settled)
        .filter(|&(gold, _)| gold > 0)
        .ok_or_else(|| {
            format!("magic-tick: coins are no upgrade: before={before:?} after={settled:?}")
        })?;
    let left = CONVERTER_CHARGES - i64::try_from(gold + platinum)?;
    let expected = Some((converter, left));
    let active = converter_charges(clients, MAGIC_CONVERTER_ACTIVE).await?;
    if active != expected {
        return Err(format!("magic-tick: upgrades gold={gold} platinum={platinum}: expected={expected:02x?} observed={active:02x?}").into());
    }
    row.pass("magic-tick", "one-charge-per-upgraded-stack");
    switch_magic(
        client,
        MAGIC_CONVERTER_ACTIVE,
        MAGIC_CONVERTER,
        "magic-toggle-off",
    )
    .await?;
    let idle = converter_charges(clients, MAGIC_CONVERTER).await?;
    if idle != expected {
        return Err(
            format!("magic-toggle-off: expected={expected:02x?} observed={idle:02x?}").into(),
        );
    }
    row.pass("magic-toggle", "switched-on-and-off-with-charges-kept");
    relog(client, clients).await?;
    wait_coins(client, refs, settled, "relog-coins-charges").await?;
    let reloaded = converter_charges(clients, MAGIC_CONVERTER).await?;
    if reloaded != expected
        || carried_entry(client, MAGIC_CONVERTER, |_| true)?.is_none()
        || carried_entry(client, GOLD_CONVERTER, |_| true)?.is_some()
    {
        return Err(format!(
            "relog-coins-charges: expected={expected:02x?} stored={reloaded:02x?} inventory={:?}",
            client.inventory()
        )
        .into());
    }
    row.pass(
        "relog-coins-charges",
        "fresh-session-kept-coins-charges-and-the-burned-converter",
    );
    Ok(())
}

async fn inventory_after_trade(
    client: &mut DevClientSession,
    expected: &BTreeMap<u32, u64>,
) -> TestResult {
    // Read through the race's pending pushes before accepting an unchanged
    // inventory, which otherwise could just be the pre-race projection.
    let reply = client.session_mut().attack_target(None).await?;
    if reply.status != CommandStatus::Accepted
        || reply.disposition != oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok
    {
        return Err(format!("logout-race: inventory readback refused {reply:?}").into());
    }
    wait_inventory(client, expected).await
}

async fn trade(
    row: &mut Row,
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
) -> TestResult {
    use oteryn_dev_client::{
        client_runtime::player_trade as runtime, client_ui::player_trade as ui,
    };
    // The cancel is still exercised when the bootstrap has no transferable leaf.
    let mut panel = ui::PlayerTradePanel {
        selected: true,
        ..Default::default()
    };
    let command = ui::request(&mut panel, ui::Intent::Cancel).ok_or("trade cancel input")?;
    let reply = runtime::send(client.session_mut(), &command).await?;
    ui::apply_result(&mut panel, &reply);
    let state = reply
        .state
        .as_ref()
        .ok_or("idle cancel omitted trade state")?;
    if state.trade_id.is_some() {
        return Err("cancel retained open trade".into());
    }
    // Cancelling no active trade does not qualify the row's cancellation action.
    let mut peer = keep_alive(client, connect_character(clients, 0x81, 0)).await?;
    let mut peer_logged_out = false;
    let result: TestResult = async {
        let item = keep_alive(&mut peer, acquire_leaf(client, world, spawns, None)).await?;
        let counter = keep_alive(
            client,
            acquire_leaf(&mut peer, world, spawns, Some(item.item_definition_ref)),
        )
        .await?;
        // The looting trip can leave the peer in combat. Reach a logout-capable
        // PZ before arming the concurrent accept and logout probe.
        keep_alive(client, return_to_pz(&mut peer, world)).await?;
        let position = tile(peer.world_spatial().actor_position)?;
        keep_alive(&mut peer, approach_position(client, position, world)).await?;
        let before_main = inventory_units(client)?;
        let before_peer = inventory_units(&peer)?;
        let id = open_reciprocal_trade(client, &mut peer, item, counter).await?;
        row.pass("request", "real-peer-offer-and-counter-opened");
        let command = runtime::PlayerTradeCommand::new(runtime::player_trade::Intent::Look {
            trade_id: id,
            counter_offer: false,
        })
        .ok_or("trade look encoding")?;
        let reply = runtime::send(client.session_mut(), &command).await?;
        let state = reply.state.as_ref().ok_or("look omitted trade state")?;
        if state.look.is_empty() {
            return Err("offered leaf look was empty".into());
        }
        row.pass("look", "offered-leaf-description");
        let command = runtime::PlayerTradeCommand::new(runtime::player_trade::Intent::Cancel)
            .ok_or("trade cancel encoding")?;
        let reply = runtime::send(client.session_mut(), &command).await?;
        let state = reply.state.as_ref().ok_or("active cancel omitted trade state")?;
        if reply.result != runtime::player_trade::ResultCode::Cancelled || state.phase != 4 {
            return Err("active trade cancellation did not close escrow".into());
        }
        peer.session_mut()
            .read_gated_delta(runtime::player_trade::STATE_DOMAIN_PLAYER_TRADE, 1)
            .await?;
        wait_inventory(client, &before_main).await?;
        wait_inventory(&mut peer, &before_peer).await?;
        row.pass(
            "cancel",
            "active-offer-closed-and-both-inventories-retained",
        );
        let expected_main = swapped_inventory(before_main, item, counter)?;
        let expected_peer = swapped_inventory(before_peer, counter, item)?;
        let id = open_reciprocal_trade(client, &mut peer, item, counter).await?;
        let accept = runtime::PlayerTradeCommand::new(runtime::player_trade::Intent::Accept {
            trade_id: id,
        })
        .ok_or("trade accept encoding")?;
        let first = runtime::send(client.session_mut(), &accept).await?;
        if first.result != runtime::player_trade::ResultCode::Accepted {
            return Err(format!("accept: first result={:?}", first.result).into());
        }
        let domain = runtime::player_trade::STATE_DOMAIN_PLAYER_TRADE;
        peer.session_mut().read_gated_delta(domain, 1).await?;
        let second = runtime::send(peer.session_mut(), &accept).await?;
        let state = second.state.as_ref().ok_or("second accept omitted trade state")?;
        if second.result != runtime::player_trade::ResultCode::Completed || state.phase != 4 {
            return Err(format!(
                "accept: second result={:?} phase={}",
                second.result, state.phase
            )
            .into());
        }
        client.session_mut().read_gated_delta(domain, 1).await?;
        wait_inventory(client, &expected_main).await?;
        wait_inventory(&mut peer, &expected_peer).await?;
        row.pass("accept", "both-accepts-and-exact-exchanged-custody");

        let item = trade_leaf(client, None).ok_or("logout-race: no carried leaf after exchange")?;
        let counter = trade_leaf(&peer, Some(item.item_definition_ref))
            .ok_or("logout-race: need distinguishable counter leaf after exchange")?;
        let raced_main = swapped_inventory(expected_main.clone(), item, counter)?;
        let raced_peer = swapped_inventory(expected_peer.clone(), counter, item)?;
        let id = open_reciprocal_trade(client, &mut peer, item, counter).await?;
        let accept = runtime::PlayerTradeCommand::new(runtime::player_trade::Intent::Accept {
            trade_id: id,
        })
        .ok_or("trade race encoding")?;
        if runtime::send(peer.session_mut(), &accept).await?.result
            != runtime::player_trade::ResultCode::Accepted
        {
            return Err("logout-race: first accept did not arm the race".into());
        }
        client.session_mut().read_gated_delta(domain, 1).await?;

        let (logout, final_accept) = tokio::join!(
            peer.session_mut().logout(),
            runtime::send(client.session_mut(), &accept),
        );
        let logout = logout?;
        peer_logged_out =
            logout.result == Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted);
        let accept = final_accept?;
        let (main, other) = match accept.result {
            runtime::player_trade::ResultCode::Completed => (raced_main, raced_peer),
            runtime::player_trade::ResultCode::Stale
            | runtime::player_trade::ResultCode::Cancelled => (expected_main, expected_peer),
            result => return Err(format!("logout-race: unexpected final accept {result:?}").into()),
        };
        if peer_logged_out {
            let old = peer.join_snapshot().game_session_id;
            let fresh = keep_alive(client, connect_character(clients, 0x81, 0)).await?;
            peer = fresh;
            peer_logged_out = false;
            let observed = inventory_units(&peer)?;
            if peer.join_snapshot().game_session_id == old || observed != other {
                return Err(format!("logout-race: fresh peer session={:?}, old={old:?}, inventory={observed:?}, expected={other:?}", peer.join_snapshot().game_session_id).into());
            }
        } else {
            if logout.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Busy) {
                return Err(format!("logout-race: unexpected logout {logout:?}").into());
            }
            keep_alive(client, inventory_after_trade(&mut peer, &other)).await?;
        }
        keep_alive(&mut peer, inventory_after_trade(client, &main)).await?;
        row.pass(
            "logout-race",
            format!("accept={:?} logout={:?} both-inventories-exact", accept.result, logout.result),
        );

        // Both custodies must survive a fresh session, not only the live projections.
        keep_alive(&mut peer, relog(client, clients)).await?;
        let observed = inventory_units(client)?;
        if observed != main {
            return Err(format!("relog-custody: inventory={observed:?}, expected={main:?}").into());
        }
        let old = peer.join_snapshot().game_session_id;
        let (result, cleanup, _, _) =
            keep_alive(client, super::logout_once(&mut peer)).await?;
        if result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
            return Err(format!("relog-custody: peer logout refused: {cleanup}").into());
        }
        peer_logged_out = true;
        peer = keep_alive(client, connect_character(clients, 0x81, 0)).await?;
        peer_logged_out = false;
        let observed = inventory_units(&peer)?;
        if peer.join_snapshot().game_session_id == old || observed != other {
            return Err(format!(
                "relog-custody: peer inventory={observed:?}, expected={other:?}"
            )
            .into());
        }
        row.pass(
            "relog-custody",
            "both-fresh-sessions-carry-the-exact-exchanged-inventories",
        );
        Ok(())
    }
    .await;
    if peer_logged_out {
        return result;
    }
    // Log the peer out even when it could not get back; that error is reported after.
    let returned = keep_alive(client, return_to_pz(&mut peer, world)).await;
    let (cleanup_result, cleanup, attempts, busy_timed_out) =
        keep_alive(client, super::fixture_logout_retrying_busy(&mut peer))
            .await
            .map_err(|error| {
                format!("trade peer cleanup logout failed: {error}; journey={result:?}")
            })?;
    if cleanup_result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("trade peer cleanup logout refused: {cleanup}; attempts={attempts}; busy_timed_out={busy_timed_out}; journey={result:?}").into());
    }
    returned?;
    result
}

async fn acquire_leaf(
    client: &mut DevClientSession,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    exclude: Option<std::num::NonZeroU32>,
) -> TestResult<oteryn_protocol_oteryn::item_view::ItemEntry> {
    for creature in ["oteryn:creature.rat", "oteryn:creature.poison_spider"] {
        if let Some(item) = trade_leaf(client, exclude) {
            return Ok(item);
        }
        travel_to_spawn(client, world, spawns, creature).await?;
        creature_sweep::restore_fixture_health(client).await?;
        client_hunt::hunt(client).await?;
    }
    trade_leaf(client, exclude).ok_or("acquisition: authored rat and spider hunts yielded no eligible carried leaf; source:apps/game-server/src/qualification/client_phases/hunt.rs:105".into())
}

fn trade_leaf(
    client: &DevClientSession,
    exclude: Option<std::num::NonZeroU32>,
) -> Option<oteryn_protocol_oteryn::item_view::ItemEntry> {
    client
        .inventory()?
        .entries
        .iter()
        .find(|item| Some(item.item_definition_ref) != exclude)
        .copied()
}

async fn open_reciprocal_trade(
    client: &mut DevClientSession,
    peer: &mut DevClientSession,
    item: oteryn_protocol_oteryn::item_view::ItemEntry,
    counter: oteryn_protocol_oteryn::item_view::ItemEntry,
) -> TestResult<[u8; 16]> {
    use oteryn_dev_client::client_runtime::player_trade as runtime;
    use runtime::player_trade::{Intent, ResultCode, STATE_DOMAIN_PLAYER_TRADE};
    let command = runtime::PlayerTradeCommand::new(Intent::Offer {
        partner: own(peer)?,
        item: item.handle.get(),
    })
    .ok_or("trade reopen encoding")?;
    let reopened = runtime::send(client.session_mut(), &command).await?;
    let state = reopened.state.as_ref().ok_or("offer omitted trade state")?;
    if reopened.result != ResultCode::Offered || state.phase != 1 || state.trade_id.is_some() {
        return Err(format!(
            "offer: expected initial offer without pair ID, observed {:?}",
            state
        )
        .into());
    }
    peer.session_mut()
        .read_gated_delta(STATE_DOMAIN_PLAYER_TRADE, 1)
        .await?;
    let command = runtime::PlayerTradeCommand::new(Intent::Offer {
        partner: own(client)?,
        item: counter.handle.get(),
    })
    .ok_or("counter offer encoding")?;
    let ready = runtime::send(peer.session_mut(), &command).await?;
    let state = ready
        .state
        .as_ref()
        .ok_or("counter offer omitted trade state")?;
    if ready.result != ResultCode::Offered || state.phase != 2 {
        return Err(format!(
            "accept: peer counter offer did not ready the trade: {:?}",
            ready.result
        )
        .into());
    }
    let id = state
        .trade_id
        .ok_or("counter: READY did not supply a pair ID")?;
    let delta = client
        .session_mut()
        .read_gated_delta(STATE_DOMAIN_PLAYER_TRADE, 1)
        .await?;
    // The server encodes this state with every trade extension of the connection.
    let own_state = client
        .session_mut()
        .decode_player_trade_state(&delta.payload)
        .map_err(|error| format!("ready counterpart state: {error:?}"))?;
    if own_state.trade_id != Some(id) || own_state.phase != 2 {
        return Err("counter: participants received different READY trade IDs".into());
    }
    Ok(id)
}

fn swapped_inventory(
    mut counts: BTreeMap<u32, u64>,
    sent: oteryn_protocol_oteryn::item_view::ItemEntry,
    received: oteryn_protocol_oteryn::item_view::ItemEntry,
) -> TestResult<BTreeMap<u32, u64>> {
    let key = sent.item_definition_ref.get();
    let available = counts
        .get_mut(&key)
        .ok_or("trade source absent from inventory")?;
    *available = available
        .checked_sub(u64::from(sent.count.get()))
        .ok_or("trade source underflow")?;
    if *available == 0 {
        counts.remove(&key);
    }
    *counts
        .entry(received.item_definition_ref.get())
        .or_default() += u64::from(received.count.get());
    Ok(counts)
}

async fn fund_market(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
    required: u64,
) -> TestResult {
    if fund_market_bank(client, clients, world, npcs, required, "E05/E07/S03", true).await? {
        locker(client, world).await?;
    }
    Ok(())
}

pub(super) async fn fund_market_bank(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
    required: u64,
    row: &str,
    reapproach_on_range_refusal: bool,
) -> TestResult<bool> {
    use super::client_row_e02::{backpack_coins, coin_refs, wait_coins};
    use super::full_row_e06::bank_balance;

    let before = bank_balance(clients, 1).await?;
    let needed = required.saturating_sub(before);
    if needed == 0 {
        return Ok(false);
    }
    let gap = "market-funding: no reachable authored Thais banker Naji for the gold deposit; source:content/world/npc-placements/placements-00500-00999.json";
    let banker = npcs
        .npcs
        .iter()
        .find(|npc| npc.key == "oteryn:npc.naji")
        .ok_or(gap)?;
    if route(world, tile(client.world_spatial().actor_position)?, |at| {
        banker
            .placements
            .iter()
            .any(|p| p.floor == at.floor && p.x.abs_diff(at.x).max(p.y.abs_diff(at.y)) <= 3)
    })
    .is_none()
    {
        return Err(gap.into());
    }

    let refs = coin_refs()?;
    let mut held = backpack_coins(client, refs)?;
    if held[0] + held[1] * 100 + held[2] * 10_000 < needed {
        character_prep::declare_seeded(
            row,
            "gold-coins-for-the-banker",
            "rat loot is random; the deposit and every later payment are played",
        );
        // One fixture entry holds at most one stack: whole hundreds go in as platinum coins.
        let (gold, platinum) = (needed % 100, needed / 100);
        let coins = [(3031, gold), (3035, platinum)]
            .into_iter()
            .filter(|&(_, count)| count > 0)
            .map(|(id, count)| Ok((id, u32::try_from(count)?)))
            .collect::<TestResult<Vec<_>>>()?;
        character_prep::grant_items(client, &coins).await?;
        // A fixture item shows in the next admission, not in the open session.
        relog(client, clients).await?;
        held[0] += gold;
        held[1] += platinum;
        wait_coins(client, refs, held, "market-funding").await?;
    }
    // Below the town no STEP route reaches the bank.
    town(client, world)
        .await
        .map_err(|error| format!("market-funding: {error}"))?;
    let actor = if reapproach_on_range_refusal {
        greet_banker(client, world, banker).await?
    } else {
        let actor = super::client_row_e02::approach(client, world, banker).await?;
        super::client_row_e01::talk(client, actor, "hi", None).await?;
        actor
    };
    let text = format!("deposit {needed} gold");
    let quote = super::client_row_e01::talk(client, actor, &text, None).await?;
    if !quote
        .lines
        .iter()
        .any(|line| line == &format!("Do you want to deposit {needed} gold?"))
    {
        return Err(format!(
            "market-funding: banker did not quote {needed} gold: {:?}",
            quote.lines
        )
        .into());
    }
    super::client_row_e01::talk(client, actor, "yes", None).await?;
    if bank_balance(clients, 1).await? != required {
        return Err(
            "market-funding: accepted dialogue did not credit exact required bank gold".into(),
        );
    }
    Ok(true)
}

/// The Market refuses with action 0 and code 15 while its book is busy, and nothing changed
/// (`dispatch/src/gameplay_transport/market.rs`); the player sends the request again.
async fn market_send(
    client: &mut DevClientSession,
    command: &oteryn_dev_client::client_runtime::market::MarketCommand,
) -> TestResult<oteryn_dev_client::client_runtime::market::MarketResponse> {
    const BOOK_BUSY: u8 = 15;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let result =
            oteryn_dev_client::client_runtime::market::send(client.session_mut(), command).await?;
        let busy = result
            .reply
            .as_ref()
            .is_some_and(|reply| reply.action == 0 && reply.code == BOOK_BUSY);
        if !busy || tokio::time::Instant::now() >= deadline {
            return Ok(result);
        }
        evidence("E2EF4_OBSERVATION E05 busy Market request repeated");
        client.service_liveness(Duration::from_millis(100)).await?;
    }
}

async fn market(
    row: &mut Row,
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
    spawns: &oteryn_world_bundle::spawn::Table,
) -> TestResult {
    use oteryn_dev_client::client_ui::market as ui;
    // The row walked to the depot locker before this journey.
    let mut panel = ui::MarketPanel {
        selected: true,
        ..Default::default()
    };
    let command = ui::request(&mut panel, ui::Intent::Wares).ok_or("market wares request input")?;
    let reply = market_send(client, &command).await?;
    if !ui::apply_result(&mut panel, &reply) {
        return Err(format!("browse: market wares: {:?}", reply.reply).into());
    }
    let definition = panel
        .rows
        .first()
        .ok_or("browse: native wares catalogue is empty")?
        .definition;
    panel.definition = definition;
    let command = ui::request(&mut panel, ui::Intent::Browse).ok_or("market book request input")?;
    let reply = market_send(client, &command).await?;
    if !ui::apply_result(&mut panel, &reply) {
        return Err(format!(
            "browse: advertised marketable definition {definition} refused: {:?}",
            reply.reply
        )
        .into());
    }
    row.pass("browse", "native-wares-and-advertised-item-book-decoded");
    let fee = oteryn_gameplay_economy::market::placement_fee(1, 1)
        .map_err(|error| format!("market fee: {error:?}"))?;
    fund_market(client, clients, world, npcs, 2 * fee + 1).await?;
    panel.sell = false;
    let command = ui::request(&mut panel, ui::Intent::CreateOffer).ok_or("market create input")?;
    let reply = market_send(client, &command).await?;
    if !ui::apply_result(&mut panel, &reply) {
        return Err(format!(
            "market-create-refused:{:?};no-minted-funds-or-premium",
            reply.reply
        )
        .into());
    }
    let id = reply.reply.ok_or("market create receipt missing")?.offer;
    let command = ui::request(&mut panel, ui::Intent::OwnOffers).ok_or("market own input")?;
    let reply = market_send(client, &command).await?;
    if !ui::apply_result(&mut panel, &reply)
        || !panel.rows.iter().any(|r| {
            r.offer == id && r.amount == 1 && r.price == 1 && r.definition == panel.definition
        })
    {
        return Err("created market offer absent or quantity/price differ".into());
    }
    row.pass("create", "own-offers-exact-id-definition-amount-price");
    panel.selected_offer = Some(id);
    let command = ui::request(&mut panel, ui::Intent::CancelOffer).ok_or("market cancel input")?;
    let reply = market_send(client, &command).await?;
    if !ui::apply_result(&mut panel, &reply) {
        return Err("market cancellation refused".into());
    }
    let command = ui::request(&mut panel, ui::Intent::OwnOffers).ok_or("market verify cancel")?;
    let reply = market_send(client, &command).await?;
    if !ui::apply_result(&mut panel, &reply) || panel.rows.iter().any(|r| r.offer == id) {
        return Err("cancelled offer remains active".into());
    }
    row.pass("cancel", "cancelled-id-absent-from-own-offers");
    let command = ui::request(&mut panel, ui::Intent::History).ok_or("market history input")?;
    let reply = market_send(client, &command).await?;
    if !ui::apply_result(&mut panel, &reply) || !panel.rows.iter().any(|entry| entry.offer == id) {
        return Err("history: cancelled offer absent from personal history".into());
    }
    let mut seller = keep_alive(client, connect_character(clients, 0x87, 0)).await?;
    let journey = market_settle(row, client, &mut seller, clients, world, spawns).await;
    let (result, reply, attempts, timeout) = fixture_logout_retrying_busy(&mut seller)
        .await
        .map_err(|error| {
            format!("market seller cleanup logout failed: {error}; journey={journey:?}")
        })?;
    if result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("market seller cleanup: {reply}; attempts={attempts}; busy_timed_out={timeout}; journey={journey:?}").into());
    }
    journey
}

/// A carried item whose market book the server opens, with its market client id. Leaves the
/// seller at a depot locker.
async fn marketable_leaf(
    seller: &mut DevClientSession,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
) -> TestResult<(oteryn_protocol_oteryn::item_view::ItemEntry, u32)> {
    use oteryn_protocol_oteryn::market::MarketRequest;

    let definitions = provisioning::item_index()?;
    let mut refused = BTreeMap::new();
    for creature in [
        None,
        Some("oteryn:creature.rat"),
        Some("oteryn:creature.poison_spider"),
    ] {
        if let Some(creature) = creature {
            travel_to_spawn(seller, world, spawns, creature).await?;
            creature_sweep::restore_fixture_health(seller).await?;
            client_hunt::hunt(seller).await?;
        }
        locker(seller, world).await?;
        let carried = seller
            .inventory()
            .ok_or("accept: seller inventory absent")?
            .entries
            .clone();
        for item in carried {
            let definition = item.item_definition_ref.get();
            let Some(client_id) = definitions
                .definition_at(item.item_definition_ref)
                .and_then(|(key, _)| key.strip_prefix("oteryn:item.tibia.i"))
                .and_then(|id| id.parse().ok())
            else {
                continue;
            };
            if refused.contains_key(&definition) {
                continue;
            }
            let book = super::full_row_e06::command(
                seller,
                MarketRequest {
                    action: 2,
                    definition,
                    offer: [0; 16],
                    amount: 0,
                    price: 0,
                    anonymous: false,
                    page: 0,
                },
            )
            .await?;
            if book.code == 1 {
                return Ok((item, client_id));
            }
            refused.insert(definition, (client_id, book.code));
        }
    }
    Err(format!(
        "accept: no marketable carried item after both hunts; refused definition=(client id, code): {refused:?}"
    )
    .into())
}

async fn market_settle(
    row: &mut Row,
    buyer: &mut DevClientSession,
    seller: &mut DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
) -> TestResult {
    use super::full_row_e06::{bank_balance, command};
    use super::full_row_e08::depot_intent;
    use super::full_row_e09::{depot_search, inbox};
    use oteryn_protocol_oteryn::{depot, market::MarketRequest};

    let (item, client_id) = keep_alive(buyer, marketable_leaf(seller, world, spawns)).await?;
    let definition = item.item_definition_ref.get();
    let market_request = |action, definition, offer, amount, price| MarketRequest {
        action,
        definition,
        offer,
        amount,
        price,
        anonymous: false,
        page: 0,
    };
    let opened = depot_intent(
        seller,
        depot::DepotIntent {
            town: None,
            box_number: 1,
            page: 0,
            action: depot::DepotAction::Browse,
        },
    )
    .await?;
    if opened.outcome != depot::DepotOutcome::Opened || opened.town.is_none() {
        return Err(format!("accept: seller depot browse refused {opened:?}").into());
    }
    let deposit = depot_intent(
        seller,
        depot::DepotIntent {
            town: opened.town,
            box_number: 1,
            page: 0,
            action: depot::DepotAction::Deposit(item.handle),
        },
    )
    .await?;
    if deposit.outcome != depot::DepotOutcome::Moved {
        return Err(format!("accept: seller depot deposit refused {deposit:?}").into());
    }
    let before = inbox(&depot_search(buyer, client_id).await?);
    let seller_gold = bank_balance(clients, 0).await?;
    let buyer_gold = bank_balance(clients, 1).await?;
    let quote = command(buyer, market_request(5, definition, [0; 16], 1, 1)).await?;
    if quote.code != 1 {
        return Err(format!("accept: funded buy offer refused code={}; need one gold escrow plus Market fee and current Premium", quote.code).into());
    }
    let accepted = command(seller, market_request(8, 0, quote.offer, 1, 0)).await?;
    if accepted.code != 1 {
        return Err(format!(
            "accept: cross-account seller refused code={}",
            accepted.code
        )
        .into());
    }
    let after = inbox(&depot_search(buyer, client_id).await?);
    let fee = oteryn_gameplay_economy::market::placement_fee(1, 1)
        .map_err(|error| format!("market fee: {error:?}"))?;
    let paid = bank_balance(clients, 0).await?;
    let charged = bank_balance(clients, 1).await?;
    if before.checked_add(1) != Some(after)
        || seller_gold.checked_add(1) != Some(paid)
        || buyer_gold.checked_sub(fee + 1) != Some(charged)
    {
        return Err(format!("accept: settlement custody mismatch inbox={before}->{after} seller={seller_gold}->{paid} buyer={buyer_gold}->{charged}").into());
    }
    row.pass(
        "accept",
        "cross-account-one-unit-inbox-and-exact-bank-deltas",
    );
    let history_request = market_request(4, 0, [0; 16], 0, 0);
    let buyer_history = command(buyer, history_request).await?;
    let seller_history = command(seller, history_request).await?;
    if !settled_offer(&buyer_history, quote.offer, definition)
        || !settled_offer(&seller_history, quote.offer, definition)
    {
        return Err("history: exact settled unit missing from a participant's history".into());
    }
    row.pass("history", "both-histories-contain-exact-settled-offer");

    // The settlement must be what two fresh sessions read, not only this pair's projections.
    let left = buyer.world_spatial().actor_position;
    keep_alive(seller, relog(buyer, clients)).await?;
    let old = seller.join_snapshot().game_session_id;
    let (result, reply, _, _) = keep_alive(buyer, super::logout_once(seller)).await?;
    if result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("relog-settlement: seller logout refused: {reply}").into());
    }
    *seller = keep_alive(buyer, connect_character(clients, 0x87, 0)).await?;
    if seller.join_snapshot().game_session_id == old {
        return Err("relog-settlement: the seller kept the old session".into());
    }
    let returned = buyer.world_spatial().actor_position;
    // A login may place the character beside its last tile, out of the locker's reach.
    keep_alive(seller, locker(buyer, world)).await?;
    let at = buyer.world_spatial().actor_position;
    let delivered = inbox(&depot_search(buyer, client_id).await.map_err(|error| {
        format!("relog-settlement: buyer left={left:?} returned={returned:?} at={at:?}: {error}")
    })?);
    let balances = (
        bank_balance(clients, 0).await?,
        bank_balance(clients, 1).await?,
    );
    let buyer_history = command(buyer, history_request).await?;
    let seller_history = command(seller, history_request).await?;
    if delivered != after
        || balances != (paid, charged)
        || !settled_offer(&buyer_history, quote.offer, definition)
        || !settled_offer(&seller_history, quote.offer, definition)
    {
        return Err(format!(
            "relog-settlement: inbox={after}->{delivered} banks=({paid}, {charged})->{balances:?} buyer={:?} seller={:?}",
            buyer_history.code, seller_history.code
        )
        .into());
    }
    row.pass(
        "relog-settlement",
        "fresh-sessions-read-the-delivered-unit-exact-balances-and-both-histories",
    );
    Ok(())
}

fn settled_offer(
    reply: &oteryn_protocol_oteryn::market::MarketReply,
    offer: [u8; 16],
    definition: u32,
) -> bool {
    reply.code == 1
        && reply.action == 4
        && reply.rows.iter().any(|entry| {
            entry.offer == offer
                && entry.definition == definition
                && entry.amount == 1
                && entry.price == 1
                && entry.state == 2
        })
}

/// Browses the stash. Browsing only reads, and a busy server answers Rejected: browse again.
/// A row handle is good only from a browse that opened.
async fn browse_stash(
    client: &mut DevClientSession,
    panel: &mut oteryn_dev_client::client_ui::stash::StashPanel,
    step: &str,
) -> TestResult {
    use oteryn_dev_client::{client_runtime::stash as runtime, client_ui::stash as ui};
    let until = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let command = ui::request(panel, ui::Intent::Refresh).ok_or("stash browse input")?;
        let reply = runtime::send(client.session_mut(), &command).await?;
        ui::apply_result(panel, &reply);
        match reply.reply.outcome {
            ui::stash::StashOutcome::Opened => return Ok(()),
            ui::stash::StashOutcome::Rejected if tokio::time::Instant::now() < until => {
                client.service_liveness(Duration::from_millis(250)).await?;
            }
            outcome => return Err(format!("stash browse {step}: {outcome:?}").into()),
        }
    }
}

async fn storage(
    row: &mut Row,
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
    spawns: &oteryn_world_bundle::spawn::Table,
) -> TestResult {
    use oteryn_dev_client::{client_runtime::stash as runtime, client_ui::stash as ui};
    use oteryn_protocol_oteryn::depot;
    // The row walked to the depot locker before this journey.
    let browse = super::full_row_e08::depot_intent(
        client,
        depot::DepotIntent {
            town: None,
            box_number: 1,
            page: 0,
            action: depot::DepotAction::Browse,
        },
    )
    .await?;
    if browse.outcome != depot::DepotOutcome::Opened || browse.town.is_none() {
        return Err(format!("depot browse: {browse:?}").into());
    }
    let leaf = client
        .inventory()
        .and_then(|inventory| inventory.entries.first())
        .copied()
        .ok_or("depot: need a real starter backpack leaf to deposit")?;
    let original = inventory_units(client)?;
    let mut deposited = original.clone();
    let definition = leaf.item_definition_ref.get();
    let carried = deposited
        .get_mut(&definition)
        .ok_or("depot source absent from inventory")?;
    *carried = carried
        .checked_sub(u64::from(leaf.count.get()))
        .ok_or("depot source underflow")?;
    if *carried == 0 {
        deposited.remove(&definition);
    }
    let moved = super::full_row_e08::depot_intent(
        client,
        depot::DepotIntent {
            town: browse.town,
            box_number: 1,
            page: 0,
            action: depot::DepotAction::Deposit(leaf.handle),
        },
    )
    .await?;
    if moved.outcome != depot::DepotOutcome::Moved || moved.total != browse.total.saturating_add(1)
    {
        return Err(format!("depot: deposit did not add an entry: {moved:?}").into());
    }
    wait_inventory(client, &deposited).await?;
    let current = super::full_row_e08::depot_intent(
        client,
        depot::DepotIntent {
            town: browse.town,
            box_number: 1,
            page: 0,
            action: depot::DepotAction::Browse,
        },
    )
    .await?;
    let stored = current
        .entries
        .first()
        .filter(|entry| entry.definition == definition && entry.count == leaf.count.get())
        .ok_or("depot: newly deposited entry absent from refreshed box")?;
    let restored = super::full_row_e08::depot_intent(
        client,
        depot::DepotIntent {
            town: browse.town,
            box_number: 1,
            page: 0,
            action: depot::DepotAction::Withdraw(stored.ordinal),
        },
    )
    .await?;
    if restored.outcome != depot::DepotOutcome::Moved || restored.total != browse.total {
        return Err(
            format!("depot: withdrawal did not remove deposited entry: {restored:?}").into(),
        );
    }
    wait_inventory(client, &original).await?;
    row.pass("depot", "exact-deposit-and-withdrawal-custody");
    let mut panel = ui::StashPanel {
        selected: true,
        ..Default::default()
    };
    browse_stash(client, &mut panel, "open").await?;
    let ware = provisioning::item_reference(&provisioning::item_index()?, STASH_WARE)?;
    let item = stash_stack(client, ware)
        .ok_or("no carried stack of at least two units for chosen-count withdrawal")?;
    let carried = inventory_units(client)?;
    let before: u64 = panel.rows.iter().map(|r| u64::from(r.quantity)).sum();
    // The window's inventory sync fills this list; a handle outside it is not a request.
    panel.carried = vec![item];
    let command =
        ui::request(&mut panel, ui::Intent::Stow(item.handle)).ok_or("stash stow input")?;
    let reply = runtime::send(client.session_mut(), &command).await?;
    ui::apply_result(&mut panel, &reply);
    if reply.reply.outcome != ui::stash::StashOutcome::Committed
        || reply.reply.stowed_quantity != item.count.get()
    {
        // The reply names no cause: a busy server answers Rejected as a real refusal does.
        return Err(format!(
            "stash stow: status={:?} {:?} item={item:?} panel-units={before} panel-rows={} carried-changed={}",
            reply.status,
            reply.reply,
            panel.rows.len(),
            inventory_units(client)? != carried
        )
        .into());
    }
    browse_stash(client, &mut panel, "after stow").await?;
    let after: u64 = panel.rows.iter().map(|r| u64::from(r.quantity)).sum();
    if after != before + u64::from(item.count.get()) {
        return Err("stash count delta differs from stowed quantity".into());
    }
    row.pass("stow", "stash-total-increased-by-exact-stack");
    let definitions = provisioning::item_index()?;
    let selected = panel
        .rows
        .iter()
        .position(|r| {
            definitions.definition_ref("Item", &r.definition_key, &r.definition_revision)
                == Some(item.item_definition_ref)
        })
        .ok_or("stowed definition absent from stash page")?;
    let command = ui::request(
        &mut panel,
        ui::Intent::Withdraw {
            row: selected,
            amount: 1,
        },
    )
    .ok_or("chosen-count withdrawal input")?;
    let reply = runtime::send(client.session_mut(), &command).await?;
    ui::apply_result(&mut panel, &reply);
    if reply.reply.outcome != ui::stash::StashOutcome::Committed {
        return Err(format!("withdraw refused: {reply:?}").into());
    }
    browse_stash(client, &mut panel, "after withdraw").await?;
    if panel
        .rows
        .iter()
        .map(|r| u64::from(r.quantity))
        .sum::<u64>()
        != after - 1
    {
        return Err("chosen one-unit withdrawal changed the wrong stash quantity".into());
    }
    let mut expected = carried;
    let units = expected
        .get_mut(&item.item_definition_ref.get())
        .ok_or("stowed inventory definition absent")?;
    *units = units
        .checked_sub(u64::from(item.count.get()) - 1)
        .ok_or("stow inventory underflow")?;
    wait_inventory(client, &expected).await?;
    row.pass(
        "chosen-withdraw",
        "one-unit-inventory-increase-and-one-unit-stash-decrease",
    );
    let retrieved = inbox_retrieval(client, clients, world, npcs, spawns).await?;
    row.pass(
        "inbox",
        "cancelled-sell-escrow-delivered-to-inbox-and-retrieved-with-exact-inventory-delta",
    );
    let expected = inventory_units(client)?;
    let stash_before: BTreeMap<_, _> = panel
        .rows
        .iter()
        .map(|r| (r.definition_key.clone(), r.quantity))
        .collect();
    relog(client, clients).await?;
    if inventory_units(client)? != expected {
        return Err("stash relog inventory changed".into());
    }
    browse_stash(client, &mut panel, "in a fresh session").await?;
    let stash_after: BTreeMap<_, _> = panel
        .rows
        .iter()
        .map(|r| (r.definition_key.clone(), r.quantity))
        .collect();
    if stash_after != stash_before {
        return Err("fresh-session stash differs from committed withdrawal".into());
    }
    let custody = super::full_row_e09::depot_search(client, retrieved).await?;
    if custody.outcome != oteryn_protocol_oteryn::depot_search::Outcome::NotFound {
        return Err(
            format!("relog-custody: retrieved item is back in custody: {custody:?}").into(),
        );
    }
    row.pass(
        "relog-custody",
        "fresh-session-exact-inventory-and-stash-and-empty-inbox",
    );
    Ok(())
}

/// Delivers one own item to the Inbox by cancelling its Market sell offer, then retrieves it
/// through depot search. Returns the item's client id, which custody no longer holds.
async fn inbox_retrieval(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
    spawns: &oteryn_world_bundle::spawn::Table,
) -> TestResult<u32> {
    use super::full_row_e06::{bank_balance, command};
    use super::full_row_e08::depot_intent;
    use super::full_row_e09::depot_search;
    use oteryn_protocol_oteryn::{
        depot,
        depot_search::{self as search, Outcome},
        market::MarketRequest,
    };

    let request = |action, definition, offer, amount, price| MarketRequest {
        action,
        definition,
        offer,
        amount,
        price,
        anonymous: false,
        page: 0,
    };
    let fee = oteryn_gameplay_economy::market::placement_fee(1, 1)
        .map_err(|error| format!("inbox: market fee: {error:?}"))?;
    fund_market(client, clients, world, npcs, fee)
        .await
        .map_err(|error| format!("inbox: {error}"))?;
    let (item, client_id) = match sellable_item(client).await? {
        Some(found) => found,
        None => {
            travel_to_spawn(client, world, spawns, "oteryn:creature.rat").await?;
            creature_sweep::restore_fixture_health(client).await?;
            client_hunt::hunt(client).await?;
            locker(client, world).await?;
            sellable_item(client)
                .await?
                .ok_or("inbox: need a carried marketable item with no stash units to sell")?
        }
    };
    let definition = item.item_definition_ref.get();
    let mut expected = inventory_units(client)?;
    let units = expected
        .get_mut(&definition)
        .ok_or("inbox: item absent from inventory")?;
    *units = units
        .checked_sub(u64::from(item.count.get()))
        .ok_or("inbox: inventory underflow")?;
    let opened = depot_intent(
        client,
        depot::DepotIntent {
            town: None,
            box_number: 1,
            page: 0,
            action: depot::DepotAction::Browse,
        },
    )
    .await?;
    if opened.outcome != depot::DepotOutcome::Opened || opened.town.is_none() {
        return Err(format!("inbox: depot browse refused {opened:?}").into());
    }
    let deposit = depot_intent(
        client,
        depot::DepotIntent {
            town: opened.town,
            box_number: 1,
            page: 0,
            action: depot::DepotAction::Deposit(item.handle),
        },
    )
    .await?;
    if deposit.outcome != depot::DepotOutcome::Moved {
        return Err(format!("inbox: depot deposit refused {deposit:?}").into());
    }
    let before = held(&depot_search(client, client_id).await?);
    let gold = bank_balance(clients, 1).await?;
    let offer = command(client, request(6, definition, [0; 16], 1, 1)).await?;
    if offer.code != 1 {
        return Err(format!("inbox: funded sell offer refused code={}", offer.code).into());
    }
    let cancelled = command(client, request(7, 0, offer.offer, 0, 0)).await?;
    if cancelled.code != 1 {
        return Err(format!("inbox: sell offer cancel refused code={}", cancelled.code).into());
    }
    let after = held(&depot_search(client, client_id).await?);
    let charged = bank_balance(clients, 1).await?;
    // One unit moved from the depot to the Inbox; only the placement fee was paid.
    if before.0.checked_sub(1) != Some(after.0)
        || before.1.checked_add(1) != Some(after.1)
        || gold.checked_sub(fee) != Some(charged)
    {
        return Err(format!("inbox: cancelled escrow custody mismatch (depot,inbox)={before:?}->{after:?} bank={gold}->{charged} fee={fee}").into());
    }
    let total = after
        .0
        .checked_add(after.1)
        .ok_or("inbox: custody total overflow")?;
    let payload = search::encode_request(search::Request::Retrieve {
        client_id,
        all: true,
    })
    .map_err(|error| format!("inbox: retrieval input: {error:?}"))?;
    let reply = client
        .session_mut()
        .settled_reply(
            search::CAPABILITY_DEPOT_SEARCH_V1,
            search::COMMAND_TYPE_DEPOT_SEARCH,
            &payload,
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("inbox: retrieval transport status={:?}", reply.status).into());
    }
    let retrieved = search::decode_reply(&reply.payload)
        .map_err(|error| format!("inbox: retrieval reply decode: {error:?}"))?;
    if retrieved.outcome != Outcome::Retrieved || retrieved.retrieved != total {
        return Err(
            format!("inbox: expected {total} retrieved units, observed {retrieved:?}").into(),
        );
    }
    let emptied = depot_search(client, client_id).await?;
    if emptied.outcome != Outcome::NotFound {
        return Err(format!("inbox: custody not empty after retrieval: {emptied:?}").into());
    }
    let units = expected
        .get_mut(&definition)
        .ok_or("inbox: item absent from expected inventory")?;
    *units = units
        .checked_add(u64::from(total))
        .ok_or("inbox: inventory overflow")?;
    wait_inventory(client, &expected)
        .await
        .map_err(|error| format!("inbox: {error}"))?;
    Ok(client_id)
}

/// The depot and Inbox units of one searched item.
fn held(reply: &oteryn_protocol_oteryn::depot_search::Reply) -> (u32, u32) {
    (
        reply.results.iter().map(|result| result.depot).sum(),
        super::full_row_e09::inbox(reply),
    )
}

/// A carried item the Market trades and the stash does not hold: retrieval serves stash units first.
async fn sellable_item(
    client: &mut DevClientSession,
) -> TestResult<Option<(oteryn_protocol_oteryn::item_view::ItemEntry, u32)>> {
    let definitions = provisioning::item_index()?;
    let entries = client
        .inventory()
        .ok_or("inbox: inventory snapshot absent")?
        .entries
        .clone();
    let mut tried = std::collections::BTreeSet::new();
    for item in entries {
        let definition = item.item_definition_ref.get();
        if !tried.insert(definition) {
            continue;
        }
        let Some(client_id) = definitions
            .definition_at(item.item_definition_ref)
            .and_then(|(key, _)| key.strip_prefix("oteryn:item.tibia.i"))
            .and_then(|id| id.parse::<u32>().ok())
        else {
            continue;
        };
        let book = super::full_row_e06::command(
            client,
            oteryn_protocol_oteryn::market::MarketRequest {
                action: 2,
                definition,
                offer: [0; 16],
                amount: 0,
                price: 0,
                anonymous: false,
                page: 0,
            },
        )
        .await?;
        match book.code {
            1 => {}
            // Not a Market ware.
            14 => continue,
            code => return Err(format!("inbox: market book refused code={code}").into()),
        }
        let stored = super::full_row_e09::depot_search(client, client_id).await?;
        if stored.results.iter().all(|result| result.stash == 0) {
            return Ok(Some((item, client_id)));
        }
    }
    Ok(None)
}

/// Where the S01 party forms: a protection zone a few steps from a sewer grate whose rats are
/// next to its return ladder. A creature that reaches a member anywhere else puts him in a
/// fight, and the server then refuses `/sharedxp` and a leave (`party_xp_command.rs`
/// `shared_xp_refused_in_fight`).
const PARTY_PLACE: TilePos = TilePos {
    x: 32342,
    y: 32223,
    floor: -7,
};

/// Starts both members beside each other at the meeting place and returns the peer.
async fn start_at_meeting_place(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
) -> TestResult<DevClientSession> {
    let spot = PARTY_PLACE;
    let beside = town_actions::offset(spot, 1, 0).ok_or("S01 fixture: no tile beside the place")?;
    if ![spot, beside]
        .into_iter()
        .all(|at| super::is_logout_rest_tile(world, at))
    {
        return Err(format!("S01 fixture: {spot:?} is no protection zone for two").into());
    }
    character_prep::declare_seeded(
        "S01",
        "placement",
        "the way to the rats leads through a corridor of them that outlasts the row for two starting characters",
    );
    let basis = spatial_basis::current(client)?;
    keep_alive(
        client,
        reset_fixture_position(clients, 0, basis.position(spot)),
    )
    .await?;
    full_e2ef5::player_logout(client).await?;
    reset_fixture_position(clients, 1, basis.position(beside)).await?;
    *client = connect_world(clients, 0x8d).await?;
    let peer = keep_alive(client, connect_character(clients, 0x82, 0)).await?;
    for (who, session, at) in [("leader", &*client, beside), ("peer", &peer, spot)] {
        let entered = tile(session.world_spatial().actor_position)?;
        // A creature on the tile moves the entry to a neighbour of it.
        if entered.floor != at.floor || town_actions::apart_from(entered, at) > 2 {
            return Err(
                format!("S01 fixture: {who} entered at {entered:?} instead of {at:?}").into(),
            );
        }
    }
    evidence(&format!("E2EF4_OBSERVATION S01 meeting-place={spot:?}"));
    Ok(peer)
}

/// Leads both members to a place beside an authored spawn that is at least two tiles wide, so
/// neither bars the other's way to the creature that comes to them.
async fn meet_in_the_open(
    client: &mut DevClientSession,
    peer: &mut DevClientSession,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    creature: &str,
) -> TestResult {
    let points = super::full_row_p05::spawn_points(spawns, creature);
    let free = |at: TilePos| {
        world
            .base()
            .tile(at.x, at.y, at.floor)
            .is_some_and(|tile| tile.walkable() && !tile.protection_zone())
    };
    let from = tile(peer.world_spatial().actor_position)?;
    let (spot, peer_path) = town_actions::nearest_town_goal(world, from, |at| {
        (points
            .iter()
            .any(|(point, _)| at.floor == point.floor && town_actions::apart_from(at, *point) <= 3)
            && [(-1, -1), (-1, 0), (0, -1), (0, 0)]
                .into_iter()
                .any(|(left, up)| {
                    [(0, 0), (1, 0), (0, 1), (1, 1)]
                        .into_iter()
                        .all(|(dx, dy)| {
                            town_actions::offset(at, left + dx, up + dy).is_some_and(free)
                        })
                }))
        .then_some(at)
    })
    .ok_or("shared-xp-split: no open place beside an authored spawn")?;
    let from = tile(client.world_spatial().actor_position)?;
    let beside = |at: TilePos| {
        at != spot
            && free(at)
            && at.floor == spot.floor
            && at.x.abs_diff(spot.x).max(at.y.abs_diff(spot.y)) == 1
    };
    let path = town_actions::town_action_route_avoiding(world, from, beside, true, |at| at != spot)
        .ok_or("shared-xp-split: no way to the peer's open place")?;
    // Both go at once, as a party does: one after the other costs the row a second long walk.
    let (peer_there, client_there) = tokio::join!(
        walk_town_actions(peer, world, &peer_path),
        walk_town_actions(client, world, &path)
    );
    peer_there?;
    client_there
}

/// Brings both members beside one live creature and names it; nobody has attacked it yet.
async fn surround_live_rat(
    client: &mut DevClientSession,
    peer: &mut DevClientSession,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    creature: &str,
) -> TestResult<EntityRef> {
    let started = tokio::time::Instant::now();
    meet_in_the_open(client, peer, world, spawns, creature).await?;
    let met = started.elapsed();
    // A live creature in view comes to the members. Walking on to the authored point leaves it,
    // and an emptied point fills again only after its minute.
    let name = super::creature_sweep::display_name(creature)?;
    let comes = tokio::time::Instant::now() + Duration::from_secs(10);
    let mut nearby = adjacent_creature(client).is_some();
    while !nearby
        && tokio::time::Instant::now() < comes
        && client.world_entities().is_some_and(|view| {
            view.iter()
                .any(|entry| super::creature_sweep::creature_named(entry, name))
        })
    {
        keep_alive(peer, async {
            client.service_liveness(Duration::from_millis(100)).await?;
            Ok(())
        })
        .await?;
        client.take_events();
        nearby = adjacent_creature(client).is_some();
    }
    if !nearby {
        keep_alive(peer, travel_to_spawn(client, world, spawns, creature)).await?;
    }
    evidence(&format!(
        "E2EF4_OBSERVATION S01 meet={met:?} find-creature={:?} came-by-itself={nearby}",
        started.elapsed().saturating_sub(met)
    ));
    let target = adjacent_creature(client)
        .ok_or("shared-xp-split: authored rat route produced no adjacent live creature")?;
    let at = client
        .world_entities()
        .and_then(|view| view.get(&target))
        .ok_or("shared-xp-split: visible rat disappeared before peer approach")?
        .position;
    let rat = tile(at)?;
    let first = tile(client.world_spatial().actor_position)?;
    let from = tile(peer.world_spatial().actor_position)?;
    let beside = |at: TilePos| {
        at != first
            && at != rat
            && at.floor == rat.floor
            && at.x.abs_diff(rat.x).max(at.y.abs_diff(rat.y)) <= 1
            && world
                .base()
                .tile(at.x, at.y, at.floor)
                .is_some_and(|tile| !tile.protection_zone())
    };
    let path = town_actions::town_action_route_avoiding(world, from, beside, true, |at| {
        at != first && at != rat
    })
    .ok_or("shared-xp-split: no reachable second attack tile beside the live rat")?;
    keep_alive(client, walk_town_actions(peer, world, &path)).await?;
    Ok(target)
}

async fn party(
    row: &mut Row,
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    rat_xp: i64,
) -> TestResult {
    use oteryn_dev_client::client_runtime::party as runtime;
    use runtime::party::{PartyDisposition, PartyIntent};
    async fn send(
        client: &mut DevClientSession,
        intent: Option<PartyIntent>,
    ) -> TestResult<runtime::party::PartyResult> {
        let command = match intent {
            Some(intent) => {
                runtime::PartyCommand::intent(intent).map_err(|e| format!("party input: {e:?}"))?
            }
            None => runtime::PartyCommand::query(),
        };
        // Busy changed nothing, and the combat lock refuses a leave for up to a minute.
        let leaving = matches!(intent, Some(PartyIntent::Leave));
        let started = tokio::time::Instant::now();
        let reply = loop {
            let reply = runtime::send(client.session_mut(), &command).await?;
            // The client empties a busy body; every other refusal names its disposition.
            let busy = reply.status == CommandStatus::Rejected && reply.operation.is_empty();
            character_prep::note_busy_answer(busy);
            if !busy || started.elapsed() >= Duration::from_secs(15) {
                let operation =
                    runtime::party::decode_party_result(&reply.operation).map_err(|e| {
                        let (status, payload) = (reply.status, &reply.operation);
                        format!("party operation: {status:?} {e:?} payload={payload:?}")
                    })?;
                match operation.disposition {
                    PartyDisposition::Ok => break reply,
                    PartyDisposition::LogoutBlocked
                        if leaving && started.elapsed() < Duration::from_secs(70) => {}
                    refused => return Err(format!("party refused: {refused:?}").into()),
                }
            }
            client.service_liveness(Duration::from_millis(250)).await?;
            client.take_events();
        };
        runtime::party::decode_party_result(
            reply.view.as_deref().ok_or("party current view absent")?,
        )
        .map_err(|e| format!("party view: {e:?}").into())
    }
    let journey = tokio::time::Instant::now();
    const RAT: &str = "oteryn:creature.rat";
    let mut peer = start_at_meeting_place(client, clients, world).await?;
    let result: TestResult = async {
        let position = tile(peer.world_spatial().actor_position)?;
        keep_alive(&mut peer, approach_position(client, position, world)).await?;
        send(client, Some(PartyIntent::Invite(own(&peer)?))).await?;
        let invitations = send(&mut peer, None).await?;
        let handle = invitations
            .invitations
            .first()
            .ok_or("party invitation not visible to peer")?
            .handle;
        row.pass("invite", "peer-current-query-has-invitation");
        let state = send(&mut peer, Some(PartyIntent::Accept(handle))).await?;
        if state.members.len() != 2 {
            return Err("party join did not produce two members".into());
        }
        row.pass("join", "two-current-members");
        let result = client
            .chat(&oteryn_dev_client::ChatIntent::Say {
                mode: oteryn_dev_client::ChatSpeechMode::Say,
                text: "/sharedxp on".into(),
            })
            .await?;
        if result.disposition != oteryn_dev_client::ChatDisposition::Ok
            || !send(client, None).await?.shared_xp_enabled
        {
            return Err(
                format!("shared XP toggle not reflected by party owner: {result:?}").into(),
            );
        }
        row.pass(
            "shared-xp-toggle",
            "leader-chat-toggle-current-state-enabled",
        );
        let state = send(client, None).await?;
        let member = state
            .members
            .iter()
            .find(|m| !m.leader)
            .ok_or("no nonleader member")?;
        let target_name = member.name.clone();
        let state = send(client, Some(PartyIntent::PassLeadership(member.handle))).await?;
        if !state
            .members
            .iter()
            .any(|m| m.leader && m.name == target_name)
        {
            return Err("leadership did not pass to selected member".into());
        }
        row.pass("leadership", "current-query-selected-member-is-leader");
        let split: TestResult = async {
            evidence(&format!("E2EF4_OBSERVATION S01 party-formed={:?}", journey.elapsed()));
            // Each member asks for his own facts at the same time.
            let (mine, theirs) = tokio::join!(
                async { TestResult::Ok((party_level(client).await?, party_base_vocation(client).await?)) },
                async {
                    TestResult::Ok((
                        party_level(&mut peer).await?,
                        party_base_vocation(&mut peer).await?,
                    ))
                }
            );
            let ((own_level, first_vocation), (peer_level, second_vocation)) = (mine?, theirs?);
            // A party shares experience only while its lowest level is two thirds of its highest.
            if own_level.min(peer_level) * 3 < own_level.max(peer_level) * 2 {
                return Err(format!("shared-xp-split: levels {own_level} and {peer_level} are too far apart to share experience").into());
            }
            let boost = keep_alive(&mut peer, client_daily_boost::reward_selection(client)).await?;
            let base = i64::try_from(client_daily_boost::boosted_xp(u64::try_from(rat_xp)?, RAT, &boost)?)?;
            let expected = two_member_share(base, [first_vocation, second_vocation])?;
            let mut attempt = 1;
            let target = loop {
                match surround_live_rat(client, &mut peer, world, spawns, RAT).await {
                    Ok(target) => break target,
                    // The cave has one-tile corridors: a member who met the rat there bars the
                    // other. Both walk on to the authored point and look for a rat again.
                    Err(error) if attempt < 3 => {
                        evidence(&format!("E2EF4_SHARED_XP approach={attempt} repeated after={error}"));
                        attempt += 1;
                    }
                    Err(error) => return Err(error),
                }
            };
            evidence(&format!("E2EF4_OBSERVATION S01 surrounded={:?}", journey.elapsed()));
            let attack = peer.session_mut().attack_target(Some(&target)).await?;
            if attack.disposition != oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok {
                return Err(format!("shared-xp-split: peer contribution refused: {attack:?}").into());
            }
            let attack = client.session_mut().attack_target(Some(&target)).await?;
            if attack.disposition != oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok {
                return Err(format!("shared-xp-split: main contribution refused: {attack:?}").into());
            }
            let death = keep_alive(&mut peer, committed_hunt_death(client, clients, None, RAT, target,
                tokio::time::Instant::now() + Duration::from_secs(45))).await?;
            let first = death.awards.get(&clients.characters[0]).copied();
            let second = death.awards.get(&clients.characters[1]).copied();
            if !death.shared || death.awards.len() != 2 || first.is_none() || second.is_none() {
                return Err(format!("shared-xp-split: exact kill settled with shared={} awards={:?} levels={own_level},{peer_level}; need positive awards for both eligible members; source:crates/gameplay/durability/src/durability/party_kill_xp.rs:1", death.shared, death.awards).into());
            }
            let occurrence = death.reward_occurrence.ok_or("shared-xp-split: principal reward occurrence absent")?;
            let mut database = sqlx::PgConnection::connect(clients.url).await?;
            let observed: Vec<(i64, i64)> = sqlx::query_as(
                "SELECT r.base_xp, m.raw_share FROM game_party_kill_xp_members p
                 JOIN game_party_kill_xp_members m USING (death_key)
                 JOIN game_party_kill_xp_receipts r USING (death_key)
                 WHERE coalesce(p.reward_occurrence_id,p.grouped_reward_id)=encode($1,'hex')::uuid LIMIT 3",
            ).bind(occurrence.as_slice()).fetch_all(&mut database).await?;
            let raw: Vec<_> = observed.iter().map(|&(_, share)| share).collect();
            if observed.iter().any(|&(receipt_base, _)| receipt_base != base)
                || !exact_party_share(&raw, expected)
            {
                return Err(format!("shared-xp-split: expected reference kill base={base} and two raw shares of {expected}; observed={observed:?}").into());
            }
            row.pass("shared-xp-split", format!("exact-rat-death-receipt-base={base}-both-raw-shares={expected}"));
            Ok(())
        }.await;
        // The leave below can still reach the journey's deadline, which would hide this error.
        evidence(&format!(
            "E2EF4_OBSERVATION S01 split-ended={:?} result={split:?}",
            journey.elapsed()
        ));
        let left: TestResult = async {
            // The leaver waits out his combat lock where no monster renews it, so he walks home
            // first. The other member walks home at the same time: a member who stands in the
            // cave meanwhile is hit again, and his own lock starts anew.
            let started = tokio::time::Instant::now();
            let leader = own(client)?.identity;
            evidence(&format!(
                "E2EF4_OBSERVATION S01 walk-home-start leader={:?} peer={:?}",
                client.actor_vitals(),
                peer.actor_vitals()
            ));
            let (home, peer_home) = tokio::join!(
                return_to_pz(client, world),
                follow_to_pz(&mut peer, leader, world)
            );
            let walked = started.elapsed();
            evidence(&format!("E2EF4_OBSERVATION S01 walk-home={walked:?}"));
            home?;
            keep_alive(&mut peer, send(client, Some(PartyIntent::Leave))).await?;
            peer_home?;
            evidence(&format!(
                "E2EF4_OBSERVATION S01 lock-wait={:?}",
                started.elapsed().saturating_sub(walked)
            ));
            if !send(client, None).await?.members.is_empty() {
                return Err("party leave retained membership".into());
            }
            row.pass("leave", "leaver-current-query-empty");
            Ok(())
        }
        .await;
        split?;
        left
    }
    .await;
    if let Err(error) = &result {
        // The leave and the way back can reach the journey's deadline, which would hide this.
        evidence(&format!(
            "E2EF4_OBSERVATION S01 journey-error={error} after={:?} leader={:?} peer={:?}",
            journey.elapsed(),
            client.actor_vitals(),
            peer.actor_vitals()
        ));
        let _ = keep_alive(&mut peer, send(client, Some(PartyIntent::Leave))).await;
    }
    // Log the peer out even when it could not get back; that error is reported after.
    let returned = keep_alive(client, return_to_pz(&mut peer, world)).await;
    let (cleanup_result, cleanup, attempts, busy_timed_out) =
        keep_alive(client, super::fixture_logout_retrying_busy(&mut peer))
            .await
            .map_err(|error| {
                format!("party peer cleanup logout failed: {error}; journey={result:?}")
            })?;
    if cleanup_result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("party peer cleanup logout refused: {cleanup}; attempts={attempts}; busy_timed_out={busy_timed_out}; journey={result:?}").into());
    }
    // The journey's own error comes first: a failed way back is mostly its consequence.
    result?;
    returned
}

/// Walks home behind the other member. The cave has one-tile corridors, and the first in one
/// fights the monster that bars it for longer than a walk waits for an occupied tile. The second
/// then walks on once the way is free; giving up would leave him in the cave until he dies.
/// Every other failure of the walk is returned at once.
async fn follow_to_pz(
    peer: &mut DevClientSession,
    leader: [u8; 16],
    world: &BundleWorld,
) -> TestResult {
    // As long as `fight_blocking_creature` lets one fight last.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    loop {
        let Err(error) = return_to_pz(peer, world).await else {
            return Ok(());
        };
        let at = tile(peer.world_spatial().actor_position)?;
        let behind_leader = peer.world_entities().is_some_and(|view| {
            view.others().any(|entry| {
                entry.entity.identity == leader
                    && tile(entry.position).is_ok_and(|ahead| {
                        ahead.floor == at.floor && town_actions::apart_from(ahead, at) <= 2
                    })
            })
        });
        let alive = peer.actor_vitals().is_none_or(|vitals| vitals.health > 0);
        if !behind_leader || !alive || tokio::time::Instant::now() >= deadline {
            return Err(error);
        }
        evidence(&format!(
            "E2EF4_OBSERVATION S01 peer waits behind the leader at={at:?} vitals={:?} after={error}",
            peer.actor_vitals()
        ));
        peer.service_liveness(Duration::from_millis(500)).await?;
    }
}

/// The name of the guild the S03 row founds.
const GUILD_NAME: &str = "Economy Row Guard";
/// The declared opponent of the S03 war part.
const OPPOSING_GUILD_NAME: &str = "Economy Row Rivals";
const GUILD_MOTD: &str = "E2EF4 message of the day";
/// Personal bank gold the leader puts into the guild bank, and what is taken out again.
const GUILD_DEPOSIT: u64 = 10;
const GUILD_WITHDRAWAL: u64 = 4;

async fn guild(
    row: &mut Row,
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
) -> TestResult {
    let mut peer = keep_alive(client, connect_character(clients, 0x88, 0)).await?;
    let journey = guild_journey(row, client, &mut peer, clients, world, npcs).await;
    // The peer leaves before the leader disbands, whatever the journey proved.
    let left = keep_alive(client, begin_guild_exit(&mut peer)).await;
    let disbanded = keep_alive(&mut peer, begin_guild_exit(client)).await;
    let left = match left {
        Ok(()) => keep_alive(client, await_no_guild(&mut peer)).await,
        failed => failed,
    };
    let disbanded = match disbanded {
        Ok(()) => keep_alive(&mut peer, await_no_guild(client)).await,
        failed => failed,
    };
    let (result, reply, attempts, timeout) =
        keep_alive(client, fixture_logout_retrying_busy(&mut peer))
            .await
            .map_err(|error| {
                format!("guild peer cleanup logout failed: {error}; journey={journey:?}")
            })?;
    if result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("guild peer cleanup: {reply}; attempts={attempts}; busy_timed_out={timeout}; journey={journey:?}").into());
    }
    journey?;
    left?;
    disbanded
}

async fn guild_journey(
    row: &mut Row,
    client: &mut DevClientSession,
    peer: &mut DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
) -> TestResult {
    use oteryn_dev_client::client_runtime::guild::{GuildCommand, guild as wire};

    // An earlier row can leave either character in a guild.
    keep_alive(peer, begin_guild_exit(client)).await?;
    keep_alive(client, begin_guild_exit(peer)).await?;
    keep_alive(peer, await_no_guild(client)).await?;
    keep_alive(client, await_no_guild(peer)).await?;
    character_prep::declare_seeded(
        "S03.full",
        "Premium for the guild leader",
        "founding needs current Premium, which no gameplay in this run earns",
    );
    keep_alive(peer, character_prep::grant_premium(client)).await?;
    let leader_name = own_name(client)?;
    let peer_name = own_name(peer)?;
    let founded = guild_act(
        client,
        "guild: found",
        GuildCommand::Intent(wire::GuildIntent::Found {
            name: GUILD_NAME.into(),
        }),
    )
    .await?;
    let guild = founded.guild;
    let summary = guild_summary(client, "guild").await?;
    if summary.guild != guild
        || summary.name != GUILD_NAME
        || summary.revision != 1
        || summary.own_rank != 1
        || summary.ranks != ["Leader", "Vice Leader", "Member"]
    {
        return Err(format!("guild: founded summary differs: {summary:?}").into());
    }
    guild_act(
        client,
        "guild: invite",
        GuildCommand::Intent(wire::GuildIntent::Invite {
            guild,
            name: peer_name.clone(),
        }),
    )
    .await?;
    guild_act(
        peer,
        "guild: join",
        GuildCommand::Intent(wire::GuildIntent::Join { guild }),
    )
    .await?;
    let member = guild_roster(client, guild, &leader_name, &peer_name, 3).await?;
    let joined = guild_summary(peer, "guild").await?;
    if joined.guild != guild || joined.own_rank != 3 || joined.revision != 3 {
        return Err(format!("guild: joined summary differs: {joined:?}").into());
    }
    row.pass(
        "guild",
        "founded-invited-joined-with-exact-summary-revision-and-roster",
    );

    // Each part reports its own gap, so a refused promotion does not hide the others.
    let mut result = Ok(());
    for part in [
        guild_ranks(row, client, peer, guild, member, &leader_name, &peer_name).await,
        guild_motd(row, client, peer, guild).await,
        guild_chat(row, client, peer, guild, &leader_name, &peer_name).await,
        guild_bank(row, client, peer, clients, world, npcs, guild).await,
        guild_relog(row, client, peer, clients, guild).await,
        guild_wars(row, client, peer, clients, guild).await,
    ] {
        if let Err(error) = part {
            evidence(&format!("E2EF4_GAP S03 {error}"));
            result = result.and(Err(error));
        }
    }
    result
}

/// What each side reserves for a war without a stake; source:
/// apps/game-server/migrations/3554_guild_war_escrow.sql `game_war_fee`.
const WAR_FEE: u64 = 1_000;

/// Gives the peer an active guild of its own and makes the founded guild active.
async fn seed_active_guilds(clients: &SeamClients<'_>, own: [u8; 16]) -> TestResult<[u8; 16]> {
    character_prep::declare_seeded(
        "S03.full",
        "an active opposing guild led by the peer, the active state of the founded guild and 1000 bank gold per leader",
        "a guild becomes active only with four vice leaders on separate Premium accounts and the row has two accounts",
    );
    for index in [1, 0] {
        super::full_row_e06::deposit_bank_gold(clients, index, "S03", i64::try_from(WAR_FEE)?)
            .await?;
    }
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let mut tx = database.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let activated = sqlx::query(
        "UPDATE game_guilds SET state=2,
             vice_deficit_since=floor(extract(epoch FROM transaction_timestamp())*1000)::bigint
         WHERE guild_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid AND state=1",
    )
    .bind(own.as_slice())
    .bind(clients.world.as_slice())
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if activated != 1 {
        return Err(format!("wars: fixture activated {activated} founded guilds").into());
    }
    let opposing: Vec<u8> = sqlx::query_scalar(
        "INSERT INTO game_guilds(guild_id,world_id,name,state,formation_deadline,
             vice_deficit_since,revision,created_at)
         SELECT uuidv7(),encode($1,'hex')::uuid,$2,2,now_ms+1209600000,now_ms,1,now_ms
         FROM (SELECT floor(extract(epoch FROM transaction_timestamp())*1000)::bigint AS now_ms) t
         RETURNING uuid_send(guild_id)",
    )
    .bind(clients.world.as_slice())
    .bind(OPPOSING_GUILD_NAME)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_guild_ranks(guild_id,level,name)
         SELECT encode($1,'hex')::uuid,level,name
         FROM (VALUES (1,'Leader'),(2,'Vice Leader'),(3,'Member')) AS ranks(level,name)",
    )
    .bind(&opposing)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_guild_members(character_id,guild_id,rank_level,title,joined_at)
         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,'',1)",
    )
    .bind(clients.characters[0].as_slice())
    .bind(&opposing)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_account_guild_leadership(account_id,guild_id,character_id)
         VALUES($1::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid)",
    )
    .bind(&clients.accounts[0])
    .bind(&opposing)
    .bind(clients.characters[0].as_slice())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    database.close().await?;
    Ok(opposing.as_slice().try_into()?)
}

/// Sends one war intent; `None` is a refusal that is not the server's busy answer.
async fn war_act(
    client: &mut DevClientSession,
    intent: oteryn_protocol_oteryn::guild_war::GuildWarIntent,
) -> TestResult<Option<[u8; 16]>> {
    use oteryn_protocol_oteryn::guild_war as wire;
    let payload = wire::encode_guild_war_intent(&intent)
        .map_err(|error| format!("wars: intent input: {error:?}"))?;
    let reply = character_prep::command_unless_busy(
        client,
        wire::CAPABILITY_GUILD_WAR_V1,
        wire::COMMAND_TYPE_GUILD_WAR_INTENT,
        &payload,
    )
    .await?;
    match reply.status {
        CommandStatus::Accepted => {
            let result = wire::decode_guild_war_result(&reply.payload)
                .map_err(|error| format!("wars: result decode: {error:?}"))?;
            if result.code != 1 {
                return Err(format!("wars: {intent:?} answered {result:?}").into());
            }
            Ok(Some(result.war))
        }
        CommandStatus::Rejected
            if !character_prep::is_busy_refusal(reply.status, &reply.payload) =>
        {
            Ok(None)
        }
        status => Err(format!("wars: {intent:?} status {status:?}").into()),
    }
}

/// The peer accepts one declaration, which the declaring leader withdraws, and refuses the next.
/// Each step moves exactly the war fee of the side it binds.
async fn guild_wars(
    row: &mut Row,
    client: &mut DevClientSession,
    peer: &mut DevClientSession,
    clients: &SeamClients<'_>,
    guild: [u8; 16],
) -> TestResult {
    use oteryn_dev_client::client_runtime::guild::{GuildCommand, guild as wire};
    use oteryn_protocol_oteryn::{guild_bank::GuildBankAction, guild_war::GuildWarIntent};

    guild_act(
        peer,
        "wars: peer leaves the founded guild",
        GuildCommand::Intent(wire::GuildIntent::Leave { guild }),
    )
    .await?;
    let opposing = seed_active_guilds(clients, guild).await?;
    let led = guild_summary(peer, "wars").await?;
    if led.guild != opposing || led.own_rank != 1 {
        return Err(format!("wars: peer does not lead the opposing guild: {led:?}").into());
    }
    let mut opening = [0; 2];
    for (index, (leader, own)) in [(&mut *client, guild), (&mut *peer, opposing)]
        .into_iter()
        .enumerate()
    {
        let paid = guild_bank_act(leader, own, GuildBankAction::Deposit(WAR_FEE)).await?;
        if paid.code != 1 || paid.guild_balance < WAR_FEE {
            return Err(format!("wars: war fee deposit refused: {paid:?}").into());
        }
        opening[index] = paid.guild_balance;
    }
    let declare = GuildWarIntent::Declare {
        opponent: opposing,
        frag_limit: 10,
        duration_days: 7,
    };
    let war = war_act(client, declare)
        .await?
        .ok_or("wars: declaration refused")?;
    guild_balances(
        client,
        peer,
        [guild, opposing],
        [opening[0] - WAR_FEE, opening[1]],
    )
    .await?;
    if let Some(second) = war_act(client, declare).await? {
        return Err(format!("wars: a second open declaration was accepted: {second:?}").into());
    }
    if war_act(peer, GuildWarIntent::Accept { war }).await? != Some(war) {
        return Err("wars: the opposing leader could not accept".into());
    }
    guild_balances(
        client,
        peer,
        [guild, opposing],
        opening.map(|balance| balance - WAR_FEE),
    )
    .await?;
    if war_act(client, GuildWarIntent::Cancel { war }).await? != Some(war) {
        return Err("wars: the declaring leader could not withdraw".into());
    }
    guild_balances(client, peer, [guild, opposing], opening).await?;

    // The refusal comes last: it closes the pair to new declarations for seven days.
    let war = war_act(client, declare)
        .await?
        .ok_or("wars: declaration after a withdrawal was refused")?;
    if war_act(peer, GuildWarIntent::Refuse { war }).await? != Some(war) {
        return Err("wars: the opposing leader could not refuse".into());
    }
    guild_balances(client, peer, [guild, opposing], opening).await?;
    if let Some(early) = war_act(client, declare).await? {
        return Err(
            format!("wars: a declaration right after a refusal was accepted: {early:?}").into(),
        );
    }
    guild_balances(client, peer, [guild, opposing], opening).await?;
    row.pass(
        "wars",
        "declare-duplicate-refusal-accept-withdraw-refuse-cooldown-with-exact-war-fees",
    );
    Ok(())
}

/// Requires the exact guild bank balances of both leaders' guilds.
async fn guild_balances(
    client: &mut DevClientSession,
    peer: &mut DevClientSession,
    guilds: [[u8; 16]; 2],
    expected: [u64; 2],
) -> TestResult {
    let observed = [
        guild_bank_ledger(client, guilds[0]).await?.guild_balance,
        guild_bank_ledger(peer, guilds[1]).await?.guild_balance,
    ];
    if observed != expected {
        return Err(
            format!("wars: guild banks expected {expected:?}, observed {observed:?}").into(),
        );
    }
    Ok(())
}

/// Renames the vice rank, then promotes the member to it and demotes him again.
async fn guild_ranks(
    row: &mut Row,
    client: &mut DevClientSession,
    peer: &mut DevClientSession,
    guild: [u8; 16],
    member: [u8; 16],
    leader_name: &str,
    peer_name: &str,
) -> TestResult {
    use oteryn_dev_client::client_runtime::guild::{GuildCommand, guild as wire};

    let mut summary = guild_summary(client, "ranks").await?;
    let names = ["Leader", "Deputy", "Member"].map(String::from).to_vec();
    guild_act(
        client,
        "ranks: rename",
        GuildCommand::SetMessage(wire::GuildTextIntent {
            guild,
            expected_revision: summary.revision,
            edit: wire::GuildTextEdit::RankName {
                level: 2,
                names: names.clone(),
            },
        }),
    )
    .await?;
    let renamed = guild_summary(peer, "ranks").await?;
    if renamed.ranks != names || renamed.revision != summary.revision + 1 {
        return Err(format!("ranks: rename not visible to the member: {renamed:?}").into());
    }
    summary = renamed;
    for level in [2, 3] {
        guild_act(
            client,
            "ranks: set rank (11 = target account is not Premium; source:crates/gameplay/durability/src/durability/guild/rank_mutation.rs:92)",
            GuildCommand::Intent(wire::GuildIntent::SetRank {
                guild,
                character: member,
                level,
                expected_revision: summary.revision,
            }),
        )
        .await?;
        guild_roster(client, guild, leader_name, peer_name, level).await?;
        let changed = guild_summary(peer, "ranks").await?;
        if changed.own_rank != level || changed.revision != summary.revision + 1 {
            return Err(format!("ranks: expected rank {level}, observed {changed:?}").into());
        }
        summary = changed;
    }
    row.pass(
        "ranks",
        "rename-promotion-and-demotion-read-by-both-members",
    );
    Ok(())
}

async fn guild_motd(
    row: &mut Row,
    client: &mut DevClientSession,
    peer: &mut DevClientSession,
    guild: [u8; 16],
) -> TestResult {
    use oteryn_dev_client::client_runtime::guild::{GuildCommand, guild as wire};

    let before = guild_summary(client, "motd").await?;
    guild_act(
        client,
        "motd: write",
        GuildCommand::SetMessage(wire::GuildTextIntent {
            guild,
            expected_revision: before.revision,
            edit: wire::GuildTextEdit::Message(GUILD_MOTD.into()),
        }),
    )
    .await?;
    for reader in [client, peer] {
        let after = guild_summary(reader, "motd").await?;
        if after.message != GUILD_MOTD || after.revision != before.revision + 1 {
            return Err(format!("motd: written message not read back: {after:?}").into());
        }
    }
    row.pass("motd", "exact-message-and-revision-read-by-both-members");
    Ok(())
}

/// How long a guild line is repeated while the server answers that chat is unavailable.
const GUILD_CHAT_RETRY: Duration = Duration::from_secs(10);

async fn guild_chat(
    row: &mut Row,
    client: &mut DevClientSession,
    peer: &mut DevClientSession,
    guild: [u8; 16],
    leader_name: &str,
    peer_name: &str,
) -> TestResult {
    for (from_leader, name, text) in [
        (true, leader_name, "E2EF4 guild leader line"),
        (false, peer_name, "E2EF4 guild member line"),
    ] {
        let speaker = if from_leader {
            &mut *client
        } else {
            &mut *peer
        };
        let rank = guild_summary(speaker, "chat").await?.own_rank;
        let deadline = tokio::time::Instant::now() + GUILD_CHAT_RETRY;
        // A busy server cannot confirm the speaker's guild and sends nothing: say it again.
        let sent = loop {
            let sent = speaker
                .chat(&oteryn_dev_client::ChatIntent::Guild { text: text.into() })
                .await?;
            if sent.disposition != oteryn_dev_client::ChatDisposition::ChatUnavailable
                || tokio::time::Instant::now() >= deadline
            {
                break sent;
            }
            evidence(&format!(
                "E2EF4_CHAT unavailable guild line repeated by={name}"
            ));
            speaker.service_liveness(Duration::from_millis(500)).await?;
        };
        if sent.disposition != oteryn_dev_client::ChatDisposition::Ok {
            return Err(format!("chat: {name} refused: {sent:?}").into());
        }
        for listener in [&mut *client, &mut *peer] {
            wait_guild_line(listener, guild, rank, name, text).await?;
        }
    }
    row.pass("chat", "guild-line-both-ways-with-exact-speaker-and-rank");
    Ok(())
}

async fn wait_guild_line(
    client: &mut DevClientSession,
    guild: [u8; 16],
    rank: u8,
    name: &str,
    text: &str,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        if client.chat_log().is_some_and(|log| {
            log.lines().any(|line| {
                matches!(line, oteryn_dev_client::ChatLine::Guild(line)
                    if line.guild_id == guild && line.rank == rank
                        && line.speaker_name == name && line.text == text)
            })
        }) {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("chat: a member did not receive {text:?} from {name}").into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
        client.take_events();
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "earning the deposited gold needs the whole world context"
)]
async fn guild_bank(
    row: &mut Row,
    client: &mut DevClientSession,
    peer: &mut DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
    guild: [u8; 16],
) -> TestResult {
    use super::full_row_e06::bank_balance;
    use oteryn_protocol_oteryn::guild_bank::GuildBankAction;

    keep_alive(
        peer,
        fund_market(client, clients, world, npcs, GUILD_DEPOSIT),
    )
    .await
    .map_err(|error| format!("bank: {error}"))?;
    let own = bank_balance(clients, 1).await?;
    let held = GUILD_DEPOSIT - GUILD_WITHDRAWAL;
    for (action, own_after, guild_after) in [
        (
            GuildBankAction::Deposit(GUILD_DEPOSIT),
            own.checked_sub(GUILD_DEPOSIT),
            GUILD_DEPOSIT,
        ),
        (
            GuildBankAction::Withdraw(GUILD_WITHDRAWAL),
            own.checked_sub(held),
            held,
        ),
    ] {
        let label = format!("bank: {action:?}");
        let reply = guild_bank_act(client, guild, action).await?;
        let stored = bank_balance(clients, 1).await?;
        if reply.code != 1
            || Some(reply.bank_balance) != own_after
            || reply.guild_balance != guild_after
            || Some(stored) != own_after
        {
            return Err(format!("{label}: expected own={own_after:?} guild={guild_after}, observed stored={stored} {reply:?}").into());
        }
    }
    // A plain member may not withdraw (code 2) and the refusal moves nothing.
    let refused = guild_bank_act(peer, guild, GuildBankAction::Withdraw(1)).await?;
    if refused.code != 2 {
        return Err(format!("bank: member withdrawal was not refused: {refused:?}").into());
    }
    let ledger = guild_bank_ledger(client, guild).await?;
    let mut entries: Vec<_> = ledger
        .entries
        .iter()
        .map(|entry| {
            (
                entry.ordinal,
                (entry.kind, entry.amount, entry.before, entry.after),
            )
        })
        .collect();
    entries.sort_unstable();
    if ledger.guild_balance != held
        || !entries.iter().map(|(_, entry)| *entry).eq([
            (1, GUILD_DEPOSIT, 0, GUILD_DEPOSIT),
            (2, GUILD_WITHDRAWAL, GUILD_DEPOSIT, held),
        ])
    {
        return Err(format!("bank: ledger differs from the two movements: {ledger:?}").into());
    }
    row.pass("bank", "exact-deposit-withdrawal-ledger-and-member-refusal");
    Ok(())
}

async fn guild_relog(
    row: &mut Row,
    client: &mut DevClientSession,
    peer: &mut DevClientSession,
    clients: &SeamClients<'_>,
    guild: [u8; 16],
) -> TestResult {
    use oteryn_protocol_oteryn::chat::guild_room::GuildRoomState;

    if !["motd", "bank"]
        .iter()
        .all(|step| row.passed.contains(step))
    {
        return Err("relog-guild-bank: need the written message and the guild bank gold".into());
    }
    let summary = guild_summary(client, "relog-guild-bank").await?;
    let ledger = guild_bank_ledger(client, guild).await?;
    keep_alive(peer, relog(client, clients)).await?;
    let fresh = guild_summary(client, "relog-guild-bank").await?;
    let fresh_ledger = guild_bank_ledger(client, guild).await?;
    if fresh != summary || fresh_ledger != ledger {
        return Err(format!(
            "relog-guild-bank: {summary:?}/{ledger:?} became {fresh:?}/{fresh_ledger:?}"
        )
        .into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let room = client.chat_log().map(|log| log.guild_room().clone());
        if matches!(&room, Some(GuildRoomState::Member { guild_id, rank: 1, motd })
            if *guild_id == guild && motd == GUILD_MOTD)
        {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("relog-guild-bank: guild room lacks the message: {room:?}").into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
        client.take_events();
    }
    row.pass(
        "relog-guild-bank",
        "fresh-session-same-guild-ledger-balance-and-room-message",
    );
    Ok(())
}

fn own_name(client: &DevClientSession) -> TestResult<String> {
    let entities = client.world_entities().ok_or("world entities missing")?;
    entities
        .iter()
        .find(|entity| entity.entity.identity == *entities.own_identity())
        .and_then(|entity| entity.display_name.as_ref())
        .ok_or("own display name missing")?
        .as_str()
        .map(str::to_owned)
        .map_err(|error| format!("invalid display name: {error:?}").into())
}

/// Sends one guild command. A refusal without a typed result is the busy answer, whose body the
/// client empties: nothing changed, so the command is sent again within the usual bound.
async fn guild_send(
    client: &mut DevClientSession,
    command: &oteryn_dev_client::client_runtime::guild::GuildCommand,
) -> TestResult<oteryn_dev_client::client_runtime::guild::GuildReply> {
    use oteryn_dev_client::client_runtime::guild::{self as runtime, GuildReply};
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    loop {
        let reply = runtime::send(client.session_mut(), command).await?;
        let busy = matches!(
            &reply,
            GuildReply::Intent {
                status: CommandStatus::Rejected,
                result: None
            } | GuildReply::Query {
                status: CommandStatus::Rejected,
                result: None
            }
        );
        character_prep::note_busy_answer(busy);
        if !busy {
            return Ok(reply);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("guild command still answered busy after 15 s".into());
        }
        client.service_liveness(Duration::from_millis(250)).await?;
    }
}

/// Sends one guild edit and requires its committed receipt (code 1).
async fn guild_act(
    client: &mut DevClientSession,
    step: &str,
    command: oteryn_dev_client::client_runtime::guild::GuildCommand,
) -> TestResult<oteryn_dev_client::client_runtime::guild::guild::GuildIntentResult> {
    use oteryn_dev_client::client_runtime::guild::GuildReply;
    match guild_send(client, &command).await? {
        GuildReply::Intent {
            status: CommandStatus::Accepted,
            result: Some(result),
        } if result.code == 1 => Ok(result),
        reply => Err(format!("{step} refused: {reply:?}").into()),
    }
}

async fn own_guild(
    client: &mut DevClientSession,
) -> TestResult<Option<oteryn_dev_client::client_runtime::guild::guild::GuildSummary>> {
    use oteryn_dev_client::client_runtime::guild::{self as runtime, GuildReply, guild as wire};
    let query = runtime::GuildCommand::Query(wire::GuildQuery::Own);
    match guild_send(client, &query).await? {
        GuildReply::Query {
            status: CommandStatus::Accepted,
            result: Some(wire::GuildQueryResult::Own(summary)),
        } => Ok(summary),
        reply => Err(format!("own guild query refused: {reply:?}").into()),
    }
}

async fn guild_summary(
    client: &mut DevClientSession,
    step: &str,
) -> TestResult<oteryn_dev_client::client_runtime::guild::guild::GuildSummary> {
    own_guild(client)
        .await?
        .ok_or_else(|| format!("{step}: own guild summary is absent").into())
}

/// Requires exactly the leader and the member at `rank`; returns the member's character id.
async fn guild_roster(
    client: &mut DevClientSession,
    guild: [u8; 16],
    leader_name: &str,
    peer_name: &str,
    rank: u8,
) -> TestResult<[u8; 16]> {
    use oteryn_dev_client::client_runtime::guild::{self as runtime, GuildReply, guild as wire};
    let query = runtime::GuildCommand::Query(wire::GuildQuery::Roster { guild, after: None });
    let reply = guild_send(client, &query).await?;
    if let GuildReply::Query {
        status: CommandStatus::Accepted,
        result: Some(wire::GuildQueryResult::Roster { members, .. }),
    } = &reply
        && members.len() == 2
        && members
            .iter()
            .any(|member| member.name == leader_name && member.level == 1)
        && let Some(member) = members
            .iter()
            .find(|member| member.name == peer_name && member.level == rank)
    {
        return Ok(member.character);
    }
    Err(format!(
        "guild roster lacks {leader_name} at rank 1 or {peer_name} at rank {rank}: {reply:?}"
    )
    .into())
}

async fn guild_bank_act(
    client: &mut DevClientSession,
    guild: [u8; 16],
    action: oteryn_protocol_oteryn::guild_bank::GuildBankAction,
) -> TestResult<oteryn_protocol_oteryn::guild_bank::GuildBankReply> {
    use oteryn_protocol_oteryn::guild_bank as wire;
    let payload = wire::encode_guild_bank_intent(&wire::GuildBankIntent { guild, action })
        .map_err(|error| format!("bank: intent input: {error:?}"))?;
    guild_bank_command(client, wire::COMMAND_TYPE_GUILD_BANK_INTENT, &payload).await
}

/// The guild balance and the newest ledger page.
async fn guild_bank_ledger(
    client: &mut DevClientSession,
    guild: [u8; 16],
) -> TestResult<oteryn_protocol_oteryn::guild_bank::GuildBankReply> {
    use oteryn_protocol_oteryn::guild_bank as wire;
    let payload = wire::encode_guild_bank_query(&wire::GuildBankQuery {
        guild: Some(guild),
        before: None,
        after_claim: None,
    })
    .map_err(|error| format!("bank: query input: {error:?}"))?;
    let reply = guild_bank_command(client, wire::COMMAND_TYPE_GUILD_BANK_QUERY, &payload).await?;
    if reply.code != 1 {
        return Err(format!("bank: ledger query refused: {reply:?}").into());
    }
    Ok(reply)
}

async fn guild_bank_command(
    client: &mut DevClientSession,
    kind: u32,
    payload: &[u8],
) -> TestResult<oteryn_protocol_oteryn::guild_bank::GuildBankReply> {
    use oteryn_protocol_oteryn::guild_bank as wire;
    let reply =
        character_prep::command_unless_busy(client, wire::CAPABILITY_GUILD_BANK_V1, kind, payload)
            .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!(
            "bank: command status {:?} payload={:?}",
            reply.status, reply.payload
        )
        .into());
    }
    wire::decode_guild_bank_reply(&reply.payload)
        .map_err(|error| format!("bank: reply decode: {error:?}").into())
}

/// Takes the character out of any guild: a leader empties the guild bank and disbands the guild,
/// a member leaves.
async fn begin_guild_exit(client: &mut DevClientSession) -> TestResult {
    use oteryn_dev_client::client_runtime::guild::{GuildCommand, guild as wire};
    use oteryn_protocol_oteryn::guild_bank::GuildBankAction;

    let Some(summary) = own_guild(client).await? else {
        return Ok(());
    };
    if summary.own_rank == 1 {
        let held = guild_bank_ledger(client, summary.guild)
            .await?
            .guild_balance;
        if held > 0 {
            let reply =
                guild_bank_act(client, summary.guild, GuildBankAction::Withdraw(held)).await?;
            if reply.code != 1 || reply.guild_balance != 0 {
                return Err(format!("guild cleanup: withdrawal refused: {reply:?}").into());
            }
        }
        let reply = guild_bank_act(
            client,
            summary.guild,
            GuildBankAction::Disband(summary.name.clone()),
        )
        .await?;
        if reply.code != 1 {
            return Err(format!("guild cleanup: disband refused: {reply:?}").into());
        }
    } else {
        guild_act(
            client,
            "guild cleanup: leave",
            GuildCommand::Intent(wire::GuildIntent::Leave {
                guild: summary.guild,
            }),
        )
        .await?;
    }
    Ok(())
}

/// Returns once the server no longer reports a membership. A disbanded guild keeps its leader
/// until the guild job, one pass each minute, removes it; the wait covers two passes. Source:
/// apps/game-server/src/node/guild_scheduler.rs.
async fn await_no_guild(client: &mut DevClientSession) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(130);
    while let Some(summary) = own_guild(client).await? {
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("guild cleanup: still a member of {}", summary.name).into());
        }
        verdict::Harness::global().bounded_wait(deadline, "guild-exit");
        client.service_liveness(Duration::from_secs(1)).await?;
        client.take_events();
    }
    Ok(())
}

async fn logout(
    row: &mut Row,
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    idle: TestResult<idle::Removal>,
) -> TestResult {
    // A death in an earlier row leaves this peer in its hometown, far from the Thais rats.
    let entry = spatial_basis::current(client)?.position(TOWN);
    keep_alive(client, reset_fixture_position(clients, 0, entry)).await?;
    keep_alive(client, logout_peer(row, clients, world, spawns)).await?;
    keep_alive(client, idle::report(row, clients, idle?)).await
}

fn is_no_logout(world: &BundleWorld, at: TilePos) -> bool {
    world
        .base()
        .tile(at.x, at.y, at.floor)
        .is_some_and(|tile| tile.no_logout())
}

/// Where a step leads when it enters no teleport.
fn on_foot(world: &BundleWorld, at: TilePos, direction: StepDirection) -> Option<TilePos> {
    destination(world, at, direction)
        .filter(|next| destination_with_teleports(world, at, direction, false) == Some(*next))
}

/// The tile, nearest to the town, from which one step leads onto an authored NOLOGOUT tile and
/// one step leads back. Protection zones come first: no monster can hold the character there.
fn beside_no_logout(world: &BundleWorld) -> Option<(TilePos, StepDirection)> {
    const STEPS: [(StepDirection, StepDirection, i16, i16); 4] = [
        (StepDirection::North, StepDirection::South, 0, 1),
        (StepDirection::East, StepDirection::West, -1, 0),
        (StepDirection::South, StepDirection::North, 0, -1),
        (StepDirection::West, StepDirection::East, 1, 0),
    ];
    world
        .base()
        .tiles()
        .filter(|(.., tile)| tile.no_logout())
        .flat_map(|(floor, x, y, _)| STEPS.map(|step| (TilePos { x, y, floor }, step)))
        .filter_map(|(at, (step, back, dx, dy))| {
            let start = town_actions::offset(at, dx, dy)?;
            (world.enterable(start)
                && world.enterable(at)
                && !is_no_logout(world, start)
                && world.facts().house_id(start).is_none()
                && on_foot(world, start, step) == Some(at)
                && on_foot(world, at, back) == Some(start))
            .then_some((start, step))
        })
        .min_by_key(|(start, _)| {
            let protected = world
                .base()
                .tile(start.x, start.y, start.floor)
                .is_some_and(|tile| tile.protection_zone());
            (
                !protected,
                town_actions::apart_from(*start, TOWN),
                start.floor.abs_diff(TOWN.floor),
            )
        })
}

async fn logout_peer(
    row: &mut Row,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
) -> TestResult {
    let mut peer = connect_character(clients, 0x83, 0).await?;
    return_to_pz(&mut peer, world).await?;
    let position = peer.world_spatial().actor_position;
    if !world
        .base()
        .tile(tile(position)?.x, tile(position)?.y, tile(position)?.floor)
        .is_some_and(|t| t.protection_zone())
    {
        let (_, cleanup, attempts, busy_timed_out) =
            super::fixture_logout_retrying_busy(&mut peer).await?;
        return Err(format!("logout peer is not on authored PZ tile: cleanup={cleanup}; attempts={attempts}; busy_timed_out={busy_timed_out}").into());
    }
    let session = peer.join_snapshot().game_session_id;
    let (result, logout, attempts, busy_timed_out) = super::logout_once(&mut peer).await?;
    if result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!(
            "PZ logout refused: {logout}; attempts={attempts}; busy_timed_out={busy_timed_out}"
        )
        .into());
    }
    row.pass("pz-logout", "authored-PZ-native-logout-accepted");
    drop(peer);
    let mut peer = connect_character(clients, 0x84, 0).await?;
    if peer.world_spatial().actor_position != position
        || peer.join_snapshot().game_session_id == session
    {
        return Err("fresh-login-position: saved PZ tile or session mismatch".into());
    }
    row.pass("relog-position", "fresh-session-at-the-saved-PZ-tile");

    let probes: TestResult = async {
        // On foot only: a quest teleport puts back a character without its level. Any other tile
        // that puts the character back is closed to it too, and the next way leads around it.
        let mut refused = std::collections::BTreeSet::new();
        let mut no_logout = loop {
            let from = tile(peer.world_spatial().actor_position)?;
            let Some(path) = route_with_landings(
                from,
                |at| is_no_logout(world, at),
                |at| !refused.contains(&at),
                |at, direction| on_foot(world, at, direction),
            ) else {
                break None;
            };
            let walked = walk(&mut peer, world, &path).await;
            let (entered, error) = match walked {
                Ok(()) => {
                    // A tile can put the character back after it accepted the step.
                    let settled = tokio::time::Instant::now() + Duration::from_secs(1);
                    while tokio::time::Instant::now() < settled {
                        peer.service_liveness(Duration::from_millis(25)).await?;
                    }
                    if is_no_logout(world, tile(peer.world_spatial().actor_position)?) {
                        break Some(Vec::new());
                    }
                    let goal = path
                        .iter()
                        .try_fold(from, |at, &direction| on_foot(world, at, direction));
                    (goal, "put back after the step was accepted".into())
                }
                Err(error) => (
                    error
                        .downcast_ref::<WalkLandingRedirect>()
                        .and_then(|redirect| redirect.expected),
                    error,
                ),
            };
            let here = tile(peer.world_spatial().actor_position)?;
            match entered {
                Some(tile) if refused.len() < 8 && refused.insert(tile) => {
                    evidence(&format!(
                        "E2EF4_OBSERVATION S09 put-back at={here:?} refused={tile:?} error={error}"
                    ));
                }
                _ => return Err(error),
            }
        };
        let placed = no_logout.is_none();
        if placed {
            fixture_logout_retrying_busy(&mut peer).await?;
            let (start, step) = beside_no_logout(world)
                .ok_or("nologout: the world has no authored NOLOGOUT tile with a way onto it")?;
            character_prep::declare_seeded(
                "S09",
                "placement",
                "no walking route leads from the town to a NOLOGOUT tile; the step onto it and the refusal are played",
            );
            character_prep::place_released_character(clients, 0, "S09", start, "beside a NOLOGOUT tile")
                .await?;
            peer = connect_character(clients, 0x84, 0).await?;
            let entered = tile(peer.world_spatial().actor_position)?;
            if entered != start {
                return Err(format!("nologout fixture: entered at {entered:?} instead of {start:?}").into());
            }
            no_logout = Some(vec![step]);
        }
        if let Some(path) = no_logout {
            walk(&mut peer, world, &path).await?;
            // A tile that puts the character back can do so after the step itself was accepted.
            let settled = tokio::time::Instant::now() + Duration::from_secs(1);
            while tokio::time::Instant::now() < settled {
                peer.service_liveness(Duration::from_millis(25)).await?;
            }
            let stood = tile(peer.world_spatial().actor_position)?;
            evidence(&format!(
                "E2EF4_OBSERVATION S09 logout-tile at={stood:?} no_logout={}",
                is_no_logout(world, stood)
            ));
            if !is_no_logout(world, stood) {
                return Err(format!("nologout: the character does not stand on a NOLOGOUT tile but on {stood:?}").into());
            }
            use oteryn_protocol_oteryn::{
                logout::LogoutResult,
                zones_nologout::{CAPABILITY_ZONES_NOLOGOUT_V1, NO_LOGOUT_MESSAGE, ServerMessage},
            };
            if !peer.selected_capabilities().contains(&CAPABILITY_ZONES_NOLOGOUT_V1) {
                return Err("nologout: the server notice capability was not selected".into());
            }
            peer.take_events();
            let response = peer.session_mut().logout().await?;
            if response.status != CommandStatus::Rejected || response.result != Some(LogoutResult::Busy) {
                return Err(format!("nologout: expected the native refusal, observed {response:?}").into());
            }
            tokio::time::timeout(Duration::from_secs(5), async {
                loop {
                    if peer.take_events().iter().any(|event| {
                        matches!(event, oteryn_dev_client::SessionEvent::ServerMessage(delta)
                            if matches!(&delta.value, ServerMessage::StatusText(text) if text == NO_LOGOUT_MESSAGE))
                    }) {
                        return TestResult::Ok(());
                    }
                    peer.service_liveness(Duration::from_millis(25)).await?;
                }
            })
            .await
            .map_err(|_| "nologout: no matching server notice after the refusal")??;
            row.pass("nologout", "authored-no-logout-server-notice-and-session-live");
        }
        if placed {
            // Back over the edge, where a logout is allowed, and home for the rats.
            let here = tile(peer.world_spatial().actor_position)?;
            let back = route_with_landings(
                here,
                |at| !is_no_logout(world, at),
                |_| true,
                |at, direction| on_foot(world, at, direction),
            )
            .ok_or("nologout: no step back from the NOLOGOUT tile")?;
            walk(&mut peer, world, &back).await?;
            fixture_logout_retrying_busy(&mut peer).await?;
            character_prep::place_released_character(clients, 0, "S09", TOWN, "town").await?;
            peer = connect_character(clients, 0x84, 0).await?;
        }
        travel_to_spawn(&mut peer, world, spawns, "oteryn:creature.rat").await?;
        if adjacent_creature(&peer).is_none() {
            return Err("fight-refusal: no adjacent live creature at authored rat route".into());
        }
        // This row needs the fight; E01 and E04 need the corpse. The refusal below proves the fight.
        if let Err(error) = client_hunt::hunt(&mut peer).await {
            evidence(&format!("E2EF4_OBSERVATION S09 hunt: {error}"));
        }
        // Busy decides nothing; the kill that was just settled can hold the character's owner.
        let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
        let response = loop {
            let response = peer.session_mut().logout().await?;
            if response.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Busy)
                || tokio::time::Instant::now() >= deadline
            {
                break response;
            }
            peer.service_liveness(Duration::from_millis(250)).await?;
        };
        if !matches!(response.result, Some(oteryn_protocol_oteryn::logout::LogoutResult::InFight { retry_after_ms }) if retry_after_ms > 0) {
            return Err(format!("fight-refusal: expected InFight after real combat, observed {response:?}").into());
        }
        row.pass("fight-refusal", "real-combat-logout-in-fight-with-retry");
        Ok(())
    }.await;
    if let Err(error) = &probes {
        evidence(&format!("E2EF4_GAP S09 {error}"));
        // Best effort: an unexpected accepted logout already released this session.
        match fixture_logout_retrying_busy(&mut peer).await {
            Ok((_, reply, ..)) => evidence(&format!("E2EF4_OBSERVATION S09 cleanup: {reply}")),
            Err(error) => evidence(&format!("E2EF4_GAP S09 cleanup: {error}")),
        }
        return probes;
    }
    return_to_pz(&mut peer, world).await?;
    let (result, reply, attempts, timeout) = fixture_logout_retrying_busy(&mut peer).await?;
    if result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!(
            "logout cleanup: {reply}; attempts={attempts}; busy_timed_out={timeout}"
        )
        .into());
    }
    Ok(())
}

fn adjacent_creature(client: &DevClientSession) -> Option<EntityRef> {
    let here = client.world_spatial().actor_position;
    client
        .world_entities()?
        .iter()
        .find(|entry| {
            entry.kind == oteryn_dev_client::EntityKind::Creature
                && entry.position.floor == here.floor
                && entry
                    .position
                    .x
                    .abs_diff(here.x)
                    .max(entry.position.y.abs_diff(here.y))
                    <= 1
        })
        .map(|entry| entry.entity)
}

async fn return_to_pz(client: &mut DevClientSession, world: &BundleWorld) -> TestResult {
    let from = tile(client.world_spatial().actor_position)?;
    // A rat hunt ends in the sewer, one ladder below the town.
    let path = town_actions::town_action_route(
        world,
        from,
        |at| {
            world
                .base()
                .tile(at.x, at.y, at.floor)
                .is_some_and(|tile| tile.protection_zone() && !tile.no_logout())
        },
        true,
    )
    .ok_or_else(|| format!("no reachable authored logout-capable PZ from {from:?}"))?;
    walk_town_actions(client, world, &path).await
}

async fn speech(
    row: &mut Row,
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
) -> TestResult {
    use oteryn_dev_client::{ChatDisposition, ChatIntent, ChatSpeechMode};
    // An earlier row can leave this peer in another town, where no town route leads.
    let entry = spatial_basis::current(client)?.position(TOWN);
    keep_alive(client, reset_fixture_position(clients, 0, entry)).await?;
    let mut peer = keep_alive(client, connect_character(clients, 0x86, 0)).await?;
    let journey: TestResult = async {
        let position = tile(peer.world_spatial().actor_position)?;
        keep_alive(&mut peer, approach_position(client, position, world)).await?;
        let speaker = own(client)?;
        for (action, mode, text) in [
            ("say", ChatSpeechMode::Say, "E2EF4 adjacent say"),
            ("whisper", ChatSpeechMode::Whisper, "E2EF4 adjacent whisper"),
        ] {
            let line = super::client_row_s18::speak(client, mode, text).await?;
            if !matches!(line, oteryn_dev_client::ChatLine::Local { speaker: actual, .. }
                if actual.identity == speaker.identity && actual.generation.get() == speaker.generation)
            {
                return Err(format!("{action}: wrong sender on echo").into());
            }
            wait_heard(&mut peer, speaker, mode, text, true).await?;
            row.pass(action, "exact-local-echo-and-adjacent-peer-line");
        }

        let speaker_at = tile(client.world_spatial().actor_position)?;
        let path = route(world, tile(peer.world_spatial().actor_position)?, |at| {
            let dx = at.x.abs_diff(speaker_at.x);
            let dy = at.y.abs_diff(speaker_at.y);
            at.floor == speaker_at.floor && dx <= 8 && dy <= 6 && (dx == 8 || dy == 6)
        }).ok_or("range: no walkable same-floor tile on the say/whisper boundary")?;
        keep_alive(client, walk(&mut peer, world, &path)).await?;
        super::client_row_s18::speak(client, ChatSpeechMode::Say, "E2EF4 boundary say").await?;
        wait_heard(&mut peer, speaker, ChatSpeechMode::Say, "E2EF4 boundary say", true).await?;
        super::client_row_s18::speak(client, ChatSpeechMode::Whisper, "E2EF4 private text").await?;
        wait_heard(&mut peer, speaker, ChatSpeechMode::Whisper, "pspsps", true).await?;
        if heard(&peer, speaker, ChatSpeechMode::Whisper, "E2EF4 private text") {
            return Err("range: distant whisper leaked its clear text".into());
        }
        let path = route(world, tile(peer.world_spatial().actor_position)?, |at| {
            let dx = at.x.abs_diff(speaker_at.x);
            let dy = at.y.abs_diff(speaker_at.y);
            at.floor == speaker_at.floor && ((dx == 9 && dy <= 6) || (dy == 7 && dx <= 8))
        }).ok_or("range: no walkable same-floor tile immediately outside the say boundary")?;
        keep_alive(client, walk(&mut peer, world, &path)).await?;
        super::client_row_s18::speak(client, ChatSpeechMode::Say, "E2EF4 outside say").await?;
        wait_heard(&mut peer, speaker, ChatSpeechMode::Say, "E2EF4 outside say", false).await?;
        row.pass("range", "say-boundary-inside-outside-and-obscured-whisper");

        Ok(())
    }.await;
    let (cleanup, reply, attempts, timeout) = fixture_logout_retrying_busy(&mut peer)
        .await
        .map_err(|error| {
            format!("speech peer cleanup logout failed: {error}; journey={journey:?}")
        })?;
    if cleanup != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("speech peer logout: {reply}; attempts={attempts}; busy_timed_out={timeout}; journey={journey:?}").into());
    }
    journey?;
    yell_levels(row, client, clients, world).await?;
    let mut mute = None;
    for index in 0..32 {
        let result = client
            .chat(&ChatIntent::Say {
                mode: ChatSpeechMode::Say,
                text: format!("E2EF4 mute {index}"),
            })
            .await?;
        if result.disposition == ChatDisposition::Muted && result.wait_seconds > 0 {
            row.pass("mute", "native-spam-gate-muted-with-positive-wait");
            mute = Some(
                tokio::time::Instant::now() + Duration::from_secs(u64::from(result.wait_seconds)),
            );
            break;
        }
    }
    let muted_until = mute.ok_or("mute: 32 lines in a row did not start a mute")?;

    // A fresh session keeps a running mute and speaks normally once it has ended.
    relog(client, clients).await?;
    let first = client
        .chat(&ChatIntent::Say {
            mode: ChatSpeechMode::Say,
            text: "E2EF4 first line after login".into(),
        })
        .await?;
    // The wait is rounded to whole seconds, so its last second proves nothing.
    let running = tokio::time::Instant::now() + Duration::from_secs(1) < muted_until;
    match first.disposition {
        ChatDisposition::Muted => {}
        ChatDisposition::Ok if !running => {}
        other => {
            return Err(
                format!("fresh-login: first line got {other:?}, mute running={running}").into(),
            );
        }
    }
    evidence(&format!(
        "E2EF4_OBSERVATION S18 fresh-login first line {:?} mute_running={running}",
        first.disposition
    ));
    while tokio::time::Instant::now() < muted_until + Duration::from_secs(1) {
        client.service_liveness(Duration::from_millis(200)).await?;
        client.take_events();
    }
    super::client_row_s18::speak(client, ChatSpeechMode::Say, "E2EF4 fresh login say").await?;
    row.pass(
        "fresh-login",
        "running-mute-kept-and-exact-echo-after-it-ended",
    );
    Ok(())
}

/// Below level 20 a yell needs level 2 and Premium; from level 20 on it needs neither. Three
/// declared speakers yell from a tile that say does not reach.
async fn yell_levels(
    row: &mut Row,
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
) -> TestResult {
    use oteryn_dev_client::{ChatDisposition, ChatIntent, ChatSpeechMode};

    character_prep::declare_seeded(
        "S18",
        "a level 8 speaker with Premium, a level 8 and a level 100 speaker without it",
        "the row cannot earn the levels; every line, refusal and range is played",
    );
    let here = tile(client.world_spatial().actor_position)?;
    let at = (9_u16..=14)
        .flat_map(|dx| (0_u16..=5).map(move |dy| (dx, dy)))
        .flat_map(|(dx, dy)| {
            [
                (here.x.checked_add(dx), here.y.checked_add(dy)),
                (here.x.checked_sub(dx), here.y.checked_add(dy)),
                (here.x.checked_add(dx), here.y.checked_sub(dy)),
                (here.x.checked_sub(dx), here.y.checked_sub(dy)),
            ]
        })
        .filter_map(|(x, y)| {
            Some(TilePos {
                x: x?,
                y: y?,
                floor: here.floor,
            })
        })
        .find(|&at| world.enterable(at) && route(world, at, |to| to == here).is_some())
        .ok_or("yell: no walkable tile beyond the say range")?;

    let premium = character_prep::dedicated_character(clients, "NODE_BOOT_W15C_ACCOUNT").await?;
    let free = character_prep::dedicated_character(clients, "NODE_BOOT_EXIVA_ACCOUNT_ID").await?;
    // Slot 4 is the C16c caster, an account without Premium.
    let veteran = SeamClients {
        accounts: clients
            .accounts
            .get(4..5)
            .ok_or("yell: C16c account absent")?,
        characters: clients
            .characters
            .get(4..5)
            .ok_or("yell: C16c character absent")?,
        ..*clients
    };
    for (scope, profile, level, admitted, text, action) in [
        (
            premium.clients(clients),
            "c05-exiva",
            8,
            true,
            "E2EF4 PREMIUM YELL",
            Some("yell"),
        ),
        (
            free.clients(clients),
            "c05-exiva",
            8,
            false,
            "E2EF4 FREE YELL",
            None,
        ),
        (
            veteran,
            "c16c-sorcerer",
            100,
            true,
            "E2EF4 LEVEL YELL",
            Some("yell-level-premium"),
        ),
    ] {
        // These seeded accounts have no Platform login; the row proves speech, not admission.
        evidence(&format!(
            "E2EF4_SEEDED S18 speaker admitted with the local signer: {text}"
        ));
        let mut speaker = keep_alive(
            client,
            with_local_admission(prepared_speaker(&scope, profile, at)),
        )
        .await?;
        let journey: TestResult = async {
            let observed = general_stats::query(&mut speaker, 1).await?.0.level;
            if observed != level {
                return Err(format!("{text}: speaker level {observed}, expected {level}").into());
            }
            let sender = own(&speaker)?;
            let reply = speaker
                .chat(&ChatIntent::Say {
                    mode: ChatSpeechMode::Yell,
                    text: text.to_lowercase(),
                })
                .await?;
            let expected = if admitted {
                ChatDisposition::Ok
            } else {
                ChatDisposition::LevelTooLow
            };
            if reply.disposition != expected {
                return Err(format!("{text}: expected {expected:?}, observed {reply:?}").into());
            }
            if admitted {
                wait_heard(&mut speaker, sender, ChatSpeechMode::Yell, text, true).await?;
            }
            wait_heard(client, sender, ChatSpeechMode::Yell, text, admitted).await
        }
        .await;
        let left = keep_alive(client, super::full_e2ef5::player_logout(&mut speaker)).await;
        journey?;
        left?;
        match action {
            Some("yell") => row.pass(
                "yell",
                "uppercase-local-echo-and-peer-line-beyond-say-range",
            ),
            Some(action) => row.pass(
                action,
                "level-8-premium-and-level-100-admitted-level-8-free-refused",
            ),
            None => {}
        }
    }
    Ok(())
}

/// Admits one declared speaker at `at` with its fixture build.
async fn prepared_speaker(
    scope: &SeamClients<'_>,
    profile: &str,
    at: TilePos,
) -> TestResult<DevClientSession> {
    let mut seed = connect_character(scope, 0x89, 0).await?;
    request_fixture_control(
        uuid_text(seed.join_snapshot().game_session_id.as_bytes()),
        "--profile",
        profile.to_owned(),
    )
    .await?;
    super::full_e2ef5::player_logout(&mut seed).await?;
    drop(seed);
    character_prep::place_released_character(scope, 0, "S18", at, "yell beyond the say range")
        .await?;
    connect_character(scope, 0x8a, 0).await
}

fn heard(
    client: &DevClientSession,
    sender: EntityRef,
    expected_mode: oteryn_dev_client::ChatSpeechMode,
    expected_text: &str,
) -> bool {
    client.chat_log().is_some_and(|log| {
        log.lines().any(|line| matches!(
        line, oteryn_dev_client::ChatLine::Local { speaker, mode, text, .. }
            if speaker.identity == sender.identity && speaker.generation.get() == sender.generation
                && *mode == expected_mode && text == expected_text
    ))
    })
}

async fn wait_heard(
    client: &mut DevClientSession,
    sender: EntityRef,
    mode: oteryn_dev_client::ChatSpeechMode,
    text: &str,
    expected: bool,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    loop {
        if heard(client, sender, mode, text) {
            return if expected {
                Ok(())
            } else {
                Err(format!("range: peer unexpectedly heard {text:?}").into())
            };
        }
        if tokio::time::Instant::now() >= deadline {
            return if expected {
                Err(format!("range: peer did not hear {text:?}").into())
            } else {
                Ok(())
            };
        }
        client.service_liveness(Duration::from_millis(25)).await?;
        client.take_events();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn economy_journey_can_leave_the_rat_sewer_through_the_authored_exit() -> TestResult {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| -> Result<(), String> {
                let (world, _, _) = compiled_town_bundle().map_err(|error| error.to_string())?;
                let sewer = TilePos {
                    x: 32369,
                    y: 32212,
                    floor: -8,
                };
                assert!(route(&world, sewer, |at| at == TOWN).is_none());
                let actions = town_return_route(&world, sewer).ok_or("no sewer return route")?;
                assert!(actions.iter().any(|action| matches!(
                    action,
                    TownAction::ChangeFloor { landing, .. } if landing.floor == TOWN.floor
                )));
                Ok(())
            })?
            .join()
            .map_err(|_| "economy sewer return check panicked")??;
        Ok(())
    }

    #[test]
    fn speech_requires_fresh_login_evidence() {
        let mut row = Row::new("E2EF4", "S18", S18);
        for action in [
            "say",
            "whisper",
            "yell",
            "range",
            "yell-level-premium",
            "mute",
        ] {
            row.pass(action, "observed");
        }
        assert!(
            !row.complete(),
            "speech without fresh admission is incomplete"
        );
    }

    #[test]
    fn a_buy_and_ordinary_sale_cannot_qualify_shop() {
        let mut row = Row::new("E2EF4", "E01", E01);
        for action in [
            "greet",
            "look",
            "buy",
            "sell",
            "deposit",
            "withdraw",
            "transfer",
            "relog-inventory-bank",
        ] {
            row.pass(action, "observed");
        }
        assert!(!row.complete());
        row.pass("sell-all", "observed");
        assert!(row.complete());
    }

    #[test]
    fn magic_upgrades_admit_only_upgrades_of_full_stacks() {
        assert_eq!(magic_upgrades([103, 100, 0], [3, 1, 1]), Some((1, 1)));
        assert_eq!(magic_upgrades([103, 100, 0], [3, 101, 0]), Some((1, 0)));
        // Lost, created and downgraded coins.
        assert_eq!(magic_upgrades([103, 100, 0], [3, 100, 0]), None);
        assert_eq!(magic_upgrades([103, 100, 0], [53, 100, 1]), None);
        assert_eq!(magic_upgrades([3, 100, 1], [3, 200, 0]), None);
    }

    #[test]
    fn denomination_plans_require_the_exact_source_and_preserve_value() {
        assert_eq!(exchange_counts([99, 0, 0], COIN_STEPS[0]), None);
        assert_eq!(exchange_counts([0, 99, 0], COIN_STEPS[2]), None);
        assert_eq!(exchange_counts([100, u64::MAX, 0], COIN_STEPS[0]), None);
        for [a, b] in [
            [COIN_STEPS[0], COIN_STEPS[1]],
            [COIN_STEPS[2], COIN_STEPS[3]],
        ] {
            assert_eq!(
                exchange_counts(a.0, a).and_then(|count| exchange_counts(count, b)),
                Some(a.0)
            );
        }
    }

    #[test]
    fn an_offer_from_another_book_does_not_qualify_settlement() {
        use oteryn_protocol_oteryn::market::{MarketReply, MarketRow};
        let offer = [1; 16];
        let mut reply = MarketReply {
            action: 4,
            code: 1,
            offer: [0; 16],
            rows: vec![MarketRow {
                offer,
                definition: 10,
                side: 1,
                amount: 1,
                price: 1,
                state: 2,
                expires_at_us: None,
                occurred_at_us: None,
                holder_name: None,
                anonymous: false,
            }],
        };
        assert!(settled_offer(&reply, offer, 10));
        assert!(!settled_offer(&reply, offer, 11));
        reply.rows[0].state = 1;
        assert!(!settled_offer(&reply, offer, 10));
    }
}

async fn while_servicing<T, P>(
    operation: impl Future<Output = TestResult<T>>,
    parked: &mut P,
    mut service: impl AsyncFnMut(&mut P) -> TestResult,
) -> TestResult<T> {
    let (done, mut stop) = tokio::sync::oneshot::channel();
    let (result, liveness) = tokio::join!(
        async {
            let result = operation.await;
            let _ = done.send(());
            result
        },
        async {
            while stop
                .try_recv()
                .is_err_and(|error| error == tokio::sync::oneshot::error::TryRecvError::Empty)
            {
                service(parked).await?;
            }
            Ok::<_, Box<dyn std::error::Error>>(())
        },
    );
    // A broken parked connection must reach the caller, even if the operation
    // also failed an assertion, so the family discards unusable sessions.
    liveness?;
    result
}

pub(super) async fn keep_alive<T>(
    parked: &mut DevClientSession,
    operation: impl Future<Output = TestResult<T>>,
) -> TestResult<T> {
    while_servicing(operation, parked, async |session| {
        session.service_liveness(Duration::from_millis(100)).await?;
        session.take_events();
        Ok(())
    })
    .await
}

#[test]
fn parked_session_is_serviced_until_operation_completes() -> TestResult {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async {
        let mut probes = 0;
        let (ready, response) = tokio::sync::oneshot::channel();
        let mut ready = Some(ready);
        let op = async {
            tokio::time::timeout(Duration::from_millis(100), response).await??;
            Ok(())
        };
        while_servicing(op, &mut probes, async |probes| {
            *probes += 1;
            if let Some(ready) = ready.take() {
                let _ = ready.send(());
            }
            tokio::task::yield_now().await;
            Ok(())
        })
        .await?;
        assert!(probes > 0);
        Ok(())
    })
}

async fn party_level(client: &mut DevClientSession) -> TestResult<u32> {
    Ok(general_stats::query(client, 1).await?.0.level)
}

async fn party_base_vocation(client: &mut DevClientSession) -> TestResult<u8> {
    let (_, vocation) = general_stats::query(client, 1).await?;
    match vocation {
        Some(1) => Ok(0),
        Some(id @ 2..=11) => Ok((id - 2) / 2 + 1),
        _ => Err("shared-xp-split: native vocation unavailable".into()),
    }
}

// Independent reference oracle for two players contributing the entire rat pool,
// without summoned attackers, event rates or Animus mastery adjustments.
fn two_member_share(base: i64, [first, second]: [u8; 2]) -> TestResult<i64> {
    let bonus = if first != 0 && second != 0 && first != second {
        30
    } else if base >= 20 {
        20
    } else {
        0
    };
    let numerator = i128::from(base) * (100 + bonus);
    Ok(i64::try_from((numerator + 199) / 200)?)
}

fn exact_party_share(raw: &[i64], expected: i64) -> bool {
    expected > 0 && raw == [expected; 2]
}

async fn finish_row(
    client: &mut Option<DevClientSession>,
    previous: &mut Option<oteryn_protocol_oteryn::GameSessionId>,
    row: Row,
    result: TestResult,
) {
    if let Err(error) = &result {
        evidence(&format!("E2EF4_GAP row-error {error}"));
        ROW_FAILED.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    if let Some(primary) = client.as_ref() {
        *previous = Some(primary.join_snapshot().game_session_id);
    }
    verify_primary(client, &result, async |primary| {
        if let Err(error) = primary.service_liveness(Duration::from_millis(25)).await {
            evidence(&format!("E2EF4_GAP primary-session {error}"));
            return Err(error.into());
        }
        Ok(())
    })
    .await;
    row.finish(&require_platform_admission(result));
}

async fn verify_primary<T>(
    slot: &mut Option<T>,
    result: &TestResult,
    probe: impl AsyncFnOnce(&mut T) -> TestResult,
) {
    if result.is_err()
        && let Some(primary) = slot.as_mut()
        && probe(primary).await.is_err()
    {
        *slot = None;
    }
}

pub(super) fn require_platform_admission(result: TestResult) -> TestResult {
    result.and_then(|()| {
        if platform_admission_active() {
            Ok(())
        } else {
            Err(super::full_row_c02::PLATFORM_ADMISSION_GAP.into())
        }
    })
}

#[cfg(test)]
mod review_regressions {
    use super::*;

    #[test]
    fn review_equal_but_wrong_party_share_fails() -> TestResult {
        let plain_rat_share = two_member_share(5, [1, 1])?;
        assert_eq!(plain_rat_share, 3);
        assert!(!exact_party_share(&[4, 4], plain_rat_share));
        assert!(exact_party_share(&[3, 3], plain_rat_share));
        assert_eq!(two_member_share(5, [1, 2])?, 4);
        assert_eq!(two_member_share(20, [0, 1])?, 12);
        Ok(())
    }

    #[test]
    fn review_fixture_only_success_cannot_qualify_platform_admission() -> TestResult {
        assert!(require_platform_admission(Ok(())).is_err());
        tokio::runtime::Builder::new_current_thread()
            .build()?
            .block_on(with_platform_admission(async {
                require_platform_admission(Ok(()))
            }))
    }

    #[test]
    fn review_primary_probe_controls_reuse_after_transport_failure() -> TestResult {
        let rt = tokio::runtime::Builder::new_current_thread().build()?;
        rt.block_on(async {
            let transport = Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof).into());
            let mut slot = Some(());
            verify_primary(&mut slot, &transport, async |_| Ok(())).await;
            assert!(
                slot.is_some(),
                "a peer failure must leave the healthy primary available"
            );
            verify_primary(&mut slot, &transport, async |_| {
                Err("primary poisoned".into())
            })
            .await;
            assert!(
                slot.is_none(),
                "a failed primary probe must discard the session"
            );
            Ok(())
        })
    }
}
