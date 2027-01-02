//! A25: combat feedback on the wire. Select with rows=331:1.
//! OTERYN_E2E_ROW_PART=0 (default) or 1. Part 0 rotates two monster attacks
//! per OTERYN_E2E_A25_CONDITION_BATCH=0..3 (default 0).
//! Crystal 201189f8: protocolgame.cpp:2217, spells.cpp:434-525,
//! player.cpp:3695 and game.cpp:7406, 7886, 8364, 8401.
use super::*;
use full_row_a17::{Steps, require};
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::{
    actor_spell::{SpellCastDisposition, SpellTarget},
    attack::{AttackIntentDisposition, ChaseMode, FightMode, FightModes},
    item_view::EquipmentSlot,
    presentation::{PresentationColor as Color, PresentationValueKind as Kind},
};
use seen::{Cue, Seen};

#[path = "full_row_a25_more.rs"]
mod more;

const ROW: &str = "A25.full";
const SETTLE: Duration = Duration::from_millis(250);

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut steps = Steps::new("A25");
    match std::env::var("OTERYN_E2E_ROW_PART").as_deref() {
        Ok("0") | Err(std::env::VarError::NotPresent) => {
            Box::pin(elements(&mut steps, clients)).await;
            Box::pin(journey(&mut steps, clients)).await;
            Box::pin(more::skill_loss(&mut steps, clients)).await;
            Box::pin(more::pvp(&mut steps, clients)).await;
        }
        Ok("1") => Box::pin(more::run(&mut steps, clients)).await,
        other => {
            steps
                .check("row-part", 1, async {
                    Err::<(), _>(
                        format!("OTERYN_E2E_ROW_PART expected 0 or 1, saw {other:?}").into(),
                    )
                })
                .await;
        }
    }
    steps.finish("combat-feedback");
}

async fn journey(steps: &mut Steps, clients: &SeamClients<'_>) {
    let Some((accounts, characters)) = steps
        .check(
            "own-character",
            30,
            character_prep::dedicated_slots(clients, &[(1, "NODE_BOOT_S16A_ACCOUNT")]),
        )
        .await
    else {
        return;
    };
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    character_prep::declare_seeded(
        ROW,
        "knight-near-level8,rat,intense healing rune",
        "check an underlevel rune and cross a level with a live attack",
    );
    if let Some(mut client) = steps
        .check("novice", 100, async {
            character_prep::prepare_build(clients, 1, 7, "knight-near-level8").await?;
            character_prep::connect_world_with_items(clients, 0xa5, &[(3152, 1)]).await
        })
        .await
    {
        for (name, fight_mode, chase) in [
            ("balanced", FightMode::Balanced, ChaseMode::Chase),
            ("defensive", FightMode::Defensive, ChaseMode::Stand),
            ("offensive", FightMode::Offensive, ChaseMode::Chase),
        ] {
            steps
                .check(name, 5, mode(&mut client, fight_mode, chase))
                .await;
        }
        steps
            .check(
                "protection-zone",
                5,
                refusal(
                    &mut client,
                    "exevo vis lux",
                    "This action is not permitted in a protection zone.",
                    false,
                ),
            )
            .await;
        steps
            .check(
                "level",
                5,
                refusal(
                    &mut client,
                    "exura ico",
                    "You do not have enough level.",
                    true,
                ),
            )
            .await;
        steps
            .check("rune-requirement", 15, rune_gate(&mut client, 3152))
            .await;
        steps
            .check("advance", 85, advance(&mut client, clients))
            .await;
        steps.check("novice-logout", 90, release(&mut client)).await;
    }
    character_prep::declare_seeded(
        ROW,
        "p11-corridor-knight,mystic-blade,adjacent-monsters",
        "isolate physical damage by target race",
    );
    let Some(mut client) = steps
        .check("swordsman", 140, async {
            let (accounts, characters) =
                character_prep::dedicated_slots(clients, &[(1, "NODE_BOOT_P02_ACCOUNT")]).await?;
            let clients = &SeamClients {
                accounts: &accounts,
                characters: &characters,
                ..*clients
            };
            character_prep::prepare_build(clients, 1, 1000, "p11-corridor-knight").await?;
            let mut client =
                character_prep::connect_world_with_items(clients, 0xa6, &[(7384, 1)]).await?;
            let hand = EquipmentSlot::RightHand;
            full_e2ef5::unequip(&mut client, &[hand]).await?;
            let key = provisioning::item_reference(&provisioning::item_index()?, 7384)?;
            full_row_c02::equip(&mut client, key, hand).await?;
            Ok(client)
        })
        .await
    else {
        return;
    };
    steps
        .check(
            "vocation",
            5,
            refusal(
                &mut client,
                "exura",
                "Your vocation cannot use this spell.",
                true,
            ),
        )
        .await;
    for (name, words) in [
        ("individual-cooldown", "exura ico"),
        ("group-cooldown", "exura med ico"),
    ] {
        steps.check(name, 8, cooldown(&mut client, words)).await;
    }
    for (name, key, color, effect) in [
        ("blood", "rat", Color::Red, 1),
        ("venom", "spider", Color::LightGreen, 17),
        ("undead", "skeleton", Color::LightGrey, 10),
        ("chocolate", "chocolate_blob", Color::LightGrey, 270),
        ("fire", "fire_elemental", Color::Orange, 1),
        ("candy", "honey_elemental", Color::DarkRed, 269),
        ("ink", "ink_blob", Color::LightGrey, 10),
        ("energy", "shrieking_cry_stal", Color::Purple, 12),
    ] {
        let mut hit = None;
        steps
            .check(
                name,
                45,
                physical(&mut client, clients, key, color, effect, &mut hit),
            )
            .await;
        // game.cpp:7410-7460 and utils_definitions.hpp, ITEM_SMALLSPLASH.
        let (step, fluid) = match key {
            "rat" => ("blood-pool", 5),
            "spider" => ("slime-pool", 6),
            "chocolate_blob" => ("chocolate-pool", 20),
            "honey_elemental" => ("candy-pool", 19),
            "ink_blob" => ("ink-pool", 18),
            _ => continue,
        };
        steps
            .check(step, 3, async { splash(&mut client, hit, 2889, fluid) })
            .await;
        if key == "rat" {
            // items.xml:2889 decays into 2890 at 45 seconds.
            steps
                .check("blood-decay", 50, async {
                    client.service_liveness(Duration::from_secs(46)).await?;
                    splash(&mut client, hit, 2890, fluid)
                })
                .await;
        }
    }
    Box::pin(more::conditions(steps, &mut client, clients)).await;
    steps.check("hunter-logout", 90, release(&mut client)).await;
}

