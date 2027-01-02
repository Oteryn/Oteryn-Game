//! A25 part 1. Each admission uses a fresh character. Source references are
//! relative to Crystal 201189f8 except where an Oteryn decision is named.
use super::*;
use oteryn_dev_client::{EntityDetail, SessionEvent};
use oteryn_protocol_oteryn::{
    actor_spell::{ActorVitals, SpellTargetPosition},
    condition_status as status, world_object as wire,
};
use std::num::NonZeroU32;
use tokio::time::Instant;

async fn player(
    clients: &SeamClients<'_>,
    account: &str,
    profile: &'static str,
    level: u32,
    items: &[(u32, u32)],
) -> TestResult<DevClientSession> {
    character_prep::declare_seeded(
        ROW,
        profile,
        "fresh build and carried kit for combat, training and loss checks",
    );
    let (accounts, characters) = character_prep::dedicated_slots(clients, &[(1, account)]).await?;
    let scoped = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    character_prep::prepare_build(scoped, 1, level, profile).await?;
    if items.is_empty() {
        connect_world(scoped, 0xab).await
    } else {
        character_prep::connect_world_with_items(scoped, 0xab, items).await
    }
}

pub(super) async fn run(steps: &mut Steps, clients: &SeamClients<'_>) {
    character_prep::declare_seeded(
        ROW,
        "rotworm,rat,demon,poison spider,bright crystal",
        "a fresh adjacent enemy of known health and race",
    );
    Box::pin(mage(steps, clients)).await;
    Box::pin(druid(steps, clients)).await;
    Box::pin(archer(steps, clients)).await;
    for (name, account, profile, level) in [
        ("adventurer", "NODE_BOOT_S16A_ACCOUNT", "knight-level8", 8),
        ("unblessed", "NODE_BOOT_C20A_ACCOUNT", "death-sorcerer", 25),
    ] {
        if let Some(mut c) = steps
            .check(name, 100, player(clients, account, profile, level, &[]))
            .await
        {
            Box::pin(death(steps, &mut c, clients, level)).await;
            steps
                .check(
                    if level == 8 {
                        "adventurer-out"
                    } else {
                        "unblessed-out"
                    },
                    80,
                    release(&mut c),
                )
                .await;
        }
    }
}

fn vitals(c: &DevClientSession) -> TestResult<ActorVitals> {
    c.actor_vitals()
        .copied()
        .ok_or_else(|| "expected actor vitals, received none".into())
}

fn reference(id: u32) -> TestResult<NonZeroU32> {
    provisioning::item_reference(&provisioning::item_index()?, id)
}

async fn equip(c: &mut DevClientSession, id: u32, slot: EquipmentSlot) -> TestResult {
    full_e2ef5::unequip(c, &[slot]).await?;
    full_row_c02::equip(c, reference(id)?, slot).await
}

async fn mage(steps: &mut Steps, clients: &SeamClients<'_>) {
    let Some(mut c) = steps
        .check(
            "training-sorcerer",
            110,
            player(
                clients,
                "NODE_BOOT_C02_SORCERER_ACCOUNT",
                "sorcerer",
                100,
                &[(3074, 1), (3147, 3), (3155, 1), (3160, 1)],
            ),
        )
        .await
    else {
        return;
    };
    let admitted = Instant::now();
    // Ultimate Healing Rune needs magic level 4 even at character level 100.
    steps.check("rune-magic", 15, rune_gate(&mut c, 3160)).await;
    // Vocation::getReqMana(1) = 1600. The two different conjures cross it.
    let mut training = Seen::default();
    for (name, words, cost, id, count) in [
        ("energy-wall", "adevo mas grav vis", 1000, 3166, 4),
        ("sudden-death-conjure", "adori gran mort", 985, 3155, 3),
    ] {
        steps
            .check(
                name,
                8,
                conjure(&mut c, words, cost, id, count, &mut training),
            )
            .await;
    }
    steps
        .check("magic-advance", 5, async {
            let stats = full_e2ef18::stats(&mut c).await?;
            let cue = [Cue::TextAs(
                "advance".into(),
                "You advanced to magic level 1.".into(),
            )];
            require(
                stats.magic_level == 1 && training.missing(&cue).is_empty(),
                (
                    "two conjures expected magic 1",
                    cue,
                    stats.magic_level,
                    training,
                ),
            )
        })
        .await;
    // Paralyze costs 1400 mana and 3 soul. Mana precedes vocation and premium.
    steps
        .check("mana-before-access", 6, async {
            c.service_liveness(Duration::from_millis(2100)).await?;
            let before = vitals(&c)?;
            require(
                before.mana < 1400,
                ("adana ani expected mana below 1400", before),
            )?;
            refused(&mut c, "adana ani", "You do not have enough mana.").await
        })
        .await;
    // login.lua:169 starts the hunting deadline on admission.
    steps
        .check("hunting-overrun", 65, async {
            c.service_liveness(Duration::from_secs(62).saturating_sub(admitted.elapsed()))
                .await?;
            Ok(())
        })
        .await;
    steps
        .check("wand-of-vortex", 60, magic_shot(&mut c, clients, 3074))
        .await;
    steps
        .check("stamina-two-minutes", 30, hunt_debit(&mut c, 2))
        .await;
    Box::pin(rest(steps, &mut c, clients)).await;
    steps.check("sorcerer-out", 85, release(&mut c)).await;
}

// data/scripts/spells/conjuring/{energy_wall_rune,sudden_death_rune}.lua
async fn conjure(
    c: &mut DevClientSession,
    words: &str,
    cost: u32,
    id: u32,
    count: u64,
    training: &mut Seen,
) -> TestResult {
    c.service_liveness(Duration::from_millis(2100)).await?;
    let index = client_spell_journey::spell_index(native_spell_book()?, words)?;
    let product = reference(id)?;
    let blank = reference(3147)?;
    let old = full_row_c02::count(c, product)?;
    let stock = full_row_c02::count(c, blank)?;
    let before = vitals(c)?;
    let mut seen = Seen::start(c);
    let cast = c.cast_spell(index, SpellTarget::None, false).await?;
    seen.watch(c, SETTLE).await?;
    training.texts.extend(seen.texts.iter().cloned());
    let made = full_row_c02::count(c, product)?;
    let left = full_row_c02::count(c, blank)?;
    require(
        cast.disposition == SpellCastDisposition::Cast
            && cast.actor_vitals_delta.as_ref().is_some_and(|d| {
                d.value.mana + cost == before.mana && d.value.soul + 5 == before.soul
            })
            && made == old + count
            && left + 1 == stock,
        (
            words,
            "expected Cast, mana cost, 5 soul, blank -1, output",
            cost,
            count,
            before,
            cast,
            (old, made),
            (stock, left),
            seen,
        ),
    )
}

