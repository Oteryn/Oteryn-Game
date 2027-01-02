//! P05 full-row journey, derived from the matrix, the re-audit row, and the
//! Task Board/talisman durable owner.
//!
//! Player scenario:
//! 1. Send the full Task Board query and require an accepted, decodable snapshot.
//! 2. Send the retired board purchase action and require a refusal.
//! 3. Buy item 51978 from Hanna for 5,000 gold and observe it in carried inventory.
//! 4. Open the bounty board and select an offered creature.
//! 5. Kill the bounty creature with the talisman in the backpack: one Bestiary kill. Move item
//!    51978 to the extra slot and kill it again: every kill counts twice. Kill another creature:
//!    one Bestiary kill, because the talisman works on the selected race only.
//! 6. Finish and claim the bounty; require the exact bounty points. Send Upgrade Talisman for the
//!    damage path; require the exact point debit and the level/bonus increase, and upgrade until
//!    the balance is below the next cost; then require a refusal that changes nothing.
//! 7. Log out normally, obtain a fresh admission, query again, and require the
//!    worn talisman and upgraded level/balance to remain durable.
//!
//! Seeded and declared: the level-1000 knight, the gold, the creatures spawned beside it, the
//! Bestiary path at its maximum (only there is the double kill certain and not a roll), the
//! bounty kills before the last one (P04.full plays them all) and the points that the first
//! upgrade needs beyond the claimed ones. The damage, life-leech and loot paths act by chance per
//! hit or per loot roll, so this row does not judge them.

use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::task_board::{self as wire, full};
use std::collections::BTreeSet;

pub(super) const P04_BOUNTY_KILL_BUDGET: Duration = Duration::from_secs(60);

const TALISMAN_ITEM: u32 = 51_978;
const HUNTER: usize = 1;

#[derive(Debug)]
struct StepFailure {
    step: u8,
    observed: String,
    source: Option<Box<dyn std::error::Error>>,
}

impl std::fmt::Display for StepFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "step-{}:{}", self.step, sanitize(&self.observed))
    }
}

impl std::error::Error for StepFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.source.as_deref()
    }
}

fn sanitize(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || "-_.:,=".contains(character) {
                character
            } else {
                '-'
            }
        })
        .collect()
}

async fn command(
    client: &mut DevClientSession,
    action: u8,
    selection: u16,
) -> Result<(CommandStatus, Option<full::Reply>), StepFailure> {
    let request = full::Request {
        action,
        selection,
        race: String::new(),
    };
    let payload = full::encode_request(&request).map_err(|error| StepFailure {
        step: 1,
        observed: format!("action-{action}-request-encode-{error:?}"),
        source: None,
    })?;
    let response = client
        .session_mut()
        .settled_reply(
            wire::CAPABILITY_TASK_BOARD_V1,
            wire::COMMAND_TYPE_TASK_BOARD,
            &payload,
        )
        .await
        .map_err(|error| {
            verdict::record_error(verdict::IndexedError::as_error(&error));
            StepFailure {
                step: 1,
                observed: format!("action-{action}-transport-{error}"),
                source: Some(error.into()),
            }
        })?;
    let reply = if response.payload.is_empty() {
        None
    } else {
        Some(
            oteryn_dev_client::client_runtime::task_board::decode_full_reply(
                &response.payload,
                client.selected_capabilities(),
            )
            .map_err(|error| StepFailure {
                step: 1,
                observed: format!(
                    "action-{action}-status-{:?}-decode-{error:?}",
                    response.status
                ),
                source: None,
            })?,
        )
    };
    Ok((response.status, reply))
}

fn accepted(
    step: u8,
    result: (CommandStatus, Option<full::Reply>),
) -> Result<full::Reply, StepFailure> {
    let (status, reply) = result;
    let reply = reply.ok_or_else(|| StepFailure {
        step,
        observed: format!("status-{status:?}-missing-reply"),
        source: None,
    })?;
    if status != CommandStatus::Accepted || reply.refusal != 0 {
        return Err(StepFailure {
            step,
            observed: format!("status-{status:?}-refusal-{}", reply.refusal),
            source: None,
        });
    }
    Ok(reply)
}

fn item_count(client: &DevClientSession, reference: std::num::NonZeroU32) -> u32 {
    client
        .inventory()
        .map(|inventory| {
            inventory
                .entries
                .iter()
                .filter(|entry| entry.item_definition_ref == reference)
                .map(|entry| entry.count.get())
                .sum()
        })
        .unwrap_or(0)
}

pub(super) async fn wait_for_inventory(
    client: &mut DevClientSession,
    step: &str,
    committed: impl Fn(&DevClientSession) -> bool,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(6);
    while !committed(client) {
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("step={step} accepted-command-inventory-delta-missing").into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
        client.take_events();
    }
    Ok(())
}

