//! A26. OTERYN_E2E_SPELL_BATCH=0 covers refusals and representative casts.
//! Pages 1..=108 rotate the remaining cases, with a fresh hunt per targeted cast.
//! Crystal 201189f871d23597b82caf88fd611454a2ddefb8, data/scripts/{spells,runes},
//! lib/register_spells.lua and src/creatures/combat/spells.cpp. Effect triples
//! are signed offsets from the combat target and the magic effect ID.
//! Directions 0..=3 are north, east, south, west. A dash denotes success.
#[path = "full_row_a26_more.rs"]
mod more;
use super::*;
use full_row_a17::{Steps, require};
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::{
    actor_spell::{SpellCastDisposition, SpellTarget, SpellTargetPosition},
    world_object as wire,
    world_spatial::ActorPosition,
};
use seen::{Cue, Seen};
use std::num::NonZeroU32;

const TABLE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tools/qualification/cue_audit/a26.tsv"
));
type Items = crate::content::item_ref::ItemDefinitionIndex;

fn index(words: &str) -> TestResult<NonZeroU32> {
    let book = native_spell_book()?;
    let spell = book
        .spoken(words)
        .ok_or_else(|| format!("expected {words}, absent from spell book"))?
        .spell;
    (1..=book.source_len())
        .filter_map(|i| u32::try_from(i).ok().and_then(NonZeroU32::new))
        .find(|i| book.indexed(*i).is_some_and(|entry| entry.key == spell.key))
        .ok_or_else(|| format!("expected {words}, no served index").into())
}

fn quantity(c: &DevClientSession, id: NonZeroU32) -> TestResult<u64> {
    Ok(c.inventory()
        .ok_or("expected inventory, absent")?
        .entries
        .iter()
        .filter(|e| e.item_definition_ref == id)
        .map(|e| u64::from(e.count.get()))
        .sum())
}

async fn rune(
    c: &mut DevClientSession,
    id: NonZeroU32,
    at: ActorPosition,
    mode: &str,
) -> TestResult<(CommandStatus, wire::UseDisposition)> {
    let handle = c
        .inventory()
        .and_then(|inv| inv.entries.iter().find(|e| e.item_definition_ref == id))
        .ok_or_else(|| format!("expected rune {id}, absent"))?
        .handle;
    let creature = if mode == "own" {
        let entities = c.world_entities().ok_or("expected entities, absent")?;
        Some(
            entities
                .iter()
                .find(|e| &e.entity.identity == entities.own_identity())
                .ok_or("expected self, absent")?
                .entity,
        )
    } else if matches!(mode, "target" | "other") {
        let kind = if mode == "other" {
            oteryn_dev_client::EntityKind::Player
        } else {
            oteryn_dev_client::EntityKind::Creature
        };
        Some(
            c.world_entities()
                .and_then(|all| all.iter().find(|e| e.kind == kind && e.position == at))
                .ok_or("expected rune target, absent")?
                .entity,
        )
    } else {
        None
    };
    let payload = wire::encode_item_use_intent(&wire::UseIntent {
        target: wire::UseTarget::Item(handle),
        use_with: creature,
        use_with_map_item: None,
        use_with_position: creature.is_none().then_some(SpellTargetPosition {
            x: at.x,
            y: at.y,
            floor: at.floor,
        }),
    })
    .map_err(|e| format!("rune encode {e:?}"))?;
    let reply = character_prep::use_payload_unless_busy(c, &payload).await?;
    let (payload, _) = oteryn_protocol_oteryn::refusal_detail::split_refusal_detail(&reply.payload)
        .map_err(|err| format!("expected rune {id} response, saw {err:?}"))?;
    let disposition = wire::decode_use_result(payload)
        .map_err(|err| format!("expected rune {id} disposition, saw {err:?}"))?;
    Ok((reply.status, disposition))
}

fn setup(clients: &SeamClients<'_>) -> TestResult<(&'static BundleWorld, Items)> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    native_spell_book()?;
    Ok((world, provisioning::item_index()?))
}

