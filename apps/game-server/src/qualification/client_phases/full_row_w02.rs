//! W02 player scenario, derived from the matrix/re-audit row and the
//! `boss_activity_wire` owner:
//! 1. Query the admitted character's boss cooldowns; expect an accepted, bounded
//!    native reply with no Faceless Bane cooldown for a fresh character.
//! 2. From a declared placement beside the authored Faceless Bane pads, walk onto the first
//!    one and USE the lever; expect the authored arrival tile and the boss in the room.
//! 3. Step onto the room tiles that open the boss to damage, strike it until its death, and
//!    require the kill and the return to the authored exit position.
//! 4. Query cooldowns and the personal reward chest; require the new boss deadline,
//!    participation kill progress, and a nonempty personal reward group.
//! 5. Return to the pad and USE the lever again while its deadline is active; require the
//!    refusal with its waiting time in words and no second entry.
//! 6. Log out normally, obtain a fresh admission, and query cooldown/reward state
//!    again; require the same durable deadline and personal reward group.
//!
//! The dedicated level-1000 knight is a declared seed: the lever needs level 250.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::boss_encounter as wire;

pub(super) const BOSS: &str = "oteryn:boss.faceless_bane";
const CREATURE: &str = "oteryn:creature.faceless_bane";
const LEVERS: &[TilePos] = &[
    TilePos {
        x: 33638,
        y: 32562,
        floor: -13,
    },
    TilePos {
        x: 33639,
        y: 32562,
        floor: -13,
    },
    TilePos {
        x: 33640,
        y: 32562,
        floor: -13,
    },
    TilePos {
        x: 33641,
        y: 32562,
        floor: -13,
    },
    TilePos {
        x: 33642,
        y: 32562,
        floor: -13,
    },
];

pub(super) async fn run_packet(row: &'static str, clients: &SeamClients<'_>) {
    character_prep::indexed_with_dedicated_character(
        row,
        clients,
        "NODE_BOOT_W02_ACCOUNT",
        async |clients, fixture| report(clients, fixture).await,
    )
    .await;
}

async fn report(clients: &SeamClients<'_>, fixture: &mut character_prep::PositionFixture) {
    character_prep::declare_seeded(
        "W02.full",
        "level-1000-knight,axe-220,royal-axe,phantasmal-axe,souleater,armour,health-and-strong-mana-potions,faceless-bane-placement",
        "Enter the level-250 boss room and win it within the row budget",
    );
    let started = std::time::Instant::now();
    let result = verdict::indexed_timeout(
        Duration::from_secs(1_200),
        verdict::observe(journey(clients, fixture)),
    )
    .await;
    match result {
        Ok(Ok(())) => evidence(&format!(
            "e2e_all scenario=W02.full status=PASS seconds={:.3} evidence=lever-room-defeat-cooldown-participation-reward-fresh-admission",
            started.elapsed().as_secs_f64()
        )),
        Ok(Err(error)) => {
            evidence(&format!("W02_GAP {error}"));
            evidence(&format!(
                "e2e_all scenario=W02.full status=FAIL seconds={:.3} evidence={}",
                started.elapsed().as_secs_f64(),
                evidence_token(&error.to_string())
            ));
        }
        Err(_) => {
            evidence(
                "W02_GAP step=journey observed=1200s-timeout need=completed-native-boss-lifecycle",
            );
            evidence(&format!(
                "e2e_all scenario=W02.full status=FAIL seconds={:.3} evidence=step-timeout:1200s;need=completed-native-boss-lifecycle",
                started.elapsed().as_secs_f64()
            ));
        }
    }
}

fn evidence_token(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || "-_.:=,;".contains(character) {
                character
            } else {
                '-'
            }
        })
        .collect()
}

async fn command(
    client: &mut DevClientSession,
    kind: u32,
    payload: &[u8],
) -> TestResult<oteryn_dev_client::client_runtime::server_mechanic::ServerMechanicResponse> {
    Ok(client
        .session_mut()
        .settled_reply(wire::CAPABILITY_BOSS_ENCOUNTER_V1, kind, payload)
        .await?)
}

async fn cooldowns(client: &mut DevClientSession) -> TestResult<Vec<u8>> {
    let reply = command(client, wire::COMMAND_TYPE_BOSS_COOLDOWNS, &[]).await?;
    if reply.status != CommandStatus::Accepted || reply.payload.is_empty() {
        return Err(
            format!("step-1-cooldown-query:observed={reply:?};need=accepted-native-list").into(),
        );
    }
    Ok(reply.payload)
}