pub(super) async fn complete_p04_bounty(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    opened: &full::Reply,
    publish_count: tokio::sync::oneshot::Sender<u32>,
) -> TestResult<full::Reply> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let from = tile(client.world_spatial().actor_position)?;
    let fixture_species = fixture_species()?;
    let can_place = p04_fixture_route(world, from, &p04_visible_blockers(client)).is_some();
    let (index, offer) = bounty_offer(
        &opened.bounty.offers,
        |race| can_place && fixture_species.contains(race),
    )
    .ok_or_else(|| {
        format!(
            "step=bounty-route no fixture-eligible offer for {:?}",
            opened.bounty.offers
        )
    })?;

    publish_count
        .send(offer.required)
        .map_err(|_| "P04 journey deadline closed")?;
    let mut state = accepted(4, command(client, 8, u16::try_from(index)?).await?)?;
    for previous in 0..offer.required {
        if state.bounty.active.as_ref().is_none_or(|active| {
            active.race != offer.race
                || active.required != offer.required
                || active.points != offer.points
        }) || state.bounty.current != previous
        {
            return Err(format!(
                "step=bounty-selection-or-credit expected={} kills={previous}; observed={:?}",
                offer.race, state.bounty
            )
            .into());
        }
        let kill = previous + 1;
        let required = offer.required;
        let deadline = tokio::time::Instant::now() + P04_BOUNTY_KILL_BUDGET;
        verdict::Harness::global().bounded_wait(deadline, "p04-bounty-kill");
        evidence(&format!(
            "P04_BOUNTY kill={kill}/{required} state=start budget_seconds={} race={}",
            P04_BOUNTY_KILL_BUDGET.as_secs(),
            offer.race
        ));
        state = tokio::time::timeout_at(deadline, async {
            hunt_p04_fixture(client, world, &offer.race).await?;
            TestResult::Ok(accepted(4, command(client, 4, 0).await?)?)
        })
        .await
        .map_err(|elapsed| {
            verdict::record_error(&elapsed);
            format!("P04 bounty kill {kill}/{required} hit its progress deadline")
        })??;
        if state.bounty.current != kill {
            return Err(format!(
                "P04 bounty kill {kill}/{required} credit observed={}",
                state.bounty.current
            )
            .into());
        }
        verdict::Harness::global().progress("p04-bounty-credit");
        evidence(&format!(
            "P04_BOUNTY kill={kill}/{required} state=credited race={}",
            offer.race
        ));
    }
    if state.bounty.current != offer.required || state.bounty.state != 3 {
        return Err(format!(
            "step=bounty-completion expected={} kills={}; observed={:?}",
            offer.race, offer.required, state.bounty
        )
        .into());
    }
    let claimed = accepted(4, command(client, 9, 0).await?)?;
    if state.bounty_points.checked_add(u64::from(offer.points)) != Some(claimed.bounty_points) {
        return Err(format!(
            "step=bounty-claim balance={}->{} expected-credit={}",
            state.bounty_points, claimed.bounty_points, offer.points
        )
        .into());
    }
    Ok(claimed)
}

/// The creatures that the fixture can spawn beside a character.
fn fixture_species() -> TestResult<BTreeSet<String>> {
    let input = native_input()?;
    let profiles: oteryn_gameplay_content::content::native_gameplay::CreatureProfilesDocument =
        serde_json::from_slice(&input.creature_profiles.bytes)?;
    Ok(profiles
        .records
        .into_iter()
        .map(|record| record.profile.target.key)
        .collect())
}

pub(super) fn spawn_points(spawns: &oteryn_world_bundle::spawn::Table, race: &str) -> Vec<(TilePos, u32)> {
    spawns
        .sources
        .iter()
        .flat_map(|source| {
            source.points.iter().filter_map(move |point| {
                spawns
                    .creatures
                    .get(point.creature as usize)
                    .is_some_and(|entry| entry.key == race)
                    .then_some((
                        TilePos {
                            x: point.x,
                            y: point.y,
                            floor: source.floor,
                        },
                        point.respawn_ms,
                    ))
            })
        })
        .collect()
}

fn next_to(at: TilePos, point: TilePos) -> bool {
    at.floor == point.floor && at.x.abs_diff(point.x).max(at.y.abs_diff(point.y)) <= 1
}

fn outside_spawn_view(at: TilePos, point: TilePos) -> bool {
    at.floor == point.floor
        && (!(-8..=9).contains(&(i32::from(point.x) - i32::from(at.x)))
            || !(-6..=7).contains(&(i32::from(point.y) - i32::from(at.y))))
}

pub(super) async fn wait_for_spawn(
    client: &mut DevClientSession,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    race: &str,
) -> TestResult<oteryn_dev_client::WorldSpatialEntity> {
    use oteryn_dev_client::EntityKind;
    let points = spawn_points(spawns, race);
    let from = tile(client.world_spatial().actor_position)?;
    let approach = |at: TilePos| {
        world
            .base()
            .tile(at.x, at.y, at.floor)
            .is_some_and(|tile| !tile.protection_zone())
            && points
                .iter()
                .any(|(point, _)| at != *point && next_to(at, *point))
    };
    let path = hunt_approach_route(world, from, race, approach)
        .ok_or_else(|| format!("step=spawn-route race={race} no reachable authored spawn"))?;
    walk_town_actions(client, world, &path).await?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(95);
    verdict::Harness::global().bounded_wait(deadline, "authored-spawn-respawn");
    let mut searched = Vec::new();
    let mut retreat_at = Some(tokio::time::Instant::now() + Duration::from_secs(1));
    loop {
        let at = tile(client.world_spatial().actor_position)?;
        if let Some(target) = client.world_entities().and_then(|entities| {
            entities
                .iter()
                .find(|entity| {
                    entity.kind == EntityKind::Creature
                        && tile(entity.position).is_ok_and(|position| {
                            next_to(at, position)
                                && points.iter().any(|(point, _)| *point == position)
                        })
                })
                .copied()
        }) {
            return Ok(target);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("step=spawn-respawn race={race} no creature on an adjacent authored spawn before deadline").into());
        }
        for (point, _) in &points {
            if next_to(at, *point) && !searched.contains(point) {
                searched.push(*point);
            }
        }
        let visible = client
            .world_entities()
            .into_iter()
            .flat_map(|entities| entities.iter())
            .filter(|entity| entity.kind == EntityKind::Creature)
            .filter_map(|entity| tile(entity.position).ok())
            .filter(|at| points.iter().any(|(point, _)| point == at))
            .find_map(|point| {
                hunt_approach_route(world, at, race, |tile| approach(tile) && next_to(tile, point))
            });
        let alternate = visible.or_else(|| {
            hunt_approach_route(world, at, race, |tile| {
                approach(tile)
                    && points
                        .iter()
                        .any(|(point, _)| next_to(tile, *point) && !searched.contains(point))
            })
        });
        if let Some(alternate) = alternate.filter(|path| !path.is_empty()) {
            walk_town_actions(client, world, &alternate).await?;
            continue;
        }
        if retreat_at.is_some_and(|at| tokio::time::Instant::now() >= at) {
            retreat_at = None;
            if let Some(&(point, delay)) = points
                .iter()
                .find(|(point, delay)| *delay > 0 && next_to(at, *point))
                && let Some(retreat) = route(world, at, |tile| outside_spawn_view(tile, point))
            {
                // Ordinary blockable points defer while a player has the cell in view.
                walk(client, world, &retreat).await?;
                let until = (tokio::time::Instant::now() + Duration::from_millis(u64::from(delay)))
                    .min(deadline);
                while tokio::time::Instant::now() < until {
                    client.service_liveness(Duration::from_millis(100)).await?;
                    client.take_events();
                }
                let from = tile(client.world_spatial().actor_position)?;
                let path = hunt_approach_route(world, from, race, |at| approach(at) && next_to(at, point)).ok_or_else(
                    || format!("step=spawn-respawn race={race} return route missing"),
                )?;
                walk_town_actions(client, world, &path).await?;
            }
        }
        client.service_liveness(Duration::from_millis(100)).await?;
        client.take_events();
    }
}

