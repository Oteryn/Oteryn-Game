//! M06: keys and level/quest door predicates, exercised through native player commands.
//!
//! Each step sends the real USE beside an authored public door, on its own character:
//! 1. USE a locked key door with no key: `Locked`, no step, door still shut.
//! 2. USE-WITH a key of another number: refused, door still shut. The matching key opens the
//!    door in one map revision.
//! 3. USE a level door below its level: `Locked`, no step. At the level the same USE commits
//!    and carries the player into the doorway.
//! 4. USE a quest door before its storage: `Locked`, no step. With the storage the same USE
//!    commits and carries the player into the doorway.
//! 5. After a fresh admission beside each door the durable level and storage still open them.
//!
//! The keys, the level, the quest storage and the place beside each door are declared fixtures:
//! the row proves what a door does with them, not how a player earns them.

use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, encode_item_use_intent,
};

#[derive(Clone, Copy, Debug)]
struct Door {
    at: TilePos,
    ordinal: u8,
    appearance: u16,
    action: u16,
}

fn doors(bytes: &[u8], world: &BundleWorld) -> TestResult<Vec<Door>> {
    let mut found = Vec::new();
    oteryn_world_bundle::bundle::visit(bytes, |manifest, sector| {
        for tile in sector.tiles {
            let at = TilePos {
                x: tile.x,
                y: tile.y,
                floor: sector.floor,
            };
            for (ordinal, item) in tile.items.iter().filter(|item| item.depth == 0).enumerate() {
                let Some(action) = item.attrs.action.filter(|action| *action != 0) else {
                    continue;
                };
                let Ok(ordinal) = u8::try_from(ordinal) else {
                    continue;
                };
                let Some(appearance) =
                    crate::map::palette_appearance(&manifest.palette[item.palette as usize].key)
                else {
                    continue;
                };
                if world.facts().doors().at(at) {
                    found.push(Door {
                        at,
                        ordinal,
                        appearance,
                        action,
                    });
                }
            }
        }
        Ok(())
    })?;
    found.sort_by_key(|door| (door.at, door.ordinal));
    Ok(found)
}

fn target(world: &BundleWorld, door: Door, revision: u64) -> TestResult<WorldObjectTarget> {
    let key = crate::map::view::placement_key(door.at, door.ordinal).ok_or("M06 placement key")?;
    let mut placement = world.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    Ok(WorldObjectTarget {
        placement,
        expected_revision: revision,
    })
}

/// The copper key definition of the native M06 key fixture.
const COPPER_KEY: u32 = 2967;
/// The locked, authored pose of a key door.
const LOCKED_KEY_DOOR: u16 = 1628;
/// The level of the qualified knight; the row picks a level door that a new character fails.
const KNIGHT_LEVEL: u32 = 100;
const RAVEN_DOOR: u16 = 10137;
const RAVEN_QUEST: &str = "oteryn:quest.the_white_raven_monastery_quest";
const RAVEN_TRACK: &str = "oteryn:quest-progress/quest/u7_24/the_white_raven_monastery/door";

fn requirement(world: &BundleWorld, door: &Door) -> Option<crate::map::door::DoorEntryRequirement> {
    let key = crate::map::view::placement_key(door.at, door.ordinal)?;
    world.facts().doors().opening_requirement(key)
}

fn nearest(
    world: &BundleWorld,
    authored: &[Door],
    what: &str,
    wanted: impl Fn(&Door) -> bool,
) -> TestResult<(Door, TilePos)> {
    client_row_m05::nearest_public_door(
        world,
        TOWN,
        authored.iter().copied().filter(|door| wanted(door)),
        |door| door.at,
    )
    .ok_or_else(|| format!("no public authored {what} door").into())
}

async fn use_door(
    client: &mut DevClientSession,
    world: &BundleWorld,
    door: Door,
) -> TestResult<UseDisposition> {
    let revision = pose(client, door)?.0;
    let target = target(world, door, revision)?;
    Ok(client
        .use_object(&target.placement, revision)
        .await?
        .disposition)
}

/// The revision and appearance of the door that the player's own map shows.
fn pose(client: &mut DevClientSession, door: Door) -> TestResult<(u64, u16)> {
    client
        .session_mut()
        .world_map_snapshot()
        .into_iter()
        .flat_map(|map| map.tiles)
        .filter(|cell| tile(cell.position).ok() == Some(door.at))
        .flat_map(|cell| cell.items)
        .find_map(|item| match item.origin {
            oteryn_protocol_oteryn::world_map::MapOrigin::BaseOrdinal {
                ordinal,
                object_revision,
            } if ordinal == door.ordinal => Some((object_revision, item.appearance_id)),
            _ => None,
        })
        .ok_or_else(|| format!("door {:?} is not on the player's map", door.at).into())
}