/// The boss-room knight with the potions that any player brings to a boss.
pub(super) async fn supplied_knight(clients: &SeamClients<'_>) -> TestResult<DevClientSession> {
    let mut seed = client_row_w10::provision_boss_knight(clients, 1).await?;
    use oteryn_protocol_oteryn::item_view::EquipmentSlot;
    full_e2ef5::unequip(
        &mut seed,
        &[EquipmentSlot::RightHand, EquipmentSlot::LeftHand],
    )
    .await?;
    let mut armour = ARMOUR.map(|(id, _)| (id, 1)).to_vec();
    armour.push((ICE_AXE, 1));
    armour.sort_unstable();
    character_prep::grant_items(&seed, &armour).await?;
    harness_support::seed_logout(&mut seed).await?;
    drop(seed);
    for tag in [0xb3, 0xb4] {
        let mut seed = connect_world(clients, tag).await?;
        character_prep::grant_items(&seed, &POTIONS.map(|potion| (potion, 100))).await?;
        harness_support::seed_logout(&mut seed).await?;
    }
    let mut client = connect_world(clients, 0xb2).await?;
    let index = provisioning::item_index()?;
    for (id, slot) in ARMOUR {
        let key = provisioning::item_reference(&index, id)?;
        full_row_c02::equip(&mut client, key, slot).await?;
    }
    Ok(client)
}

async fn journey(
    clients: &SeamClients<'_>,
    fixture: &mut character_prep::PositionFixture,
) -> TestResult {
    let mut client = supplied_knight(clients).await?;
    let before = cooldowns(&mut client).await?;
    if contains_key(&before, BOSS) {
        return Err(
            "step-1-fresh-cooldown:observed=faceless-bane-present;need=fresh-node-boot-character"
                .into(),
        );
    }
    evidence("W02_CHECK step=1 status=PASS observed=accepted-empty-target-cooldown");

    let world = lever_world(clients)?;
    defeat_faceless_bane(clients, fixture, &mut client, world).await?;
    evidence("W02_CHECK step=3 status=PASS observed=native-boss-removal-and-channel-return");

    let after = cooldowns(&mut client).await?;
    let settled_cooldown = nested_entry(&after, 2, BOSS)?
        .ok_or("step-4-cooldown:observed=no-target-entry;need=new-durable-boss-deadline")?;
    let observed_at = varint_field(&after, 1)?;
    let cooldown_deadline = varint_field(&settled_cooldown, 2)?;
    if observed_at
        .zip(cooldown_deadline)
        .is_none_or(|(now, deadline)| deadline <= now)
    {
        return Err(format!(
            "step-4-cooldown:observed-now={observed_at:?},deadline={cooldown_deadline:?};need=future-boss-deadline"
        )
        .into());
    }
    let progress = nested_entry(&after, 4, BOSS)?
        .ok_or("step-4-participation:observed=no-target-progress;need=positive-kill-progress")?;
    if varint_field(&progress, 2)?.is_none_or(|count| count == 0) {
        return Err(
            "step-4-participation:observed=zero-kill-count;need=positive-kill-progress".into(),
        );
    }
    let chest = command(&mut client, wire::COMMAND_TYPE_BOSS_REWARD_OPEN, &[]).await?;
    let settled_reward = nested_entry(&chest.payload, 2, BOSS)?;
    let reward_count = settled_reward
        .as_ref()
        .map(|entry| varint_field(entry, 5))
        .transpose()?
        .flatten();
    if chest.status != CommandStatus::Accepted || reward_count.is_none_or(|count| count == 0) {
        return Err(format!(
            "step-4-reward:observed={chest:?};need=personal-participation-reward-group"
        )
        .into());
    }
    let settled_reward = settled_reward.ok_or(
        "step-4-reward:observed=missing-target-group;need=personal-participation-reward-group",
    )?;
    evidence("W02_CHECK step=4 status=PASS observed=cooldown-and-personal-reward");

    let repeated = pull_lever(clients, fixture, &mut client, world).await?;
    if repeated != oteryn_protocol_oteryn::world_object::UseDisposition::Rejected {
        return Err(
            format!("step-5-cooldown-refusal:observed-USE={repeated:?};need=Rejected").into(),
        );
    }
    let words = refusal_words(&mut client).await;
    let position = client.world_spatial().actor_position;
    if tile(position)? != LEVERS[0] {
        return Err(format!("step-5-no-second-entry:observed-position={position:?}").into());
    }
    evidence("W02_CHECK step=5 status=PASS observed=cooldown-refusal-and-no-second-entry");

    let old_session = client.join_snapshot().game_session_id;
    let logout = client.session_mut().logout().await?;
    if logout.status != CommandStatus::Accepted {
        return Err(format!("step-6-logout:observed={logout:?};need=accepted-logout").into());
    }
    drop(client);
    let mut fresh = connect_world(clients, 0xb3).await?;
    if fresh.join_snapshot().game_session_id == old_session {
        return Err("step-6-fresh-admission:observed=reused-session;need=new-session".into());
    }
    let durable = cooldowns(&mut fresh).await?;
    let durable_chest = command(&mut fresh, wire::COMMAND_TYPE_BOSS_REWARD_OPEN, &[]).await?;
    let durable_cooldown = nested_entry(&durable, 2, BOSS)?;
    let durable_reward = nested_entry(&durable_chest.payload, 2, BOSS)?;
    if durable_cooldown.as_ref() != Some(&settled_cooldown)
        || durable_chest.status != CommandStatus::Accepted
        || durable_reward.as_ref() != Some(&settled_reward)
    {
        return Err(format!("step-6-durable-recheck:observed-cooldown-match={},reward-match={},chest-status={:?};need=same-deadline-and-personal-reward-group", durable_cooldown.as_ref() == Some(&settled_cooldown), durable_reward.as_ref() == Some(&settled_reward), durable_chest.status).into());
    }
    evidence("W02_CHECK step=6 status=PASS observed=durable-state-after-fresh-admission");
    // Asked last, so that missing words do not hide the durable checks.
    words
}

