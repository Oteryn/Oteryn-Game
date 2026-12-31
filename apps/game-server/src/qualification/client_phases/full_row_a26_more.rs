//! OTERYN_E2E_ROW_PART=1. Spell batches 0 (refusals), 1 (soul), 2..6 (party),
//! 7..9 (named casts and healing runes), 10..15 (Find Person), 16..17 (requirements and rope),
//! 18..19 (shields), 20..57 (elemental stances), 58..59 (outburst and rune eligibility), 60..70 (toggle off), 71..103 (monk weapons),
//! 104..115 (melee missiles), 116..120 (distant party), 121..124 (empty rune targets),
//! 125..142 (named creatures, reward bosses and Chained Penance), 143..185 (Find Fiend).
use super::*;
use oteryn_dev_client::{ChatDisposition, ChatIntent, ChatSpeechMode};
use oteryn_protocol_oteryn::{
    exiva,
    party::{PartyDisposition, PartyIntent},
};

pub(super) const TABLE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tools/qualification/cue_audit/a26_more.tsv"
));

pub(super) fn stance(name: &str) -> Option<(&'static str, u32)> {
    match name.split_once("-attack-")?.0 {
        "flames" => Some(("uteta flam", 5)),
        "thunder" => Some(("uteta vis", 287)),
        "decay" => Some(("uteta mort", 285)),
        _ => None,
    }
}

// master_of_{flames,thunder,decay}.lua. The subsequent combat tests observe
// the persistent condition through the changed element, not just its start cue.
pub(super) async fn activate(c: &mut DevClientSession, words: &str, effect: u32) -> TestResult {
    let at = c.world_spatial().actor_position;
    let before = c
        .actor_vitals()
        .copied()
        .ok_or("expected caster vitals, absent")?;
    let mut seen = Seen::start(c);
    let result = c
        .cast_spell(index(words)?, SpellTarget::None, false)
        .await?;
    seen.watch(c, Duration::from_millis(800)).await?;
    let cues = [
        Cue::Text(words.into()),
        Cue::EffectAt(at, effect),
        Cue::Sound(10),
    ];
    let mana = result
        .actor_vitals_delta
        .as_ref()
        .map(|delta| delta.value.mana);
    require(
        result.disposition == SpellCastDisposition::Cast
            && mana == before.mana.checked_sub(400)
            && mana.is_some()
            && seen.missing(&cues).is_empty(),
        format!(
            "{words} expected {cues:?} and 400 mana from {}, saw {result:?} {seen:?}",
            before.mana
        ),
    )
}

// Buy down the actual soul balance in five-point installments. Every installment
// must be paid and must produce three runes. No failed command is retried.
pub(super) async fn spend(steps: &mut Steps, c: &mut DevClientSession, items: &Items) {
    let Some((blank, product, rounds)) = steps
        .check("soul-stock", 5, async {
            let soul = c
                .actor_vitals()
                .ok_or("expected soul balance, absent")?
                .soul;
            require(
                (5..=200).contains(&soul),
                format!("expected 5..200 soul, saw {soul}"),
            )?;
            Ok((
                provisioning::item_reference(items, 3147)?,
                provisioning::item_reference(items, 3155)?,
                soul / 5,
            ))
        })
        .await
    else {
        return;
    };
    for round in 1..=rounds {
        let payment = async {
            c.service_liveness(Duration::from_millis(2100)).await?;
            let before = c.actor_vitals().copied().ok_or("expected vitals, absent")?;
            let stock = (quantity(c, blank)?, quantity(c, product)?);
            let mut seen = Seen::start(c);
            let result = c
                .cast_spell(index("adori gran mort")?, SpellTarget::None, false)
                .await?;
            seen.watch(c, Duration::from_millis(700)).await?;
            let balance = result
                .actor_vitals_delta
                .as_ref()
                .map(|d| (d.value.mana, d.value.soul));
            let expected = before.mana.checked_sub(985).zip(before.soul.checked_sub(5));
            let actual = (quantity(c, blank)?, quantity(c, product)?);
            require(
                result.disposition == SpellCastDisposition::Cast
                    && expected.is_some()
                    && balance == expected
                    && actual.0 + 1 == stock.0
                    && actual.1 == stock.1 + 3,
                format!(
                    "payment {round} expected balance {expected:?}, -1 blank +3 runes from {stock:?}, saw {actual:?} {result:?} {seen:?}"
                ),
            )?;
            Ok(seen)
        };
        let paid = steps.check("soul-payment", 8, payment).await;
        let Some(seen) = paid else { break };
        steps
            .check("soul-conjuration-cues", 2, async {
                let cues = [
                    Cue::Text("adori gran mort".into()),
                    Cue::EffectAt(c.world_spatial().actor_position, 14),
                    Cue::Sound(10),
                ];
                require(
                    seen.missing(&cues).is_empty(),
                    format!("payment {round} expected {cues:?}, saw {seen:?}"),
                )
            })
            .await;
    }
}