/// USE `door` and require `Locked` with the player and the door where they were.
async fn stays_shut(
    client: &mut DevClientSession,
    world: &BundleWorld,
    door: Door,
    step: &str,
) -> TestResult {
    let before = (client.world_spatial().actor_position, pose(client, door)?);
    let answer = use_door(client, world, door).await?;
    client.service_liveness(Duration::from_millis(500)).await?;
    client.take_events();
    let after = (client.world_spatial().actor_position, pose(client, door)?);
    if answer != UseDisposition::Locked || before != after {
        return Err(format!(
            "{step} observed={answer:?} {before:?}->{after:?}; need Locked and no change"
        )
        .into());
    }
    evidence(&format!("M06_CHECK {step} door={:?} locked", door.at));
    Ok(())
}

/// USE `door` and require the commit, the open pose and the step into the doorway.
async fn lets_in(
    client: &mut DevClientSession,
    world: &BundleWorld,
    door: Door,
    step: &str,
) -> TestResult {
    let answer = use_door(client, world, door).await?;
    if answer != UseDisposition::Committed {
        return Err(format!("{step} observed={answer:?}; need Committed").into());
    }
    character_prep::await_state(
        client,
        &format!("{step} player in the doorway {:?}", door.at),
        |client, _| {
            (tile(client.world_spatial().actor_position).ok() == Some(door.at)
                && pose(client, door).is_ok_and(|(_, shown)| shown != door.appearance))
            .then_some(())
        },
    )
    .await?;
    evidence(&format!("M06_CHECK {step} door={:?} entered", door.at));
    Ok(())
}

async fn use_key_on_door(
    client: &mut DevClientSession,
    world: &BundleWorld,
    door: Door,
) -> TestResult<(CommandStatus, UseDisposition)> {
    let revision = pose(client, door)?.0;
    let intent = UseIntent {
        target: UseTarget::Item(full_row_w19b::handle(client, COPPER_KEY)?),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(target(world, door, revision)?)),
        use_with_position: None,
    };
    let payload = encode_item_use_intent(&intent)
        .map_err(|error| format!("M06 USE-WITH encode: {error:?}"))?;
    let reply = client.session_mut().world_context_use(&payload).await?;
    let disposition = crate::qualification::decode_use_reply(&reply.payload)
        .map_err(|error| format!("M06 USE-WITH reply {:?}: {error:?}", reply.status))?;
    Ok((reply.status, disposition))
}

/// Admit the row's character beside a door.
async fn admit_beside(
    clients: &SeamClients<'_>,
    tag: u8,
    beside: TilePos,
) -> TestResult<DevClientSession> {
    character_prep::place_released_character(
        clients,
        1,
        "M06.full",
        beside,
        "the row proves the door, not the way to it",
    )
    .await?;
    connect_world(clients, tag).await
}