/// The refused USE names the boss and the time that is left.
async fn refusal_words(client: &mut DevClientSession) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut shown = Vec::new();
    while !shown.iter().any(|line: &String| {
        line.contains("You have to wait") && line.contains("to face Faceless Bane again!")
    }) {
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "step-5-cooldown-words:observed={shown:?};need=You-have-to-wait-to-face-Faceless-Bane"
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
        shown.extend(client.take_events().into_iter().filter_map(|event| {
            matches!(
                event,
                oteryn_dev_client::SessionEvent::ServerMessage(_)
                    | oteryn_dev_client::SessionEvent::ChatLine(_)
            )
            .then(|| format!("{event:?}"))
        }));
    }
    Ok(())
}

/// The lever stands beside the first pad.
const LEVER: (TilePos, u8) = (
    TilePos {
        x: 33637,
        y: 32562,
        floor: -13,
    },
    2,
);
const ARRIVAL: TilePos = TilePos {
    x: 33617,
    y: 32567,
    floor: -13,
};
const EXIT: TilePos = TilePos {
    x: 33616,
    y: 32523,
    floor: -15,
};
/// Six steps onto these tiles open the boss to damage for one minute. One tile counts again
/// after ten seconds. The boss heals and closes itself twice, each time at a fifth of its life.
const TILES: [(u16, u16); 13] = [
    (33614, 32557),
    (33620, 32557),
    (33611, 32558),
    (33617, 32558),
    (33623, 32558),
    (33610, 32561),
    (33624, 32561),
    (33611, 32563),
    (33623, 32563),
    (33613, 32567),
    (33615, 32567),
    (33619, 32567),
    (33621, 32567),
];
/// Great, ultimate and supreme health potions; the strongest is drunk first. The boss closes
/// and heals itself twice, so one stack does not last for the fight.
const HEALTH_POTIONS: [u32; 3] = [239, 7643, 23375];
/// The potions of one admission in ascending ids: the mana potion pays for the healing words.
const POTIONS: [u32; 4] = [MANA_POTION, 239, 7643, 23375];
const MANA_POTION: u32 = 237;
const ICE_AXE: u32 = 34085;
const FIRE_AXE: u32 = 32616;
/// Knight armour against the fire, death and physical blows of the boss; it also raises the axe
/// skill.
const ARMOUR: [(u32, oteryn_protocol_oteryn::item_view::EquipmentSlot); 5] = [
    (4033, oteryn_protocol_oteryn::item_view::EquipmentSlot::Feet),
    // The boss resists physical damage. Burster Spectres ignore it entirely.
    (
        FIRE_AXE,
        oteryn_protocol_oteryn::item_view::EquipmentSlot::RightHand,
    ),
    (
        39147,
        oteryn_protocol_oteryn::item_view::EquipmentSlot::Armor,
    ),
    (
        43876,
        oteryn_protocol_oteryn::item_view::EquipmentSlot::Legs,
    ),
    (
        53229,
        oteryn_protocol_oteryn::item_view::EquipmentSlot::Head,
    ),
];
/// The attack spells leave this much mana for the healing words.
const HEALING_MANA: u32 = 1_500;
/// Attack spells of a Knight with their own cooldown.
const ATTACK_SPELLS: [(&str, Duration); 4] = [
    ("exori gran ico", Duration::from_secs(30)),
    ("exori gran", Duration::from_secs(6)),
    ("exori", Duration::from_secs(4)),
    ("exori ico", Duration::from_secs(6)),
];
const PRESSES: usize = 6;
const TILE_REUSE: Duration = Duration::from_millis(10_500);
const WINDOW: Duration = Duration::from_secs(60);