async fn refused(c: &mut DevClientSession, words: &str, text: &str) -> TestResult {
    let index = client_spell_journey::spell_index(native_spell_book()?, words)?;
    let at = c.world_spatial().actor_position;
    let before = vitals(c)?;
    let mut seen = Seen::start(c);
    use oteryn_dev_client::client_runtime::spell;
    let mut feedback = spell::SpellFeedback::default();
    let reply = spell::cast_selected(c.session_mut(), &mut feedback, index, false).await?;
    if let Some(answer) = feedback.text() {
        seen.answered(answer);
    }
    seen.watch(c, SETTLE).await?;
    let cues = [Cue::Text(text.into()), Cue::EffectAt(at, 3)];
    let after = vitals(c)?;
    require(
        reply.status == CommandStatus::Rejected
            && reply.actor_vitals_delta.is_none()
            && before == after
            && seen.missing(&cues).is_empty(),
        (
            words,
            "expected refusal without debit",
            cues,
            before,
            reply,
            after,
            seen,
        ),
    )
}

async fn druid(steps: &mut Steps, clients: &SeamClients<'_>) {
    let Some(mut c) = steps
        .check(
            "rune-druid",
            110,
            player(
                clients,
                "NODE_BOOT_C02_DRUID_ACCOUNT",
                "rune-druid",
                100,
                &[
                    (3066, 1),
                    (3148, 1),
                    (3152, 2),
                    (3155, 1),
                    (3180, 1),
                    (3182, 1),
                ],
            ),
        )
        .await
    else {
        return;
    };
    steps.check("food", 6, food(&mut c)).await;
    steps
        .check("rune-open-ground", 60, async {
            creature_sweep::leave_protection_zone(&mut c, full_e2ef7::qualification_world(clients)?)
                .await
        })
        .await;
    for (name, id, dz, text) in [
        ("upstairs", 3152, -1, "First go upstairs."),
        ("downstairs", 3152, 1, "First go downstairs."),
        ("occupied-square", 3180, 0, "There is not enough room."),
        ("out-of-range", 3148, 0, "Destination is out of reach."),
        (
            "creature-only",
            3152,
            0,
            "You can only use this rune on creatures.",
        ),
    ] {
        steps
            .check(name, 20, wrong_tile(&mut c, clients, id, dz, text))
            .await;
    }
    // Holy Missile is paladin-only. Give it an actual creature target so
    // RuneSpell::canExecuteAction cannot reject a missing target first.
    steps
        .check("rune-vocation", 55, async {
            c.service_liveness(SETTLE).await?;
            let world = full_e2ef7::qualification_world(clients)?;
            let target =
                full_row_p05::spawn_beside(&mut c, world, "oteryn:creature.bright_crystal", ROW)
                    .await?;
            let key = reference(3182)?;
            let before = full_row_c02::count(&c, key)?;
            let mut seen = Seen::start(&mut c);
            let (answer, _) = full_row_c06::use_rune(&mut c, key, Some(target.entity)).await?;
            seen.watch(&mut c, SETTLE).await?;
            let after = full_row_c02::count(&c, key)?;
            // Server decision, world_object.rs:166, common rune gate.
            let expected = wire::UseDisposition::RequirementNotMet;
            require(
                answer == expected && before == 1 && after == before,
                (
                    "holy missile expected one retained",
                    expected,
                    answer,
                    before,
                    after,
                    seen,
                ),
            )
        })
        .await;
    steps
        .check("rod", 60, magic_shot(&mut c, clients, 3066))
        .await;
    steps
        .check("stamina-one-minute", 30, hunt_debit(&mut c, 1))
        .await;
    Box::pin(spectator(steps, &mut c, clients)).await;
    steps.check("shield", 8, shield(&mut c)).await;
    steps
        .check("absorption", 55, incoming(&mut c, clients, true))
        .await;
    steps
        .check("magic-loss", 100, async {
            let before = full_e2ef18::stats(&mut c).await?;
            require(
                before.magic_level == 18 && before.level == 100,
                ("expected level 100, magic 18", before),
            )?;
            let _report = lethal(&mut c, clients, 100).await?;
            let after = full_e2ef18::stats(&mut c).await?;
            // player.cpp:4091. At level 100, about 4.5% of the cumulative
            // 1600 * 1.1^(n-1) mana costs exceeds Food, Shield and the rod
            // debits together but is less than the cost of magic level 18.
            require(
                after.magic_level == 17,
                ("druid expected magic 18 -> 17", before, after),
            )
        })
        .await;
    steps.check("druid-out", 85, release(&mut c)).await;
}

async fn food(c: &mut DevClientSession) -> TestResult {
    let before = vitals(c)?;
    let at = c.world_spatial().actor_position;
    let index = client_spell_journey::spell_index(native_spell_book()?, "exevo pan")?;
    let mut seen = Seen::start(c);
    let cast = c.cast_spell(index, SpellTarget::None, false).await?;
    seen.watch(c, SETTLE).await?;
    let cues = [Cue::Sound(1042), Cue::EffectAt(at, 15)];
    require(
        cast.disposition == SpellCastDisposition::Cast
            && cast.actor_vitals_delta.as_ref().is_some_and(|d| {
                d.value.mana + 120 == before.mana && d.value.soul + 1 == before.soul
            })
            && seen.missing(&cues).is_empty(),
        (
            "exevo pan expected 120 mana, 1 soul",
            before,
            cues,
            cast,
            seen,
        ),
    )
}