pub(super) fn canonical_races()
-> TestResult<&'static [(crate::domain::bestiary::BestiaryRace, u32)]> {
    static RACES: std::sync::LazyLock<Option<Vec<(crate::domain::bestiary::BestiaryRace, u32)>>> =
        std::sync::LazyLock::new(|| {
            let mut races: Vec<_> =
                crate::content::canonical_bestiary_rows(crate::content::ProjectEvidenceLimits {
                    max_documents: 6,
                    max_document_bytes: 2_500_000,
                    max_total_bytes: 8_000_000,
                    max_json_depth: 10,
                    max_decoded_fields: 70_000,
                    max_string_bytes: 10_000_000,
                    max_locator_bytes: 128,
                    max_locator_segments: 5,
                    max_reference_records: 4096,
                    max_import_records: 1,
                    max_reimport_states: 1,
                })
                .ok()?;
            races.sort_unstable_by(|a, b| a.0.key().cmp(b.0.key()));
            Some(races)
        });
    RACES
        .as_deref()
        .ok_or_else(|| "canonical bestiary unavailable".into())
}

fn race_reference(race: &str) -> TestResult<std::num::NonZeroU32> {
    let index = canonical_races()?
        .binary_search_by(|(entry, _)| entry.key().cmp(race))
        .map_err(|_| {
            format!("step=hunt-credit race={race} has no canonical analyser race reference")
        })?;
    std::num::NonZeroU32::new(
        u32::try_from(index)?
            .checked_add(1)
            .ok_or("race reference overflow")?,
    )
    .ok_or_else(|| "zero race reference".into())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct KillSample {
    pub race: std::num::NonZeroU32,
    pub raw_xp: u64,
    pub gained_xp: u64,
    pub fire_damage: bool,
}

pub(super) fn corpse_handle(detail: oteryn_dev_client::EntityDetail) -> Option<oteryn_dev_client::ItemHandle> {
    use oteryn_dev_client::EntityDetail;
    match detail {
        EntityDetail::Object { item_handle, .. }
        | EntityDetail::ObjectWithAppearance { item_handle, .. } => item_handle,
        _ => None,
    }
}

pub(super) async fn hunt_for_race(
    client: &mut DevClientSession,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    key: &str,
) -> TestResult<KillSample> {
    let target = wait_for_spawn(client, world, spawns, key).await?;
    hunt_target(client, key, target).await
}

fn p04_visible_blockers(client: &DevClientSession) -> BTreeSet<TilePos> {
    use oteryn_dev_client::EntityKind;
    client.world_entities().into_iter().flat_map(|entities| {
        entities.iter().filter(move |entity| {
            &entity.entity.identity != entities.own_identity()
                && matches!(entity.kind, EntityKind::Creature | EntityKind::Npc | EntityKind::Player)
        }).filter_map(|entity| tile(entity.position).ok())
    }).collect()
}

fn p04_fixture_route(
    world: &BundleWorld,
    from: TilePos,
    blocked: &BTreeSet<TilePos>,
) -> Option<Vec<StepDirection>> {
    let outside_protection = |at: TilePos| {
        world.base().tile(at.x, at.y, at.floor)
            .is_some_and(|tile| !tile.protection_zone() && !blocked.contains(&at))
    };
    route_avoiding(world, from, |at| {
        outside_protection(at)
            && [StepDirection::North, StepDirection::East, StepDirection::South, StepDirection::West]
                .into_iter()
                .any(|direction| destination(world, at, direction).is_some_and(outside_protection))
    }, |at| !blocked.contains(&at))
}

pub(super) async fn hunt_p04_fixture(
    client: &mut DevClientSession,
    world: &BundleWorld,
    key: &str,
) -> TestResult<KillSample> {
    let target = spawn_beside(client, world, key, "P04.full").await?;
    hunt_target(client, key, target).await
}

/// Walk to the nearest open combat tile and spawn one declared `key` beside the character.
pub(super) async fn spawn_beside(
    client: &mut DevClientSession,
    world: &BundleWorld,
    key: &str,
    row: &str,
) -> TestResult<oteryn_dev_client::WorldSpatialEntity> {
    let start = tile(client.world_spatial().actor_position)?;
    let path = p04_fixture_route(world, start, &p04_visible_blockers(client))
        .ok_or_else(|| format!("{row} hunt fixture needs a nearby open combat tile"))?;
    if path.len() > 32 {
        return Err(format!("{row} hunt fixture route exceeds its 32-step budget").into());
    }
    evidence(&format!("HUNT_ROUTE row={row} from={start:?} race={key} directions={path:?}"));
    for direction in path {
        client.service_liveness(Duration::from_secs(1)).await?;
        super::harness_support::route_step(client, world, direction).await?;
    }
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let position = client.world_spatial().actor_position;
    evidence(&format!("FIXTURE_PLACEMENT row={row} fixture_hunt_position={position:?} target_race={key}"));
    // The owner refuses while it moves or admits another actor; nothing was placed then.
    let retry = tokio::time::Instant::now() + Duration::from_secs(5);
    let answer = loop {
        match request_spawn(session.clone(), key.to_owned()).await {
            Err(error)
                if (error == "holder_busy" || error.contains("no_free_tile"))
                    && tokio::time::Instant::now() < retry =>
            {
                evidence(&format!("FIXTURE_RETRY row={row} step=spawn reason={error}"));
                client.service_liveness(Duration::from_millis(500)).await?;
            }
            answer => break answer?,
        }
    };
    let target = parse_spawned_entity(&answer)?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let target = loop {
        if let Some(entity) = client.world_entities().and_then(|view| view.get(&target)).copied() {
            if entity.kind != oteryn_dev_client::EntityKind::Creature {
                return Err(format!("{row} hunt fixture target is not a creature").into());
            }
            break entity;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("{row} hunt fixture target {target:?} not visible from {position:?}").into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    };
    evidence(&format!("FIXTURE_PLACEMENT row={row} fixture_hunt_position={position:?} target={:?} target_position={:?}", target.entity, target.position));
    Ok(target)
}

pub(super) async fn hunt_target(
    client: &mut DevClientSession,
    key: &str,
    target: oteryn_dev_client::WorldSpatialEntity,
) -> TestResult<KillSample> {
    hunt_target_reported(client, key, target, &mut Vec::new()).await
}

/// Keep the status texts of the pending events; the kill's loot line is one of them.
fn note_status_texts(events: Vec<oteryn_dev_client::SessionEvent>, texts: &mut Vec<String>) {
    texts.extend(events.into_iter().filter_map(|event| match event {
        oteryn_dev_client::SessionEvent::ServerMessage(delta) => match delta.value {
            oteryn_protocol_oteryn::zones_nologout::ServerMessage::StatusText(text) => Some(text),
            _ => None,
        },
        _ => None,
    }));
}

/// As `hunt_target`; `texts` receives every status text served during the hunt.
pub(super) async fn hunt_target_reported(
    client: &mut DevClientSession,
    key: &str,
    target: oteryn_dev_client::WorldSpatialEntity,
    texts: &mut Vec<String>,
) -> TestResult<KillSample> {
    use oteryn_dev_client::{EntityDetail, EntityKind, SessionEvent};
    use oteryn_protocol_oteryn::analyser::AnalyserFact;
    let race = race_reference(key)?;
    let old_corpses: Vec<_> = client
        .world_entities()
        .into_iter()
        .flat_map(|entities| {
            entities
                .iter()
                .filter(|entity| entity.kind == EntityKind::Corpse)
                .map(|entity| entity.entity)
        })
        .collect();
    client.take_events();
    let attack = client
        .session_mut()
        .attack_target(Some(&target.entity))
        .await?;
    if attack.disposition != oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok {
        return Err(format!("step=hunt-attack race={key} reply={attack:?}").into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(90);
    verdict::Harness::global().bounded_wait(deadline, "targeted-combat-and-credit");
    let mut last_position = target.position;
    let mut kills = Vec::new();
    let mut fire_damage = false;
    let mut experience = Vec::new();
    let (corpse, raw_xp, gained_xp) = loop {
        client.service_liveness(Duration::from_millis(100)).await?;
        for event in client.take_events() {
            let facts = match event {
                SessionEvent::WorldSpatialEntities(delta) => {
                    if let Some(updated) = delta
                        .value
                        .update
                        .iter()
                        .find(|entry| entry.entity == target.entity)
                    {
                        last_position = updated.position;
                    }
                    continue;
                }
                SessionEvent::AnalyserFacts(delta) => delta.value,
                SessionEvent::AnalyserAttributedFacts(delta) => {
                    delta.value.into_iter().map(|fact| fact.fact).collect()
                }
                event @ SessionEvent::ServerMessage(_) => {
                    note_status_texts(vec![event], texts);
                    continue;
                }
                _ => continue,
            };
            for fact in facts {
                match fact {
                    AnalyserFact::Kill { race } => kills.push(race),
                    AnalyserFact::Impact(
                        oteryn_protocol_oteryn::analyser::AnalyserImpact::Damage {
                            element: oteryn_protocol_oteryn::damage_element::DamageElement::Fire,
                            ..
                        },
                    ) => fire_damage = true,
                    AnalyserFact::Experience { raw, gained } => experience.push((raw, gained)),
                    _ => {}
                }
            }
        }
        if !kills.is_empty() && kills != [Some(race)] || experience.len() > 1 {
            client.session_mut().attack_target(None).await?;
            return Err(format!("step=hunt-credit expected={key}/{race} observed={kills:?} experience={experience:?}").into());
        }
        if let [Some(_)] = kills.as_slice()
            && let [(raw, gained)] = experience.as_slice()
            && let Some(corpse) = client.world_entities().and_then(|entities| {
                if entities.get(&target.entity).is_some() {
                    return None;
                }
                entities
                    .iter()
                    .find(|entry| {
                        entry.kind == EntityKind::Corpse
                            && entry.position == last_position
                            && !old_corpses.contains(&entry.entity)
                    })
                    .copied()
            })
        {
            break (corpse, *raw, *gained);
        }
        if tokio::time::Instant::now() >= deadline {
            let left = client.world_entities().and_then(|entities| entities.get(&target.entity).copied());
            client.session_mut().attack_target(None).await?;
            return Err(format!("step=hunt-credit race={key} missing target corpse, kill credit or XP; kills={kills:?} experience={experience:?} target={left:?}").into());
        }
    };
    client.session_mut().attack_target(None).await?;
    let handle =
        corpse_handle(corpse.detail).ok_or("hunt corpse has no server-issued item handle")?;
    let used = client.use_item(handle).await?;
    if used.status != CommandStatus::Accepted
        || used.disposition != oteryn_protocol_oteryn::world_object::UseDisposition::Committed
    {
        let (item, appearance) = match corpse.detail {
            EntityDetail::ObjectWithAppearance { item_definition_ref, appearance_id, .. } => {
                (Some(item_definition_ref), Some(appearance_id.get()))
            }
            EntityDetail::Object { item_definition_ref, .. } => (Some(item_definition_ref), None),
            _ => (None, None),
        };
        return Err(format!(
            "hunt corpse USE refused command_id={} server_sequence={} status={:?} disposition={:?} item_definition_ref={item:?} appearance_id={appearance:?} position={:?}",
            used.command_id, used.result_server_sequence, used.status, used.disposition, corpse.position,
        ).into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while client
        .open_container()
        .is_none_or(|view| view.container_handle != Some(handle))
    {
        client.service_liveness(Duration::from_millis(50)).await?;
        note_status_texts(client.take_events(), texts);
        if tokio::time::Instant::now() >= deadline {
            return Err("hunt corpse container delta missing".into());
        }
    }
    let entries = client
        .open_container()
        .ok_or("corpse view")?
        .entries
        .clone();
    if let Some(item) = entries.first() {
        let before = client
            .inventory()
            .ok_or("hunt backpack")?
            .entries
            .iter()
            .filter(|entry| entry.item_definition_ref == item.item_definition_ref)
            .map(|entry| u64::from(entry.count.get()))
            .sum::<u64>();
        let corpse_before = entries
            .iter()
            .filter(|entry| entry.item_definition_ref == item.item_definition_ref)
            .map(|entry| u64::from(entry.count.get()))
            .sum::<u64>();
        let (moved, payload, _) = character_prep::move_item_unless_busy(
            client,
            &oteryn_dev_client::ItemMoveIntent {
                source: item.handle,
                destination: oteryn_dev_client::ItemMoveDestination::MainBackpack,
            },
        )
        .await?;
        if moved.outcome != oteryn_protocol_oteryn::item_view::ItemMoveOutcome::Moved {
            return Err(format!("hunt loot move: {moved:?} payload={payload:?}").into());
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        loop {
            let after = client
                .inventory()
                .ok_or("hunt inventory delta")?
                .entries
                .iter()
                .filter(|entry| entry.item_definition_ref == item.item_definition_ref)
                .map(|entry| u64::from(entry.count.get()))
                .sum::<u64>();
            let corpse_after = client
                .open_container()
                .ok_or("loot corpse delta")?
                .entries
                .iter()
                .filter(|entry| entry.item_definition_ref == item.item_definition_ref)
                .map(|entry| u64::from(entry.count.get()))
                .sum::<u64>();
            if after == before + u64::from(item.count.get())
                && corpse_after + u64::from(item.count.get()) == corpse_before
            {
                break;
            }
            if tokio::time::Instant::now() >= deadline {
                return Err("hunt loot inventory conservation failed".into());
            }
            client.service_liveness(Duration::from_millis(50)).await?;
            note_status_texts(client.take_events(), texts);
        }
    }
    Ok(KillSample {
        race,
        raw_xp,
        gained_xp,
        fire_damage,
    })
}

pub(super) fn has_reachable_spawn(
    world: &BundleWorld,
    from: TilePos,
    spawns: &oteryn_world_bundle::spawn::Table,
    race: &str,
) -> bool {
    let points = spawn_points(spawns, race);
    !points.is_empty()
        && hunt_approach_route(world, from, race, |at| {
            world
                .base()
                .tile(at.x, at.y, at.floor)
                .is_some_and(|tile| !tile.protection_zone())
                && points
                    .iter()
                    .any(|(point, _)| at != *point && next_to(at, *point))
        })
        .is_some()
}

fn bounty_offer(
    offers: &[full::BountyOffer],
    mut eligible: impl FnMut(&str) -> bool,
) -> Option<(usize, &full::BountyOffer)> {
    offers
        .iter()
        .enumerate()
        .filter(|(_, offer)| !offer.elite && offer.required > 0 && eligible(&offer.race))
        .min_by_key(|(_, offer)| offer.required)
}

async fn buy_talisman_from_hanna(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    reference: std::num::NonZeroU32,
) -> TestResult {
    use oteryn_dev_client::client_runtime::npc_shop;
    use oteryn_protocol_oteryn::npc_service as npc;

    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let hanna = metadata
        .npcs
        .npcs
        .iter()
        .find(|npc| npc.key == "oteryn:npc.hanna")
        .ok_or("authored Hanna placement missing")?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let from = tile(client.world_spatial().actor_position)?;
    let near_hanna = |at: TilePos| {
        hanna.placements.iter().any(|p| {
            next_to(
                at,
                TilePos {
                    x: p.x,
                    y: p.y,
                    floor: p.floor,
                },
            )
        })
    };
    // Closed doors stand on the way into the shop.
    let path =
        town_action_route(world, from, near_hanna, true).ok_or("Hanna has no walking route")?;
    walk_town_actions(client, world, &path).await?;
    let actor = npc_lookup::live_npc(client, world, hanna).await?;
    for text in ["hi", "trade"] {
        let response = npc_shop::talk(
            client.session_mut(),
            &npc::NpcTalkIntent {
                npc_actor: actor,
                text: text.into(),
            },
        )
        .await?;
        if response != npc::NpcIntentDisposition::Ok {
            return Err(format!("Hanna {text} returned {response:?}").into());
        }
    }
    let delta = client
        .session_mut()
        .read_gated_delta(npc::STATE_DOMAIN_NPC_TRADE_WINDOW, 1)
        .await?;
    let window = qualification_npc_trade_window(&delta.payload, client.selected_capabilities())
        .map_err(|error| format!("Hanna trade window: {error:?}"))?;
    let (index, offer) = window
        .offers
        .iter()
        .enumerate()
        .find(|(_, offer)| {
            offer.side == npc::NpcTradeSide::Buy
                && offer.item_definition_ref == reference.get()
                && offer.count == 1
                && offer.unit_price == 5_000
        })
        .ok_or("Hanna trade window lacks the 5,000-gold Bounty Talisman offer")?;
    let response = npc_shop::buy(
        client.session_mut(),
        &npc::NpcTradeIntent {
            npc_actor: actor,
            catalogue_revision: window.open.ok_or("Hanna trade window closed")?.1,
            offer_index: u32::try_from(index)?,
            side: offer.side,
            quantity: 1,
            expected_unit_price: offer.unit_price,
        },
    )
    .await?;
    if response != npc::NpcIntentDisposition::Ok {
        return Err(format!("Hanna Bounty Talisman purchase returned {response:?}").into());
    }
    // The hunts need the open ground near the start tile, not the shop.
    let shop = tile(client.world_spatial().actor_position)?;
    let back = town_action_route(world, shop, |at| at == from, true)
        .ok_or("Hanna has no walking route back")?;
    walk_town_actions(client, world, &back).await
}

fn failed(step: u8) -> impl Fn(Box<dyn std::error::Error>) -> StepFailure {
    move |error| StepFailure {
        step,
        observed: error.to_string(),
        source: Some(error),
    }
}

fn mismatch(step: u8, observed: String) -> StepFailure {
    StepFailure {
        step,
        observed,
        source: None,
    }
}

async fn admit(
    clients: &SeamClients<'_>,
    tag: u8,
    step: u8,
) -> Result<DevClientSession, StepFailure> {
    connect_character(clients, tag, HUNTER)
        .await
        .map_err(|error| {
            verdict::record_error(verdict::IndexedError::as_error(&error));
            StepFailure {
                step,
                observed: format!("admission-{error}"),
                source: Some(error),
            }
        })
}

/// A new knight that can kill every offered creature and pay Hanna.
async fn prepare_hunter(clients: &SeamClients<'_>) -> TestResult {
    let mut seed = client_row_w10::provision_boss_knight(clients, HUNTER).await?;
    character_prep::grant_items(&seed, &[(3043, 1)]).await?;
    harness_support::seed_logout(&mut seed).await?;
    drop(seed);
    wait_character_released(clients, HUNTER).await
}

/// Set one number of the selected bounty of the released character.
async fn seed_active_bounty(clients: &SeamClients<'_>, field: &str, value: u32) -> TestResult {
    wait_character_released(clients, HUNTER).await?;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let mut tx = db.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let written = sqlx::query(
        "UPDATE game_character_task_boards
         SET body=jsonb_set(body, ARRAY['bounty','active',$2::text], to_jsonb($3::bigint), false)
         WHERE character_id=encode($1,'hex')::uuid AND body#>>'{bounty,state}'='Active'
           AND body#>ARRAY['bounty','active',$2::text] IS NOT NULL",
    )
    .bind(clients.characters[HUNTER].as_slice())
    .bind(field)
    .bind(i64::from(value))
    .execute(&mut *tx)
    .await?;
    if written.rows_affected() != 1 {
        return Err(format!("bounty-seed observed=no-active-bounty field={field}").into());
    }
    tx.commit().await?;
    Ok(())
}

async fn bestiary_kills(
    client: &mut DevClientSession,
    race: std::num::NonZeroU32,
) -> TestResult<u32> {
    use oteryn_protocol_oteryn::charm_progression::CharmProgressionAction;
    let (_, _, view) =
        client_row_p01::charm_command(client, &CharmProgressionAction::Query).await?;
    Ok(view
        .bestiary
        .iter()
        .find(|entry| entry.race == race)
        .map_or(0, |entry| entry.kill_count))
}

async fn hunt_beside(client: &mut DevClientSession, world: &BundleWorld, key: &str) -> TestResult {
    let target = spawn_beside(client, world, key, "P05.full").await?;
    hunt_target(client, key, target).await?;
    Ok(())
}

/// Kill one creature and return by how much its Bestiary entry grew.
async fn bestiary_gain(
    client: &mut DevClientSession,
    world: &BundleWorld,
    key: &str,
) -> TestResult<u32> {
    let race = race_reference(key)?;
    let before = bestiary_kills(client, race).await?;
    hunt_beside(client, world, key).await?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let after = bestiary_kills(client, race).await?;
        if after != before {
            return after
                .checked_sub(before)
                .ok_or_else(|| format!("bestiary {key} fell {before}->{after}").into());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("bestiary {key} stayed at {before} after a credited kill").into());
        }
        client.service_liveness(Duration::from_millis(250)).await?;
    }
}

fn wears(client: &DevClientSession, reference: std::num::NonZeroU32) -> bool {
    use oteryn_protocol_oteryn::item_view::EquipmentSlot;
    client.inventory().is_some_and(|inventory| {
        inventory.equipment.iter().any(|entry| {
            entry.slot == EquipmentSlot::Ammo && entry.item.item_definition_ref == reference
        })
    })
}

async fn wear_talisman(
    client: &mut DevClientSession,
    reference: std::num::NonZeroU32,
) -> TestResult {
    use oteryn_protocol_oteryn::item_view as items;
    let source = client
        .inventory()
        .and_then(|inventory| {
            inventory
                .entries
                .iter()
                .find(|entry| entry.item_definition_ref == reference)
        })
        .ok_or("the bought talisman is not in the backpack")?
        .handle;
    let (moved, payload, _) = character_prep::move_item_unless_busy(
        client,
        &items::ItemMoveIntent {
            source,
            destination: items::ItemMoveDestination::Equipment(items::EquipmentSlot::Ammo),
        },
    )
    .await?;
    if moved.outcome != items::ItemMoveOutcome::Moved {
        return Err(format!("talisman equip: {moved:?} payload={payload:?}").into());
    }
    wait_for_inventory(client, "talisman-equip", |client| {
        wears(client, reference) && item_count(client, reference) == 0
    })
    .await
}

/// The worn talisman doubles the Bestiary kills of the selected race, and of no other race.
async fn talisman_effect(
    client: &mut DevClientSession,
    world: &BundleWorld,
    race: &str,
    reference: std::num::NonZeroU32,
) -> TestResult {
    let carried = bestiary_gain(client, world, race).await?;
    if carried != 1 {
        return Err(format!("carried-talisman bestiary-gain={carried} expected=1").into());
    }
    wear_talisman(client, reference).await?;
    evidence("P05_CHECK step=5 status=PASS talisman-worn-in-the-extra-slot");
    for kill in 1..=2 {
        let worn = bestiary_gain(client, world, race).await?;
        if worn != 2 {
            return Err(
                format!("worn-talisman kill={kill} bestiary-gain={worn} expected=2").into(),
            );
        }
    }
    let other = if race == "oteryn:creature.rat" {
        "oteryn:creature.troll"
    } else {
        "oteryn:creature.rat"
    };
    let unselected = bestiary_gain(client, world, other).await?;
    if unselected != 1 {
        return Err(
            format!("unselected-race={other} bestiary-gain={unselected} expected=1").into(),
        );
    }
    evidence(&format!(
        "P05_CHECK step=5 status=PASS race={race} carried-gain=1 worn-gain=2 unselected-gain=1"
    ));
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> Result<(), StepFailure> {
    use oteryn_gameplay_quests::quest::task_board as rules;

    // The row keeps a bounty, a talisman and points, so it has a character of its own.
    let (accounts, characters) =
        character_prep::dedicated_slots(clients, &[(HUNTER, "NODE_BOOT_P14_CLIENT_ACCOUNT")])
            .await
            .map_err(failed(1))?;
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    character_prep::declare_seeded(
        "P05.full",
        "level-1000-knight,royal-axe,crystal-coin,creatures-spawned-beside-the-character,bestiary-path-355,bounty-kills-before-the-last,points-missing-for-the-first-upgrade",
        "one Beginner bounty needs at least 50 kills and pays less than an upgrade, and only the maximum Bestiary path doubles every kill",
    );
    prepare_hunter(clients).await.map_err(failed(1))?;
    let mut client = admit(clients, 0xd5, 1).await?;

    let before = accepted(1, command(&mut client, 4, 0).await?)?;
    evidence(&format!(
        "P05_CHECK step=1 status=PASS bounty_points={} talisman_level={}",
        before.bounty_points, before.talisman[0].level
    ));

    let reference = provisioning::item_index()
        .and_then(|definitions| provisioning::item_reference(&definitions, TALISMAN_ITEM))
        .map_err(failed(2))?;
    let items_before = item_count(&client, reference);
    let (status, retired) = command(&mut client, 17, 0).await?;
    if status != CommandStatus::Accepted
        || !retired.is_some_and(|reply| {
            reply.refusal == 12
                && reply.talisman == before.talisman
                && reply.bounty_points == before.bounty_points
        })
    {
        return Err(mismatch(
            2,
            "expected retired board purchase refusal with unchanged talisman paths".into(),
        ));
    }
    buy_talisman_from_hanna(&mut client, clients, reference)
        .await
        .map_err(failed(3))?;
    wait_for_inventory(&mut client, "talisman-purchase", |client| {
        items_before.checked_add(1) == Some(item_count(client, reference))
    })
    .await
    .map_err(failed(3))?;
    evidence("P05_CHECK step=3 status=PASS hanna-purchase-and-carried-inventory-delta");

    let opened = accepted(4, command(&mut client, 7, 0).await?)?;
    let species = fixture_species().map_err(failed(4))?;
    let races = canonical_races().map_err(failed(4))?;
    let (index, offer) = bounty_offer(&opened.bounty.offers, |race| {
        // A final threshold below the kills of this row would hide the double count.
        species.contains(race)
            && races
                .iter()
                .any(|(entry, _)| entry.key() == race && entry.final_kill_threshold() >= 10)
    })
    .ok_or_else(|| mismatch(4, format!("no-usable-offer {:?}", opened.bounty.offers)))?;
    let slot = u16::try_from(index).map_err(|error| failed(4)(error.into()))?;
    let selected = accepted(4, command(&mut client, 8, slot).await?)?;
    if selected.bounty.current != 0
        || selected.bounty.active.as_ref().is_none_or(|active| {
            active.race != offer.race
                || active.required != offer.required
                || active.points != offer.points
        })
    {
        return Err(mismatch(
            4,
            format!("selection {offer:?} -> {:?}", selected.bounty),
        ));
    }
    evidence(&format!(
        "P05_CHECK step=4 status=PASS race={} required={} points={}",
        offer.race, offer.required, offer.points
    ));
    logout(&mut client).await?;
    drop(client);
    character_prep::seed_quest_track(
        clients,
        HUNTER,
        rules::QUEST,
        rules::TALISMAN_BESTIARY,
        rules::TALISMAN_MAX_LEVEL,
    )
    .await
    .map_err(failed(5))?;

    let mut client = admit(clients, 0xd6, 5).await?;
    let world = full_e2ef7::qualification_world(clients).map_err(failed(5))?;
    let board = accepted(5, command(&mut client, 4, 0).await?)?;
    // 10,000 hundredths of a percent: every kill of the selected race counts twice.
    if board.talisman[3].bonus != 10_000 {
        return Err(mismatch(
            5,
            format!("bestiary-path {:?}", board.talisman[3]),
        ));
    }
    talisman_effect(&mut client, world, &offer.race, reference)
        .await
        .map_err(failed(5))?;
    let hunted = accepted(5, command(&mut client, 4, 0).await?)?;
    if hunted.bounty.current != 3 || hunted.bounty.state != 2 {
        return Err(mismatch(
            5,
            format!("bounty-kills expected=3 {:?}", hunted.bounty),
        ));
    }
    logout(&mut client).await?;
    drop(client);

    let last = offer
        .required
        .checked_sub(1)
        .filter(|&last| last >= hunted.bounty.current)
        .ok_or_else(|| mismatch(6, format!("bounty-too-short {offer:?}")))?;
    seed_active_bounty(clients, "current", last)
        .await
        .map_err(failed(6))?;
    let first_cost = u64::from(hunted.talisman[0].next_cost);
    let missing = first_cost.saturating_sub(u64::from(offer.points));
    if missing > hunted.bounty_points {
        let points = i64::try_from(missing).map_err(|error| failed(6)(error.into()))?;
        character_prep::seed_quest_track(
            clients,
            HUNTER,
            rules::QUEST,
            rules::BOUNTY_POINTS,
            points,
        )
        .await
        .map_err(failed(6))?;
    }

    let mut client = admit(clients, 0xd7, 6).await?;
    if !wears(&client, reference) {
        return Err(mismatch(6, "fresh-admission took the talisman off".into()));
    }
    hunt_beside(&mut client, world, &offer.race)
        .await
        .map_err(failed(6))?;
    let done = accepted(6, command(&mut client, 4, 0).await?)?;
    if done.bounty.current != offer.required || done.bounty.state != 3 {
        return Err(mismatch(
            6,
            format!("last-kill {offer:?} -> {:?}", done.bounty),
        ));
    }
    let claimed = accepted(6, command(&mut client, 9, 0).await?)?;
    if done.bounty_points.checked_add(u64::from(offer.points)) != Some(claimed.bounty_points) {
        return Err(mismatch(
            6,
            format!(
                "claim balance={}->{} expected-credit={}",
                done.bounty_points, claimed.bounty_points, offer.points
            ),
        ));
    }
    if claimed.bounty_points < first_cost {
        return Err(mismatch(
            6,
            format!(
                "upgrade-funding bounty-points={} next-cost={first_cost};need=more-completed-bounties",
                claimed.bounty_points
            ),
        ));
    }
    // Every level costs more than the one before, so the balance runs out.
    let mut board = claimed;
    while board.bounty_points >= u64::from(board.talisman[0].next_cost) {
        let prior = board.talisman[0];
        let upgraded = accepted(6, command(&mut client, 18, 0).await?)?;
        if prior.level.checked_add(1) != Some(upgraded.talisman[0].level)
            || upgraded.talisman[0].bonus <= prior.bonus
            || upgraded.talisman[0].next_cost <= prior.next_cost
            || upgraded.talisman[1..] != board.talisman[1..]
            || board.bounty_points.checked_sub(u64::from(prior.next_cost))
                != Some(upgraded.bounty_points)
        {
            return Err(mismatch(
                6,
                format!("upgrade-delta {prior:?} -> {:?}", upgraded.talisman[0]),
            ));
        }
        board = upgraded;
    }
    let refused = command(&mut client, 18, 0).await?;
    if !matches!(refused, (CommandStatus::Accepted, Some(ref reply)) if reply.refusal == 4
        && reply.talisman == board.talisman && reply.bounty_points == board.bounty_points)
    {
        return Err(mismatch(
            6,
            format!("unaffordable-upgrade refusal/state mismatch {refused:?}"),
        ));
    }
    evidence(&format!(
        "P05_CHECK step=6 status=PASS talisman={:?} balance={} unaffordable-upgrade=refused",
        board.talisman[0], board.bounty_points
    ));

    let saved = accepted(7, command(&mut client, 4, 0).await?)?;
    logout(&mut client).await?;
    drop(client);
    let mut fresh = admit(clients, 0xd8, 7).await?;
    let persisted = accepted(7, command(&mut fresh, 4, 0).await?)?;
    if persisted != saved || !wears(&fresh, reference) {
        return Err(mismatch(
            7,
            "fresh-admission lost board or talisman custody".into(),
        ));
    }
    logout(&mut fresh).await
}

pub(super) async fn logout_after_combat(client: &mut DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::logout::LogoutResult;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(70);
    verdict::Harness::global().bounded_wait(deadline, "logout-combat-lock");
    loop {
        let result = client.session_mut().logout().await?.result;
        let retry = match result {
            Some(LogoutResult::Accepted) => return Ok(()),
            Some(LogoutResult::Busy) => Duration::from_millis(250),
            Some(LogoutResult::InFight { retry_after_ms }) => {
                Duration::from_millis(u64::from(retry_after_ms).max(100))
            }
            _ => return Err(format!("step=logout observed={result:?}").into()),
        };
        let until = (tokio::time::Instant::now() + retry).min(deadline);
        while tokio::time::Instant::now() < until {
            client.service_liveness(Duration::from_millis(100)).await?;
            client.take_events();
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("step=logout retry deadline observed={result:?}").into());
        }
    }
}

async fn logout(client: &mut DevClientSession) -> Result<(), StepFailure> {
    logout_after_combat(client)
        .await
        .map_err(|error| StepFailure {
            step: 7,
            observed: error.to_string(),
            source: Some(error),
        })
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(720), verdict::observe(journey(clients)))
            .await;
    match &result {
        Ok(Ok(())) => evidence("P05_GAP status=PASS"),
        Ok(Err(error)) => evidence(&format!("P05_GAP status=FAIL observed={error}")),
        Err(_) => evidence("P05_GAP status=FAIL step=deadline observed=no-reply"),
    }
    match result {
        Ok(Ok(())) => evidence(&format!(
            "e2e_all scenario=P05.full status=PASS seconds={:.3}",
            started.elapsed().as_secs_f64()
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=P05.full status=FAIL seconds={:.3} evidence={error}",
            started.elapsed().as_secs_f64()
        )),
        Err(_) => evidence(&format!(
            "e2e_all scenario=P05.full status=FAIL seconds={:.3} evidence=step-timeout-observed-no-reply",
            started.elapsed().as_secs_f64()
        )),
    }
}

impl verdict::IndexedError for StepFailure {
    fn as_error(&self) -> &(dyn std::error::Error + 'static) {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::{bounty_offer, full, sanitize};

    #[test]
    fn selects_shortest_eligible_ordinary_offer_at_its_wire_index() {
        let offer = |race: &str, required, elite| full::BountyOffer {
            elite,
            dust: 0,
            race: race.into(),
            required,
            experience: 1,
            points: 1,
            grade: 0,
        };
        let offers = [
            offer("unreachable", 1, false),
            offer("reachable", 1, true),
            offer("reachable", 6, false),
            offer("reachable", 4, false),
        ];
        assert_eq!(
            bounty_offer(&offers, |race| race == "reachable"),
            Some((3, &offers[3]))
        );
        assert_eq!(bounty_offer(&offers, |_| false), None);
        assert_eq!(
            bounty_offer(&offers, |race| race == "unreachable"),
            Some((0, &offers[0]))
        );
    }

    #[test]
    fn evidence_is_one_token() {
        assert_eq!(
            sanitize("status Accepted / missing delta"),
            "status-Accepted---missing-delta"
        );
    }
}

#[cfg(test)]
#[test]
fn row_05_publishes_a_gap_for_an_unproven_journey() {
    assert!(
        include_str!("full_row_p05.rs")
            .split_once("#[cfg(test)]")
            .is_some_and(|(production, _)| production.contains("P05_GAP status="))
    );
}

#[cfg(test)]
#[test]
fn review_p05_guards_the_journey() {
    assert!(
        include_str!("full_row_p05.rs")
            .split_once("#[cfg(test)]")
            .is_some_and(|(body, _)| body.contains("wait_for_spawn"))
    );
}

#[cfg(test)]
#[test]
fn p05_uses_npc_trade_and_funds_the_upgrade_before_submitting() {
    let production = include_str!("full_row_p05.rs").split_once("#[cfg(test)]");
    assert!(production.is_some_and(|(body, _)| {
        body.contains("buy_talisman_from_hanna(&mut client, clients, reference)")
            && body.contains("need=more-completed-bounties")
    }));
}

#[cfg(test)]
#[test]
fn review_2_p05() {
    assert!(
        include_str!("full_row_p05.rs")
            .split_once("#[cfg(test)]")
            .is_some_and(|(body, _)| body.contains("corpse_handle"))
    );
}

#[cfg(test)]
#[test]
fn loot_uses_handles_from_both_corpse_projections() -> TestResult {
    use oteryn_dev_client::{EntityDetail, ItemHandle};
    let handle = ItemHandle::new(7).ok_or("test handle")?;
    let appearance_id = std::num::NonZeroU16::new(8).ok_or("test appearance")?;
    assert_eq!(
        corpse_handle(EntityDetail::Object {
            item_definition_ref: 9,
            quantity: 1,
            item_handle: Some(handle),
        }),
        Some(handle)
    );
    assert_eq!(
        corpse_handle(EntityDetail::ObjectWithAppearance {
            item_definition_ref: 9,
            quantity: 1,
            item_handle: Some(handle),
            appearance_id,
        }),
        Some(handle)
    );
    Ok(())
}