/// Stand on the first pad and USE the lever; only a busy refusal is sent again.
async fn pull_lever(
    clients: &SeamClients<'_>,
    fixture: &mut character_prep::PositionFixture,
    client: &mut DevClientSession,
    world: &BundleWorld,
) -> TestResult<oteryn_protocol_oteryn::world_object::UseDisposition> {
    let pad = LEVERS[0];
    let start = character_prep::placement_start(world, pad, |at| at == pad)
        .ok_or("step-2-lever:observed=no-fixture-approach-to-the-first-pad")?;
    fixture.relocate(clients, client, start, CREATURE).await?;
    full_row_a18::walk_to(client, world, pad).await?;
    let placement = crate::map::view::placement_key(LEVER.0, LEVER.1)
        .ok_or("step-2-lever:observed=no-placement-key")?;
    let mut key = world.base().digest().to_vec();
    key.extend_from_slice(&placement.to_be_bytes());
    let mut attempt = 1;
    let used = loop {
        client.take_events();
        let expected_revision = character_prep::published_revision(client, &key)?;
        let payload = oteryn_protocol_oteryn::world_object::encode_use_intent(
            &oteryn_protocol_oteryn::world_object::WorldObjectTarget {
                placement: key.clone(),
                expected_revision,
            },
        )
        .map_err(|error| format!("step-2-lever:encode={error:?}"))?;
        let reply = character_prep::use_payload_unless_busy(client, &payload).await?;
        let used = crate::qualification::decode_use_reply(&reply.payload)
            .map_err(|error| format!("step-2-lever:reply={reply:?} decode={error}"))?;
        evidence(&format!(
            "W02_CHECK lever revision={expected_revision} status={:?} disposition={used:?} payload={:?}",
            reply.status, reply.payload
        ));
        // The lever changed after the client saw it: a player looks again and pulls again.
        if used != oteryn_protocol_oteryn::world_object::UseDisposition::StaleState || attempt == 3
        {
            break used;
        }
        attempt += 1;
        client.service_liveness(Duration::from_secs(1)).await?;
    };
    Ok(used)
}

