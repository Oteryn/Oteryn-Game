//! W16 player scenario, derived from the matrix row and its Summer population owner.
//!
//! 1. Log in a provisioned node-boot character and issue an ordinary STEP; require an accepted
//!    movement disposition and the corresponding spatial delta before testing remote content.
//! 2. Issue native TARGET_WALK commands, in turn, for Mayor Pocaro and both Wayland Smythers
//!    placements from the compiled production bundle.  Require each accepted reply and every
//!    spatial delta until the character is within speech range of the authored placement.
//! 3. At each reached Summer NPC, send NPC_TALK `hi`; require `Ok` plus a conversation delta
//!    (Mayor/Wayland identity text).  Send `danger`, `name`, and `bye` to Wayland and require the
//!    catalogue replies; this is the positive NPC reachability path named by the owner test.
//! 4. Send TARGET_WALK to an invalid floor as the refusal path; require a rejected reply and no
//!    position delta.  This proves an invalid destination is not mistaken for map reachability.
//! 5. Log out, obtain a fresh admission, and require a new game session at the last reached cell;
//!    NPC dialogue is static population, so no inventory, quest, or economy mutation is expected.
//! 6. Follow the compiled Radiant spawn routes and require each live creature in the roster.
//! 7. Enter each Summer boss room as a player, by its lever or its entry tile, and require the
//!    arrival tile, the living boss with its name, and an accepted attack on it. The quest steps
//!    before the entries are declared seeds.

use super::*;
use oteryn_dev_client::{DevClientSession, SessionEvent};

const SUMMER_ACTORS: &[(&str, &str)] = &[
    ("radiant_acolyte", "Radiant Acolyte"),
    ("radiant_inquisitor", "Radiant Inquisitor"),
    ("radiant_paragon", "Radiant Paragon"),
    ("radiant_templar", "Radiant Templar"),
    ("radiant_warden", "Radiant Warden"),
    ("radiant_zealot", "Radiant Zealot"),
];

/// How the authored quest callback opens the boss room.
enum Entry {
    /// USE of the lever, a placement (tile, ordinal), from the first pad.
    Lever(TilePos, u8, TilePos),
    /// A STEP onto the entry tile (second) from the tile beside it (first).
    Tile(TilePos, TilePos),
}

struct SummerBoss {
    name: &'static str,
    quest: &'static str,
    track: &'static str,
    value: i64,
    entry_track: Option<&'static str>,
    entry: Entry,
    arrival: TilePos,
}

const fn at(x: u16, y: u16, floor: i8) -> TilePos {
    TilePos { x, y, floor }
}

const MAKE_BELIEVE: &str = "oteryn:quest.authored.make_believe_quest";
const THALASSARA: &str = "oteryn:quest-progress/make-believe/thalassara";
const BROKEN_MOON: &str = "oteryn:quest.authored.shards_of_a_broken_moon_quest";
const BROKEN_MOON_STORY: &str = "oteryn:quest-progress/authored/shards-of-a-broken-moon/story";

/// The quests that Shards of a Broken Moon asks for before it starts.
const EARLIER_QUESTS: [&str; 2] = [
    "oteryn:quest.within_the_tides_quest",
    "oteryn:quest.grimvale_quest",
];

/// content/quests/authored-bindings/{make_believe,shards_of_a_broken_moon}_journey.json
const BOSSES: [SummerBoss; 5] = [
    SummerBoss {
        name: "Mimar Haffar",
        quest: MAKE_BELIEVE,
        track: THALASSARA,
        value: 6,
        entry_track: Some("oteryn:quest-progress/make-believe/mimar-fight"),
        entry: Entry::Lever(at(33810, 32690, -15), 1, at(33806, 32689, -15)),
        arrival: at(33869, 32693, -15),
    },
    SummerBoss {
        name: "Maior Domus",
        quest: MAKE_BELIEVE,
        track: THALASSARA,
        value: 8,
        entry_track: Some("oteryn:quest-progress/make-believe/maior-fight"),
        entry: Entry::Lever(at(33679, 32686, -15), 2, at(33679, 32687, -15)),
        arrival: at(33738, 32692, -15),
    },
    SummerBoss {
        name: "Phosphorus",
        quest: MAKE_BELIEVE,
        track: THALASSARA,
        value: 10,
        entry_track: None,
        entry: Entry::Lever(at(33679, 32749, -15), 2, at(33679, 32750, -15)),
        arrival: at(33743, 32753, -15),
    },
    SummerBoss {
        name: "Rakesh Moonfang",
        quest: BROKEN_MOON,
        track: BROKEN_MOON_STORY,
        value: 12,
        entry_track: Some("oteryn:quest-progress/authored/shards-of-a-broken-moon/rakesh-lair"),
        entry: Entry::Tile(at(33038, 32964, -8), at(33039, 32964, -8)),
        arrival: at(33045, 32988, -8),
    },
    SummerBoss {
        name: "The Moonsnow Magnolia",
        quest: BROKEN_MOON,
        track: BROKEN_MOON_STORY,
        value: 17,
        entry_track: Some("oteryn:quest-progress/authored/shards-of-a-broken-moon/magnolia-room"),
        entry: Entry::Tile(at(33901, 32717, -9), at(33901, 32718, -9)),
        arrival: at(33929, 32764, -9),
    },
];