// spells.cpp:569-619. A non-aggressive healing rune isolates tile checks.
async fn wrong_tile(
    c: &mut DevClientSession,
    clients: &SeamClients<'_>,
    id: u32,
    dz: i16,
    text: &str,
) -> TestResult {
    c.service_liveness(Duration::from_millis(2100)).await?;
    let at = c.world_spatial().actor_position;
    // Magic Wall (3180) blocks creatures, including the caster standing here.
    let mut target = SpellTargetPosition {
        x: at.x,
        y: at.y,
        floor: at
            .floor
            .checked_add(dz)
            .ok_or("healing rune expected adjacent floor")?,
    };
    if id == 3148 {
        let world = full_e2ef7::qualification_world(clients)?;
        let here = tile(at)?;
        let x = [here.x.checked_add(6), here.x.checked_sub(6)]
            .into_iter()
            .flatten()
            .find(|x| {
                (here.x.min(*x)..=here.x.max(*x)).all(|col| {
                    world
                        .base()
                        .tile(col, here.y, here.floor)
                        .is_some_and(|t| t.walkable())
                })
            })
            .ok_or("3148 expected existing tile six steps away")?;
        target.x = x.into();
    } else if dz == 0 && id == 3152 {
        let world = full_e2ef7::qualification_world(clients)?;
        let here = tile(at)?;
        let open = [
            StepDirection::North,
            StepDirection::East,
            StepDirection::South,
            StepDirection::West,
        ]
        .into_iter()
        .filter_map(|d| destination(world, here, d))
        .find(|p| {
            p.floor == here.floor
                && c.world_entities()
                    .is_some_and(|v| v.iter().all(|e| tile(e.position).ok() != Some(*p)))
        })
        .ok_or("healing rune expected empty neighbouring tile, none visible")?;
        target.x = open.x.into();
        target.y = open.y.into();
    }
    let payload = wire::encode_item_use_intent(&wire::UseIntent {
        target: wire::UseTarget::Item(full_row_w19b::handle(c, id)?),
        use_with: None,
        use_with_map_item: None,
        use_with_position: Some(target),
    })
    .map_err(|e| format!("{id} target encode {e:?}"))?;
    let key = reference(id)?;
    let before = full_row_c02::count(c, key)?;
    let mut seen = Seen::start(c);
    let reply = character_prep::use_payload_unless_busy(c, &payload).await?;
    seen.watch(c, SETTLE).await?;
    let after = full_row_c02::count(c, key)?;
    let (body, detail) = oteryn_protocol_oteryn::refusal_detail::split_refusal_detail(&reply.payload)
        .map_err(|e| format!("{id} expected use result, saw {e:?}"))?;
    if let Some(detail) = detail {
        seen.answered(detail.reference_message());
    }
    let result = wire::decode_use_result(body)
        .map_err(|e| format!("{id} expected disposition, saw {e:?}"))?;
    // actions.cpp:291,601 rejects floor changes before playerRuneSpellCheck.
    let mut cues = vec![Cue::Text(text.into())];
    if dz == 0 {
        cues.push(Cue::EffectAt(at, 3));
    }
    require(
        result != wire::UseDisposition::Committed
            && seen.effects.contains(&(at, 3)) == (dz == 0)
            && before == after
            && seen.missing(&cues).is_empty(),
        (
            id,
            "expected refused, unchanged",
            cues,
            before,
            after,
            result,
            seen,
        ),
    )
}

// items.xml 3066/3074, WeaponWand::getWeaponDamage and monster/vermins/rotworm.lua.
// RANGED0 decision: Oteryn takes the configured mana per shot.
async fn magic_shot(c: &mut DevClientSession, clients: &SeamClients<'_>, id: u32) -> TestResult {
    let (cost, missile, effect, color) = if id == 3074 {
        (1, 5, 12, Color::Purple)
    } else {
        (2, 39, 9, Color::LightGreen)
    };
    equip(c, id, EquipmentSlot::RightHand).await?;
    let world = full_e2ef7::qualification_world(clients)?;
    let target = full_row_p05::spawn_beside(c, world, "oteryn:creature.rotworm", ROW).await?;
    let mut seen = Seen::start(c);
    let from = c.world_spatial().actor_position;
    let deadline = Instant::now() + Duration::from_secs(9);
    let mut mana = vitals(c)?.mana;
    let reply = c.session_mut().attack_target(Some(&target.entity)).await?;
    require(
        reply.disposition == AttackIntentDisposition::Ok,
        (id, "rotworm expected attack Ok", reply),
    )?;
    let mut paid = Vec::new();
    while Instant::now() < deadline {
        c.service_liveness(Duration::from_millis(50)).await?;
        let events = c.take_events();
        seen.note(&events);
        for event in events {
            if let SessionEvent::ActorVitals(d) = event {
                if d.value.mana < mana {
                    paid.push(mana - d.value.mana);
                }
                mana = d.value.mana;
            }
        }
        if !paid.is_empty()
            && seen
                .values
                .iter()
                .any(|(kind, _, _)| *kind == Kind::DamageDealt)
        {
            break;
        }
    }
    seen.watch(c, SETTLE).await?;
    let hp = c
        .world_entities()
        .and_then(|v| v.get(&target.entity))
        .and_then(|e| match e.detail {
            EntityDetail::Actor { health_percent, .. } => Some(health_percent),
            _ => None,
        });
    let rolled = seen
        .values
        .iter()
        .find(|(k, _, _)| *k == Kind::DamageDealt)
        .map(|(_, n, _)| *n);
    // Server decision: round the surviving health percentage up and cap it at 100.
    let expected = rolled.map(|n| (65u64.saturating_sub(n) * 100).div_ceil(65).min(100));
    let flight = (from, target.position, missile);
    let cues = [
        Cue::EffectAt(target.position, effect),
        Cue::Value(Kind::DamageDealt, color),
    ];
    require(
        rolled.is_some_and(|n| (8..=18).contains(&n))
            && expected == hp.map(u64::from)
            && paid == [cost]
            && seen.missiles.contains(&flight)
            && seen.missing(&cues).is_empty(),
        (
            id,
            "rotworm expected 8..18 damage, mana, health %, flight",
            cost,
            expected,
            flight,
            cues,
            paid,
            hp,
            seen,
        ),
    )
}

async fn timer(c: &mut DevClientSession, icon: u8) -> TestResult<Option<i64>> {
    let reply = c
        .session_mut()
        .settled_reply(
            status::CAPABILITY_CONDITION_STATUS_V1,
            status::COMMAND_TYPE_CONDITION_STATUS_QUERY,
            &[],
        )
        .await?;
    require(
        reply.status == CommandStatus::Accepted,
        ("condition query expected acceptance", icon, &reply),
    )?;
    let state = status::ConditionStatus::decode(&reply.payload)
        .ok_or("expected condition list, malformed answer")?;
    Ok(state
        .conditions
        .iter()
        .find(|s| s.icon == icon)
        .map(|s| s.remaining_ms))
}

async fn shield(c: &mut DevClientSession) -> TestResult {
    let index = client_spell_journey::spell_index(native_spell_book()?, "utamo vita")?;
    let before = vitals(c)?;
    let at = c.world_spatial().actor_position;
    let mut seen = Seen::start(c);
    let start = Instant::now();
    let cast = c.cast_spell(index, SpellTarget::None, false).await?;
    seen.watch(c, SETTLE).await?;
    let remaining = timer(c, 17).await?;
    let elapsed = i64::try_from(start.elapsed().as_millis())?;
    let cues = [Cue::EffectAt(at, 13), Cue::Sound(1044)];
    require(
        cast.disposition == SpellCastDisposition::Cast
            && cast
                .actor_vitals_delta
                .as_ref()
                .is_some_and(|d| d.value.mana + 50 == before.mana)
            && remaining.is_some_and(|ms| (180000 - elapsed..=180000).contains(&ms))
            && seen.missing(&cues).is_empty(),
        (
            "utamo vita expected 50 mana, icon 17 for 180000 ms",
            cues,
            before,
            cast,
            remaining,
            elapsed,
            seen,
        ),
    )
}