async fn join(c: &mut DevClientSession, other: &mut DevClientSession) -> TestResult {
    use full_row_a07::{own_actor, own_name, party_command};
    let leader = own_name(c)?;
    party_command(
        c,
        Some(PartyIntent::Invite(own_actor(other)?)),
        PartyDisposition::Ok,
    )
    .await?;
    let list = party_command(other, None, PartyDisposition::Ok).await?;
    let invitation = list
        .invitations
        .iter()
        .find(|inv| inv.name == leader)
        .ok_or_else(|| format!("expected invite from {leader}, saw {list:?}"))?;
    party_command(
        other,
        Some(PartyIntent::Accept(invitation.handle)),
        PartyDisposition::Ok,
    )
    .await?;
    Ok(())
}

pub(super) async fn party(
    scope: &SeamClients<'_>,
    c: &mut DevClientSession,
    world: &BundleWorld,
    items: &Items,
    row: &Case,
) -> TestResult {
    let mut other = connect_character(scope, 0xa7, 0).await?;
    let result = async {
        let at = other.world_spatial().actor_position;
        if !full_row_a17::within(tile(c.world_spatial().actor_position)?, tile(at)?, 1) {
            full_row_a17::walk_beside(c, world, tile(at)?).await?;
        }
        join(c, &mut other).await?;
        if row.mode == "distant" {
            let start = tile(other.world_spatial().actor_position)?;
            let origin = tile(c.world_spatial().actor_position)?;
            let path = route(world, start, |pos| {
                pos.floor == origin.floor && !full_row_a17::within(pos, origin, 36)
            })
            .ok_or("expected a same-floor route beyond party range, none found")?;
            let travel = walk(&mut other, world, &path);
            tokio::pin!(travel);
            loop {
                tokio::select! {
                done=&mut travel=>{done?;break;},
                alive=c.service_liveness(Duration::from_millis(500))=>alive?,
                }
            }
            return check(c, world, items, row).await;
        }
        let mut seen = Seen::start(&mut other);
        let cast = check(c, world, items, row).await;
        seen.watch(&mut other, Duration::from_millis(400)).await?;
        // heal_party.lua:2 calls setParameter, not setArea, so the effect is on the caster.
        let pos = if row.words == "utura mas sio" {
            c.world_spatial().actor_position
        } else {
            at
        };
        let cues = [Cue::EffectAt(pos, 13)];
        require(
            cast.is_ok() && seen.missing(&cues).is_empty(),
            format!(
                "{} expected paired cast and {cues:?}, saw {cast:?}, partner {seen:?}",
                row.words
            ),
        )
    }
    .await;
    harness_support::seed_logout(&mut other).await?;
    result
}

pub(super) async fn find(c: &mut DevClientSession, name: &str, line: Option<&str>) -> TestResult {
    c.service_liveness(Duration::from_millis(2100)).await?;
    let at = c.world_spatial().actor_position;
    let words = format!("exiva \"{name}\"");
    let before = c.actor_vitals().ok_or("expected mana, absent")?.mana;
    let mut seen = Seen::start(c);
    let reply = c
        .chat(&ChatIntent::Say {
            mode: ChatSpeechMode::Say,
            text: words.clone(),
        })
        .await?;
    seen.watch(c, Duration::from_millis(1000)).await?;
    let (cues, cost) = if let Some(message) = line {
        (
            vec![
                Cue::Text(message.replace("<name>", name)),
                Cue::EffectAt(at, 13),
                Cue::Sound(1020),
                Cue::Text(words.clone()),
            ],
            20,
        )
    } else {
        (
            vec![
                Cue::Text("A player with this name is not online.".into()),
                Cue::EffectAt(at, 3),
            ],
            0,
        )
    };
    let after = c.actor_vitals().map(|v| v.mana);
    require(
        (reply.disposition == ChatDisposition::Ok) == line.is_some()
            && after.is_some()
            && before.checked_sub(cost) == after
            && seen.missing(&cues).is_empty(),
        format!(
            "{words} expected {cues:?} and {cost} mana from {before}, saw {after:?} {reply:?} {seen:?}"
        ),
    )
}