/// Win the Faceless Bane room as its lever opens it and require the authored exit.
pub(super) async fn defeat_faceless_bane(
    clients: &SeamClients<'_>,
    fixture: &mut character_prep::PositionFixture,
    client: &mut DevClientSession,
    world: &BundleWorld,
) -> TestResult {
    use oteryn_protocol_oteryn::world_object::UseDisposition;
    let used = pull_lever(clients, fixture, client, world).await?;
    if used != UseDisposition::Committed {
        return Err(format!("step-2-lever:observed-USE={used:?};need=Committed").into());
    }
    let limit = tokio::time::Instant::now() + Duration::from_secs(870);
    verdict::Harness::global().bounded_wait(limit, "faceless-bane-room");
    character_prep::await_state(client, "arrival in the Faceless Bane room", |client, _| {
        (tile(client.world_spatial().actor_position).ok()? == ARRIVAL).then_some(())
    })
    .await?;
    let boss = character_prep::await_state(client, "Faceless Bane in view", |client, _| {
        client
            .world_entities()?
            .iter()
            .find(|entry| creature_sweep::creature_named(entry, "Faceless Bane"))
            .map(|entry| entry.entity)
    })
    .await?;
    evidence("W02_CHECK step=2 status=PASS observed=lever-USE-arrival-and-boss");
    client
        .session_mut()
        .set_fight_modes(&oteryn_protocol_oteryn::attack::FightModes {
            fight_mode: oteryn_protocol_oteryn::attack::FightMode::Offensive,
            chase: oteryn_protocol_oteryn::attack::ChaseMode::Stand,
            secure: true,
        })
        .await?;
    let index = provisioning::item_index()?;
    let potions = HEALTH_POTIONS
        .iter()
        .map(|&potion| provisioning::item_reference(&index, potion))
        .collect::<TestResult<Vec<_>>>()?;
    let mana_potion = provisioning::item_reference(&index, MANA_POTION)?;
    let mut fight = Fight {
        mana_potion,
        fire: provisioning::item_reference(&index, FIRE_AXE)?,
        ice: provisioning::item_reference(&index, ICE_AXE)?,
        next_great_heal: tokio::time::Instant::now(),
        boss,
        killed: false,
        health: 100,
        pressed: Default::default(),
        next_heal: tokio::time::Instant::now(),
        rounds: 0,
        last_walk: None,
        potions,
        spells: [tokio::time::Instant::now(); ATTACK_SPELLS.len()],
        next_spell: tokio::time::Instant::now(),
        drunk: 0,
        started: tokio::time::Instant::now(),
        shown_health: 0,
    };
    while !fight.killed {
        if tokio::time::Instant::now() >= limit {
            return Err(fight.report(client, "the room time ran out").into());
        }
        fight.clear_spectres(client, world, limit).await?;
        fight.press_tiles(client, world, limit).await?;
        if !fight.killed {
            fight.strike(client, world).await?;
        }
    }
    evidence(&format!("W02_FIGHT {}", fight.report(client, "won")));
    // The winners stay for one minute; then the room puts them out.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(75);
    verdict::Harness::global().bounded_wait(deadline, "faceless-bane-exit");
    while tile(client.world_spatial().actor_position)? != EXIT {
        if tokio::time::Instant::now() >= deadline {
            return Err(fight
                .report(client, "step-3-return-to-channel:no authored exit")
                .into());
        }
        client.service_liveness(Duration::from_millis(250)).await?;
        client.take_events();
    }
    Ok(())
}

struct Fight {
    fire: std::num::NonZeroU32,
    ice: std::num::NonZeroU32,
    mana_potion: std::num::NonZeroU32,
    /// When the strongest healing words may be spoken again.
    next_great_heal: tokio::time::Instant,
    boss: oteryn_dev_client::EntityRef,
    killed: bool,
    /// The last shown health of the boss in percent.
    health: u8,
    pressed: std::collections::BTreeMap<TilePos, tokio::time::Instant>,
    next_heal: tokio::time::Instant,
    rounds: usize,
    last_walk: Option<String>,
    potions: Vec<std::num::NonZeroU32>,
    /// When each attack spell may be spoken again.
    spells: [tokio::time::Instant; ATTACK_SPELLS.len()],
    next_spell: tokio::time::Instant,
    drunk: usize,
    started: tokio::time::Instant,
    /// The knight's health when it was printed last.
    shown_health: u32,
}

impl Fight {
    fn report(&self, client: &DevClientSession, what: &str) -> String {
        format!(
            "{what};seconds={},drunk={},boss-health={}%,rounds={},boss-at={:?},at={:?},vitals={:?},last-walk={:?}",
            self.started.elapsed().as_secs(),
            self.drunk,
            self.health,
            self.rounds,
            full_row_a18::position_of(client, self.boss),
            client.world_spatial().actor_position,
            client.actor_vitals(),
            self.last_walk
        )
    }