/// The walk command for a cell that the player's client itself refuses to send.
fn walk_payload(position: ActorPosition) -> Vec<u8> {
    let mut cell = Vec::new();
    for (field, value) in [
        (1_u8, position.x),
        (2, position.y),
        (3, i32::from(position.floor)),
    ] {
        cell.push(field << 3);
        let mut value = ((value as u32) << 1) ^ ((value >> 31) as u32);
        while value >= 128 {
            cell.push((value as u8 & 127) | 128);
            value >>= 7;
        }
        cell.push(value as u8);
    }
    let mut payload = vec![10, cell.len() as u8];
    payload.extend(cell);
    payload
}

const NPCS: [&str; 2] = ["oteryn:npc.mayor_pocaro", "oteryn:npc.wayland_smythers"];

fn summer_placements_match(mayor: usize, wayland: usize) -> bool {
    mayor == 1 && wayland == 2
}

pub(super) async fn run_packet(
    clients: &SeamClients<'_>,
    fixture: &mut character_prep::PositionFixture,
) {
    let started = std::time::Instant::now();
    let result = verdict::indexed_timeout(
        Duration::from_secs(1_800),
        verdict::observe(async {
            let population = journey(clients, fixture).await;
            // The rooms are entered whatever the population steps showed.
            match (population, summer_bosses(clients).await) {
                (Err(first), Err(second)) => Err(format!("{first};{second}").into()),
                (Err(error), Ok(())) | (Ok(()), Err(error)) => Err(error),
                (Ok(()), Ok(())) => Ok(()),
            }
        }),
    )
    .await;
    let (status, detail) = match result {
        Ok(Ok(())) => (
            "PASS",
            "all-summer-map-dialogue-and-population-steps-validated".to_owned(),
        ),
        Ok(Err(error)) => ("FAIL", evidence_token(&error.to_string())),
        Err(_) => (
            "FAIL",
            "step=summer-route-observed=deadline-timeout".to_owned(),
        ),
    };
    if status == "FAIL" {
        evidence(&format!("W16_GAP {detail}"));
    }
    evidence(&format!(
        "SEAM_EVIDENCE e2e_all scenario=W16.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

async fn journey(
    clients: &SeamClients<'_>,
    fixture: &mut character_prep::PositionFixture,
) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let mut client = connect_world(clients, 0xb6).await?;

    // The first mechanic command is deliberately local and must produce the same real delta as
    // every other player walk.  It prevents a missing remote route from becoming a probe-only row.
    let before = client.world_spatial().actor_position;
    let start = tile(before)?;
    let direction = [
        StepDirection::East,
        StepDirection::North,
        StepDirection::West,
        StepDirection::South,
    ]
    .into_iter()
    .find(|direction| destination(world, start, *direction).is_some())
    .ok_or("step=initial-step observed=no-compiled-landing")?;
    let step = client.step_retrying(direction).await?;
    if step.disposition != StepDisposition::Moved || step.world_spatial_delta.is_none() {
        return Err(format!("step=initial-step observed={step:?}").into());
    }
    if client.world_spatial().actor_position == before {
        return Err("step=initial-step observed=accepted-without-position-delta".into());
    }

    // Every NPC and monster is visited, also after one of them failed.
    let mut failed = Vec::new();
    let mut reached = [0usize; 2];
    for (index, key) in NPCS.into_iter().enumerate() {
        let npc = metadata
            .npcs
            .npcs
            .iter()
            .find(|npc| npc.key == key)
            .ok_or_else(|| format!("step=compiled-placement observed=missing-{key}"))?;
        for placement in &npc.placements {
            let at = TilePos {
                x: placement.x,
                y: placement.y,
                floor: placement.floor,
            };
            let visited = character_prep::part("W16", key, 150, async {
                let start = character_prep::interaction_start(world, at, 3).ok_or_else(|| {
                    format!("step=summer-fixture observed=no-approach-to-{key} at={at:?}")
                })?;
                fixture.relocate(clients, &mut client, start, key).await?;
                client.take_events();
                let path = route(world, start, |pos| npc_speech_range(pos, at))
                    .ok_or("step=summer-fixture observed=no-route-to-speech-range")?;
                let approach = path
                    .into_iter()
                    .try_fold(start, |pos, step| destination(world, pos, step))
                    .ok_or("step=summer-fixture observed=invalid-route-landing")?;
                let basis = spatial_basis::current(&mut client)?;
                let reply = client
                    .session_mut()
                    .target_walk(basis.position(approach))
                    .await?;
                if reply.status != CommandStatus::Accepted {
                    return Err(format!(
                        "step=target-walk-{key} observed=status-{:?}-payload-{:?}",
                        reply.status, reply.payload
                    )
                    .into());
                }
                wait_for_destination(&mut client, basis.position(approach), key).await?;
                reached[index] += 1;
                // The NPC may have wandered from its placement.
                let actor = npc_lookup::live_npc(&mut client, world, npc).await?;
                talk(&mut client, key, actor).await
            })
            .await;
            if visited.is_none() {
                failed.push(key.to_owned());
            }
        }
    }
    if !summer_placements_match(reached[0], reached[1]) {
        failed.push(format!("step=summer-placements observed=reached-{reached:?} need=1-Mayor-and-2-Wayland-placements"));
    }

    let saved = client.world_spatial().actor_position;
    client.take_events();
    let refused = client
        .session_mut()
        .settled_reply(
            oteryn_protocol_oteryn::target_move::CAPABILITY_TARGET_MOVE_V1,
            oteryn_protocol_oteryn::target_move::COMMAND_TYPE_TARGET_MOVE_INTENT,
            &walk_payload(ActorPosition { floor: 16, ..saved }),
        )
        .await?;
    if refused.status != CommandStatus::Rejected {
        return Err(format!("step=invalid-floor-refusal observed={refused:?}").into());
    }
    client.service_liveness(Duration::from_millis(50)).await?;
    if client.world_spatial().actor_position != saved {
        return Err("step=invalid-floor-refusal observed=position-changed".into());
    }
    if client.session_mut().logout().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("step=logout observed=refused".into());
    }
    drop(client);
    let mut fresh = connect_world(clients, 0xb7).await?;
    if fresh.world_spatial().actor_position != saved {
        return Err(format!(
            "step=fresh-admission observed={:?}-expected={saved:?}",
            fresh.world_spatial().actor_position
        )
        .into());
    }
    for &(suffix, name) in SUMMER_ACTORS {
        let key = format!("oteryn:creature.{suffix}");
        let seen = character_prep::part("W16", &key, 150, async {
            let start = character_prep::spawn_start(world, &metadata.spawns, &key, |_| true)
                .ok_or_else(|| format!("step=summer-fixture observed=no-approach-to-{key}"))?;
            fixture.relocate(clients, &mut fresh, start, &key).await?;
            super::full_row_w22a::travel_to_named_spawn(
                &mut fresh,
                world,
                &metadata.spawns,
                &key,
                name,
            )
            .await
            .map_err(|error| format!("step=summer-population-route need={key} observed={error}"))?;
            if !fresh.world_entities().is_some_and(|entities| {
                entities.iter().any(|entry| {
                    entry.kind == oteryn_dev_client::EntityKind::Creature
                        && entry.display_name.is_some_and(|label| {
                            label
                                .as_str()
                                .is_ok_and(|shown| shown.eq_ignore_ascii_case(name))
                        })
                })
            }) {
                return Err(format!(
                    "step=summer-population-observation need={key} observed=no-matching-live-actor"
                )
                .into());
            }
            Ok(())
        })
        .await;
        if seen.is_none() {
            failed.push(key);
        }
    }
    if fresh.session_mut().logout().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("step=final-logout observed=refused".into());
    }
    if !failed.is_empty() {
        return Err(format!("step=summer-population failed={}", failed.join(",")).into());
    }
    Ok(())
}