// Crystal find_person.lua: direction sectors split at |dy/dx|=0.4142 and
// 2.4142. Choose tiles well inside each sector and exercise the disputed
// 251..274 range explicitly. Native TilePos floor increases upwards.
fn destination_for(
    world: &BundleWorld,
    origin: TilePos,
    page: usize,
    direction: (i16, i16, i8),
    wild: bool,
) -> TestResult<TilePos> {
    let (dx, dy, dz) = direction;
    let (lo, hi) = match page {
        10 => (1_i16, 4_i16),
        11..=13 => (5, 100),
        14 => (251, 274),
        15 => (275, 360),
        _ => return Err(format!("unknown Find Person page {page}").into()),
    };
    for distance in lo..=hi {
        let span = if page == 10 { distance } else { distance / 4 };
        for offset in -span..=span {
            let (x, y) = if page == 10 {
                (distance, offset)
            } else if dx == 0 {
                (offset, distance * dy)
            } else if dy == 0 {
                (distance * dx, offset)
            } else {
                (distance * dx, (distance - offset.abs()) * dy)
            };
            let Some((x, y)) = origin
                .x
                .checked_add_signed(x)
                .zip(origin.y.checked_add_signed(y))
            else {
                continue;
            };
            let at = TilePos {
                x,
                y,
                floor: origin.floor + dz,
            };
            if world.enterable(at)
                && (!wild
                    || (world
                        .base()
                        .tile(at.x, at.y, at.floor)
                        .is_some_and(|t| !t.protection_zone())
                        && !world.floors().contains(at)
                        && world.floors().teleport(at).is_none()))
            {
                return Ok(at);
            }
        }
    }
    Err(format!(
        "expected walkable Find Person tile {direction:?} at {lo}..{hi} from {origin:?}, found none"
    )
    .into())
}

async fn placed(scope: &SeamClients<'_>, at: TilePos) -> TestResult<DevClientSession> {
    character_prep::place_released_character(scope, 0, "A26", at, "Find Person partner").await?;
    character_prep::owe_town_start(scope, 0);
    connect_character(scope, 0xa8, 0).await
}

async fn locate_one(
    scope: &SeamClients<'_>,
    c: &mut DevClientSession,
    at: TilePos,
    line: &str,
) -> TestResult {
    let placement = placed(scope, at);
    tokio::pin!(placement);
    let mut other = loop {
        tokio::select! {
        result=&mut placement=>break result?,
        alive=c.service_liveness(Duration::from_millis(500))=>alive?,
        }
    };
    let result: TestResult = async {
        let actual = tile(other.world_spatial().actor_position)?;
        require(
            actual == at,
            format!("expected partner at {at:?}, saw {actual:?}"),
        )?;
        let name = full_row_a07::own_name(&other)?;
        let reply = character_prep::command_unless_busy(
            &mut other,
            exiva::CAPABILITY_EXIVA_SETTINGS_V1,
            exiva::COMMAND_TYPE_EXIVA_SETTINGS,
            &[0, 1],
        )
        .await?;
        require(
            reply.status == CommandStatus::Accepted && reply.payload == [1],
            format!("expected Exiva consent [1], saw {:?}", reply.payload),
        )?;
        find(c, &name, Some(line)).await
    }
    .await;
    harness_support::seed_logout(&mut other).await?;
    result
}

pub(super) async fn locate(
    steps: &mut Steps,
    scope: &SeamClients<'_>,
    c: &mut DevClientSession,
    world: &BundleWorld,
    page: usize,
) {
    for record in DIRECTIONS.lines() {
        let fields: Vec<_> = record.split('\t').collect();
        let &[batch, x, y, z, line] = fields.as_slice() else {
            steps
                .check("direction-table", 1, async {
                    require(false, format!("expected five fields, saw {record}"))
                })
                .await;
            continue;
        };
        if batch != page.to_string() {
            continue;
        }
        steps
            .check(line, 65, async {
                let origin = tile(c.world_spatial().actor_position)?;
                let at = destination_for(
                    world,
                    origin,
                    page,
                    (x.parse()?, y.parse()?, z.parse()?),
                    false,
                )?;
                locate_one(scope, c, at, line).await
            })
            .await;
    }
    steps
        .check(
            "partner-return",
            20,
            character_prep::restore_pending_origin(scope, 0),
        )
        .await;
}