struct Case {
    name: &'static str,
    profile: &'static str,
    words: &'static str,
    rune: u32,
    mode: &'static str,
    turn: usize,
    effects: &'static str,
    missile: u32,
    sounds: &'static str,
    item: u32,
    count: u64,
    refusal: &'static str,
}
fn cases() -> TestResult<(usize, Vec<Case>)> {
    let table = match std::env::var("OTERYN_E2E_ROW_PART") {
        Err(std::env::VarError::NotPresent) => TABLE,
        Ok(value) if value == "0" => TABLE,
        Ok(value) if value == "1" => more::TABLE,
        other => return Err(format!("expected OTERYN_E2E_ROW_PART=0|1, saw {other:?}").into()),
    };
    let page = std::env::var("OTERYN_E2E_SPELL_BATCH")
        .unwrap_or_else(|_| "0".into())
        .parse::<usize>()?;
    let mut rows = Vec::new();
    for line in table.lines().skip(1) {
        let fields: Vec<_> = line.split('\t').collect();
        let &[
            batch,
            name,
            profile,
            words,
            rune,
            mode,
            turn,
            effects,
            missile,
            sounds,
            item,
            count,
            refusal,
        ] = fields.as_slice()
        else {
            return Err(format!("expected 13 columns, saw {line}").into());
        };
        if batch.parse::<usize>()? == page {
            rows.push(Case {
                name,
                profile,
                words,
                rune: rune.parse()?,
                mode,
                turn: turn.parse()?,
                effects,
                missile: missile.parse()?,
                sounds,
                item: item.parse()?,
                count: count.parse()?,
                refusal: if refusal == "-" { "" } else { refusal },
            });
        }
    }
    require(
        !rows.is_empty(),
        format!("expected populated page, saw {page}"),
    )?;
    rows.sort_by_key(|r| (match r.profile {
        "low" => 0,
        "free" => 1,
        "knight" => 2,
        "caster" => 3,
        "rune-druid" | "rune-sorcerer" => 4,
        "sweep-sorcerer" => 5,
        "sweep-druid" => 6,
        _ => 7,
    }, r.profile));
    Ok((page, rows))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut steps = Steps::new("A26");
    Box::pin(journey(&mut steps, clients)).await;
    steps.finish("crystal-spells-and-runes");
}
async fn journey(steps: &mut Steps, clients: &SeamClients<'_>) {
    character_prep::declare_seeded(
        "A26",
        "vocation,level,magic level,premium,runes,blank runes,partner,placement,authored creatures,weapons,fiendish rat",
        "observe player casts independently of acquisition",
    );
    let Some((world, items, (page, rows), accounts, characters)) = steps
        .check("spell-fixtures", 120, async {
            let (world, items) = setup(clients)?;
            let selected = cases()?;
            let mut slots = Vec::new();
            if selected
                .1
                .iter()
                .any(|r| matches!(r.mode, "locate" | "paired" | "other" | "friend" | "distant"))
            {
                slots.push((0, "NODE_BOOT_M11A_CLIENT_ACCOUNT"));
            }
            let (accounts, characters) = character_prep::dedicated_slots(clients, &slots).await?;
            Ok((world, items, selected, accounts, characters))
        })
        .await
    else {
        return;
    };
    let scope = SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    for group in rows.chunk_by(|a, b| a.profile == b.profile) {
        let Some(first) = group.first() else { continue };
        let account = match first.profile {
            "low" => "NODE_BOOT_S16A_ACCOUNT",
            "free" => "NODE_BOOT_C20B_ACCOUNT",
            "knight" => "NODE_BOOT_C08_ACCOUNT",
            "caster" => "NODE_BOOT_C10_ACCOUNT",
            "rune-druid" => "NODE_BOOT_C02_DRUID_ACCOUNT",
            "rune-sorcerer" => "NODE_BOOT_C02_SORCERER_ACCOUNT",
            "sweep-sorcerer" => "NODE_BOOT_C17B_ACCOUNT",
            "sweep-druid" => "NODE_BOOT_C19B_DRUID_ACCOUNT",
            "sweep-knight" => "NODE_BOOT_P02_ACCOUNT",
            "sweep-monk" => "NODE_BOOT_C12_MONK_ACCOUNT",
            "sweep-paladin" => "NODE_BOOT_C19B_PALADIN_ACCOUNT",
            _ => "NODE_BOOT_P01_ACCOUNT",
        };
        let Some((accounts, characters)) = steps
            .check(first.profile, 20, character_prep::dedicated_slots(&scope, &[(1, account)]))
            .await
        else {
            continue;
        };
        let scope = SeamClients {
            accounts: &accounts,
            characters: &characters,
            ..scope
        };
        let Some(mut c) = steps
            .check(first.profile, 75, async {
                let profile = first.profile;
                let (level, build) = match profile {
                    "low" => (7, "knight-near-level8"),
                    "free" | "caster" => (100, "sorcerer"),
                    "rune-druid" | "rune-sorcerer" => (100, profile),
                    "knight" => (100, "knight"),
                    _ => (1000, profile),
                };
                if profile != "sweep-none" {
                    character_prep::prepare_build(&scope, 1, level, build).await?;
                }
                let mut seed = connect_character(&scope, 0xa6, 1).await?;
                let mut grants = std::collections::BTreeMap::new();
                if let Some(id) = more::weapon(first.name) {
                    grants.insert(id, 1);
                }
                for row in group {
                    if row.mode == "soul" {
                        grants.insert(3147, 41);
                    }
                    if row.rune != 0 {
                        *grants.entry(row.rune).or_insert(0_u32) += 1;
                    }
                    match row.item {
                        0 | 3147 => {}
                        7367 => {
                            grants.insert(3277, 1);
                        }
                        3321 => {
                            grants.insert(3289, 1);
                        }
                        _ if row.effects == "0,0,14" => {
                            grants.insert(3147, 8);
                        }
                        _ => {}
                    }
                }
                let result: TestResult = async {
                    if matches!(profile, "sweep-druid" | "sweep-paladin") {
                        character_prep::grant_premium(&seed).await?;
                    }
                    require(
                        grants.len() <= 8 && grants.values().sum::<u32>() <= 100,
                        format!("expected at most 8 grants and 100 pieces, saw {grants:?}"),
                    )?;
                    if !grants.is_empty() {
                        character_prep::grant_items(&seed, &grants.into_iter().collect::<Vec<_>>())
                            .await?;
                    }
                    Ok(())
                }
                .await;
                harness_support::seed_logout(&mut seed).await?;
                result?;
                if first.mode == "rope" {
                    more::rope_start(&scope, world).await?;
                }
                if matches!(first.mode, "target" | "unreachable") {
                    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
                    let spawns = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?.spawns;
                    let start = character_prep::spawn_start(
                        world,
                        &spawns,
                        "oteryn:creature.magma_crawler",
                        |_| true,
                    )
                    .ok_or("expected magma crawler spawn, none reachable")?;
                    character_prep::place_released_character(
                        &scope,
                        1,
                        "A26",
                        start,
                        "spell target",
                    )
                    .await?;
                    character_prep::owe_town_start(&scope, 1);
                }
                connect_character(&scope, 0xa6, 1).await
            })
            .await
        else {
            continue;
        };
        if first.mode == "fiend" {
            steps
                .check(first.name, 45, more::fiend(&mut c, world, page))
                .await;
        } else if first.mode == "locate" {
            more::locate(steps, &scope, &mut c, world, page).await;
        } else {
            if let Some(id) = more::weapon(first.name) {
                steps
                    .check(
                        "equip-elemental-weapon",
                        25,
                        more::equip(&mut c, &items, id),
                    )
                    .await;
            }
            if first.mode == "soul" {
                more::spend(steps, &mut c, &items).await;
            }
            if let Some((words, effect)) = more::stance(first.name) {
                steps
                    .check(words, 8, more::activate(&mut c, words, effect))
                    .await;
            }
            for row in group {
                if row.name == "outburst-unlearned"
                    || row.refusal.is_empty()
                        && matches!(
                            row.words,
                            "exori mas nia" | "exori infir nia" | "exori nia" | "exori gran nia"
                        )
                {
                    steps
                        .check("build-harmony", 28, more::harmony(&mut c, world))
                        .await;
                }
                if matches!(row.mode, "illusion" | "named" | "summon") {
                    steps
                        .check(row.name, 28, async {
                            if row.mode == "summon" {
                                creature_sweep::leave_protection_zone(&mut c, world).await?;
                            }
                            more::named(&mut c, row).await
                        })
                        .await;
                    continue;
                }
                if row.mode.starts_with("spawn:") {
                    steps
                        .check(row.name, 95, more::encounter(&mut c, world, &items, row))
                        .await;
                    continue;
                }
                if row.mode == "friend" {
                    steps
                        .check(row.name, 45, more::friend(&scope, &mut c, world, row))
                        .await;
                    continue;
                }
                if row.mode == "other" {
                    steps
                        .check(
                            row.name,
                            40,
                            more::healing_rune(&scope, &mut c, &items, row),
                        )
                        .await;
                    continue;
                }
                if matches!(
                    row.mode,
                    "field-pz" | "field-empty" | "no-corpse" | "no-item"
                ) {
                    steps
                        .check(row.name, 30, more::empty_rune(&mut c, world, &items, row))
                        .await;
                    continue;
                }
                if matches!(row.mode, "paired" | "distant") {
                    steps
                        .check(
                            row.name,
                            65,
                            more::party(&scope, &mut c, world, &items, row),
                        )
                        .await;
                    continue;
                }
                if row.mode == "offline" {
                    steps
                        .check(row.name, 8, more::find(&mut c, "Absent Traveller", None))
                        .await;
                    continue;
                }
                steps
                    .check(row.name, 48, Box::pin(check(&mut c, world, &items, row)))
                    .await;
            }
        }
        steps
            .check(
                "logout",
                if matches!(first.mode, "target" | "unreachable")
                    || first.mode.starts_with("spawn:")
                    || first.mode == "fiend"
                {
                    90
                } else {
                    25
                },
                async {
                    if matches!(first.mode, "target" | "unreachable")
                        || first.mode.starts_with("spawn:")
                        || first.mode == "fiend"
                    {
                        c.session_mut().attack_target(None).await?;
                        c.service_liveness(Duration::from_secs(61)).await?;
                    }
                    harness_support::seed_logout(&mut c).await
                },
            )
            .await;
        if matches!(first.mode, "target" | "unreachable" | "rope") {
            steps
                .check(
                    "return",
                    30,
                    character_prep::restore_pending_origin(&scope, 1),
                )
                .await;
        }
    }
}