// Crystal data/scripts/runes/intense_healing_rune.lua requires level 15.
// Oteryn server decision: all rune requirements share REQUIREMENT_NOT_MET
// (crates/protocol-oteryn/src/world_object.rs, UseDisposition).
async fn rune_gate(client: &mut DevClientSession, id: u32) -> TestResult {
    let reference = provisioning::item_reference(&provisioning::item_index()?, id)?;
    let entities = client
        .world_entities()
        .ok_or("rune expected visible caster, no entities")?;
    let caster = entities
        .iter()
        .find(|entry| &entry.entity.identity == entities.own_identity())
        .map(|entry| entry.entity)
        .ok_or("rune expected visible caster, self absent")?;
    let before = full_row_p11::inventory_count(client.inventory(), reference);
    let mut seen = Seen::start(client);
    let (reply, _) = full_row_c06::use_rune(client, reference, Some(caster)).await?;
    seen.watch(client, SETTLE).await?;
    let after = full_row_p11::inventory_count(client.inventory(), reference);
    let expected = oteryn_protocol_oteryn::world_object::UseDisposition::RequirementNotMet;
    require(
        reply == expected && before.is_some_and(|n| n > 0) && after == before,
        (
            id,
            "expected rune refusal and unchanged count",
            expected,
            before,
            reply,
            after,
            seen,
        ),
    )
}

async fn mode(
    client: &mut DevClientSession,
    fight_mode: FightMode,
    chase: ChaseMode,
) -> TestResult {
    let sent = FightModes {
        fight_mode,
        chase,
        secure: true,
    };
    let expected = sent;
    let mut seen = Seen::start(client);
    let reply = client.session_mut().set_fight_modes(&sent).await?;
    seen.watch(client, SETTLE).await?;
    let actual = client.session_mut().combat_state().map(|s| s.modes);
    require(
        reply.disposition == AttackIntentDisposition::Ok && actual == Some(expected),
        (sent, "expected Ok", expected, reply, actual, seen),
    )
}