// The name parameter is part of the spoken command. Observe the resulting outfit
// and the position of a newly summoned creature through the player's own client.
pub(super) async fn named(c: &mut DevClientSession, row: &Case) -> TestResult {
    use oteryn_protocol_oteryn::appearance::Look;
    if row.words.starts_with("utevo res ") && !row.words.starts_with("utevo res ina") {
        // The summoning spell is aggressive by default (summon_creature.lua).
        c.service_liveness(Duration::from_millis(200)).await?;
    }
    let name = full_row_a07::own_name(c)?;
    let words = row.words.replace("<self>", &name);
    let at = c.world_spatial().actor_position;
    let own = full_row_a07::own_actor(c)?;
    let rats = |c: &DevClientSession| {
        c.world_entities()
            .map(|all| {
                all.iter()
                    .filter(|e| creature_sweep::creature_named(e, "rat"))
                    .map(|e| (e.entity, e.position))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    };
    let prior = rats(c);
    c.service_liveness(Duration::from_millis(2100)).await?;
    let before = c.actor_vitals().ok_or("expected vitals, absent")?.mana;
    let mut seen = Seen::start(c);
    let reply = c
        .chat(&ChatIntent::Say {
            mode: ChatSpeechMode::Say,
            text: words.clone(),
        })
        .await?;
    seen.watch(c, Duration::from_millis(1000)).await?;
    let after = c.actor_vitals().map(|v| v.mana);
    let mut cues = Vec::new();
    let success = row.refusal.is_empty();
    let mut appearance = None;
    let mut cost = 0;
    if success {
        cues.push(Cue::Text(words.clone()));
        if row.mode == "illusion" {
            cost = 100;
            cues.extend([Cue::EffectAt(at, 14), Cue::Sound(1038)]);
            appearance = Some(Look::Outfit {
                look_type: 21,
                colours: [0; 4],
                addons: 0,
            });
        } else {
            cost = 200;
            let current = rats(c);
            let (_, pos) = current
                .iter()
                .find(|(id, _)| !prior.iter().any(|(old, _)| old == id))
                .ok_or_else(|| {
                    format!("{words} expected new Rat, saw {current:?} after {prior:?}, {seen:?}")
                })?;
            cues.extend([
                Cue::EffectAt(at, 13),
                Cue::EffectAt(*pos, 11),
                Cue::Sound(1009),
            ]);
        }
    } else {
        cues.extend([Cue::Text(row.refusal.into()), Cue::EffectAt(at, 3)]);
    }
    let look = c
        .session_mut()
        .visible_appearances()
        .into_iter()
        .find(|v| v.entity.entity == own)
        .and_then(|v| v.look);
    require(
        (reply.disposition == ChatDisposition::Ok) == success
            && after.is_some()
            && before.checked_sub(cost) == after
            && (appearance.is_none() || appearance == look)
            && seen.missing(&cues).is_empty(),
        format!(
            "{words} expected {cues:?}, look {appearance:?}, mana {before}-{cost}, saw {reply:?} {look:?} {after:?} {seen:?}"
        ),
    )
}

pub(super) async fn healing_rune(
    scope: &SeamClients<'_>,
    c: &mut DevClientSession,
    items: &Items,
    row: &Case,
) -> TestResult {
    let mut other = connect_character(scope, 0xa9, 0).await?;
    let result = async {
        let pos = other.world_spatial().actor_position;
        c.service_liveness(Duration::from_millis(2200)).await?;
        let id = provisioning::item_reference(items, row.rune)?;
        let count = quantity(c, id)?;
        let mut seen = Seen::start(c);
        let reply = rune(c, id, pos, "other").await?;
        seen.watch(c, Duration::from_millis(1000)).await?;
        let cues = [
            Cue::Text(row.refusal.into()),
            Cue::EffectAt(c.world_spatial().actor_position, 3),
        ];
        let left = quantity(c, id)?;
        require(
            reply.1 != wire::UseDisposition::Committed
                && left == count
                && seen.missing(&cues).is_empty(),
            format!(
                "rune {} expected {cues:?}, {count} retained, saw {reply:?}, {left} {seen:?}",
                row.rune
            ),
        )
    }
    .await;
    harness_support::seed_logout(&mut other).await?;
    result
}

// data/items/items.xml elementalbond. All monk combat selectors read CONST_SLOT_LEFT.
pub(super) fn weapon(name: &str) -> Option<u32> {
    match name.split_once("-attack-")?.0 {
        // combat.cpp:1274 resolves CONST_ANI_WEAPONTYPE (254) before transmission.
        "shield" => Some(3412),
        "sword" => Some(3264),
        "axe" => Some(3276),
        "club" => Some(3270),
        "earth" => Some(50160),
        "energy" => Some(10391),
        "physical" => Some(10389),
        _ => None,
    }
}

pub(super) async fn equip(c: &mut DevClientSession, items: &Items, id: u32) -> TestResult {
    use oteryn_protocol_oteryn::item_view::EquipmentSlot;
    let key = provisioning::item_reference(items, id)?;
    let (result, _, _) = character_prep::equip_unless_busy(c, key).await?;
    let mut seen = Seen::default();
    let mut actual = None;
    let slot = if id == 3412 {
        EquipmentSlot::RightHand
    } else {
        EquipmentSlot::LeftHand
    };
    let state = character_prep::await_state(c, "equipped item", |client, events| {
        seen.note(&events);
        actual = client
            .inventory()?
            .equipment
            .iter()
            .find(|e| e.slot == slot)
            .map(|e| e.item.item_definition_ref);
        (actual == Some(key)).then_some(())
    })
    .await;
    require(
        state.is_ok() && result.status == CommandStatus::Accepted,
        format!("expected {id} ({key}) in {slot:?}, saw {actual:?} {result:?} {seen:?}"),
    )
}

pub(super) async fn harmony(c: &mut DevClientSession, world: &BundleWorld) -> TestResult {
    creature_sweep::leave_protection_zone(c, world).await?;
    c.service_liveness(Duration::from_millis(4200)).await?;
    let mut seen = Seen::start(c);
    let result = c
        .cast_spell(index("exori mas pug")?, SpellTarget::None, false)
        .await?;
    seen.watch(c, Duration::from_millis(500)).await?;
    let actual = c.actor_vitals().map(|v| v.harmony);
    require(
        result.disposition == SpellCastDisposition::Cast && actual == Some(1),
        format!("Flurry of Blows expected one harmony, saw {actual:?} {result:?} {seen:?}"),
    )
}

pub(super) fn wait_ms(row: &Case) -> u64 {
    match (row.mode, row.words) {
        ("remove", "uteta flam" | "uteta mort" | "uteta vis") => 30200,
        ("remove", "utori con") => 10200,
        ("unreachable", _) => 200,
        (_, "exevo tempo mas san") if row.turn != 0 => 26200,
        (_, "exori max vis") if row.turn != 0 => 30200,
        (_, "exori mas amp pug") if row.turn != 0 => 12200,
        (_, "exori gran mas pug") if row.turn != 0 => 10200,
        (_, "exevo mort ora") if row.turn != 0 => 6200,
        ("front", _) if row.turn != 0 => 8500,
        ("front", _) => 4200,
        _ => 2200,
    }
}

// Crystal data/global.lua and Position:moveUpstairs. Select a ground rope
// spot with a clear default landing so no fallback direction is ambiguous.
pub(super) async fn rope_start(scope: &SeamClients<'_>, world: &BundleWorld) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let mut spot = None;
    oteryn_world_bundle::bundle::visit(&bytes, |manifest, sector| {
        if spot.is_some() || sector.floor >= 0 {
            return Ok(());
        }
        for t in sector.tiles {
            if !t
                .items
                .iter()
                .filter(|entry| entry.depth == 0)
                .any(|entry| {
                    manifest
                        .palette
                        .get(entry.palette as usize)
                        .is_some_and(|item| {
                            item.terrain.is_some_and(|v| {
                                v.kind == oteryn_world_bundle::bundle::TerrainKind::Ground
                            }) && matches!(
                                crate::map::palette_appearance(&item.key),
                                Some(
                                    386 | 421 | 7762 | 12202 | 12936 | 14238 | 17238 | 23363 | 21965
                                        ..=21968
                                )
                            )
                        })
                })
            {
                continue;
            }
            let origin = TilePos {
                x: t.x,
                y: t.y,
                floor: sector.floor,
            };
            let Some(y) = t.y.checked_add(1) else {
                continue;
            };
            let landing = TilePos {
                x: t.x,
                y,
                floor: sector.floor + 1,
            };
            if world.enterable(origin) && world.enterable(landing) {
                spot = Some(origin);
                break;
            }
        }
        Ok(())
    })?;
    let at = spot.ok_or("expected rope spot with south landing, none found")?;
    character_prep::place_released_character(scope, 1, "A26", at, "magic rope").await?;
    character_prep::owe_town_start(scope, 1);
    Ok(())
}

pub(super) async fn friend(
    scope: &SeamClients<'_>,
    c: &mut DevClientSession,
    world: &BundleWorld,
    row: &Case,
) -> TestResult {
    let mut partner = connect_character(scope, 0xaa, 0).await?;
    let result = async {
        let to = partner.world_spatial().actor_position;
        let name = full_row_a07::own_name(&partner)?;
        if !full_row_a17::within(tile(c.world_spatial().actor_position)?, tile(to)?, 1) {
            full_row_a17::walk_beside(c, world, tile(to)?).await?;
        }
        c.service_liveness(Duration::from_millis(2100)).await?;
        let at = c.world_spatial().actor_position;
        let words = format!("{} \"{name}\"", row.words);
        let mut cues = vec![Cue::Text(words.clone()), Cue::Sound(row.sounds.parse()?)];
        if row.words == "exura sio" {
            cues.extend([Cue::EffectAt(at, 13), Cue::EffectAt(to, 15)]);
        } else {
            cues.push(Cue::EffectAt(to, 13));
        }
        let mut seen = Seen::start(c);
        let reply = c
            .chat(&ChatIntent::Say {
                mode: ChatSpeechMode::Say,
                text: words.clone(),
            })
            .await?;
        seen.watch(c, Duration::from_millis(1000)).await?;
        require(
            reply.disposition == ChatDisposition::Ok && seen.missing(&cues).is_empty(),
            format!("{words} expected {cues:?}, saw {reply:?} {seen:?}"),
        )
    }
    .await;
    harness_support::seed_logout(&mut partner).await?;
    result
}

pub(super) async fn empty_rune(
    c: &mut DevClientSession,
    world: &BundleWorld,
    items: &Items,
    row: &Case,
) -> TestResult {
    if row.mode != "field-pz" {
        creature_sweep::leave_protection_zone(c, world).await?;
    }
    let at = c.world_spatial().actor_position;
    let pos = tile(at)?;
    let pz = world
        .base()
        .tile(pos.x, pos.y, pos.floor)
        .is_some_and(|t| t.protection_zone());
    require(
        pz == (row.mode == "field-pz"),
        format!("{} unexpected zone at {pos:?}, pz={pz}", row.name),
    )?;
    let id = provisioning::item_reference(items, row.rune)?;
    let before = quantity(c, id)?;
    c.service_liveness(Duration::from_millis(2200)).await?;
    let mut seen = Seen::start(c);
    let reply = rune(c, id, at, "ground").await?;
    seen.watch(c, Duration::from_millis(900)).await?;
    let left = quantity(c, id)?;
    let cues = [Cue::Text(row.refusal.into()), Cue::EffectAt(at, 3)];
    require(
        reply.1 != wire::UseDisposition::Committed
            && left == before
            && seen.missing(&cues).is_empty(),
        format!(
            "{} expected {cues:?} and {before} charges, saw {reply:?} {left} {seen:?}",
            row.name
        ),
    )
}

// mass_spirit_mend.lua:41-47 distinguishes players, Leiden and nine named
// creatures. Check the target callback separately from the blue area effect.
pub(super) async fn encounter(
    c: &mut DevClientSession,
    world: &BundleWorld,
    items: &Items,
    row: &Case,
) -> TestResult {
    let key = row
        .mode
        .strip_prefix("spawn:")
        .ok_or("expected spawn key")?;
    let target = full_row_p05::spawn_beside(c, world, key, "A26").await?;
    let origin = c.world_spatial().actor_position;
    let at = target.position;
    let mut cues = Vec::new();
    let success = row.refusal.is_empty();
    if success {
        let effect = row
            .effects
            .strip_prefix("0,0,")
            .ok_or("missing creature effect")?
            .parse()?;
        cues.push(Cue::EffectAt(at, effect));
        if row.rune == 0 {
            cues.push(Cue::Text(row.words.into()));
        }
    } else {
        cues.extend([Cue::Text(row.refusal.into()), Cue::EffectAt(origin, 3)]);
    }
    for sound in row.sounds.split_terminator(',') {
        cues.push(Cue::Sound(sound.parse()?));
    }
    let mut seen = Seen::start(c);
    let mut stock = None;
    let accepted = if row.rune != 0 {
        let id = provisioning::item_reference(items, row.rune)?;
        stock = Some((id, quantity(c, id)?));
        let result = rune(c, id, at, "target").await?;
        result == (CommandStatus::Accepted, wire::UseDisposition::Committed)
    } else {
        use oteryn_dev_client::client_runtime::spell;
        let mut feedback = spell::SpellFeedback::default();
        let result =
            spell::cast_selected(c.session_mut(), &mut feedback, index(row.words)?, false).await?;
        if let Some(text) = feedback.text() {
            seen.answered(text);
        }
        result.disposition == SpellCastDisposition::Cast
    };
    seen.watch(c, Duration::from_millis(1200)).await?;
    let charges = if let Some((id, n)) = stock {
        Some((n, quantity(c, id)?))
    } else {
        None
    };
    let count = |pos| seen.effects.iter().filter(|e| **e == (pos, 13)).count();
    let mend = row.words != "exura mas nia"
        || (count(origin) == 2
            && count(at)
                == if key == "oteryn:creature.leiden" {
                    1
                } else {
                    2
                });
    require(
        accepted == success
            && charges.is_none_or(|(n, left)| left + 1 == n)
            && mend
            && seen.missing(&cues).is_empty(),
        format!(
            "{} expected cast={success} {cues:?}, one charge per rune and separate Mend callbacks, saw cast={accepted} stock={charges:?} {seen:?}",
            row.name
        ),
    )
}

const DIRECTIONS: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tools/qualification/cue_audit/a26_exiva.tsv"
));