async fn check(
    c: &mut DevClientSession,
    world: &BundleWorld,
    items: &Items,
    row: &Case,
) -> TestResult {
    let dirs = [
        StepDirection::North,
        StepDirection::East,
        StepDirection::South,
        StepDirection::West,
    ];
    let dir = *dirs.get(row.turn).ok_or("expected cardinal direction")?;
    let (dx, dy) = *[(0, -1), (1, 0), (0, 1), (-1, 0)]
        .get(row.turn)
        .ok_or("invalid rotation")?;
    if matches!(
        row.mode,
        "front" | "ground" | "self" | "no-target" | "target"
    ) {
        creature_sweep::leave_protection_zone(c, world).await?;
    }
    if matches!(row.mode, "front" | "self" | "ground") {
        let from = tile(c.world_spatial().actor_position)?;
        let mut path = route(world, from, |at| {
            destination(world, at, dir).is_some_and(|to| {
                to.floor == from.floor
                    && world
                        .base()
                        .tile(to.x, to.y, to.floor)
                        .is_some_and(|t| !t.protection_zone())
            })
        })
        .ok_or_else(|| format!("expected final step {dir:?} near {from:?}, no route"))?;
        path.push(dir);
        walk(c, world, &path).await?;
    }
    c.service_liveness(Duration::from_millis(more::wait_ms(row)))
        .await?;
    let origin = c.world_spatial().actor_position;
    if matches!(row.mode, "front" | "ground" | "self") {
        use oteryn_dev_client::EntityDetail;
        let actor = full_row_a07::own_actor(c)?;
        let observed = c
            .world_entities()
            .and_then(|all| all.iter().find(|entry| entry.entity == actor))
            .and_then(|entry| match entry.detail {
                EntityDetail::Actor { direction, .. }
                | EntityDetail::ActorWithIcons { direction, .. } => {
                    Some((entry.position, direction))
                }
                _ => None,
            });
        require(
            observed == Some((origin, dir)),
            format!(
                "{} expected position {origin:?} facing {dir:?}, saw {observed:?}",
                row.name
            ),
        )?;
    }
    if row.mode == "pz" {
        let pos = tile(origin)?;
        require(
            world
                .base()
                .tile(pos.x, pos.y, pos.floor)
                .is_some_and(|t| t.protection_zone()),
            format!("expected protection zone, saw {origin:?}"),
        )?;
    }
    if row.mode == "mana" {
        let vitals = c.actor_vitals().ok_or("expected mana, absent")?;
        require(
            vitals.mana < 985,
            format!("expected mana below 985, saw {}", vitals.mana),
        )?;
    }
    let mut at = origin;
    let mut target = SpellTarget::None;
    if matches!(row.mode, "front" | "ground") && row.refusal.is_empty() {
        at.x += dx;
        at.y += dy;
        if row.mode == "ground" {
            target = SpellTarget::Position(SpellTargetPosition {
                x: at.x,
                y: at.y,
                floor: at.floor,
            });
        }
    }
    if matches!(row.mode, "target" | "unreachable") {
        let (entity, pos) = c
            .world_entities()
            .and_then(|all| {
                all.iter()
                    .filter(|e| {
                        e.kind == oteryn_dev_client::EntityKind::Creature
                            && e.position.floor == origin.floor
                            && (row.mode != "unreachable"
                                || e.position
                                    .x
                                    .abs_diff(origin.x)
                                    .max(e.position.y.abs_diff(origin.y))
                                    > 3)
                    })
                    .min_by_key(|e| {
                        e.position
                            .x
                            .abs_diff(origin.x)
                            .max(e.position.y.abs_diff(origin.y))
                    })
                    .map(|e| (e.entity, e.position))
            })
            .ok_or_else(|| format!("expected creature near {origin:?}, none visible"))?;
        at = pos;
        let distance = pos.x.abs_diff(origin.x).max(pos.y.abs_diff(origin.y));
        if row.mode == "unreachable" {
            require(
                distance > 3,
                format!("expected Curse target beyond 3 tiles, saw {distance}"),
            )?;
        } else if distance > 1 && row.rune == 0 {
            full_row_a17::walk_beside(c, world, tile(pos)?).await?;
        }
        if row.rune == 0 {
            let attack = c.session_mut().attack_target(Some(&entity)).await?;
            require(
                attack.status == CommandStatus::Accepted,
                format!("expected attack on {entity:?}, saw {attack:?}"),
            )?;
            target = SpellTarget::AttackTarget;
        }
    }
    let origin = c.world_spatial().actor_position;
    if !row.refusal.is_empty() {
        at = origin;
    }
    let product = if row.item > 0 {
        let id = provisioning::item_reference(items, row.item)?;
        Some((id, quantity(c, id)? + row.count))
    } else {
        None
    };
    let mut cues = Vec::new();
    let landing = if row.mode == "rope" {
        let dest = ActorPosition {
            x: origin.x,
            y: origin.y + 1,
            floor: origin.floor - 1,
        };
        cues.push(Cue::EffectAt(dest, 11));
        Some(dest)
    } else {
        None
    };
    // Paralyze marks both the victim and the caster.
    // desintegrate_rune.lua:24-26 reports cancellation even on a paid use.
    if row.rune == 3197 {
        cues.push(Cue::Text("Sorry, not possible.".into()));
    }
    if row.rune == 3165 {
        cues.push(Cue::EffectAt(origin, 15));
    }
    let center = if matches!(row.rune, 3177 | 3178) {
        origin
    } else {
        at
    };
    for effect in row.effects.split_whitespace() {
        let mut parts = effect.split(',');
        let x = parts.next().ok_or("missing x")?.parse::<i32>()?;
        let y = parts.next().ok_or("missing y")?.parse::<i32>()?;
        let id = parts.next().ok_or("missing effect")?.parse()?;
        cues.push(Cue::EffectAt(
            ActorPosition {
                x: center.x + x,
                y: center.y + y,
                ..center
            },
            id,
        ));
    }
    for sound in row.sounds.split_terminator(',') {
        cues.push(Cue::Sound(sound.parse()?));
    }
    if row.missile != 0 {
        cues.push(Cue::Missile(row.missile));
    }
    if row.rune == 0 && !row.refusal.is_empty() && row.refusal != "puff-only" {
        cues.push(Cue::Text(row.refusal.into()));
    } else if row.rune == 0 && row.refusal.is_empty() {
        cues.push(Cue::Text(row.words.into()));
    }
    if matches!(row.mode, "cooldown" | "group") {
        let first = c
            .cast_spell(index("utevo lux")?, SpellTarget::None, false)
            .await?;
        require(
            first.disposition == SpellCastDisposition::Cast,
            format!("expected Light before cooldown, saw {first:?}"),
        )?;
        c.service_liveness(Duration::from_millis(250)).await?;
    }
    let before = c
        .actor_vitals()
        .copied()
        .ok_or("expected caster vitals, absent")?;
    if row.mode == "soul" {
        require(
            before.soul < 5 && before.mana >= 985,
            format!("expected soul <5 and mana >=985, saw {before:?}"),
        )?;
    }
    let charge = if row.rune != 0 {
        let id = provisioning::item_reference(items, row.rune)?;
        Some((id, quantity(c, id)?))
    } else {
        None
    };
    let mut seen = Seen::start(c);
    // Oteryn server-line decision, dispatch-combat/rune_use_bridge.rs::spell_disposition.
    // Rune eligibility failures share one USE result, independent of the failed requirement.
    let expected_use = match (row.rune, row.refusal) {
        (0, _) => None,
        (_, "") => Some((CommandStatus::Accepted, wire::UseDisposition::Committed)),
        (_, "REQUIREMENT_NOT_MET") => Some((
            CommandStatus::Accepted,
            wire::UseDisposition::RequirementNotMet,
        )),
        (_, other) => {
            return Err(format!("{} expected a rune disposition, saw {other}", row.name).into());
        }
    };
    let mut observed_use = None;
    let mut paid = None;
    let accepted = if row.rune != 0 {
        let reply = rune(
            c,
            provisioning::item_reference(items, row.rune)?,
            at,
            row.mode,
        )
        .await?;
        observed_use = Some(reply);
        reply.1 == wire::UseDisposition::Committed
    } else {
        use oteryn_dev_client::client_runtime::spell;
        let mut feedback = spell::SpellFeedback::default();
        let result = if matches!(target, SpellTarget::Position(_)) {
            c.cast_spell(index(row.words)?, target, false).await?
        } else {
            spell::cast_selected(
                c.session_mut(),
                &mut feedback,
                index(row.words)?,
                target == SpellTarget::AttackTarget,
            )
            .await?
        };
        if let Some(text) = feedback.text() {
            seen.answered(text);
        }
        paid = result.actor_vitals_delta.map(|delta| delta.value);
        result.disposition == SpellCastDisposition::Cast
    };
    seen.watch(
        c,
        Duration::from_millis(if row.words == "exevo tempo mas san" {
            3500
        } else {
            1400
        }),
    )
    .await?;
    let missing = seen.missing(&cues);
    let after = paid
        .or_else(|| c.actor_vitals().copied())
        .ok_or("expected post-cast vitals, absent")?;
    let harmony = match row.words {
        "exori mas nia" | "exori infir nia" | "exori nia" | "exori gran nia"
            if row.refusal.is_empty() =>
        {
            before.harmony > 0 && after.harmony == 0
        }
        "exori mas pug" | "exori gran mas pug" | "exori mas amp pug" | "exori pug"
        | "exori infir pug" | "exori gran pug" | "exori amp pug"
            if before.harmony == 0 =>
        {
            after.harmony == 1
        }
        _ => true,
    };
    let expected_cost = match row.words {
        _ if !row.refusal.is_empty() => Some((0, 0)),
        "exura" | "utevo lux" | "exani tera" => Some((20, 0)),
        "adori gran mort" => Some((985, 5)),
        "uteta flam" | "uteta mort" | "uteta vis" => Some((400, 0)),
        _ => None,
    };
    let cost = (
        i64::from(before.mana) - i64::from(after.mana),
        i64::from(before.soul) - i64::from(after.soul),
    );
    let charges = match charge {
        Some((id, n)) => Some((
            n.checked_sub(u64::from(row.refusal.is_empty())),
            quantity(c, id)?,
        )),
        None => None,
    };
    let echo = row.words != "exevo mort ora"
        || cues.iter().all(|cue| match cue {
            Cue::EffectAt(pos, id) => {
                seen.effects.iter().filter(|e| **e == (*pos, *id)).count() == 2
            }
            _ => true,
        });
    // A shifted or over-wide wave can include all required tiles plus extra hits.
    let extra: Vec<_> = seen
        .effects
        .iter()
        .filter(|(pos, id)| {
            cues.iter()
                .any(|cue| matches!(cue,Cue::EffectAt(_,expected) if expected==id))
                && !cues.contains(&Cue::EffectAt(*pos, *id))
                && !(row.mode == "paired" && row.words == "utevo mas sio" && *id == 13)
        })
        .collect();
    let light = match row.words {
        "utevo lux" => Some((6, 215)),
        "utevo gran lux" | "utevo vis lux" => Some((8, 215)),
        _ => None,
    };
    let actual = if light.is_some() && accepted {
        let own = full_row_a07::own_actor(c)?;
        c.session_mut()
            .visible_appearances()
            .iter()
            .find(|a| a.entity.entity == own)
            .and_then(|a| a.light)
    } else {
        None
    };
    let inventory = if let Some((id, _)) = product {
        Some(quantity(c, id)?)
    } else {
        None
    };
    let count = product.map(|(_, n)| n);
    require(
        accepted == row.refusal.is_empty()
            && landing.is_none_or(|pos| pos == c.world_spatial().actor_position)
            && harmony
            && expected_use == observed_use
            && expected_cost.is_none_or(|expected| expected == cost)
            && charges.is_none_or(|(n, actual)| n == Some(actual))
            && echo
            && missing.is_empty()
            && extra.is_empty()
            && count == inventory
            && (!row.refusal.is_empty() || light == actual)
            && (row.mode != "pz" || !seen.effects.contains(&(origin, 3))),
        format!(
            "{} expected landing={landing:?} cost={expected_cost:?} cast={} use={expected_use:?} cues={cues:?} item={} count={count:?} light={light:?}, saw position={:?} vitals={before:?}->{after:?} cost={cost:?} charges(expected,seen)={charges:?} double-echo={echo} cast={accepted} use={observed_use:?} missing={missing:?} extra={extra:?} count={inventory:?} light={actual:?} {seen:?}",
            row.name,
            row.refusal.is_empty(),
            row.item,
            c.world_spatial().actor_position
        ),
    )
}