    /// Read what the server showed since the last call and heal as a player does.
    async fn observe(&mut self, client: &mut DevClientSession, wait: Duration) -> TestResult {
        use oteryn_dev_client::EntityDetail;
        client.service_liveness(wait).await?;
        let kill = client
            .take_events()
            .iter()
            .any(full_row_w22a::observes_kill);
        let shown = client
            .world_entities()
            .and_then(|entities| entities.get(&self.boss))
            .map(|entry| entry.detail);
        if let Some(
            EntityDetail::Actor { health_percent, .. }
            | EntityDetail::ActorWithIcons { health_percent, .. },
        ) = shown
        {
            self.health = health_percent;
        }
        self.killed |= kill && (shown.is_none() || self.health == 0);
        let here = tile(client.world_spatial().actor_position)?;
        if !self.killed && here.floor != ARRIVAL.floor {
            return Err(self.report(client, "the fighter left the room").into());
        }
        let vitals = client.actor_vitals().copied();
        if let Some(vitals) = vitals
            && vitals.health.abs_diff(self.shown_health) > vitals.max_health / 10
        {
            self.shown_health = vitals.health;
            evidence(&format!(
                "W02_FIGHT second={} health={}/{} mana={} boss-health={}% drunk={}",
                self.started.elapsed().as_secs(),
                vitals.health,
                vitals.max_health,
                vitals.mana,
                self.health,
                self.drunk
            ));
        }
        if let Some(vitals) = vitals
            && let hurt = u64::from(vitals.health) * 10 < u64::from(vitals.max_health) * 8
            && (hurt || vitals.mana * 2 < vitals.max_mana)
            && tokio::time::Instant::now() >= self.next_heal
        {
            self.next_heal = tokio::time::Instant::now() + Duration::from_millis(1_050);
            let great = u64::from(vitals.health) * 2 < u64::from(vitals.max_health)
                && tokio::time::Instant::now() >= self.next_great_heal;
            if great {
                self.next_great_heal = tokio::time::Instant::now() + Duration::from_secs(600);
            }
            if hurt {
                client
                    .chat(&oteryn_protocol_oteryn::chat::ChatIntent::Say {
                        mode: oteryn_protocol_oteryn::chat::ChatSpeechMode::Say,
                        text: if great { "exura gran ico" } else { "exura ico" }.into(),
                    })
                    .await?;
            }
            // A mana potion pays for more healing words than one health potion heals, so a fighter
            // without a deep wound refills the mana first.
            let spent = vitals.mana * 2 < vitals.max_mana
                && u64::from(vitals.health) * 10 >= u64::from(vitals.max_health) * 5;
            let wanted = if hurt && !spent {
                self.potions.as_slice()
            } else {
                std::slice::from_ref(&self.mana_potion)
            };
            let carried = client.inventory().and_then(|inventory| {
                wanted.iter().rev().find_map(|potion| {
                    inventory
                        .entries
                        .iter()
                        .find(|entry| entry.item_definition_ref == *potion)
                        .map(|entry| entry.handle)
                })
            });
            if let Some(handle) = carried {
                let (_, used, _) =
                    character_prep::use_item_unless_busy(client, handle, Duration::from_secs(2))
                        .await?;
                self.drunk += usize::from(
                    used == oteryn_protocol_oteryn::world_object::UseDisposition::Committed,
                );
            }
        }
        Ok(())
    }

    /// Speak the first attack spell whose cooldown is over.
    async fn speak_attack(&mut self, client: &mut DevClientSession) -> TestResult {
        let now = tokio::time::Instant::now();
        let spent = client
            .actor_vitals()
            .is_some_and(|vitals| vitals.mana < HEALING_MANA);
        if spent || now < self.next_spell {
            return Ok(());
        }
        if let Some(index) = self.spells.iter().position(|ready| now >= *ready) {
            let (words, cooldown) = ATTACK_SPELLS[index];
            self.spells[index] = now + cooldown;
            self.next_spell = now + Duration::from_millis(2_100);
            client
                .chat(&oteryn_protocol_oteryn::chat::ChatIntent::Say {
                    mode: oteryn_protocol_oteryn::chat::ChatSpeechMode::Say,
                    text: words.into(),
                })
                .await?;
        }
        Ok(())
    }

    /// Take the first step of `path` and heal while it lasts. The general walk would fight a
    /// monster in the way for up to a minute, and nobody would heal the fighter meanwhile.
    async fn step(
        &mut self,
        client: &mut DevClientSession,
        world: &BundleWorld,
        path: &[StepDirection],
    ) -> TestResult {
        let Some(&direction) = path.first() else {
            return Ok(());
        };
        let wait = match harness_support::route_step(client, world, direction).await {
            Ok(wait_ms) => Duration::from_millis(u64::from(wait_ms)),
            Err(error) => {
                self.last_walk = Some(error.to_string());
                Duration::from_millis(250)
            }
        };
        self.observe(client, wait).await
    }