// game.cpp:8185, 8471. Compare the text and number to the actual pool delta.
async fn incoming(
    c: &mut DevClientSession,
    clients: &SeamClients<'_>,
    shielded: bool,
) -> TestResult {
    let world = full_e2ef7::qualification_world(clients)?;
    let rat = full_row_p05::spawn_beside(c, world, "oteryn:creature.rat", ROW).await?;
    let at = c.world_spatial().actor_position;
    let mut previous = vitals(c)?;
    let mut seen = Seen::start(c);
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut loss = None;
    while loss.is_none() && Instant::now() < deadline {
        c.service_liveness(Duration::from_millis(50)).await?;
        let events = c.take_events();
        seen.note(&events);
        for event in events {
            if let SessionEvent::ActorVitals(d) = event {
                let change = if shielded {
                    previous.mana.checked_sub(d.value.mana)
                } else {
                    previous.health.checked_sub(d.value.health)
                };
                if change.is_some_and(|n| n > 0) {
                    loss = change;
                    break;
                }
                previous = d.value;
            }
        }
    }
    seen.watch(c, SETTLE).await?;
    let reply = c.session_mut().attack_target(Some(&rat.entity)).await?;
    let n = loss
        .ok_or_else(|| format!("rat expected positive damage shield={shielded}, saw {seen:?}"))?;
    let (text, kind, color, effect) = if shielded {
        // Crystal formats the non-critical attack with two leading spaces.
        (
            format!("You lose {n} mana due to an   attack by a rat."),
            Kind::Mana,
            Color::Blue,
            2,
        )
    } else {
        let noun = if n == 1 { "hitpoint" } else { "hitpoints" };
        (
            format!("You lose {n} {noun} due to an attack by a rat."),
            Kind::DamageReceived,
            Color::Red,
            1,
        )
    };
    let cues = [Cue::Text(text), Cue::EffectAt(at, effect)];
    let value = (kind, u64::from(n), color);
    require(
        reply.disposition == AttackIntentDisposition::Ok
            && seen.missing(&cues).is_empty()
            && seen.values.contains(&value),
        (
            "rat expected attack Ok and attributed loss",
            value,
            cues,
            reply,
            seen,
        ),
    )
}

// Weapon::useFist, Weapons::getMaxWeaponDamage and Player::getAttackFactor.
// Multiply first, then round the 0.085 * 1.2 * 7 term once.
async fn fist(c: &mut DevClientSession, clients: &SeamClients<'_>) -> TestResult {
    let stats = full_e2ef18::stats(c).await?;
    let maximum = u64::from(stats.level / 5) + (714 * u64::from(stats.skills[0]) + 500) / 1000;
    let (mut seen, target) = attack(c, clients, "rat").await?;
    let cues = [
        Cue::Sound(1),
        Cue::EffectAt(target.position, 1),
        Cue::Value(Kind::DamageDealt, Color::Red),
    ];
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline
        && c.world_entities()
            .is_some_and(|v| v.get(&target.entity).is_some())
    {
        seen.watch(c, SETTLE).await?;
    }
    seen.watch(c, SETTLE).await?;
    require(
        c.world_entities()
            .is_some_and(|v| v.get(&target.entity).is_none())
            && seen.missing(&cues).is_empty()
            && seen
                .values
                .iter()
                .all(|(kind, n, _)| *kind != Kind::DamageDealt || (1..=maximum).contains(n)),
        (
            "rat expected unarmed kill, fist skill, maximum",
            stats.skills[0],
            maximum,
            cues,
            seen,
        ),
    )
}

async fn archer(steps: &mut Steps, clients: &SeamClients<'_>) {
    let Some(mut c) = steps
        .check(
            "archer",
            100,
            player(
                clients,
                "NODE_BOOT_C19B_KNIGHT_ACCOUNT",
                "knight",
                100,
                &[(3074, 1), (3264, 1), (3350, 1), (3447, 90)],
            ),
        )
        .await
    else {
        return;
    };
    steps
        .check(
            "bare-hands",
            12,
            full_e2ef5::unequip(&mut c, &[EquipmentSlot::RightHand, EquipmentSlot::LeftHand]),
        )
        .await;
    steps
        .check("wand-vocation", 18, async {
            // items.xml:3074 restricts the hand slot to sorcerers.
            let before = c
                .inventory()
                .cloned()
                .ok_or("knight expected wand inventory, saw none")?;
            let mut seen = Seen::start(&mut c);
            let (reply, _, _) = character_prep::equip_unless_busy(&mut c, reference(3074)?).await?;
            seen.watch(&mut c, SETTLE).await?;
            let expected = oteryn_protocol_oteryn::item_view::ItemMoveOutcome::RequirementNotMet;
            require(
                reply.outcome == expected && c.inventory() == Some(&before),
                (
                    "knight wand expected unchanged kit",
                    expected,
                    reply,
                    before,
                    c.inventory(),
                    seen,
                ),
            )
        })
        .await;
    steps
        .check("victim", 60, incoming(&mut c, clients, false))
        .await;
    steps.check("fist", 65, fist(&mut c, clients)).await;
    steps
        .check(
            "weapon-before-premium",
            6,
            refused(
                &mut c,
                "exori",
                "You need to equip a weapon to use this spell.",
            ),
        )
        .await;
    steps
        .check(
            "harmony",
            6,
            refused(&mut c, "exori mas nia", "You do not have enough harmony."),
        )
        .await;
    // C19B Knight is outside provision_stack.sh's premium cohort.
    steps
        .check("premium-after-sword", 12, async {
            equip(&mut c, 3264, EquipmentSlot::RightHand).await?;
            refused(&mut c, "exori", "You need a premium account.").await
        })
        .await;
    steps
        .check("poison-spider", 65, poison(&mut c, clients))
        .await;
    if let Some((before, shots, after, miss, blocked, advance, seen)) = steps
        .check("arrow-flight", 180, arrows(&mut c, clients))
        .await
    {
        steps
            .check("ammunition", 1, async {
                require(
                    shots > 0 && before.checked_sub(shots) == Some(after),
                    ("bow expected one arrow per missile", before, shots, after),
                )
            })
            .await;
        steps
            .check("miss", 1, async {
                require(miss, ("bow expected puff 3 and sound 12 at miss", &seen))
            })
            .await;
        steps
            .check("armour-block", 1, async {
                require(blocked, ("bright crystal expected block 4", &seen))
            })
            .await;
        steps
            .check("distance-advance", 1, async {
                require(
                    seen.missing(&advance).is_empty(),
                    ("bow expected", advance, &seen),
                )
            })
            .await;
    }
    steps.check("archer-out", 85, release(&mut c)).await;
}