async fn refusal(client: &mut DevClientSession, words: &str, text: &str, puff: bool) -> TestResult {
    let index = client_spell_journey::spell_index(native_spell_book()?, words)?;
    let at = client.world_spatial().actor_position;
    let before = client
        .actor_vitals()
        .copied()
        .ok_or("missing pre-cast vitals")?;
    let mut seen = Seen::start(client);
    use oteryn_dev_client::client_runtime::spell;
    let mut feedback = spell::SpellFeedback::default();
    let reply = spell::cast_selected(client.session_mut(), &mut feedback, index, false).await?;
    if let Some(answer) = feedback.text() {
        seen.answered(answer);
    }
    seen.watch(client, SETTLE).await?;
    let after = client.actor_vitals().copied();
    let expected = match text {
        "You are exhausted." => SpellCastDisposition::CoolingDown,
        "You do not have enough level." => SpellCastDisposition::LevelTooLow,
        "Your vocation cannot use this spell." => SpellCastDisposition::NotAvailable,
        _ => SpellCastDisposition::Rejected,
    };
    let cues = [Cue::Text(text.into())];
    require(
        reply.disposition == expected
            && reply.actor_vitals_delta.is_none()
            && after == Some(before)
            && seen.missing(&cues).is_empty()
            && seen.effects.contains(&(at, 3)) == puff,
        (
            words,
            "expected no debit",
            before,
            expected,
            text,
            ("puff", at, puff),
            reply,
            after,
            seen,
        ),
    )
}

async fn cooldown(client: &mut DevClientSession, words: &str) -> TestResult {
    client.service_liveness(Duration::from_millis(2100)).await?;
    let index = client_spell_journey::spell_index(native_spell_book()?, "exura ico")?;
    let before = client
        .actor_vitals()
        .copied()
        .ok_or("missing wound cleansing vitals")?;
    let at = client.world_spatial().actor_position;
    let mut seen = Seen::start(client);
    let cast = client.cast_spell(index, SpellTarget::None, false).await?;
    seen.watch(client, SETTLE).await?;
    let after = client.actor_vitals().copied();
    let refused = refusal(client, words, "You are exhausted.", true).await;
    let cues = [Cue::EffectAt(at, 13), Cue::Sound(1123)];
    require(
        cast.disposition == SpellCastDisposition::Cast
            && after.is_some_and(|v| v.mana.checked_add(40) == Some(before.mana))
            && seen.missing(&cues).is_empty()
            && refused.is_ok(),
        (
            "exura ico expected Cast, 40 mana",
            before,
            cues,
            cast,
            after,
            seen,
            words,
            refused,
        ),
    )
}

async fn attack(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    key: &str,
) -> TestResult<(Seen, oteryn_dev_client::WorldSpatialEntity)> {
    let world = full_e2ef7::qualification_world(clients)?;
    let target =
        full_row_p05::spawn_beside(client, world, &format!("oteryn:creature.{key}"), ROW).await?;
    let seen = Seen::start(client);
    let reply = client
        .session_mut()
        .attack_target(Some(&target.entity))
        .await?;
    require(
        reply.disposition == AttackIntentDisposition::Ok,
        (key, "expected attack Ok", reply),
    )?;
    Ok((seen, target))
}

async fn advance(client: &mut DevClientSession, clients: &SeamClients<'_>) -> TestResult {
    let (mut seen, _) = attack(client, clients, "rat").await?;
    seen.require(
        client,
        Duration::from_secs(40),
        &[Cue::TextAs(
            "advance".into(),
            "You advanced from Level 7 to Level 8.".into(),
        )],
    )
    .await
}

fn splash(
    client: &mut DevClientSession,
    at: Option<ActorPosition>,
    id: u16,
    fluid: u32,
) -> TestResult {
    let position = at.ok_or_else(|| format!("expected splash {id}/{fluid}, no hit position"))?;
    let tile = client
        .session_mut()
        .world_map_snapshot()
        .and_then(|map| map.tiles.into_iter().find(|t| t.position == position));
    require(
        tile.as_ref().is_some_and(|t| {
            t.items
                .iter()
                .any(|i| i.appearance_id == id && i.sub_type == fluid)
        }),
        (
            "expected pool appearance and fluid",
            position,
            id,
            fluid,
            tile,
        ),
    )
}