    async fn wield(&self, client: &mut DevClientSession, ice: bool) -> TestResult {
        use oteryn_protocol_oteryn::item_view::EquipmentSlot::RightHand;
        let axe = if ice { self.ice } else { self.fire };
        if !client.inventory().is_some_and(|view| {
            view.equipment
                .iter()
                .any(|entry| entry.slot == RightHand && entry.item.item_definition_ref == axe)
        }) {
            full_e2ef5::unequip(client, &[RightHand]).await?;
            full_row_c02::equip(client, axe, RightHand).await?;
        }
        Ok(())
    }

    /// Kill the spectres that the boss calls when it heals itself; they hit the fighter and
    /// stand on the way to the tiles.
    async fn clear_spectres(
        &mut self,
        client: &mut DevClientSession,
        world: &BundleWorld,
        limit: tokio::time::Instant,
    ) -> TestResult {
        let end = limit.min(tokio::time::Instant::now() + Duration::from_secs(90));
        while !self.killed && tokio::time::Instant::now() < end {
            self.observe(client, Duration::from_millis(200)).await?;
            let here = tile(client.world_spatial().actor_position)?;
            let distance = |at: TilePos| here.x.abs_diff(at.x).max(here.y.abs_diff(at.y));
            let nearest = client
                .world_entities()
                .into_iter()
                .flat_map(|entities| entities.others())
                .filter(|entry| {
                    entry.kind == oteryn_dev_client::EntityKind::Creature
                        && entry.entity != self.boss
                })
                .filter_map(|entry| Some((entry.entity, tile(entry.position).ok()?)))
                .filter(|(_, at)| at.floor == here.floor)
                .min_by_key(|(_, at)| distance(*at));
            let Some((spectre, at)) = nearest else {
                return Ok(());
            };
            if distance(at) > 1 {
                let taken = visible_blocking_tiles(client);
                let beside = |tile: TilePos| {
                    tile != at && tile.x.abs_diff(at.x).max(tile.y.abs_diff(at.y)) <= 1
                };
                let Some(path) = route_avoiding(world, here, beside, |at| !taken.contains(&at))
                else {
                    continue;
                };
                self.step(client, world, &path).await?;
                continue;
            }
            // Gazers resist fire and take extra ice damage.
            let gazer = client
                .world_entities()
                .and_then(|entities| entities.get(&spectre))
                .is_some_and(|entry| creature_sweep::creature_named(entry, "Gazer Spectre"));
            self.wield(client, gazer).await?;
            let target = client
                .session_mut()
                .combat_state()
                .and_then(|state| state.target);
            if target != Some(spectre) {
                full_row_a18::attack(client, Some(&spectre)).await?;
            }
            self.speak_attack(client).await?;
        }
        Ok(())
    }

    /// Whether a step from `here` onto `at` opens the boss a little more.
    fn counts_again(&self, here: TilePos, now: tokio::time::Instant, at: TilePos) -> bool {
        at != here
            && at.floor == ARRIVAL.floor
            && TILES.contains(&(at.x, at.y))
            && self
                .pressed
                .get(&at)
                .is_none_or(|last| now.duration_since(*last) >= TILE_REUSE)
    }

    /// Step onto six tiles that count again.
    async fn press_tiles(
        &mut self,
        client: &mut DevClientSession,
        world: &BundleWorld,
        limit: tokio::time::Instant,
    ) -> TestResult {
        if self.killed {
            return Ok(());
        }
        self.wield(client, false).await?;
        self.rounds += 1;
        let mut presses = 0;
        while presses < PRESSES && !self.killed && tokio::time::Instant::now() < limit {
            self.observe(client, Duration::from_millis(50)).await?;
            let here = tile(client.world_spatial().actor_position)?;
            let taken = visible_blocking_tiles(client);
            let now = tokio::time::Instant::now();
            let Some(path) = route_avoiding(
                world,
                here,
                |at| self.counts_again(here, now, at),
                |at| !taken.contains(&at),
            ) else {
                self.observe(client, Duration::from_millis(250)).await?;
                continue;
            };
            // One step at a time: the fighter also heals on the way. A monster can step into the
            // way; then the next round picks another tile.
            self.step(client, world, &path).await?;
            let reached = tile(client.world_spatial().actor_position)?;
            if self.counts_again(here, now, reached) {
                self.pressed.insert(reached, tokio::time::Instant::now());
                presses += 1;
            }
        }
        Ok(())
    }