// One sustained attack. Misses and blocks do not each consume a second arrow.
// items.xml:3447 and weapons.cpp:402, WeaponDistance::useWeapon.
type Volley = (u64, u64, u64, bool, bool, [Cue; 1], Seen);
async fn arrows(c: &mut DevClientSession, clients: &SeamClients<'_>) -> TestResult<Volley> {
    equip(c, 3350, EquipmentSlot::RightHand).await?;
    equip(c, 3447, EquipmentSlot::Ammo).await?;
    let key = reference(3447)?;
    let before = full_row_c02::count(c, key)?;
    let skill = full_e2ef18::stats(c).await?.skills[4];
    let (mut seen, target) = attack(c, clients, "bright_crystal").await?;
    let advance = [Cue::TextAs(
        "advance".into(),
        format!("You advanced to distance fighting level {}.", skill + 1),
    )];
    let deadline = Instant::now() + Duration::from_secs(135);
    let mut shots = 0u64;
    let mut miss = false;
    let mut blocked = false;
    while Instant::now() < deadline {
        let pos = c
            .world_entities()
            .and_then(|v| v.get(&target.entity))
            .map(|e| e.position)
            .ok_or_else(|| format!("archery expected live bright crystal, saw {seen:?}"))?;
        let mut flight = Seen::default();
        flight.watch(c, SETTLE).await?;
        for &(from, to, id) in &flight.missiles {
            if id == 3 {
                shots += 1;
                let reach = if from.x.abs_diff(pos.x).max(from.y.abs_diff(pos.y)) <= 1 {
                    0
                } else {
                    1
                };
                require(
                    to.floor == pos.floor
                        && to.x.abs_diff(pos.x).max(to.y.abs_diff(pos.y)) <= reach,
                    ("arrow expected scatter radius", reach, pos, from, to),
                )?;
                miss |= flight.effects.contains(&(to, 3)) && flight.sounds.contains(&(to, 12));
                blocked |= flight.effects.contains(&(to, 4));
            }
        }
        seen.texts.extend(flight.texts);
        seen.effects.extend(flight.effects);
        seen.sounds.extend(flight.sounds);
        seen.missiles.extend(flight.missiles);
        seen.values.extend(flight.values);
        if miss && blocked && seen.missing(&advance).is_empty() {
            break;
        }
    }
    let stop = c.session_mut().attack_target(None).await?;
    c.service_liveness(SETTLE).await?;
    let after = full_row_c02::count(c, key)?;
    require(
        stop.disposition == AttackIntentDisposition::Ok,
        ("expected stop attack Ok", stop),
    )?;
    Ok((before, shots, after, miss, blocked, advance, seen))
}

async fn lethal(
    c: &mut DevClientSession,
    clients: &SeamClients<'_>,
    level: u32,
) -> TestResult<Seen> {
    let before = full_e2ef18::stats(c).await?;
    require(
        before.level == level && (level != 25 || before.experience == 204800),
        ("expected fresh death fixture", level, before),
    )?;
    let world = full_e2ef7::qualification_world(clients)?;
    let mut seen = Seen::start(c);
    full_row_p05::spawn_beside(c, world, "oteryn:creature.demon", ROW).await?;
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        c.service_liveness(Duration::from_millis(100)).await?;
        let events = c.take_events();
        seen.note(&events);
        if events.iter().any(|event| {
            matches!(event, SessionEvent::ActorVitals(d)
             if d.value.health == 0 || d.value.death_occurrence_id.is_some())
        }) {
            break;
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "level {level} demon expected lethal vitals, saw {:?} {seen:?}",
                vitals(c)?
            )
            .into());
        }
    }
    seen.watch(c, Duration::from_secs(2)).await?;
    Ok(seen)
}

// player.cpp:4059-4269. A fresh unpromoted level 25 has exactly 204800 XP.
// With no blessings or PvP reduction, ceil((25+50)*50*(625-125+8)/100)
// is 19050. A level 8 character retains adventurer protection.
async fn death(steps: &mut Steps, c: &mut DevClientSession, clients: &SeamClients<'_>, level: u32) {
    let novice = level == 8;
    let name = if novice { "young-death" } else { "adult-death" };
    let Some(seen) = steps.check(name, 105, lethal(c, clients, level)).await else {
        return;
    };
    let messages = if novice {
        vec![(
            "adventurer-protection",
            "You still have adventurer's blessings for being level lower than 21!",
        )]
    } else {
        vec![
            ("death-notice", "You are dead."),
            ("death-cause", "You died during PvE."),
            ("loss-report", "You lost 19050 experience."),
            (
                "downgrade",
                "You were downgraded from Level 25 to Level 24.",
            ),
            ("no-blessings", "You weren't protected with any blessings."),
        ]
    };
    for (name, text) in messages {
        steps
            .check(name, 1, async {
                let cues = [Cue::TextAs("advance".into(), text.into())];
                require(
                    seen.missing(&cues).is_empty(),
                    ("demon death expected", cues, &seen),
                )
            })
            .await;
    }
    if !novice {
        steps
            .check("death-xp", 6, async {
                let after = full_e2ef18::stats(c).await?;
                require(
                    after.experience == 185750 && after.level == 24,
                    ("unblessed death expected 185750 XP and level 24", after),
                )
            })
            .await;
    }
    steps
        .check(
            if novice {
                "young-respawn"
            } else {
                "adult-respawn"
            },
            5,
            async {
                let after = vitals(c)?;
                require(
                    after.health == after.max_health && after.health > 0,
                    ("demon expected full health on respawn", level, after),
                )
            },
        )
        .await;
}

// Poison Spider melee: 30 total, delayed by 4000 ms per tick. The list in
// ConditionDamage::generateDamageList starts at ceil(30/20), seven 2s then
// sixteen 1s. Read the initial timer before another melee can refresh it.
async fn poison(c: &mut DevClientSession, clients: &SeamClients<'_>) -> TestResult {
    let world = full_e2ef7::qualification_world(clients)?;
    let spider = full_row_p05::spawn_beside(c, world, "oteryn:creature.poison_spider", ROW).await?;
    let at = c.world_spatial().actor_position;
    let mut seen = Seen::start(c);
    let deadline = Instant::now() + Duration::from_secs(17);
    let mut last_clear = Instant::now();
    let initial = loop {
        seen.watch(c, Duration::from_millis(100)).await?;
        if let Some(ms) = timer(c, 1).await? {
            break ms;
        }
        if Instant::now() >= deadline {
            return Err(format!("poison spider expected poison icon 1, saw {seen:?}").into());
        }
        last_clear = Instant::now();
    };
    let observed = i64::try_from(last_clear.elapsed().as_millis())?;
    let reply = c.session_mut().attack_target(Some(&spider.entity)).await?;
    let mut tick = Seen::default();
    tick.watch(c, Duration::from_millis(4500)).await?;
    let number = (Kind::DamageReceived, 2, Color::LightGreen);
    let cues = [Cue::EffectAt(at, 9)];
    require(
        reply.disposition == AttackIntentDisposition::Ok
            && (92000 - observed..=92000).contains(&initial)
            && tick.values.contains(&number)
            && tick.missing(&cues).is_empty(),
        (
            "poison expected 92000 ms and first tick after 4 s",
            number,
            cues,
            initial,
            observed,
            reply,
            tick,
        ),
    )
}