async fn journey(clients: &SeamClients<'_>, world: &BundleWorld, bytes: &[u8]) -> TestResult {
    use crate::map::door::DoorEntryRequirement;
    let authored = doors(bytes, world)?;
    // A key of the next number must exist for the wrong-key step, so the last number is left out.
    let (key, by_key) = nearest(world, &authored, "locked key", |door| {
        door.appearance == LOCKED_KEY_DOOR && door.action < u16::MAX
    })?;
    let (level, by_level) = nearest(world, &authored, "level", |door| {
        matches!(requirement(world, door),
            Some(DoorEntryRequirement::Level(level)) if (10..=KNIGHT_LEVEL).contains(&level))
    })?;
    let (quest, by_quest) = nearest(world, &authored, "quest", |door| {
        requirement(world, door) == Some(DoorEntryRequirement::Storage(RAVEN_DOOR))
    })?;
    character_prep::declare_seeded(
        "M06.full",
        &format!(
            "copper keys {} and {}, knight level {KNIGHT_LEVEL}, {RAVEN_TRACK}=1, places beside {:?} {:?} {:?}",
            key.action + 1,
            key.action,
            key.at,
            level.at,
            quest.at
        ),
        "the row proves the door predicates, not how a player earns them",
    );

    let mut client = admit_beside(clients, 0xb6, by_key).await?;
    stays_shut(&mut client, world, key, "step-1-key-door-without-a-key").await?;
    character_prep::seed_numbered_key(clients, 1, &mut client, COPPER_KEY, key.action + 1).await?;
    drop(client);
    let mut client = connect_world(clients, 0xb7).await?;
    let before = pose(&mut client, key)?;
    let wrong = use_key_on_door(&mut client, world, key).await?;
    client.service_liveness(Duration::from_millis(500)).await?;
    client.take_events();
    if wrong.1 == UseDisposition::Committed || pose(&mut client, key)? != before {
        return Err(format!(
            "step-2-wrong-key observed={wrong:?} {before:?}->{:?}",
            pose(&mut client, key)?
        )
        .into());
    }
    evidence(&format!("M06_CHECK step-2-wrong-key observed={wrong:?}"));
    renumber_key(clients, &mut client, key.action).await?;
    drop(client);
    let mut client = connect_world(clients, 0xb8).await?;
    let before = pose(&mut client, key)?;
    let right = use_key_on_door(&mut client, world, key).await?;
    if right != (CommandStatus::Accepted, UseDisposition::Committed) {
        return Err(format!("step-2-matching-key observed={right:?}; need Committed").into());
    }
    character_prep::await_state(
        &mut client,
        &format!("step-2 key door {:?} open", key.at),
        |client, _| {
            pose(client, key)
                .is_ok_and(|shown| shown.0 == before.0 + 1 && shown.1 != LOCKED_KEY_DOOR)
                .then_some(())
        },
    )
    .await?;
    evidence("M06_CHECK step-2-matching-key door-open");
    harness_support::seed_logout(&mut client).await?;
    drop(client);

    let mut client = admit_beside(clients, 0xb9, by_level).await?;
    stays_shut(&mut client, world, level, "step-3-below-the-level").await?;
    harness_support::seed_logout(&mut client).await?;
    drop(client);
    let mut client = admit_beside(clients, 0xba, by_quest).await?;
    stays_shut(&mut client, world, quest, "step-4-before-the-storage").await?;
    harness_support::seed_logout(&mut client).await?;
    drop(client);

    character_prep::prepare_build(clients, 1, KNIGHT_LEVEL, "knight").await?;
    character_prep::seed_quest_track(clients, 1, RAVEN_QUEST, RAVEN_TRACK, 1).await?;
    for (tag, step, door, beside) in [
        (0xbb, "step-3-at-the-level", level, by_level),
        (0xbc, "step-4-with-the-storage", quest, by_quest),
        (0xbd, "step-5-level-door-after-relog", level, by_level),
        (0xbe, "step-5-quest-door-after-relog", quest, by_quest),
    ] {
        let mut client = admit_beside(clients, tag, beside).await?;
        lets_in(&mut client, world, door, step).await?;
        // A doorway can lie in a no-logout zone; the place beside the door let the row log out.
        let back = route(world, door.at, |at| at == beside)
            .ok_or_else(|| format!("{step} no step back out of the doorway {:?}", door.at))?;
        walk(&mut client, world, &back).await?;
        harness_support::seed_logout(&mut client).await?;
    }
    Ok(())
}

/// Give the released character's one key another number; keys keep their number in play.
async fn renumber_key(
    clients: &SeamClients<'_>,
    client: &mut DevClientSession,
    number: u16,
) -> TestResult {
    use sqlx::Connection as _;
    harness_support::seed_logout(client).await?;
    wait_character_released(clients, 1).await?;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let mut tx = db.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let changed = sqlx::query(
        "UPDATE game_item_keys k SET key_number=$3
           FROM game_item_container_slots s
           JOIN game_item_container_entries e ON e.parent_item_instance_id=s.item_instance_id
          WHERE k.item_instance_id=e.item_instance_id
            AND s.character_id=encode($1,'hex')::uuid AND s.world_id=encode($2,'hex')::uuid",
    )
    .bind(clients.characters[1].as_slice())
    .bind(clients.world.as_slice())
    .bind(i32::from(number))
    .execute(&mut *tx)
    .await?;
    if changed.rows_affected() != 1 {
        return Err(format!(
            "M06 key renumbering touched {} keys",
            changed.rows_affected()
        )
        .into());
    }
    tx.commit().await?;
    Ok(())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    character_prep::indexed_with_dedicated_character(
        "M06.full",
        clients,
        "NODE_BOOT_M06_ACCOUNT",
        async |clients, _fixture| report(clients).await,
    )
    .await;
}

async fn report(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result: TestResult = verdict::observe(async {
        let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
        let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
        let world = load_world(
            bytes.clone(),
            &pin,
            WorldId::decode(&clients.world)?,
            ChannelId::decode(&clients.channel)?,
        )?;
        verdict::observe(journey(clients, world, &bytes)).await
    })
    .await;
    if let Err(error) = &result {
        evidence(&format!("M06_GAP {error}"));
    }
    evidence(&format!(
        "e2e_all scenario=M06.full status={} seconds={:.3}",
        if result.is_ok() { "PASS" } else { "FAIL" },
        started.elapsed().as_secs_f64()
    ));
}