async fn physical(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    key: &str,
    color: Color,
    effect: u32,
    hit: &mut Option<ActorPosition>,
) -> TestResult {
    let (mut seen, target) = attack(client, clients, key).await?;
    *hit = Some(target.position);
    let mut cues = vec![
        Cue::EffectAt(target.position, effect),
        Cue::Value(Kind::DamageDealt, color),
    ];
    // The floating roll can exceed remaining HP. The loss sentence uses actual HP lost.
    if key == "rat" {
        cues.push(Cue::Text(
            "A rat loses 20 hitpoints due to your  attack.".into(),
        ));
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(23);
    while tokio::time::Instant::now() < deadline
        && client
            .world_entities()
            .is_some_and(|v| v.get(&target.entity).is_some())
    {
        seen.watch(client, SETTLE).await?;
    }
    seen.watch(client, SETTLE).await?;
    let dead = client
        .world_entities()
        .is_some_and(|v| v.get(&target.entity).is_none());
    let lock = client.session_mut().combat_state().map(|s| s.in_fight);
    require(
        dead && lock == Some(true) && seen.missing(&cues).is_empty()
            // Crystal game.cpp:7406. Only blood targets take red physical numbers.
            && seen.values.iter().all(|(kind, _, actual)| *kind != Kind::DamageDealt || *actual == color),
        (key, "expected dead and in fight", cues, dead, lock, seen),
    )
}

async fn release(client: &mut DevClientSession) -> TestResult {
    // A creature that still attacks renews the fight for ever.
    creature_sweep::clear_creatures(client).await?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(70);
    while client
        .session_mut()
        .combat_state()
        .is_some_and(|s| s.in_fight)
        && tokio::time::Instant::now() < deadline
    {
        client.service_liveness(SETTLE).await?;
        drop(client.take_events());
    }
    harness_support::seed_logout(client).await
}

// data/scripts/runes/*.lua, utils_definitions.hpp and game.cpp:7468-7502.
const RUNES: [(&str, u32, Color, u32, u32); 5] = [
    ("sudden-death", 3155, Color::DarkRed, 39, 32),
    ("avalanche", 3161, Color::SkyBlue, 44, 29),
    ("stone-shower", 3175, Color::LightGreen, 9, 30),
    ("great-fireball", 3191, Color::Orange, 16, 4),
    ("thunderstorm", 3202, Color::Purple, 12, 36),
];

async fn elements(steps: &mut Steps, clients: &SeamClients<'_>) {
    let Some(mut client) = steps
        .check("rune-caster", 125, async {
            let (accounts, characters) =
                character_prep::dedicated_slots(clients, &[(1, "NODE_BOOT_C02_DRUID_ACCOUNT")])
                    .await?;
            let scoped = &SeamClients {
                accounts: &accounts,
                characters: &characters,
                ..*clients
            };
            character_prep::declare_seeded(
                ROW,
                "premium magic-level-18 druid, five rune stacks, rats",
                "test haste and each rune against a fresh blood target",
            );
            character_prep::prepare_build(scoped, 1, 100, "rune-druid").await?;
            let mut seed = connect_world(scoped, 0xa7).await?;
            character_prep::grant_items(&seed, &RUNES.map(|(_, id, ..)| (id, 2))).await?;
            harness_support::seed_logout(&mut seed).await?;
            drop(seed);
            connect_world(scoped, 0xa8).await
        })
        .await
    else {
        return;
    };
    steps.check("haste", 40, haste(&mut client)).await;
    steps
        .check("actual-healing", 65, healing(&mut client, clients))
        .await;
    for (name, id, color, effect, missile) in RUNES {
        steps
            .check(
                name,
                40,
                rune(&mut client, clients, id, color, effect, missile),
            )
            .await;
    }
    steps.check("caster-logout", 90, release(&mut client)).await;
}

async fn rune(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    id: u32,
    color: Color,
    effect: u32,
    missile: u32,
) -> TestResult {
    let reference = provisioning::item_reference(&provisioning::item_index()?, id)?;
    client.service_liveness(Duration::from_millis(2100)).await?;
    let world = full_e2ef7::qualification_world(clients)?;
    let target = full_row_p05::spawn_beside(client, world, "oteryn:creature.rat", ROW).await?;
    let from = client.world_spatial().actor_position;
    let quantity = |c: &DevClientSession| -> TestResult<u64> {
        Ok(c.inventory()
            .ok_or("missing rune inventory")?
            .entries
            .iter()
            .filter(|e| e.item_definition_ref == reference)
            .map(|e| u64::from(e.count.get()))
            .sum())
    };
    let before = quantity(client)?;
    let mut seen = Seen::start(client);
    let (reply, _) = full_row_c06::use_rune(client, reference, Some(target.entity)).await?;
    seen.watch(client, Duration::from_secs(1)).await?;
    let after = quantity(client)?;
    let cues = [
        Cue::EffectAt(target.position, effect),
        Cue::Value(Kind::DamageDealt, color),
    ];
    let flight = (from, target.position, missile);
    require(
        reply == oteryn_protocol_oteryn::world_object::UseDisposition::Committed
            && before.checked_sub(1) == Some(after)
            && seen.missing(&cues).is_empty()
            && seen.missiles.contains(&flight),
        (
            id,
            "expected committed, one spent",
            before,
            after,
            reply,
            cues,
            flight,
            seen,
        ),
    )
}

async fn haste_timer(client: &mut DevClientSession) -> TestResult<Option<i64>> {
    use oteryn_protocol_oteryn::condition_status as wire;
    let reply = client
        .session_mut()
        .settled_reply(
            wire::CAPABILITY_CONDITION_STATUS_V1,
            wire::COMMAND_TYPE_CONDITION_STATUS_QUERY,
            &[],
        )
        .await?;
    require(
        reply.status == CommandStatus::Accepted,
        ("haste expected status query accepted", &reply),
    )?;
    let status =
        wire::ConditionStatus::decode(&reply.payload).ok_or("malformed haste condition status")?;
    Ok(status
        .conditions
        .iter()
        .find(|c| c.icon == 13)
        .map(|c| c.remaining_ms))
}

async fn haste(client: &mut DevClientSession) -> TestResult {
    let index = client_spell_journey::spell_index(native_spell_book()?, "utani hur")?;
    let at = client.world_spatial().actor_position;
    let mut seen = Seen::start(client);
    let start = tokio::time::Instant::now();
    let cast = client.cast_spell(index, SpellTarget::None, false).await?;
    let initial = haste_timer(client).await?;
    let elapsed = i64::try_from(start.elapsed().as_millis())?;
    let cues = [Cue::EffectAt(at, 15), Cue::Sound(1006)];
    seen.watch(client, Duration::from_millis(30100)).await?;
    let end = haste_timer(client).await?;
    require(
        cast.disposition == SpellCastDisposition::Cast
            && initial.is_some_and(|ms| (30000 - elapsed..=30000).contains(&ms))
            && end.is_none()
            && seen.missing(&cues).is_empty(),
        (
            "utani hur expected cast, haste icon for 30000 ms then absent",
            cues,
            cast,
            elapsed,
            initial,
            end,
            seen,
        ),
    )
}

// A Rat's blows do not get through the druid's armour. A Rotworm's roll varies, so the actual
// gain is read from the cast's own vitals delta, independently of the number and sentence.
async fn healing(client: &mut DevClientSession, clients: &SeamClients<'_>) -> TestResult {
    let world = full_e2ef7::qualification_world(clients)?;
    let target = full_row_p05::spawn_beside(client, world, "oteryn:creature.rotworm", ROW).await?;
    let mut incoming = Seen::start(client);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(18);
    while tokio::time::Instant::now() < deadline
        && client
            .actor_vitals()
            .is_some_and(|v| v.health == v.max_health)
    {
        incoming.watch(client, SETTLE).await?;
    }
    let before = client
        .actor_vitals()
        .copied()
        .ok_or("exura expected initial health, absent")?;
    let index = client_spell_journey::spell_index(native_spell_book()?, "exura")?;
    let at = client.world_spatial().actor_position;
    let mut seen = Seen::start(client);
    let cast = client.cast_spell(index, SpellTarget::None, false).await?;
    seen.watch(client, SETTLE).await?;
    let cleanup = client
        .session_mut()
        .attack_target(Some(&target.entity))
        .await?;
    let gain=cast.actor_vitals_delta.as_ref().and_then(|delta|delta.value.health.checked_sub(before.health)).filter(|n|*n>0)
 .ok_or_else(||format!("exura expected positive gain after Rotworm hit, before={before:?} incoming={incoming:?} cast={cast:?} seen={seen:?}"))?;
    let noun = if gain == 1 { "hitpoint" } else { "hitpoints" };
    let cues = [
        Cue::Text(format!("You heal yourself for {gain} {noun}.")),
        Cue::EffectAt(at, 13),
        Cue::Sound(1001),
    ];
    let number = (Kind::Healed, u64::from(gain), Color::PastelRed);
    require(
        cast.disposition == SpellCastDisposition::Cast
            && seen.values.contains(&number)
            && seen.missing(&cues).is_empty()
            && cleanup.disposition == AttackIntentDisposition::Ok,
        (
            "exura expected Cast and rat attack Ok",
            number,
            cues,
            cast,
            seen,
            cleanup,
        ),
    )
}