// data/events/scripts/player.lua:115-134. Wait for the kill, not a particular
// stamina value: a missing debit must report the value actually published.
async fn hunt_debit(c: &mut DevClientSession, minutes: u16) -> TestResult {
    let deadline = Instant::now() + Duration::from_secs(24);
    let mut seen = Seen::default();
    while c
        .session_mut()
        .combat_state()
        .is_some_and(|state| state.target.is_some())
        && Instant::now() < deadline
    {
        seen.watch(c, SETTLE).await?;
    }
    seen.watch(c, SETTLE).await?;
    let stats = full_e2ef18::stats(c).await?;
    require(
        stats.stamina_minutes == 2520 - minutes && stats.experience > 15694800,
        (
            "rotworm expected XP and stamina",
            2520 - minutes,
            stats,
            seen,
        ),
    )
}

// Oteryn dispatch-core/gameplay_transport/resting_area.rs:234-254:
// Premium, no streak requirement, 360 s above 2340, 120 s per base-vocation soul.
// The two messages are from data/libs/systems/daily_reward.lua:31,54.
async fn rest(steps: &mut Steps, c: &mut DevClientSession, clients: &SeamClients<'_>) {
    let Some((start, stamina)) = steps
        .check("shrine", 95, async {
            let world = full_e2ef7::qualification_world(clients)?;
            let shrines = full_e2ef7::shrine_positions()?;
            let from = tile(c.world_spatial().actor_position)?;
            let path = route(world, from, |at| {
                is_logout_rest_tile(world, at)
                    && shrines.iter().any(|s| {
                        s.floor == at.floor && s.x.abs_diff(at.x).max(s.y.abs_diff(at.y)) <= 1
                    })
            })
            .ok_or_else(|| format!("expected reachable resting shrine from {from:?}, none"))?;
            walk(c, world, &path).await?;
            let stats = full_e2ef18::stats(c).await?;
            let start = vitals(c)?;
            require(
                start.soul < 200 && (2340..2520).contains(&stats.stamina_minutes),
                (
                    "expected soul and upper-band stamina deficits",
                    start,
                    stats,
                ),
            )?;
            Ok((start, stats.stamina_minutes))
        })
        .await
    else {
        return;
    };
    let mut seen = Seen::start(c);
    let opened = Instant::now();
    steps
        .check("rested-soul", 130, async {
            seen.watch(c, Duration::from_secs(121)).await?;
            let after = vitals(c)?;
            let cues = [Cue::Text("One soul point has been restored.".into())];
            require(
                after.soul == start.soul + 1 && seen.missing(&cues).is_empty(),
                ("shrine expected soul", start.soul + 1, cues, after, &seen),
            )
        })
        .await;
    steps
        .check("rested-stamina", 250, async {
            seen.watch(c, Duration::from_secs(362).saturating_sub(opened.elapsed()))
                .await?;
            let after = full_e2ef18::stats(c).await?;
            let cues = [Cue::Text("One minute of stamina has been refilled.".into())];
            require(
                after.stamina_minutes == stamina + 1 && seen.missing(&cues).is_empty(),
                ("shrine expected stamina", stamina + 1, cues, after, seen),
            )
        })
        .await;
}

// Each pair runs on the existing sword hunter in part 0. Source files are
// data-global/monster/**/<key>.lua. Timers and effects are from monsters.cpp
// and condition.cpp. For randomized damage lists only the cast effect and
// icon are fixed. Melee conditions specify the total and interval instead.
struct Affliction {
    name: &'static str,
    key: &'static str,
    icon: u8,
    duration: Option<i64>,
    effect: Option<u32>,
    tick: Option<(u64, Color, u32, u64)>,
}

pub(super) async fn conditions(
    steps: &mut Steps,
    c: &mut DevClientSession,
    clients: &SeamClients<'_>,
) {
    let cases = [
        Affliction {
            name: "burning",
            key: "clomp",
            icon: 2,
            duration: Some(54000),
            effect: None,
            tick: Some((1, Color::Orange, 16, 9000)),
        },
        Affliction {
            name: "paralysis",
            key: "avalanche",
            icon: 14,
            duration: Some(10000),
            effect: Some(3),
            tick: None,
        },
        Affliction {
            name: "bleeding",
            key: "minotaur_hunter",
            icon: 4,
            duration: None,
            effect: Some(10),
            tick: None,
        },
        Affliction {
            name: "drunk",
            key: "wormling",
            icon: 10,
            duration: Some(10000),
            effect: Some(38),
            tick: None,
        },
        Affliction {
            name: "curse",
            key: "orclops_doomhauler",
            icon: 8,
            duration: None,
            effect: Some(5),
            tick: None,
        },
        Affliction {
            name: "energy-condition",
            key: "sparkion",
            icon: 3,
            duration: None,
            effect: Some(48),
            tick: None,
        },
        // generateDamageList(400,20) gives 72 ticks, starting with 20.
        Affliction {
            name: "freezing",
            key: "true_frost_flower_asura",
            icon: 6,
            duration: Some(288000),
            effect: None,
            tick: Some((20, Color::SkyBlue, 44, 4000)),
        },
        Affliction {
            name: "fear",
            key: "devoted_radiant_paragon",
            icon: 12,
            duration: Some(6000),
            effect: None,
            tick: None,
        },
    ];
    let Some(pair) = steps
        .check("condition-batch", 1, async {
            let index = match std::env::var("OTERYN_E2E_A25_CONDITION_BATCH") {
                Err(std::env::VarError::NotPresent) => 0,
                Ok(v) => v.parse::<usize>().map_err(|_| {
                    format!("OTERYN_E2E_A25_CONDITION_BATCH expected 0..3, saw {v:?}")
                })?,
                Err(e) => {
                    return Err(
                        format!("OTERYN_E2E_A25_CONDITION_BATCH expected 0..3, saw {e}").into(),
                    );
                }
            };
            cases
                .as_chunks::<2>()
                .0
                .get(index)
                .ok_or_else(|| format!("condition batch expected 0..3, saw {index}").into())
        })
        .await
    else {
        return;
    };
    for case in pair {
        character_prep::declare_seeded(ROW, case.key, "observe the monster's own condition attack");
        steps
            .check(case.name, 105, observe_condition(c, clients, case))
            .await;
    }
}