async fn summer_bosses(clients: &SeamClients<'_>) -> TestResult {
    let world = full_e2ef7::qualification_world(clients)?;
    let (accounts, characters) =
        character_prep::dedicated_slots(clients, &[(1, "NODE_BOOT_W16_ACCOUNT")]).await?;
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    character_prep::declare_seeded(
        "W16.full",
        "level 650 knight, two completed earlier quests, Make Believe story 3, Thalassara 6/8/10, Broken Moon story 12/17, entry flags at 0 where present, a start beside the entry",
        "the boss entries are under test, not the quests that lead to them",
    );
    character_prep::prepare_build(clients, 1, 650, "p04-task-board").await?;
    let mut failures = Vec::new();
    for boss in &BOSSES {
        let result = enter_boss(clients, world, boss).await;
        evidence(&format!("W16_CHECK boss={:?} result={result:?}", boss.name));
        if let Err(error) = result {
            failures.push(format!("boss={}:{error}", boss.name));
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(format!("step=summer-boss-encounters {}", failures.join(";")).into())
    }
}

async fn enter_boss(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    boss: &SummerBoss,
) -> TestResult {
    if boss.quest == MAKE_BELIEVE {
        character_prep::seed_quest_track(
            clients,
            1,
            MAKE_BELIEVE,
            "oteryn:quest-progress/make-believe/story",
            3,
        )
        .await?;
    }
    if let Some(track) = boss.entry_track {
        character_prep::seed_quest_track(clients, 1, boss.quest, track, 0).await?;
    }
    if boss.quest == BROKEN_MOON {
        for earlier in EARLIER_QUESTS {
            character_prep::seed_quest_completed(clients, 1, earlier).await?;
        }
    }
    character_prep::seed_quest_track(clients, 1, boss.quest, boss.track, boss.value).await?;
    evidence(&format!(
        "W16_SEED boss={:?} track={} value={} entry_reset={:?}",
        boss.name, boss.track, boss.value, boss.entry_track
    ));
    let start = match boss.entry {
        Entry::Lever(_, _, pad) => pad,
        Entry::Tile(from, _) => from,
    };
    character_prep::place_released_character(clients, 1, "W16.full", start, boss.name).await?;
    let mut client = connect_character(clients, 0xb8, 1).await?;
    let fought = fight(&mut client, world, boss, start).await;
    let left = leave_boss(&mut client).await;
    drop(client);
    fought?;
    left
}

async fn fight(
    client: &mut DevClientSession,
    world: &BundleWorld,
    boss: &SummerBoss,
    start: TilePos,
) -> TestResult {
    let here = tile(client.world_spatial().actor_position)?;
    if here != start {
        return Err(format!("placed at {here:?} instead of {start:?}").into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    match boss.entry {
        Entry::Lever(lever, ordinal, _) => {
            let placement = crate::map::view::placement_key(lever, ordinal)
                .ok_or("the lever has no placement key")?;
            let mut key = world.base().digest().to_vec();
            key.extend_from_slice(&placement.to_be_bytes());
            use oteryn_protocol_oteryn::world_object::UseDisposition;
            let mut repeats = 0;
            loop {
                let used = client.session_mut().use_object(&key, 0).await?;
                if used.disposition == UseDisposition::Committed {
                    evidence(&format!(
                        "W16_USE boss={:?} command={} Committed resends={repeats}",
                        boss.name, used.command_id
                    ));
                    break;
                }
                let detail = client.session_mut().last_refusal_detail();
                if used.disposition != UseDisposition::Rejected || detail.is_some() {
                    return Err(format!(
                        "lever USE answered {:?} detail={detail:?}",
                        used.disposition
                    )
                    .into());
                }
                let pause = Duration::from_millis(250);
                if tokio::time::Instant::now() + pause >= deadline {
                    return Err(format!("lever USE still Rejected after {repeats} resends").into());
                }
                client.service_liveness(pause).await?;
                if tokio::time::Instant::now() >= deadline {
                    return Err(format!("lever USE still Rejected after {repeats} resends").into());
                }
                repeats += 1;
                evidence(&format!(
                    "W16_USE boss={:?} command={} Rejected detail=none resend={repeats}",
                    boss.name, used.command_id
                ));
            }
        }
        Entry::Tile(from, target) => {
            // The entry itself is a teleport, so no walking route ends on it.
            let direction = if target.x > from.x {
                StepDirection::East
            } else {
                StepDirection::South
            };
            let stepped = client.step_retrying(direction).await?.disposition;
            // A refused callback can return the player to the start even after Moved.
            evidence(&format!(
                "W16_STEP boss={:?} from={from:?} target={target:?} result={stepped:?} landed={:?} expected={:?}",
                boss.name,
                tile(client.world_spatial().actor_position)?,
                boss.arrival
            ));
            if stepped != StepDisposition::Moved {
                return Err(format!("entry STEP answered {stepped:?}").into());
            }
        }
    }
    let mut arrived = false;
    let actor = loop {
        arrived |= tile(client.world_spatial().actor_position)? == boss.arrival;
        let seen = client.world_entities().and_then(|entities| {
            entities.iter().find(|entity| {
                entity.kind == oteryn_dev_client::EntityKind::Creature
                    && entity
                        .display_name
                        .as_ref()
                        .and_then(|label| label.as_str().ok())
                        .is_some_and(|shown| shown.eq_ignore_ascii_case(boss.name))
            })
        });
        if let Some(entity) = seen.filter(|_| arrived) {
            break entity.entity;
        }
        if tokio::time::Instant::now() >= deadline {
            let visible = seen.is_some();
            let mut feedback = Vec::new();
            for event in client.take_events() {
                match event {
                    SessionEvent::NpcConversation(delta) => feedback.extend(delta.value.lines),
                    SessionEvent::ServerMessage(delta) => {
                        feedback.push(format!("{:?}", delta.value))
                    }
                    _ => {}
                }
            }
            return Err(format!(
                "after the entry: arrived={arrived} at={:?} boss-in-view={visible} feedback={feedback:?}",
                client.world_spatial().actor_position
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
    };
    let answer = full_row_a18::attack(client, Some(&actor)).await?;
    if answer != oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok {
        return Err(format!("attack on the boss answered {answer:?}").into());
    }
    Ok(())
}

/// The rooms have no exit during the fight: the knight leaves by a logout after the fight, or
/// after the boss has killed it.
async fn leave_boss(client: &mut DevClientSession) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(180);
    loop {
        let result = client.session_mut().logout().await?.result;
        if result == Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("the knight could not leave the room: {result:?}").into());
        }
        client.service_liveness(Duration::from_secs(2)).await?;
        client.take_events();
    }
}

fn npc_speech_range(at: TilePos, target: TilePos) -> bool {
    at.floor == target.floor
        && (1..=3).contains(&at.x.abs_diff(target.x).max(at.y.abs_diff(target.y)))
}

async fn wait_for_destination(
    client: &mut DevClientSession,
    target: ActorPosition,
    key: &str,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    loop {
        let at = client.world_spatial().actor_position;
        if at == target {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("step=target-walk-{key} observed=timeout-at-{at:?}").into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
    }
}

async fn talk(
    client: &mut DevClientSession,
    key: &str,
    actor: oteryn_dev_client::EntityRef,
) -> TestResult {
    use oteryn_dev_client::client_runtime::npc_shop as runtime;
    use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, NpcTalkIntent};
    let exchanges = if key.ends_with("wayland_smythers") {
        &[
            ("hi", "Wayland Smythers, in service of science"),
            ("danger", "humble messenger"),
            ("name", "Wayland Smythers"),
            ("bye", "do be careful"),
        ][..]
    } else {
        &[
            ("hi", "mayor of what remains"),
            ("bye", "Keep your head down out there"),
        ][..]
    };
    for (text, expected) in exchanges {
        client.take_events();
        let disposition = runtime::talk(
            client.session_mut(),
            &NpcTalkIntent {
                npc_actor: actor,
                text: (*text).into(),
            },
        )
        .await?;
        if disposition != NpcIntentDisposition::Ok {
            return Err(format!("step=3-npc-talk-{key}-{text} observed={disposition:?}").into());
        }

        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        let mut lines = Vec::new();
        while lines.is_empty() && tokio::time::Instant::now() < deadline {
            client.service_liveness(Duration::from_millis(25)).await?;
            for event in client.take_events() {
                if let SessionEvent::NpcConversation(delta) = event {
                    lines.extend(delta.value.lines);
                }
            }
        }
        if !lines.iter().any(|line| line.contains(expected)) {
            return Err(format!(
                "step=3-npc-talk-{key}-{text} observed=replies-{lines:?}-expected-text-{expected:?}"
            )
            .into());
        }
    }
    Ok(())
}

fn evidence_token(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '=' | ':' | '.')
            {
                character
            } else {
                '-'
            }
        })
        .take(400)
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn review_regression_population_plan_excludes_encounter_bosses() {
        assert_eq!(super::SUMMER_ACTORS.len(), 6);
        assert!(
            super::SUMMER_ACTORS
                .iter()
                .all(|(key, _)| key.starts_with("radiant_"))
        );
    }

    #[test]
    fn journey_regression_requires_each_summer_npcs_placements() {
        assert!(super::summer_placements_match(1, 2));
        assert!(!super::summer_placements_match(0, 3));
        assert!(!super::summer_placements_match(2, 1));
    }

    #[test]
    fn evidence_is_one_report_token() {
        let token = super::evidence_token("step=walk observed=Rejected [8, 1]");
        assert!(!token.is_empty());
        assert!(!token.chars().any(char::is_whitespace));
    }
}