    /// Strike the boss until it dies, heals itself or its open minute ends.
    async fn strike(&mut self, client: &mut DevClientSession, world: &BundleWorld) -> TestResult {
        let end = tokio::time::Instant::now() + WINDOW;
        let mut lowest = self.health;
        while !self.killed && tokio::time::Instant::now() < end {
            self.observe(client, Duration::from_millis(200)).await?;
            lowest = lowest.min(self.health);
            if self.health > lowest.saturating_add(40) {
                return Ok(());
            }
            let here = tile(client.world_spatial().actor_position)?;
            let Some(at) = full_row_a18::position_of(client, self.boss) else {
                let taken = visible_blocking_tiles(client);
                if let Some(path) = route_avoiding(
                    world,
                    here,
                    |at| at.x.abs_diff(ARRIVAL.x) <= 1 && at.y.abs_diff(32562) <= 1,
                    |at| !taken.contains(&at),
                ) {
                    self.step(client, world, &path).await?;
                }
                continue;
            };
            let beside =
                |here: TilePos| here != at && here.x.abs_diff(at.x).max(here.y.abs_diff(at.y)) <= 1;
            if !beside(here) {
                let taken = visible_blocking_tiles(client);
                if let Some(path) = route_avoiding(world, here, beside, |at| !taken.contains(&at)) {
                    self.step(client, world, &path).await?;
                }
                continue;
            }
            let target = client
                .session_mut()
                .combat_state()
                .and_then(|state| state.target);
            if target != Some(self.boss) && full_row_a18::position_of(client, self.boss).is_some() {
                full_row_a18::attack(client, Some(&self.boss)).await?;
            }
            self.speak_attack(client).await?;
        }
        Ok(())
    }
}

fn contains_key(payload: &[u8], key: &str) -> bool {
    payload
        .windows(key.len())
        .any(|window| window == key.as_bytes())
}

fn read_varint(payload: &[u8], at: &mut usize) -> TestResult<u64> {
    let mut value = 0_u64;
    for shift in (0..70).step_by(7) {
        let byte = *payload
            .get(*at)
            .ok_or("boss-reply:observed=truncated-varint")?;
        *at += 1;
        if shift == 63 && byte > 1 {
            return Err("boss-reply:observed=overflowing-varint".into());
        }
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Ok(value);
        }
    }
    Err("boss-reply:observed=overlong-varint".into())
}

fn nested_entry(payload: &[u8], field: u64, key: &str) -> TestResult<Option<Vec<u8>>> {
    let mut at = 0;
    while at < payload.len() {
        let tag = read_varint(payload, &mut at)?;
        match tag & 7 {
            0 => {
                read_varint(payload, &mut at)?;
            }
            2 => {
                let len = usize::try_from(read_varint(payload, &mut at)?)?;
                let end = at
                    .checked_add(len)
                    .filter(|end| *end <= payload.len())
                    .ok_or("boss-reply:observed=truncated-field")?;
                if tag >> 3 == field && contains_key(&payload[at..end], key) {
                    return Ok(Some(payload[at..end].to_vec()));
                }
                at = end;
            }
            wire_type => {
                return Err(
                    format!("boss-reply:observed=unsupported-wire-type-{wire_type}").into(),
                );
            }
        }
    }
    Ok(None)
}

fn varint_field(payload: &[u8], field: u64) -> TestResult<Option<u64>> {
    let mut at = 0;
    while at < payload.len() {
        let tag = read_varint(payload, &mut at)?;
        match tag & 7 {
            0 => {
                let value = read_varint(payload, &mut at)?;
                if tag >> 3 == field {
                    return Ok(Some(value));
                }
            }
            2 => {
                let len = usize::try_from(read_varint(payload, &mut at)?)?;
                at = at
                    .checked_add(len)
                    .filter(|end| *end <= payload.len())
                    .ok_or("boss-reply:observed=truncated-field")?;
            }
            wire_type => {
                return Err(
                    format!("boss-reply:observed=unsupported-wire-type-{wire_type}").into(),
                );
            }
        }
    }
    Ok(None)
}

pub(super) fn lever_world(clients: &SeamClients<'_>) -> TestResult<&'static BundleWorld> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evidence_is_one_report_token() {
        assert_eq!(
            evidence_token("step 2: Refused(Position)"),
            "step-2:-Refused-Position-"
        );
    }

    #[test]
    fn cooldown_key_detection_requires_contiguous_wire_text() {
        assert!(contains_key(b"\x0a\x1boteryn:boss.faceless_bane", BOSS));
        assert!(!contains_key(b"oteryn:boss.other", BOSS));
    }
}