// One freshly marked rat per run, before unlocking its bestiary entry.
// Crystal config.lua.dist gives it one hour, so find_fiend.lua:99-104
// does not append the under-fifteen-minutes notice.
pub(super) async fn fiend(
    c: &mut DevClientSession,
    world: &BundleWorld,
    page: usize,
) -> TestResult {
    character_prep::declare_seeded(
        "A26",
        "one fresh fiendish rat",
        "select a known direction and distance without random forge rotation",
    );
    creature_sweep::leave_protection_zone(c, world).await?;
    let record = DIRECTIONS
        .lines()
        .nth(page.checked_sub(143).ok_or("invalid fiend batch")?)
        .ok_or("missing fiend bearing")?;
    let fields: Vec<_> = record.split('\t').collect();
    let &[band, x, y, z, line] = fields.as_slice() else {
        return Err(format!("expected five fields, saw {record}").into());
    };
    let pos = c.world_spatial().actor_position;
    let at = destination_for(
        world,
        tile(pos)?,
        band.parse()?,
        (x.parse()?, y.parse()?, z.parse()?),
        true,
    )?;
    let answer = request_fixture_control(
        uuid_text(c.join_snapshot().game_session_id.as_bytes()),
        "--spawn-forge",
        format!(
            "oteryn:creature.rat {} {} {} fiendish",
            at.x, at.y, -at.floor
        ),
    )
    .await?;
    let spawned = parse_spawned_entity(&answer)?;
    let expected = format!(
        "{} Be prepared to find a creature of difficulty level \"Unknown\".",
        line.replace("<name>", "The monster")
    );
    let mut seen = Seen::start(c);
    let result = c
        .cast_spell(index("exiva moe res")?, SpellTarget::None, false)
        .await?;
    seen.watch(c, Duration::from_millis(1100)).await?;
    let cues = [
        Cue::Text("exiva moe res".into()),
        Cue::Text(expected),
        Cue::EffectAt(pos, 13),
        Cue::Sound(10),
    ];
    require(
        result.disposition == SpellCastDisposition::Cast && seen.missing(&cues).is_empty(),
        format!(
            "Find Fiend from {pos:?} to {spawned:?} at {at:?} expected {cues:?}, saw {result:?} {seen:?}"
        ),
    )
}