async fn observe_condition(
    c: &mut DevClientSession,
    clients: &SeamClients<'_>,
    case: &Affliction,
) -> TestResult {
    let world = full_e2ef7::qualification_world(clients)?;
    let target =
        full_row_p05::spawn_beside(c, world, &format!("oteryn:creature.{}", case.key), ROW).await?;
    let mut seen = Seen::start(c);
    let deadline = Instant::now() + Duration::from_secs(50);
    let mut last = Instant::now();
    let remaining = loop {
        seen.watch(c, Duration::from_millis(100)).await?;
        let active = timer(c, case.icon).await?;
        if active.is_some() || Instant::now() >= deadline {
            break active;
        }
        last = Instant::now();
    };
    let elapsed = i64::try_from(last.elapsed().as_millis())?;
    let at = c.world_spatial().actor_position;
    let reply = c.session_mut().attack_target(Some(&target.entity)).await?;
    let mut tick = Seen::default();
    let tick_ok = if let Some((amount, color, effect, interval)) = case.tick {
        tick.watch(c, Duration::from_millis(interval + 500)).await?;
        tick.values.contains(&(Kind::DamageReceived, amount, color))
            && tick.effects.contains(&(at, effect))
    } else {
        true
    };
    let duration_ok = remaining.is_some_and(|ms| {
        case.duration
            .is_none_or(|total| (total - elapsed..=total).contains(&ms))
    });
    let effect_ok = case
        .effect
        .is_none_or(|id| seen.effects.contains(&(at, id)));
    require(
        duration_ok && effect_ok && tick_ok && reply.disposition == AttackIntentDisposition::Ok,
        (
            case.key,
            "expected icon, duration, cast effect, tick, counterattack Ok",
            case.icon,
            case.duration,
            case.effect,
            case.tick,
            remaining,
            elapsed,
            seen,
            tick,
            reply,
        ),
    )
}

// Game::buildMessageAsSpectator and Combat::addDistanceEffect. The witness
// observes the same hit independently through a second client.
async fn spectator(steps: &mut Steps, c: &mut DevClientSession, clients: &SeamClients<'_>) {
    let Some(mut other) = steps
        .check(
            "witness-online",
            60,
            full_e2ef4::keep_alive(c, async {
                let (accounts, characters) =
                    character_prep::dedicated_slots(clients, &[(1, "NODE_BOOT_P02_ACCOUNT")])
                        .await?;
                let scope = &SeamClients {
                    accounts: &accounts,
                    characters: &characters,
                    ..*clients
                };
                connect_world(scope, 0xae).await
            }),
        )
        .await
    else {
        return;
    };
    let shot = steps
        .check("witness-shot", 95, async {
            let world = full_e2ef7::qualification_world(clients)?;
            let rat = full_e2ef4::keep_alive(
                &mut other,
                full_row_p05::spawn_beside(c, world, "oteryn:creature.rat", ROW),
            )
            .await?;
            let from = c.world_spatial().actor_position;
            full_e2ef4::keep_alive(c, full_row_a17::walk_beside(&mut other, world, tile(from)?))
                .await?;
            let to = c
                .world_entities()
                .and_then(|v| v.get(&rat.entity))
                .map(|e| e.position)
                .ok_or("expected rat visible at cast, saw none")?;
            let name = full_row_a07::own_name(c)?;
            let mut caster = Seen::start(c);
            let mut witness = Seen::start(&mut other);
            let (result, _) = full_row_c06::use_rune(c, reference(3155)?, Some(rat.entity)).await?;
            caster.watch(c, SETTLE).await?;
            witness.watch(&mut other, Duration::from_secs(1)).await?;
            require(
                result == wire::UseDisposition::Committed,
                ("sudden death expected committed", result, &caster, &witness),
            )?;
            Ok((caster, witness, (from, to, 32), name))
        })
        .await;
    if let Some((caster, witness, flight, name)) = shot {
        steps
            .check("witness-missile", 1, async {
                require(
                    caster.missiles.contains(&flight) && witness.missiles.contains(&flight),
                    (
                        "expected sudden death flight on both clients",
                        flight,
                        &caster,
                        &witness,
                    ),
                )
            })
            .await;
        steps
            .check("witness-loss", 1, async {
                let cues = [
                    Cue::Text(format!(
                        "A rat loses 20 hitpoints due to an attack by {name}."
                    )),
                    Cue::EffectAt(flight.1, 39),
                    Cue::Value(Kind::DamageOthers, Color::DarkRed),
                ];
                let number = caster
                    .values
                    .iter()
                    .find(|(kind, _, _)| *kind == Kind::DamageDealt)
                    .map(|(_, n, _)| (Kind::DamageOthers, *n, Color::DarkRed));
                require(
                    witness.missing(&cues).is_empty()
                        && number.is_some_and(|v| witness.values.contains(&v)),
                    ("expected attributed loss, same roll", cues, number, witness),
                )
            })
            .await;
    }
    steps
        .check(
            "witness-out",
            80,
            full_e2ef4::keep_alive(c, release(&mut other)),
        )
        .await;
}

// Open PvP only. Use the nonlethal Paralyze rune so the target stays neutral
// and the caster incurs the aggression lock, not the unjustified kill lock.
pub(super) async fn pvp(steps: &mut Steps, clients: &SeamClients<'_>) {
    use pvp_fixture::{KILLER, PvpWorld, RUNE_CASTER};
    character_prep::declare_seeded(
        ROW,
        "Open PvP, level 100 druid magic 18, knight, Paralyze",
        "test secure mode and the aggressive rune lock",
    );
    let Some((mut caster, mut peer)) = steps
        .check("pvp-pair", 180, async {
            let world = full_e2ef7::qualification_world(clients)?;
            let fixture = PvpWorld::prepared(clients, ROW, &[KILLER, RUNE_CASTER]).await?;
            let scoped = &fixture.clients(clients);
            let mut seed = connect_world(scoped, 0xd1).await?;
            character_prep::grant_items_at(
                pvp_fixture::control_socket_env(scoped.world),
                &seed,
                &[(3165, 2)],
            )
            .await?;
            harness_support::seed_logout(&mut seed).await?;
            drop(seed);
            let mut caster = connect_world(scoped, 0xd2).await?;
            creature_sweep::leave_protection_zone(&mut caster, world).await?;
            let here = tile(caster.world_spatial().actor_position)?;
            let peer = full_e2ef4::keep_alive(&mut caster, async {
                let mut peer = connect_character(scoped, 0xd3, 0).await?;
                let from = tile(peer.world_spatial().actor_position)?;
                let blocked = visible_blocking_tiles(&peer);
                let path = route_avoiding(
                    world,
                    from,
                    |at| {
                        at != here
                            && full_row_a17::within(at, here, 1)
                            && world
                                .base()
                                .tile(at.x, at.y, at.floor)
                                .is_some_and(|t| !t.protection_zone())
                    },
                    |at| at != here && !blocked.contains(&at),
                )
                .ok_or("PvP expected open ground next to caster, none reachable")?;
                walk(&mut peer, world, &path).await?;
                Ok(peer)
            })
            .await?;
            Ok((caster, peer))
        })
        .await
    else {
        return;
    };
    steps
        .check(
            "paralyze-mana-setup",
            8,
            full_e2ef4::keep_alive(&mut peer, food(&mut caster)),
        )
        .await;
    steps
        .check("support-cooldown", 4, async {
            caster.service_liveness(Duration::from_millis(2100)).await?;
            Ok(())
        })
        .await;
    for (name, secure) in [("secure-rune", true), ("hostile-rune", false)] {
        steps
            .check(name, 22, paralyze(&mut caster, &mut peer, secure))
            .await;
    }
    steps
        .check("paralysis-expired", 10, async {
            full_e2ef4::keep_alive(&mut caster, async {
                peer.service_liveness(Duration::from_millis(6100)).await?;
                let active = timer(&mut peer, 14).await?;
                require(
                    active.is_none(),
                    ("Paralyze expected expired after 6000 ms", active),
                )
            })
            .await
        })
        .await;
    // The second charge is a distinct mana-gate test, after the first
    // Paralysis and individual cooldown expired. Oteryn world_object.rs:166.
    steps
        .check("rune-mana", 20, async {
            let before = vitals(&caster)?;
            require(
                before.mana < 1400,
                ("Paralyze expected mana below 1400", before),
            )?;
            let view = peer.world_entities().ok_or("expected knight view")?;
            let target = view
                .iter()
                .find(|e| e.entity.identity == *view.own_identity())
                .map(|e| e.entity)
                .ok_or("expected visible knight")?;
            let key = reference(3165)?;
            let stock = full_row_c02::count(&caster, key)?;
            let mut seen = Seen::start(&mut caster);
            let (answer, _) = full_row_c06::use_rune(&mut caster, key, Some(target)).await?;
            seen.watch(&mut caster, SETTLE).await?;
            let after = full_row_c02::count(&caster, key)?;
            let expected = wire::UseDisposition::RequirementNotMet;
            require(
                answer == expected && after == stock && stock > 0,
                (
                    "Paralyze low mana expected unchanged charges",
                    expected,
                    answer,
                    stock,
                    after,
                    seen,
                ),
            )
        })
        .await;
    steps
        .check(
            "pvp-peer-out",
            85,
            full_e2ef4::keep_alive(&mut caster, release(&mut peer)),
        )
        .await;
    steps
        .check("pvp-caster-out", 85, release(&mut caster))
        .await;
}

