//! A28 part 1. Stand beside an authored object before the tested input.
//! Directions use the bundle convention (surface -7).
use super::*;
use full_row_m08::Object;
use oteryn_protocol_oteryn::{
    item_look::ItemLookTarget,
    world_map::MapOrigin,
    world_object::{MapUseTarget, UseIntent, UseTarget, encode_item_use_intent},
};
use std::collections::BTreeSet;
const ROW: &str = "A28.full";
type Client = DevClientSession;
#[derive(Clone, Copy, Debug)]
struct Site {
    object: Object,
    stand: TilePos,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Case {
    Climb,
    Descend,
    Press(u16, u16),
    Ladder(bool),
    Grate,
    Rope,
    Dig(u16),
    Swamp,
    SwampCooldown,
    Sand,
    Sign,
    Level,
    Door,
    Portal,
    Chain,
    Cycle,
    Pull,
    PullItem,
    Push,
    Wall,
    WallLook,
    WallTime,
    StairWall,
    MonsterWall,
}
use Case::*;

const CASES: &[(&str, Case)] = &[
    ("parcel-climb", Climb),
    ("parcel-descent", Descend),
    ("switch-stone", Press(419, 420)),
    ("switch-wood", Press(431, 430)),
    ("switch-452", Press(452, 453)),
    ("switch-563", Press(563, 564)),
    ("switch-549", Press(549, 562)),
    ("switch-10145", Press(10145, 10146)),
    ("ladder-south", Ladder(false)),
    ("ladder-alternate", Ladder(true)),
    ("sewer-grate", Grate),
    ("rope-spot", Rope),
    ("dig-593", Dig(593)),
    ("dig-606", Dig(606)),
    ("dig-608", Dig(608)),
    ("dig-867", Dig(867)),
    ("dig-21341", Dig(21341)),
    ("swamp-find", Swamp),
    ("swamp-exhaustion", SwampCooldown),
    ("sand-puff", Sand),
    ("blank-sign", Sign),
    ("pass-level-gate", Level),
    ("occupied-door", Door),
    ("portal-effects", Portal),
    ("portal-item-chain", Chain),
    ("portal-item-cycle", Cycle),
    ("rope-player", Pull),
    ("rope-top-item", PullItem),
    ("push-partner", Push),
    ("wall-cues", Wall),
    ("wall-look", WallLook),
    ("wall-duration", WallTime),
    ("wall-stair", StairWall),
    ("wall-monster", MonsterWall),
];

pub(super) fn clear(w: &BundleWorld, p: TilePos) -> bool {
    full_row_a19::plain(w, p)
        && w.facts().house_id(p).is_none()
        && w.base()
            .tile(p.x, p.y, p.floor)
            .is_some_and(|t| t.walkable() && !t.no_logout())
}
fn above(w: &BundleWorld, p: TilePos) -> Option<TilePos> {
    [
        (0, 1),
        (0, -1),
        (1, 0),
        (-1, 0),
        (-1, 1),
        (1, 1),
        (-1, -1),
        (1, -1),
    ]
    .into_iter()
    .filter_map(|(x, y)| offset(p, x, y, 1))
    .find(|&q| clear(w, q))
}
fn dir(from: TilePos, to: TilePos) -> StepDirection {
    if from.x < to.x {
        StepDirection::East
    } else if from.x > to.x {
        StepDirection::West
    } else if from.y < to.y {
        StepDirection::South
    } else {
        StepDirection::North
    }
}
fn near(w: &BundleWorld, p: TilePos) -> Option<TilePos> {
    [(0, -1), (-1, 0), (1, 0), (0, 1)]
        .into_iter()
        .filter_map(|(dx, dy)| offset(p, dx, dy, 0))
        .find(|&s| clear(w, s))
}
fn portal_end(w: &BundleWorld, p: TilePos) -> Option<(Case, TilePos)> {
    let mut path = BTreeSet::new();
    let mut at = p;
    while let Some(next) = w.floors().teleport(at) {
        if !path.insert(at) {
            return Some((Cycle, p));
        }
        at = next;
    }
    if !clear(w, at) {
        return None;
    }
    match path.len() {
        0 => None,
        1 => Some((Portal, at)),
        _ => Some((Chain, at)),
    }
}

fn select(w: &BundleWorld, c: Case, o: Object, action: u16, blank: bool) -> Option<Site> {
    let p = o.at;
    let id = o.appearance;
    if w.facts().house_id(p).is_some() {
        return None;
    }
    let south = |z| offset(p, 0, 1, z).is_some_and(|q| clear(w, q));
    let below = || offset(p, 0, 0, -1).is_some_and(|q| clear(w, q));
    let ok = match c {
        Press(a, _) => id == a && action == 0 && clear(w, p),
        Ladder(alt) => id == 1948 && above(w, p).is_some() && south(1) != alt,
        Grate | Pull | PullItem => id == 435 && below() && south(0),
        Rope => matches!(id, 386 | 421 | 12935 | 12936) && south(1),
        Dig(a) => id == a && o.ordinal == 0 && below() && south(-1),
        Swamp | SwampCooldown => id == 17950,
        Sand => id == 231 && action == 0 && clear(w, p),
        Sign => (2012..=2017).contains(&id) && blank,
        Level => id == 1646 && (1001..=1100).contains(&action),
        Door => id == 1629 && action == 0 && offset(p, 1, 0, 0).is_some_and(|q| clear(w, q)),
        Portal | Chain | Cycle => portal_end(w, p).is_some_and(|(k, end)| {
            k == c && (c != Portal || (id == 1949 && full_row_a17::within(p, end, 4)))
        }),
        StairWall => flag(id) != 0 && !full_row_a18::protected(w, p),
        _ => false,
    };
    if !ok {
        return None;
    }
    let stand = near(w, p)?;
    if matches!(c, Pull | PullItem) && stand.y > p.y
        || c == Door && stand.x > p.x
        || c == StairWall && full_row_a18::protected(w, stand)
    {
        return None;
    }
    Some(Site { stand, object: o })
}

fn sites(w: &BundleWorld) -> TestResult<Vec<Option<Site>>> {
    let mut found = vec![None; CASES.len()];
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    oteryn_world_bundle::bundle::visit(&bytes, |manifest, sector| {
        for t in sector.tiles {
            let at = TilePos {
                x: t.x,
                y: t.y,
                floor: sector.floor,
            };
            for (i, item) in t.items.iter().filter(|i| i.depth == 0).enumerate() {
                let Some(appearance) =
                    crate::map::palette_appearance(&manifest.palette[item.palette as usize].key)
                else {
                    continue;
                };
                let Ok(ordinal) = u8::try_from(i) else {
                    continue;
                };
                if !matches!(
                    appearance,
                    231 | 386
                        | 419
                        | 421
                        | 431
                        | 435
                        | 452
                        | 549
                        | 563
                        | 593
                        | 606
                        | 608
                        | 867
                        | 1629
                        | 1646
                        | 1948
                        | 1949
                        | 2012..=2017 | 10145 | 12935 | 12936 | 17950 | 21341
                ) && flag(appearance) == 0
                    && w.floors().teleport(at).is_none()
                {
                    continue;
                }
                let obj = Object {
                    at,
                    ordinal,
                    appearance,
                };
                for (slot, &(_, c)) in found.iter_mut().zip(CASES) {
                    if slot.is_none() {
                        *slot = select(
                            w,
                            c,
                            obj,
                            item.attrs.action.unwrap_or_default(),
                            item.attrs.text.as_ref().is_none_or(|s| s.is_empty()),
                        )
                    }
                }
            }
        }
        Ok(())
    })?;
    let mut used = BTreeSet::new();
    for (slot, &(_, c)) in found.iter_mut().zip(CASES) {
        if matches!(
            c,
            Climb | Descend | Push | Wall | WallLook | WallTime | MonsterWall
        ) {
            *slot = w.base().tiles().find_map(|(floor, x, y, t)| {
                if !t.walkable() || t.no_logout() || !(-12..=-4).contains(&floor) {
                    return None;
                }
                let stand = TilePos { x, y, floor };
                let at = offset(stand, 1, 0, 0)?;
                if !clear(w, stand) {
                    return None;
                }
                let empty = |p: TilePos| w.base().tile(p.x, p.y, p.floor).is_none();
                let ok = match c {
                    Climb => {
                        floor != -8
                            && empty(offset(stand, 0, 0, 1)?)
                            && clear(w, offset(at, 0, 0, 1)?)
                    }
                    Descend => floor != -7 && empty(at) && clear(w, offset(at, 0, 0, -1)?),
                    Push => {
                        clear(w, at)
                            && clear(w, offset(at, 1, 0, 0)?)
                            && full_row_a18::protected(w, stand)
                            && full_row_a18::protected(w, at)
                            && full_row_a18::protected(w, offset(at, 1, 0, 0)?)
                    }
                    _ => clear(w, at) && !t.protection_zone() && !full_row_a18::protected(w, at),
                };
                (ok && used.insert(at)).then_some(Site {
                    stand,
                    object: Object {
                        at,
                        ordinal: 0,
                        appearance: 0,
                    },
                })
            });
        }
    }
    Ok(found)
}

pub(super) async fn run(steps: &mut Steps, clients: &SeamClients<'_>) {
    let Some((accounts, characters)) = steps
        .check(
            "players",
            45,
            character_prep::dedicated_slots(
                clients,
                &[(0, "NODE_BOOT_P01_ACCOUNT"), (1, "NODE_BOOT_P02_ACCOUNT")],
            ),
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
    let Some((world, found)) = steps
        .check("world-sites", 100, async {
            let w = read_map(clients)?.world;
            Ok((w, sites(w)?))
        })
        .await
    else {
        return;
    };
    character_prep::declare_seeded(
        ROW,
        "level 100 sorcerer, partner, rune, rope, shovel, parcels and loose items",
        "place each actor next to one independent authored test site",
    );
    steps
        .check(
            "build",
            60,
            character_prep::prepare_build(clients, 1, 100, "rune-sorcerer"),
        )
        .await;
    steps
        .check("kit", 35, async {
            let mut c = connect_world(clients, 0x2c).await?;
            let result = character_prep::grant_items(
                &c,
                &[(2920, 3), (3003, 1), (3180, 6), (3457, 1), (3503, 6)],
            )
            .await;
            let out = harness_support::seed_logout(&mut c).await;
            result.and(out)
        })
        .await;
    for (&(name, case), site) in CASES.iter().zip(found) {
        let budget = match case {
            Dig(593) => 95,
            Pull | Door | PullItem | Descend | Push | Chain => 40,
            WallTime => 50,
            _ => 20,
        };
        steps
            .check(name, budget, async {
                let site = site.ok_or_else(|| {
                    format!("{name} expected accessible {case:?}, no matching authored site")
                })?;
                exercise(clients, world, site, case)
                    .await
                    .map_err(|e| format!("{name} {site:?} expected {case:?}, saw {e}").into())
            })
            .await;
    }
    Box::pin(house(steps, clients, world)).await;
}

fn here(c: &Client) -> TestResult<TilePos> {
    tile(c.world_spatial().actor_position)
}
fn items(c: &mut Client, p: TilePos) -> TestResult<Vec<u16>> {
    let view = c
        .session_mut()
        .world_map_snapshot()
        .ok_or("expected world map, absent")?;
    let t = view
        .tiles
        .iter()
        .find(|t| tile(t.position).ok() == Some(p))
        .ok_or_else(|| format!("expected tile {p:?} in view, absent"))?;
    Ok(t.items.iter().map(|i| i.appearance_id).collect())
}
fn pose(c: &mut Client, o: Object) -> TestResult<(u64, u16)> {
    c.session_mut()
        .world_map_snapshot()
        .into_iter()
        .flat_map(|m| m.tiles)
        .filter(|t| tile(t.position).ok() == Some(o.at))
        .flat_map(|t| t.items)
        .find_map(|i| match i.origin {
            MapOrigin::BaseOrdinal {
                ordinal,
                object_revision,
            } if ordinal == o.ordinal => Some((object_revision, i.appearance_id)),
            _ => None,
        })
        .ok_or_else(|| format!("expected {o:?} in map, absent").into())
}

async fn use_at(c: &mut Client, w: &BundleWorld, o: Object, tool: u32) -> TestResult<Seen> {
    let (rev, id) = pose(c, o)?;
    require(id == o.appearance, ("expected source", o, id))?;
    let target = full_row_m08::target(w, o, rev)?;
    let (target, use_with_map_item) = if tool == 0 {
        (UseTarget::WorldObject(target), None)
    } else {
        (
            UseTarget::Item(full_row_w19b::handle(c, tool)?),
            Some(MapUseTarget::Object(target)),
        )
    };
    let payload = encode_item_use_intent(&UseIntent {
        target,
        use_with: None,
        use_with_map_item,
        use_with_position: None,
    })
    .map_err(|e| format!("expected use intent, {e:?}"))?;
    c.service_liveness(GAP).await?;
    let mut seen = Seen::start(c);
    let answer = character_prep::use_payload_unless_busy(c, &payload).await?;
    if let Ok((_, Some(detail))) =
        oteryn_protocol_oteryn::refusal_detail::split_refusal_detail(&answer.payload)
    {
        seen.answered(detail.reference_message());
    }
    seen.note(&c.take_events());
    seen.watch(c, Duration::from_millis(450)).await?;
    evidence(&format!(
        "A28 use {o:?} tool={tool} reply={:?} seen={seen:?}",
        answer.status
    ));
    Ok(seen)
}

async fn drop_one(c: &mut Client, id: u32, p: TilePos) -> TestResult {
    let h = full_row_w19b::handle(c, id)?;
    c.service_liveness(GAP).await?;
    let mut seen = Seen::start(c);
    let result = mail::post(c, h, p).await?;
    seen.note(&c.take_events());
    seen.watch(c, GAP).await?;
    require(
        result == ItemMoveOutcome::Moved,
        ("expected drop", id, p, result, seen),
    )
}

// Appearance 3503 has AppearanceFlags.height (27). Tile::hasHeight counts
// entries with this flag, independently of the elevation of each sprite.
async fn parcels(c: &mut Client, p: TilePos) -> TestResult {
    for n in 1..=3 {
        drop_one(c, 3503, p).await?;
        let shown = items(c, p)?;
        require(
            shown.iter().filter(|&&id| id == 3503).count() == n,
            ("expected parcels", n, shown),
        )?;
    }
    Ok(())
}
async fn login(clients: &SeamClients<'_>, slot: usize, p: TilePos) -> TestResult<Client> {
    character_prep::place_released_character(clients, slot, ROW, p, "world interaction").await?;
    let mut c = connect_character(clients, if slot == 1 { 0x2d } else { 0x2e }, slot).await?;
    if here(&c)? != p {
        let actual = here(&c)?;
        harness_support::seed_logout(&mut c).await?;
        return Err(format!("expected start {p:?}, saw {actual:?}").into());
    }
    Ok(c)
}
async fn exercise(clients: &SeamClients<'_>, w: &BundleWorld, s: Site, k: Case) -> TestResult {
    let p = s.object.at;
    let below = offset(p, 0, 0, -1).ok_or("expected floor below")?;
    if matches!(k, Descend | PullItem) {
        let mut c = login(clients, 1, below).await?;
        let r = if k == Descend {
            parcels(&mut c, below).await
        } else {
            async {
                drop_one(&mut c, 2920, below).await?;
                drop_one(&mut c, 3503, below).await
            }
            .await
        };
        let out = harness_support::seed_logout(&mut c).await;
        r.and(out)?;
    }
    // Once the digger drops underground the original ground is no longer in
    // their viewport. Leave the partner above to see the change and decay.
    if let Dig(id) = k {
        let observer = full_row_a19::around(p)
            .find(|&q| q != p && q != s.stand && clear(w, q))
            .ok_or("expected a second vantage point for the hole")?;
        character_prep::place_released_character(
            clients,
            0,
            ROW,
            observer,
            "observe opened ground",
        )
        .await?;
        let mut digger = login(clients, 1, s.stand).await?;
        let result = async {
            let mut witness =
                full_e2ef4::keep_alive(&mut digger, connect_character(clients, 0x2e, 0)).await?;
            let checked = async {
                let start = pose(&mut witness, s.object)?;
                require(start.1 == id, ("expected closed hole", id, start))?;
                let sent = Instant::now();
                let seen = use_at(&mut digger, w, s.object, 3457).await?;
                witness.service_liveness(GAP).await?;
                let shown = pose(&mut witness, s.object)?;
                require(
                    here(&digger)? == below && shown.1 == id + 1,
                    (
                        "expected landing and open hole",
                        below,
                        id + 1,
                        here(&digger)?,
                        shown,
                        seen,
                    ),
                )?;
                if id == 593 {
                    while sent.elapsed() < Duration::from_secs(62) {
                        witness.service_liveness(Duration::from_millis(250)).await?;
                        digger.service_liveness(Duration::from_millis(50)).await?;
                        let current = pose(&mut witness, s.object)?;
                        if current.1 == id {
                            return require(
                                sent.elapsed() >= Duration::from_secs(60),
                                (
                                    "expected 60 second decay after digging",
                                    sent.elapsed(),
                                    current,
                                ),
                            );
                        }
                    }
                    return Err(format!(
                        "expected 594 to decay to 593 after 60s, saw {:?}",
                        pose(&mut witness, s.object)?
                    )
                    .into());
                }
                Ok(())
            }
            .await;
            let out = harness_support::seed_logout(&mut witness).await;
            checked.and(out)
        }
        .await;
        let out = harness_support::seed_logout(&mut digger).await;
        return result.and(out);
    }
    let partner = match k {
        Pull => Some(below),
        Push => Some(p),
        _ => None,
    };
    if let Some(q) = partner {
        character_prep::place_released_character(clients, 0, ROW, q, "second player").await?;
    }
    let mut c = login(clients, 1, s.stand).await?;
    if k == Chain {
        let dropped = drop_one(&mut c, 2920, p).await;
        let out = harness_support::seed_logout(&mut c).await;
        dropped.and(out)?;
        drop(c);
        let (_, end) = portal_end(w, p).ok_or("expected chain end")?;
        let mut observer = login(
            clients,
            1,
            near(w, end).ok_or("expected adjacent chain end viewpoint")?,
        )
        .await?;
        let shown = items(&mut observer, end);
        harness_support::seed_logout(&mut observer).await?;
        let shown = shown?;
        return require(
            shown.contains(&2920),
            ("expected torch at final portal exit", end, shown),
        );
    }
    let result = if let Some(q) = partner {
        pair(clients, &mut c, s, k, w, q).await
    } else {
        solo(&mut c, w, s, k).await
    };
    let out = harness_support::seed_logout(&mut c).await;
    result.and(out)
}

async fn pair(
    clients: &SeamClients<'_>,
    c: &mut Client,
    s: Site,
    k: Case,
    w: &BundleWorld,
    q: TilePos,
) -> TestResult {
    let mut other = full_e2ef4::keep_alive(c, connect_character(clients, 0x2e, 0)).await?;
    let result = async {
        require(here(&other)? == q, ("expected partner", q, here(&other)?))?;
        let actor = full_row_a07::own_actor(&other)?;
        let (expected, seen) = if k == Push {
            let to = offset(q, 1, 0, 0).ok_or("expected push destination")?;
            let mut seen = Seen::start(c);
            let reply = full_row_a19::push(c, actor, to).await?;
            seen.note(&c.take_events());
            require(
                reply == full_row_a19::MOVED,
                ("expected partner push Moved", reply, &seen),
            )?;
            (to, seen)
        } else {
            let to = offset(s.object.at, 0, 1, 0).ok_or("expected rope exit")?;
            (to, use_at(c, w, s.object, 3003).await?)
        };
        other.service_liveness(Duration::from_millis(1500)).await?;
        c.service_liveness(GAP).await?;
        let observed = full_row_a18::position_of(c, actor);
        require(
            here(&other)? == expected && observed == Some(expected) && here(c)? == s.stand,
            (
                "expected partner and mover",
                expected,
                s.stand,
                here(&other)?,
                observed,
                here(c)?,
                seen,
            ),
        )
    }
    .await;
    let out = harness_support::seed_logout(&mut other).await;
    result.and(out)
}

async fn step(c: &mut Client, d: StepDirection, expected: TilePos) -> TestResult<Seen> {
    c.service_liveness(GAP).await?;
    let mut seen = Seen::start(c);
    let answer = c.step_retrying(d).await?;
    seen.note(&c.take_events());
    seen.watch(c, GAP).await?;
    require(
        answer.disposition == StepDisposition::Moved && here(c)? == expected,
        (
            "expected Moved",
            expected,
            answer.disposition,
            here(c)?,
            &seen,
        ),
    )?;
    Ok(seen)
}

async fn solo(c: &mut Client, w: &BundleWorld, s: Site, k: Case) -> TestResult {
    let o = s.object;
    let p = o.at;
    let basis = spatial_basis::current(c)?;
    let d = dir(s.stand, p);
    match k {
        Climb | Descend => {
            if k == Climb {
                parcels(c, s.stand).await?
            }
            let expected = offset(p, 0, 0, if k == Climb { 1 } else { -1 })
                .ok_or("expected height landing")?;
            step(c, d, expected).await?;
            let v = c.world_entities().ok_or("expected own actor, absent")?;
            let facing = v
                .iter()
                .find(|e| &e.entity.identity == v.own_identity())
                .and_then(|e| match e.detail {
                    EntityDetail::Actor { direction, .. }
                    | EntityDetail::ActorWithIcons { direction, .. } => Some(direction),
                    _ => None,
                });
            require(facing == Some(d), ("expected facing", d, facing))
        }
        Press(a, b) => {
            let entered = step(c, d, p).await?;
            let pressed = pose(c, o)?;
            let left = step(c, dir(p, s.stand), s.stand).await?;
            let restored = pose(c, o)?;
            require(
                pressed.1 == b && restored.1 == a,
                (
                    "expected pressed then released",
                    b,
                    a,
                    pressed,
                    restored,
                    entered,
                    left,
                ),
            )
        }
        Ladder(_) | Rope | Grate => {
            let expected = if k == Grate {
                offset(p, 0, 0, -1)
            } else {
                above(w, p)
            }
            .ok_or("expected exit")?;
            let seen = use_at(c, w, o, if k == Rope { 3003 } else { 0 }).await?;
            require(
                here(c)? == expected,
                ("expected exit", expected, here(c)?, seen),
            )
        }
        Swamp | SwampCooldown => swamp(c, w, o, k == SwampCooldown).await,
        Sand => {
            use_at(c, w, o, 3457)
                .await?
                .require(
                    c,
                    Duration::from_secs(1),
                    &[Cue::EffectAt(basis.position(p), 3)],
                )
                .await
        }
        Sign => {
            let target = full_row_m08::target(w, o, pose(c, o)?.0)?;
            let mut seen = Seen::start(c);
            let text = look_sweep::text(c, ItemLookTarget::WorldObject(target)).await?;
            seen.answered(text);
            seen.require(
                c,
                GAP,
                &[Cue::Text(
                    "You see a sign.\nNothing is written on it.".into(),
                )],
            )
            .await
        }
        Level | Door => {
            let mut seen = use_at(c, w, o, 0).await?;
            let open = if k == Level { 1647 } else { 1630 };
            let expected = if k == Level { p } else { s.stand };
            let shown = pose(c, o)?;
            require(
                here(c)? == expected
                    && shown.1 == open
                    && seen.sounds.contains(&(basis.position(p), 2674)),
                (
                    "expected open, position, sound 2674",
                    open,
                    expected,
                    shown,
                    here(c)?,
                    &seen,
                ),
            )?;
            if k == Door {
                step(c, d, p).await?;
                seen = use_at(
                    c,
                    w,
                    Object {
                        appearance: open,
                        ..o
                    },
                    0,
                )
                .await?;
                let east = offset(p, 1, 0, 0).ok_or("expected east displacement")?;
                let closed = pose(c, o)?;
                require(
                    here(c)? == east
                        && closed.1 == 1629
                        && seen.sounds.contains(&(basis.position(p), 2675)),
                    (
                        "expected east, door 1629, sound 2675",
                        east,
                        here(c)?,
                        closed,
                        seen,
                    ),
                )?;
            }
            Ok(())
        }
        Portal => {
            let (_, to) = portal_end(w, p).ok_or("expected portal destination")?;
            step(c, d, to)
                .await?
                .require(
                    c,
                    Duration::from_secs(1),
                    &[
                        Cue::EffectAt(basis.position(p), 11),
                        Cue::EffectAt(basis.position(to), 11),
                    ],
                )
                .await
        }
        Cycle => {
            let (_, to) = portal_end(w, p).ok_or("expected portal end")?;
            drop_one(c, 2920, p).await?;
            let shown = items(c, to)?;
            require(
                shown.contains(&2920),
                ("expected torch at portal end", to, shown),
            )
        }
        PullItem => {
            let seen = use_at(c, w, o, 3003).await?;
            let shown = items(c, offset(p, 0, 1, 0).ok_or("expected pull exit")?)?;
            require(
                shown.contains(&3503) && !shown.contains(&2920),
                ("expected only parcel pulled", shown, seen),
            )
        }
        Wall | WallLook | WallTime | StairWall | MonsterWall => wall(c, w, s, k).await,
        Push | Pull | Chain | Dig(_) => Err("expected separate observation session, absent".into()),
    }
}

async fn swamp(c: &mut Client, w: &BundleWorld, o: Object, cooldown: bool) -> TestResult {
    let finds = [
        (4259, "You dug up a dead snake."),
        (3028, "You dug up a small diamond."),
        (17858, "You dug up a leech."),
    ];
    let counts = |c: &Client| -> TestResult<_> {
        let bag = full_row_w19b::carried(c)?;
        Ok(finds.map(|(id, _)| bag.get(&id).copied().unwrap_or_default()))
    };
    let at = c.world_spatial().actor_position;
    let before = counts(c)?;
    let mut seen = use_at(c, w, o, 3457).await?;
    let after = counts(c)?;
    if cooldown {
        let quiet = before.iter().sum::<u64>() == 1
            && before == after
            && !seen.effects.contains(&(at, 9))
            && !seen
                .texts
                .iter()
                .any(|(_, text)| finds.iter().any(|(_, msg)| text == msg));
        return require(
            quiet,
            (
                "expected exhausted swamp, unchanged finds and no reward cues",
                before,
                after,
                seen,
            ),
        );
    }
    let i = (0..3)
        .find(|&i| {
            let mut wanted = before;
            wanted[i] += 1;
            wanted == after
        })
        .ok_or_else(|| {
            format!("expected one of {finds:?}, saw {before:?} -> {after:?}, {seen:?}")
        })?;
    seen.require(
        c,
        Duration::from_secs(1),
        &[
            Cue::TextAs("advance".into(), finds[i].1.into()),
            Cue::EffectAt(at, 9),
        ],
    )
    .await
}

// node_boot/stage_scenarios.sh selects the no-PvP world for A28.
// Crystal magic_wall.lua selects ITEM_MAGICWALL_SAFE on Optional PvP.
async fn wall(c: &mut Client, w: &BundleWorld, s: Site, k: Case) -> TestResult {
    use oteryn_protocol_oteryn::actor_spell::SpellTargetPosition;
    let p = s.object.at;
    let basis = spatial_basis::current(c)?;
    let target = basis.position(p);
    let source = basis.position(s.stand);
    c.service_liveness(Duration::from_millis(2100)).await?;
    let monster = if k == MonsterWall {
        Some(full_row_a18::place(c, "oteryn:creature.rat", p).await?)
    } else {
        None
    };
    let intent = UseIntent {
        target: UseTarget::Item(full_row_w19b::handle(c, 3180)?),
        use_with: None,
        use_with_map_item: None,
        use_with_position: Some(SpellTargetPosition {
            x: target.x,
            y: target.y,
            floor: target.floor,
        }),
    };
    let payload =
        encode_item_use_intent(&intent).map_err(|e| format!("expected rune intent, {e:?}"))?;
    c.service_liveness(GAP).await?;
    if let Some(id) = monster {
        let actual = full_row_a18::position_of(c, id);
        require(actual == Some(p), ("expected monster at", p, actual))?;
    }
    if k == StairWall {
        require(w.floors().contains(p), ("expected floor change tile", p))?;
    }
    let before = items(c, p)?;
    require(
        !before.iter().any(|id| matches!(*id, 2128 | 10181)),
        ("expected clear wall target", p, &before),
    )?;
    let mut seen = Seen::start(c);
    let started = Instant::now();
    let response = character_prep::use_payload_unless_busy(c, &payload).await?;
    seen.note(&c.take_events());
    seen.watch(c, Duration::from_millis(700)).await?;
    let after = items(c, p)?;
    if k == MonsterWall {
        if let Ok((_, Some(detail))) =
            oteryn_protocol_oteryn::refusal_detail::split_refusal_detail(&response.payload)
        {
            seen.answered(detail.reference_message());
        }
        let cues = [
            Cue::Text("There is not enough room.".into()),
            Cue::EffectAt(source, 3),
        ];
        return require(
            before == after && seen.missing(&cues).is_empty(),
            (
                "expected monster refusal, no wall",
                cues,
                before,
                after,
                seen,
            ),
        );
    }
    if k == WallLook {
        let origin = c
            .session_mut()
            .world_map_snapshot()
            .into_iter()
            .flat_map(|m| m.tiles)
            .filter(|t| tile(t.position).ok() == Some(p))
            .flat_map(|t| t.items)
            .find(|i| i.appearance_id == 10181)
            .map(|i| i.origin);
        let look = match origin {
            Some(MapOrigin::Handle(h)) => ItemLookTarget::Item(h),
            Some(MapOrigin::BaseOrdinal {
                ordinal,
                object_revision,
            }) => ItemLookTarget::WorldObject(full_row_m08::target(
                w,
                Object {
                    at: p,
                    ordinal,
                    appearance: 10181,
                },
                object_revision,
            )?),
            _ => {
                return Err(format!(
                    "expected visible magic wall 10181 for LOOK, saw {after:?} {origin:?}"
                )
                .into());
            }
        };
        let expected = format!("You see a magic wall.\nCasted by: {}", player_name(c)?);
        let actual = look_sweep::text(c, look).await?;
        return require(actual == expected, ("expected wall LOOK", expected, actual));
    }
    if k == WallTime {
        require(after.contains(&10181), ("expected magic wall 10181", after))?;
        loop {
            let present = items(c, p)?.contains(&10181);
            let elapsed = started.elapsed();
            if !present || elapsed > Duration::from_secs(24) {
                return require(
                    !present
                        && elapsed >= Duration::from_secs(16)
                        && elapsed <= Duration::from_secs(24),
                    (
                        "expected wall expiry 16..24s measured every 50ms",
                        elapsed,
                        present,
                    ),
                );
            }
            c.service_liveness(Duration::from_millis(50)).await?;
        }
    }
    if k == StairWall {
        return require(
            after == before && seen.missiles.contains(&(source, target, 5)),
            (
                "expected energy missile and unchanged tile",
                source,
                target,
                before,
                after,
                response.status,
                seen,
            ),
        );
    }
    let cues = [Cue::Missile(5), Cue::Sound(10), Cue::Sound(1086)];
    let missing = seen.missing(&cues);
    require(
        after.contains(&10181)
            && seen.missiles.contains(&(source, target, 5))
            && missing.is_empty(),
        (
            "expected Optional PvP wall 10181, energy 5, sounds 10 and 1086",
            source,
            target,
            after,
            response.status,
            &seen,
            missing,
        ),
    )
}

use full_row_a10::accepted;
use full_row_g01::HOUSE;

async fn guests(c: &mut Client, world: [u8; 16], members: Vec<[u8; 16]>) -> TestResult {
    use oteryn_dev_client::client_runtime::house::{self as ui, Action};
    use oteryn_protocol_oteryn::house as wire;
    let house = full_row_g01::authored_house()?;
    let town = house["town"]["key"]
        .as_str()
        .ok_or("expected authored town")?;
    let query = wire::encode_house_acl_read_query(
        world,
        town,
        &wire::HouseAclRead {
            house: HOUSE.into(),
            selector: wire::HouseAclSelector::Guest,
        },
    )
    .map_err(|e| format!("guest query {e:?}"))?;
    let read = accepted(
        c,
        wire::CAPABILITY_HOUSE_V1,
        wire::COMMAND_TYPE_HOUSE_QUERY,
        &query,
    )
    .await?;
    let before = wire::decode_house_acl_snapshot(&read)
        .map_err(|e| format!("expected guest list, {e:?}"))?;
    let change = ui::mutation(
        world,
        HOUSE,
        before.revision,
        &Action::Guests(members.clone()),
    )?;
    let bytes = accepted(c, change.capability, change.kind, &change.payload).await?;
    let (status, revision) = ui::result(&bytes)?;
    let read = accepted(
        c,
        wire::CAPABILITY_HOUSE_V1,
        wire::COMMAND_TYPE_HOUSE_QUERY,
        &query,
    )
    .await?;
    let after = wire::decode_house_acl_snapshot(&read)
        .map_err(|e| format!("expected saved guest list, {e:?}"))?;
    require(
        status == wire::HouseDisposition::Ok as u64
            && revision > before.revision
            && after.revision == revision
            && after.members == members,
        ("expected guest list", members, status, revision, after),
    )
}

async fn house(steps: &mut Steps, clients: &SeamClients<'_>, w: &BundleWorld) {
    character_prep::declare_seeded(
        ROW,
        "Upper Swamp Lane 4 ownership, free guest then Premium for both",
        "save an invitation, use the pillow and revoke while inside",
    );
    let Some((accounts, characters)) = steps
        .check("house-ownership", 45, async {
            // The node grants Premium to its approved fixture accounts only; no other row gives
            // it to the guest's account, which starts free here.
            let account = required("NODE_BOOT_C19B_PALADIN_ACCOUNT")?;
            let owner = full_row_g01::fixture_character(clients, &account).await?;
            let guest =
                character_prep::dedicated_character(clients, "NODE_BOOT_G23_ACCOUNT").await?;
            let (mut accounts, mut characters) = guest.replace_slot(clients, 1)?;
            accounts[0] = account;
            characters[0] = owner;
            let scope = SeamClients {
                accounts: &accounts,
                characters: &characters,
                ..*clients
            };
            full_row_g01::prepare_owned_house(&scope).await?;
            full_row_g07::assign_fixture_scope(&scope).await?;
            Ok((accounts, characters))
        })
        .await
    else {
        return;
    };
    let scope = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let Some(mut owner) = steps
        .check("house-owner", 25, connect_character(scope, 0x31, 0))
        .await
    else {
        return;
    };
    steps
        .check(
            "save-invitation",
            12,
            guests(&mut owner, scope.world, vec![characters[1]]),
        )
        .await;
    let entry = TilePos {
        x: 32360,
        y: 32252,
        floor: -7,
    };
    if let Some(mut visitor) = steps
        .check(
            "visit",
            35,
            full_e2ef4::keep_alive(&mut owner, login(scope, 1, entry)),
        )
        .await
    {
        steps
            .check(
                "enter-invited",
                20,
                full_e2ef4::keep_alive(&mut owner, full_row_g07::enter_house(&mut visitor, scope)),
            )
            .await;
        steps
            .check(
                "free-pillow",
                30,
                full_e2ef4::keep_alive(&mut owner, async {
                    let pillow = bed(&mut visitor, w).await?;
                    let mut seen = use_at(&mut visitor, w, pillow, 0).await?;
                    seen.require(
                        &mut visitor,
                        Duration::from_secs(1),
                        &[Cue::Text("You need a premium account.".into())],
                    )
                    .await
                }),
            )
            .await;
        steps
            .check("revoke-inside", 20, async {
                let old = here(&visitor)?;
                require(
                    w.facts().house_id(old).is_some(),
                    ("expected guest inside before removal", old),
                )?;
                let basis = spatial_basis::current(&mut visitor)?;
                let mut seen = Seen::start(&mut visitor);
                guests(&mut owner, scope.world, Vec::new()).await?;
                seen.watch(&mut visitor, Duration::from_secs(2)).await?;
                let cues = [
                    Cue::EffectAt(basis.position(old), 3),
                    Cue::EffectAt(basis.position(entry), 11),
                ];
                require(
                    here(&visitor)? == entry && seen.missing(&cues).is_empty(),
                    (
                        "expected immediate ejection",
                        entry,
                        cues,
                        here(&visitor)?,
                        seen,
                    ),
                )
            })
            .await;
        steps
            .check(
                "visitor-out",
                12,
                harness_support::seed_logout(&mut visitor),
            )
            .await;
    }
    steps
        .check(
            "guest-premium",
            20,
            full_e2ef4::keep_alive(&mut owner, async {
                let mut v = connect_world(scope, 0x32).await?;
                let granted = character_prep::grant_premium(&v).await;
                let out = harness_support::seed_logout(&mut v).await;
                granted.and(out)
            }),
        )
        .await;
    steps
        .check("owner-premium", 8, character_prep::grant_premium(&owner))
        .await;
    steps
        .check(
            "invite-again",
            10,
            guests(&mut owner, scope.world, vec![characters[1]]),
        )
        .await;
    steps
        .check("owner-out", 12, harness_support::seed_logout(&mut owner))
        .await;
    drop(owner);
    let slept = steps
        .check("premium-pillow", 50, async {
            let mut v = login(scope, 1, entry).await?;
            let result = sleep_guest(&mut v, w, scope).await;
            if result.is_err() {
                harness_support::seed_logout(&mut v).await?;
            }
            result
        })
        .await;
    steps
        .check("wake-guest", 45, async {
            let pillow = slept.ok_or("expected sleeping guest, pillow use failed")?;
            let mut owner = login(scope, 0, entry).await?;
            let result = async {
                full_row_g07::enter_house(&mut owner, scope).await?;
                let from = here(&owner)?;
                let house = w
                    .facts()
                    .house_id(from)
                    .ok_or("owner expected in house, outside")?;
                let path = route_avoiding(
                    w,
                    from,
                    |p| full_row_a17::within(p, pillow.at, 1),
                    |p| w.facts().house_id(p) == Some(house),
                )
                .ok_or("expected route to sleeping guest, absent")?;
                walk(&mut owner, w, &path).await?;
                let occupied = pose(&mut owner, pillow)?.1;
                require(
                    occupied != pillow.appearance,
                    ("expected occupied pillow", pillow, occupied),
                )?;
                let at = owner.world_spatial().actor_position;
                let seen = use_at(
                    &mut owner,
                    w,
                    Object {
                        appearance: occupied,
                        ..pillow
                    },
                    0,
                )
                .await?;
                let restored = pose(&mut owner, pillow)?.1;
                require(
                    restored == pillow.appearance && seen.effects.contains(&(at, 3)),
                    ("expected free pillow and puff", pillow, at, restored, seen),
                )
            }
            .await;
            let out = harness_support::seed_logout(&mut owner).await;
            result.and(out)
        })
        .await;
}

async fn bed(c: &mut Client, w: &BundleWorld) -> TestResult<Object> {
    use crate::map::view::MapFacts;
    use oteryn_protocol_oteryn::world_map::MapDefinition;
    let start = here(c)?;
    let house = w
        .facts()
        .house_id(start)
        .ok_or("expected guest inside house, outside")?;
    let index = provisioning::item_index()?;
    let mut heads = BTreeMap::new();
    for p in w.facts().house_tiles(house) {
        let Some(t) = w.base().tile(p.x, p.y, p.floor) else {
            continue;
        };
        for (i, (&id, _)) in t
            .ids()
            .iter()
            .zip(t.depths())
            .filter(|&(_, d)| *d == 0)
            .enumerate()
        {
            let Ok(ordinal) = u8::try_from(i) else {
                continue;
            };
            if let Some(entry) = w.facts().base_entry(p, ordinal, id)
                && let MapDefinition::Item(reference) = entry.definition
                && let Some((key, _)) = index.definition_at(reference)
                && let Some(appearance) = crate::map::palette_appearance(key)
                && let Some((blanket, dx, dy)) = partner(appearance)
                && let Some(other) = offset(p, dx, dy, 0)
                && w.facts().house_id(other) == Some(house)
            {
                heads.insert(
                    p,
                    (
                        Object {
                            at: p,
                            ordinal,
                            appearance,
                        },
                        other,
                        blanket,
                    ),
                );
            }
        }
    }
    let adjacent = |at: TilePos| {
        heads
            .values()
            .find(|(o, _, _)| {
                o.at.floor == at.floor
                    && u32::from(o.at.x.abs_diff(at.x)) + u32::from(o.at.y.abs_diff(at.y)) == 1
            })
            .copied()
    };
    let path = route_avoiding(
        w,
        start,
        |p| adjacent(p).is_some(),
        |p| w.facts().house_id(p) == Some(house),
    )
    .ok_or("expected reachable pillow, none")?;
    walk(c, w, &path).await?;
    let (pillow, other, blanket) =
        adjacent(here(c)?).ok_or("expected pillow beside guest, absent")?;
    let shown = items(c, other)?;
    require(
        shown.contains(&blanket),
        ("expected blanket", other, blanket, shown),
    )?;
    Ok(pillow)
}

// Crystal data/items/items.xml bedpart=pillow, bedpartof, partnerdirection.
fn partner(id: u16) -> Option<(u16, i16, i16)> {
    match id {
        694 => Some((695, 0, 1)),
        696 => Some((697, 1, 0)),
        698 => Some((699, 0, 1)),
        700 => Some((701, 1, 0)),
        702 => Some((703, 0, 1)),
        704 => Some((705, 1, 0)),
        706 => Some((707, 0, 1)),
        708 => Some((709, 1, 0)),
        710 => Some((711, 0, 1)),
        712 => Some((713, 1, 0)),
        714 => Some((715, 0, 1)),
        716 => Some((717, 1, 0)),
        718 => Some((719, 0, 1)),
        720 => Some((721, 1, 0)),
        722 => Some((723, 0, 1)),
        724 => Some((725, 1, 0)),
        726 => Some((731, 0, 1)),
        732 => Some((733, 1, 0)),
        734 => Some((735, 0, 1)),
        736 => Some((737, 1, 0)),
        738 => Some((739, 0, 1)),
        740 => Some((741, 1, 0)),
        742 => Some((743, 0, 1)),
        744 => Some((745, 1, 0)),
        764 => Some((765, 0, 1)),
        766 => Some((767, 1, 0)),
        2487 => Some((2488, 0, 1)),
        2489 => Some((2490, 1, 0)),
        2491 => Some((2492, 0, 1)),
        2493 => Some((2494, 1, 0)),
        2495 => Some((2496, 0, 1)),
        2497 => Some((2498, 1, 0)),
        2499 => Some((2500, 0, 1)),
        2501 => Some((2502, 1, 0)),
        2503 => Some((2504, 0, 1)),
        2505 => Some((2506, 1, 0)),
        2507 => Some((2508, 0, 1)),
        2509 => Some((2510, 1, 0)),
        5495 => Some((5496, 0, 1)),
        5497 => Some((5498, 1, 0)),
        5499 => Some((5500, 1, 0)),
        5501 => Some((5502, 0, 1)),
        15506 => Some((15507, 0, 1)),
        15508 => Some((15509, 1, 0)),
        15510 => Some((15511, 0, 1)),
        15512 => Some((15513, 1, 0)),
        15514 => Some((15515, 0, 1)),
        15516 => Some((15517, 1, 0)),
        17917 => Some((17918, 0, 1)),
        17919 => Some((17920, 1, 0)),
        17921 => Some((17922, 0, 1)),
        17923 => Some((17924, 1, 0)),
        17925 => Some((17926, 0, 1)),
        17927 => Some((17928, 1, 0)),
        26088 => Some((26089, 0, 1)),
        26090 => Some((26091, 1, 0)),
        26092 => Some((26093, 0, 1)),
        26094 => Some((26095, 1, 0)),
        26096 => Some((26097, 0, 1)),
        26098 => Some((26099, 1, 0)),
        32473 => Some((32482, 0, 1)),
        32474 => Some((32483, 0, 1)),
        32475 => Some((32484, 0, 1)),
        32476 => Some((32485, 0, 1)),
        32477 => Some((32486, 0, 1)),
        32478 => Some((32487, 0, 1)),
        32479 => Some((32488, 0, 1)),
        32480 => Some((32489, 0, 1)),
        32481 => Some((32490, 0, 1)),
        32491 => Some((32500, 1, 0)),
        32492 => Some((32501, 1, 0)),
        32493 => Some((32502, 1, 0)),
        32494 => Some((32503, 1, 0)),
        32495 => Some((32504, 1, 0)),
        32496 => Some((32505, 1, 0)),
        32497 => Some((32506, 1, 0)),
        32498 => Some((32507, 1, 0)),
        32499 => Some((32508, 1, 0)),
        32509 => Some((32527, 0, 1)),
        32510 => Some((32528, 0, 1)),
        32511 => Some((32529, 0, 1)),
        32512 => Some((32530, 0, 1)),
        32513 => Some((32531, 0, 1)),
        32514 => Some((32532, 0, 1)),
        32515 => Some((32533, 0, 1)),
        32516 => Some((32534, 0, 1)),
        32517 => Some((32535, 0, 1)),
        32518 => Some((32527, 0, 1)),
        32519 => Some((32528, 0, 1)),
        32520 => Some((32529, 0, 1)),
        32521 => Some((32530, 0, 1)),
        32522 => Some((32531, 0, 1)),
        32523 => Some((32532, 0, 1)),
        32524 => Some((32533, 0, 1)),
        32525 => Some((32534, 0, 1)),
        32526 => Some((32535, 0, 1)),
        32536 => Some((33458, 1, 0)),
        32541 => Some((33459, 1, 0)),
        32542 => Some((33460, 1, 0)),
        32543 => Some((33461, 1, 0)),
        32544 => Some((33462, 1, 0)),
        32545 => Some((33463, 1, 0)),
        32546 => Some((33464, 1, 0)),
        32547 => Some((33465, 1, 0)),
        32548 => Some((33466, 1, 0)),
        32549 => Some((33458, 1, 0)),
        32550 => Some((33459, 1, 0)),
        32551 => Some((33460, 1, 0)),
        32552 => Some((33461, 1, 0)),
        32553 => Some((33462, 1, 0)),
        32554 => Some((33463, 1, 0)),
        32555 => Some((33464, 1, 0)),
        32556 => Some((33465, 1, 0)),
        32557 => Some((33466, 1, 0)),
        32795 => Some((32796, 0, 1)),
        32797 => Some((32798, 1, 0)),
        34312 => Some((34313, 0, 1)),
        34314 => Some((34315, 1, 0)),
        34316 => Some((34317, 0, 1)),
        34318 => Some((34319, 1, 0)),
        34320 => Some((34321, 0, 1)),
        34322 => Some((34323, 1, 0)),
        35189 => Some((35190, 0, 1)),
        35191 => Some((35192, 1, 0)),
        35193 => Some((35203, 0, 1)),
        35204 => Some((35205, 1, 0)),
        35206 => Some((35207, 0, 1)),
        35208 => Some((35209, 1, 0)),
        35851 => Some((35852, 0, 1)),
        35853 => Some((35854, 1, 0)),
        35855 => Some((35856, 0, 1)),
        35857 => Some((35858, 1, 0)),
        35859 => Some((35860, 0, 1)),
        35861 => Some((35862, 1, 0)),
        35863 => Some((35864, 0, 1)),
        35865 => Some((35866, 1, 0)),
        35867 => Some((35868, 0, 1)),
        35869 => Some((35870, 1, 0)),
        35871 => Some((35872, 0, 1)),
        35873 => Some((35874, 1, 0)),
        35875 => Some((35876, 0, 1)),
        35877 => Some((35878, 1, 0)),
        35879 => Some((35880, 0, 1)),
        35881 => Some((35882, 1, 0)),
        35883 => Some((35884, 0, 1)),
        35885 => Some((35886, 1, 0)),
        35928 => Some((35929, 0, 1)),
        35930 => Some((35931, 1, 0)),
        35932 => Some((35933, 0, 1)),
        35934 => Some((35935, 1, 0)),
        35936 => Some((35937, 0, 1)),
        35938 => Some((35939, 1, 0)),
        37023 => Some((37024, 0, 1)),
        37025 => Some((37026, 1, 0)),
        37027 => Some((37028, 0, 1)),
        37029 => Some((37030, 1, 0)),
        37031 => Some((37032, 0, 1)),
        37033 => Some((37034, 1, 0)),
        37193 => Some((37194, 0, 1)),
        37195 => Some((37196, 1, 0)),
        37197 => Some((37198, 0, 1)),
        37199 => Some((37200, 1, 0)),
        37201 => Some((37202, 0, 1)),
        37203 => Some((37204, 1, 0)),
        37786 => Some((37787, 0, 1)),
        37788 => Some((37789, 1, 0)),
        37790 => Some((37791, 0, 1)),
        37792 => Some((37797, 1, 0)),
        37793 => Some((37793, 0, 1)),
        37795 => Some((37796, 1, 0)),
        39429 => Some((39430, 0, 1)),
        39431 => Some((39432, 1, 0)),
        39433 => Some((39434, 0, 1)),
        39435 => Some((39436, 1, 0)),
        39437 => Some((39438, 0, 1)),
        39439 => Some((39440, 1, 0)),
        39781 => Some((39782, 0, 1)),
        39784 => Some((39783, 1, 0)),
        39785 => Some((39786, 0, 1)),
        39788 => Some((39789, 0, 1)),
        39791 => Some((39787, 1, 0)),
        39792 => Some((39790, 1, 0)),
        42279 => Some((42280, 0, 1)),
        42281 => Some((42282, 1, 0)),
        42283 => Some((42284, 0, 1)),
        42285 => Some((42286, 1, 0)),
        42287 => Some((42288, 0, 1)),
        42289 => Some((42290, 1, 0)),
        42351 => Some((42352, 0, 1)),
        42353 => Some((42354, 1, 0)),
        42355 => Some((42356, 0, 1)),
        42357 => Some((42358, 1, 0)),
        42359 => Some((42360, 0, 1)),
        42361 => Some((42362, 1, 0)),
        48441 => Some((48442, 0, 1)),
        48443 => Some((48444, 1, 0)),
        48449 => Some((48450, 0, 1)),
        48451 => Some((48452, 1, 0)),
        50213 => Some((50214, 0, 1)),
        50215 => Some((50216, 1, 0)),
        51208 => Some((51209, 0, 1)),
        51210 => Some((51211, 1, 0)),
        51212 => Some((51213, 0, 1)),
        51214 => Some((51215, 1, 0)),
        51216 => Some((51217, 0, 1)),
        51218 => Some((51219, 1, 0)),
        _ => None,
    }
}

async fn sleep_guest(
    c: &mut Client,
    w: &BundleWorld,
    scope: &SeamClients<'_>,
) -> TestResult<Object> {
    use oteryn_protocol_oteryn::server_modal as modal;
    full_row_g07::enter_house(c, scope).await?;
    let pillow = bed(c, w).await?;
    let cap = modal::CAPABILITY_SERVER_MODAL_V1;
    let query = modal::COMMAND_TYPE_SERVER_MODAL_QUERY;
    let opt = accepted(c, cap, query, modal::QUERY_WITH_TERMINAL_REPLY).await?;
    require(
        modal::Reply::decode(&opt) == Ok(modal::Reply::None),
        ("expected no pending dialog", opt),
    )?;
    let seen = use_at(c, w, pillow, 0).await?;
    let bytes = accepted(c, cap, query, &[]).await?;
    let Ok(modal::Reply::Dialog(dialog)) = modal::Reply::decode(&bytes) else {
        return Err(format!("expected Choose a Skill, saw {bytes:?} {seen:?}").into());
    };
    let choice = dialog
        .choices
        .iter()
        .find(|(_, label)| label == "Magic Level and Shielding")
        .map(|(id, _)| *id);
    require(
        dialog.title == "Choose a Skill"
            && dialog.message == "Please choose a skill:"
            && dialog.buttons.contains(&(1, "Okay".into()))
            && choice.is_some(),
        (
            "expected Choose a Skill with Okay and Magic Level and Shielding",
            &dialog,
            seen,
        ),
    )?;
    let answer = modal::Answer {
        dialog_id: dialog.id,
        button_id: 1,
        choice_id: choice,
    };
    let bytes = accepted(
        c,
        cap,
        modal::COMMAND_TYPE_SERVER_MODAL_ANSWER,
        &answer.encode()?,
    )
    .await?;
    let reply = modal::Reply::decode(&bytes);
    require(
        reply == Ok(modal::Reply::AnsweredAndLoggedOut(answer)),
        ("expected logout on sleep", reply),
    )?;
    Ok(pillow)
}