// data/scripts/runes/paralyze_rune.lua and spells.cpp:622,1539.
async fn paralyze(
    c: &mut DevClientSession,
    peer: &mut DevClientSession,
    secure: bool,
) -> TestResult {
    use oteryn_protocol_oteryn::pvp_expert as expert;
    let mode = expert::ExpertFightModes {
        modes: FightModes {
            secure,
            ..FightModes::DEFAULT
        },
        expert: expert::ExpertMode::RedFist,
    };
    let reply = c
        .session_mut()
        .settled_reply(
            expert::CAPABILITY_PVP_EXPERT_V1,
            expert::COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT,
            &expert::encode_expert_fight_modes(&mode),
        )
        .await?;
    require(
        reply.status == CommandStatus::Accepted,
        ("expected accepted PvP mode", mode, reply),
    )?;
    c.service_liveness(SETTLE).await?;
    let view = peer
        .world_entities()
        .ok_or("expected PvP target view, none")?;
    let target = view
        .iter()
        .find(|e| e.entity.identity == *view.own_identity())
        .map(|e| e.entity)
        .ok_or("expected knight on screen, absent")?;
    let from = c.world_spatial().actor_position;
    let to = peer.world_spatial().actor_position;
    let rune = reference(3165)?;
    let before = full_row_c02::count(c, rune)?;
    let mana = vitals(c)?.mana;
    let mut seen = Seen::start(c);
    let mut victim = Seen::start(peer);
    let start = Instant::now();
    let (answer, _) = full_row_c06::use_rune(c, rune, Some(target)).await?;
    seen.watch(c, SETTLE).await?;
    victim.watch(peer, SETTLE).await?;
    let active = timer(peer, 14).await?;
    let elapsed = i64::try_from(start.elapsed().as_millis())?;
    let after = full_row_c02::count(c, rune)?;
    let left = vitals(c)?.mana;
    let lock = c.session_mut().combat_state().map(|s| s.in_fight);
    if secure {
        let cues = [
            Cue::Text("Turn secure mode off if you really want to attack unmarked players.".into()),
            Cue::EffectAt(from, 3),
        ];
        require(
            answer != wire::UseDisposition::Committed
                && before == after
                && mana == left
                && active.is_none()
                && seen.missing(&cues).is_empty(),
            (
                "secure Paralyze expected refusal no cost",
                cues,
                answer,
                before,
                after,
                mana,
                left,
                active,
                seen,
            ),
        )
    } else {
        let cues = [Cue::EffectAt(from, 15), Cue::EffectAt(to, 14)];
        require(
            answer == wire::UseDisposition::Committed
                && before == after + 1
                && mana == left + 1400
                && lock == Some(true)
                && active.is_some_and(|ms| (6000 - elapsed..=6000).contains(&ms))
                && seen.missing(&cues).is_empty()
                && victim.missing(&cues).is_empty(),
            (
                "open Paralyze expected committed, 1 rune, 1400 mana, fight, 6000 ms",
                cues,
                answer,
                (before, after),
                (mana, left),
                lock,
                active,
                seen,
                victim,
            ),
        )
    }
}

// q_w13 seeds sword 110 with zero tries. At level 200 the unblessed
// getLostPercent loss is under 4%, less than the final sword level's
// share of the cumulative tries (vocations.xml Knight, multiplier 1.1).
pub(super) async fn skill_loss(steps: &mut Steps, clients: &SeamClients<'_>) {
    character_prep::declare_seeded(
        ROW,
        "q_w13 knight and demon",
        "cross a known sword training boundary on death",
    );
    let Some(mut c) = steps
        .check("sword-loss-build", 90, async {
            let (accounts, characters) =
                character_prep::dedicated_slots(clients, &[(1, "NODE_BOOT_W13_ACCOUNT")]).await?;
            let scoped = &SeamClients {
                accounts: &accounts,
                characters: &characters,
                ..*clients
            };
            let mut seed = connect_world(scoped, 0xdc).await?;
            let session = seed.join_snapshot().game_session_id;
            request_fixture_control(
                uuid_text(session.as_bytes()),
                "--profile",
                "q_w13".to_owned(),
            )
            .await?;
            harness_support::seed_logout(&mut seed).await?;
            drop(seed);
            connect_world(scoped, 0xdd).await
        })
        .await
    else {
        return;
    };
    steps
        .check("sword-loss", 105, async {
            let before = full_e2ef18::stats(&mut c).await?;
            require(
                before.skills[2] == 110,
                ("expected sword level 110", before),
            )?;
            let seen = lethal(&mut c, clients, 200).await?;
            let after = full_e2ef18::stats(&mut c).await?;
            require(
                after.skills[2] == 109,
                ("demon expected sword 110 -> 109", after, seen),
            )
        })
        .await;
    steps.check("sword-loss-out", 80, release(&mut c)).await;
}
