//! A34. Two players act at the same moment. Crystal 201189f8 handles packets
//! one after another, so one request wins and the other meets the new state.
//! Either player may win; each race runs with both players sending first.
use super::*;
use character_prep as prep;
use full_e2ef4::keep_alive;
use full_row_a07::{own_actor, own_name};
use full_row_a17::{Steps, require, within};
use full_row_m08::Object;
use full_row_w19b::{await_carried, carried, changed, handle};
use oteryn_dev_client::{
    DevClientSession as Client, EntityKind, EntityRef,
    client_runtime::{
        inventory::{self, MoveRequest, MoveResponse},
        player_trade::{self as trade_runtime, PlayerTradeCommand},
    },
};
use oteryn_protocol_oteryn::{
    CommandStatus,
    item_view::{ItemHandle, ItemMoveDestination as To, ItemMoveOutcome},
    party::{PartyDisposition, PartyIntent},
    player_trade::{self as trade, ResultCode},
    refusal_detail::split_refusal_detail,
    world_map::MapOrigin,
    world_object::{
        UseDisposition, UseIntent, UseTarget, WorldObjectTarget, encode_item_use_intent,
    },
};
use seen::{Cue, Seen};
use std::collections::BTreeSet;
use tokio::time::Instant;

#[path = "full_row_a35.rs"]
mod a35;
#[path = "full_row_a35_more.rs"]
mod a35_fields;
#[path = "full_row_a34_pvp.rs"]
mod pvp;
#[path = "full_row_a34_more.rs"]
mod setup;
#[path = "full_row_a34_social.rs"]
mod social;

const ROW: &str = "A34.full";
const SETTLE: Duration = Duration::from_millis(450);
/// The stack and the single thing of the floor races.
const MUSHROOM: u32 = 3723;
const SHOVEL: u32 = 3457;

/// The separate row A35 uses the two-player scene of this file.
pub(super) async fn run_a35(clients: &SeamClients<'_>) {
    let mut steps = Steps::new("A35");
    let part = std::env::var("OTERYN_E2E_ROW_PART").ok();
    if matches!(part.as_deref(), None | Some("0")) {
        Box::pin(a35::run(&mut steps, clients)).await;
    }
    if matches!(part.as_deref(), None | Some("1")) {
        Box::pin(a35_fields::run(&mut steps, clients)).await;
    }
    if !matches!(part.as_deref(), None | Some("0" | "1")) {
        steps
            .check("part", 1, async {
                require(false, ("OTERYN_E2E_ROW_PART expected 0 or 1, saw", part))
            })
            .await;
    }
    steps.finish("a35");
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut steps = Steps::new("A34");
    match std::env::var("OTERYN_E2E_ROW_PART").as_deref() {
        Err(std::env::VarError::NotPresent) | Ok("0") => {
            Box::pin(races(&mut steps, clients)).await;
        }
        Ok("1") => Box::pin(setup::run(&mut steps, clients)).await,
        Ok("2") => Box::pin(social::run(&mut steps, clients)).await,
        Ok("3") => Box::pin(pvp::run(&mut steps, clients)).await,
        value => {
            steps
                .check("part", 1, async {
                    require(false, ("OTERYN_E2E_ROW_PART expected 0 to 3, saw", value))
                })
                .await;
        }
    }
    steps.finish("a34");
}

struct Pair {
    a: Client,
    b: Client,
}

fn open(w: &BundleWorld, p: TilePos) -> bool {
    full_row_a19::plain(w, p)
        && w.facts().house_id(p).is_none()
        && w.base()
            .tile(p.x, p.y, p.floor)
            .is_some_and(|t| t.walkable() && !t.no_logout())
}

fn here(c: &Client) -> TestResult<TilePos> {
    tile(c.world_spatial().actor_position)
}

fn beside(p: TilePos, dx: i16) -> TestResult<TilePos> {
    town_actions::offset(p, dx, 0).ok_or_else(|| format!("no tile {dx} beside {p:?}").into())
}

/// An open tile near the temple with an open tile west and east of it.
fn square(w: &BundleWorld, temple: TilePos, protected: bool) -> TestResult<TilePos> {
    full_row_a18::reachable(w, temple)
        .into_iter()
        .find(|&p| {
            [-1, 0, 1].into_iter().all(|dx| {
                town_actions::offset(p, dx, 0)
                    .is_some_and(|q| open(w, q) && full_row_a18::protected(w, q) == protected)
            })
        })
        .ok_or_else(|| {
            format!("expected three open tiles near {temple:?}, protection {protected}").into()
        })
}

/// Two fresh characters of level 100 with the carried goods of `items`.
async fn kit(clients: &SeamClients<'_>, slot: usize, items: &[(u32, u32)]) -> TestResult {
    let mut c = connect_character(clients, 0x34, slot).await?;
    prep::grant_items(&c, items).await?;
    harness_support::seed_logout(&mut c).await
}

async fn login(clients: &SeamClients<'_>, slot: usize, p: TilePos) -> TestResult<Client> {
    prep::place_released_character(clients, slot, ROW, p, "stand at the contested thing").await?;
    let tag = 0x35 + u8::try_from(slot)?;
    let mut c = connect_character(clients, tag, slot).await?;
    let at = here(&c)?;
    if at != p {
        harness_support::seed_logout(&mut c).await?;
        return Err(format!("slot {slot} expected to start at {p:?}, saw {at:?}").into());
    }
    Ok(c)
}

async fn pair(clients: &SeamClients<'_>, a: TilePos, b: TilePos) -> TestResult<Pair> {
    let mut first = login(clients, 0, a).await?;
    let second = keep_alive(&mut first, login(clients, 1, b)).await?;
    Ok(Pair {
        a: first,
        b: second,
    })
}

impl Pair {
    async fn rest(&mut self, time: Duration) -> TestResult {
        let (a, b) = tokio::join!(self.a.service_liveness(time), self.b.service_liveness(time));
        a?;
        b?;
        Ok(())
    }

    /// A player who fought stays up to 60 s (Crystal config pzLocked).
    async fn leave(mut self) -> TestResult {
        let (a, b) = tokio::join!(
            full_row_p05::logout_after_combat(&mut self.a),
            full_row_p05::logout_after_combat(&mut self.b),
        );
        a?;
        b
    }
}

/// The pieces of `id` that lie at `p` in this client's view, with their handles.
fn lying(c: &mut Client, p: TilePos, id: u32) -> Vec<(ItemHandle, u32)> {
    c.session_mut()
        .world_map_snapshot()
        .into_iter()
        .flat_map(|m| m.tiles)
        .filter(|t| tile(t.position).ok() == Some(p))
        .flat_map(|t| t.items)
        .filter(|i| u32::from(i.appearance_id) == id)
        .filter_map(|i| match i.origin {
            MapOrigin::Handle(h) => Some((h, i.count)),
            _ => None,
        })
        .collect()
}

async fn see_floor(c: &mut Client, p: TilePos, id: u32, count: u32) -> TestResult<ItemHandle> {
    prep::await_state(c, "the dropped thing on the floor", |c, _| {
        lying(c, p, id)
            .into_iter()
            .find(|(_, n)| *n == count)
            .map(|(h, _)| h)
    })
    .await
    .map_err(|e| format!("expected {count} of {id} at {p:?}: {e}").into())
}

async fn see_empty(c: &mut Client, p: TilePos, id: u32) -> TestResult {
    prep::await_state(c, "the thing gone from the floor", |c, _| {
        lying(c, p, id).is_empty().then_some(())
    })
    .await
    .map_err(|e| format!("expected no {id} at {p:?}: {e}").into())
}

/// Ask for a thing until the server decides; a busy character is not an answer.
async fn take(c: &mut Client, source: ItemHandle, count: Option<u32>) -> TestResult<MoveResponse> {
    let limit = Instant::now() + Duration::from_secs(10);
    loop {
        let answer = c
            .session_mut()
            .move_item_counted(MoveRequest {
                source,
                destination: To::MainBackpack,
                count,
            })
            .await?;
        if answer.outcome != ItemMoveOutcome::Rejected || answer.detail.is_some() {
            return Ok(answer);
        }
        if Instant::now() >= limit {
            return Err(format!("expected a decision on {source:?}, busy for 10 s").into());
        }
        c.service_liveness(Duration::from_millis(25)).await?;
    }
}

/// Both ask for the same source; `flip` lets the second player send first.
async fn both_take(
    p: &mut Pair,
    source: (ItemHandle, ItemHandle),
    count: Option<u32>,
    flip: bool,
) -> TestResult<(MoveResponse, MoveResponse)> {
    let (a, b) = if flip {
        let (b, a) = tokio::join!(
            take(&mut p.b, source.1, count),
            take(&mut p.a, source.0, count)
        );
        (a, b)
    } else {
        tokio::join!(
            take(&mut p.a, source.0, count),
            take(&mut p.b, source.1, count)
        )
    };
    Ok((a?, b?))
}

/// One winner; returns whether the first player won, and the loser's answer.
fn one_winner(
    what: &str,
    answers: (MoveResponse, MoveResponse),
) -> TestResult<(bool, MoveResponse)> {
    let (a, b) = answers;
    let won = (
        a.outcome == ItemMoveOutcome::Moved,
        b.outcome == ItemMoveOutcome::Moved,
    );
    require(won.0 != won.1, (what, "expected exactly one Moved", a, b))?;
    Ok(if won.0 { (true, b) } else { (false, a) })
}

/// game.cpp:1920 sends RETURNVALUE_NOTPOSSIBLE when the thing is gone.
fn loser_text(what: &str, answers: &[MoveResponse]) -> TestResult {
    let texts: Vec<_> = answers
        .iter()
        .map(|a| inventory::feedback(Some(*a)))
        .collect();
    require(
        !texts.is_empty() && texts.iter().all(|t| *t == "Sorry, not possible."),
        (
            what,
            "expected every loser to read \"Sorry, not possible.\"",
            texts,
            answers,
        ),
    )
}

async fn floor(
    p: &mut Pair,
    at: TilePos,
    id: u32,
    count: u32,
    losers: &mut Vec<MoveResponse>,
) -> TestResult {
    for flip in [false, true] {
        let a_drops = carried(&p.a)?.contains_key(&id);
        let owner = if a_drops { &mut p.a } else { &mut p.b };
        let thing = handle(owner, id)?;
        let moved = full_row_e09::post(owner, thing, at).await?;
        require(
            moved == ItemMoveOutcome::Moved,
            ("drop of", id, at, "expected Moved", moved),
        )?;
        let source = (
            see_floor(&mut p.a, at, id, count).await?,
            see_floor(&mut p.b, at, id, count).await?,
        );
        p.rest(Duration::from_millis(250)).await?;
        let before = (carried(&p.a)?, carried(&p.b)?);
        let (first, loser) = one_winner("floor thing", both_take(p, source, None, flip).await?)?;
        losers.push(loser);
        let gain = [(id, i64::from(count))];
        let expected = if first {
            (changed(&before.0, &gain)?, before.1)
        } else {
            (before.0, changed(&before.1, &gain)?)
        };
        await_carried(&mut p.a, "floor-race-first-player", &expected.0).await?;
        await_carried(&mut p.b, "floor-race-second-player", &expected.1).await?;
        see_empty(&mut p.a, at, id).await?;
        see_empty(&mut p.b, at, id).await?;
    }
    Ok(())
}

/// Both want 30 of 50: after the first split only 20 lie there. A move of more
/// than the stack holds is refused (tile.cpp queryRemove, NOTPOSSIBLE).
async fn split(p: &mut Pair, at: TilePos, losers: &mut Vec<MoveResponse>) -> TestResult {
    let owner = if carried(&p.a)?.contains_key(&MUSHROOM) {
        &mut p.a
    } else {
        &mut p.b
    };
    let thing = handle(owner, MUSHROOM)?;
    let moved = full_row_e09::post(owner, thing, at).await?;
    require(
        moved == ItemMoveOutcome::Moved,
        ("drop of 50 mushrooms expected Moved", moved),
    )?;
    let source = (
        see_floor(&mut p.a, at, MUSHROOM, 50).await?,
        see_floor(&mut p.b, at, MUSHROOM, 50).await?,
    );
    p.rest(Duration::from_millis(250)).await?;
    let before = (carried(&p.a)?, carried(&p.b)?);
    let (first, loser) = one_winner("30 of 50", both_take(p, source, Some(30), false).await?)?;
    losers.push(loser);
    let expected = if first {
        (changed(&before.0, &[(MUSHROOM, 30)])?, before.1)
    } else {
        (before.0, changed(&before.1, &[(MUSHROOM, 30)])?)
    };
    await_carried(&mut p.a, "split-race-first-player", &expected.0).await?;
    await_carried(&mut p.b, "split-race-second-player", &expected.1).await?;
    see_floor(&mut p.a, at, MUSHROOM, 20).await?;
    let rest = see_floor(&mut p.b, at, MUSHROOM, 20).await?;
    let answer = take(&mut p.b, rest, None).await?;
    require(
        answer.outcome == ItemMoveOutcome::Moved,
        ("the remaining 20 expected to be taken", answer),
    )?;
    await_carried(
        &mut p.b,
        "split-race-remainder",
        &changed(&expected.1, &[(MUSHROOM, 20)])?,
    )
    .await?;
    see_empty(&mut p.a, at, MUSHROOM).await
}

async fn form_party(a: &mut Client, b: &mut Client) -> TestResult {
    let leader = own_name(a)?;
    full_row_a07::party_command(
        a,
        Some(PartyIntent::Invite(own_actor(b)?)),
        PartyDisposition::Ok,
    )
    .await?;
    let invitation = full_row_a07::party_command(b, None, PartyDisposition::Ok)
        .await?
        .invitations
        .into_iter()
        .find(|entry| entry.name == leader)
        .ok_or_else(|| format!("expected an invitation of {leader}, none shown"))?;
    full_row_a07::party_command(
        b,
        Some(PartyIntent::Accept(invitation.handle)),
        PartyDisposition::Ok,
    )
    .await?;
    let seen = full_row_a07::party_command(b, None, PartyDisposition::Ok).await?;
    require(
        seen.members.len() == 2,
        ("party expected 2 members", seen.members),
    )
}

/// The corpse handles of both players for the corpse that appeared at the kill.
async fn corpse(c: &mut Client, old: &BTreeSet<EntityRef>) -> TestResult<ItemHandle> {
    prep::await_state(c, "the fresh corpse", |c, _| {
        c.world_entities()?
            .iter()
            .filter(|e| e.kind == EntityKind::Corpse && !old.contains(&e.entity))
            .find_map(|e| full_row_p05::corpse_handle(e.detail))
    })
    .await
}

fn corpses(c: &Client) -> BTreeSet<EntityRef> {
    c.world_entities()
        .into_iter()
        .flat_map(|v| v.iter())
        .filter(|e| e.kind == EntityKind::Corpse)
        .map(|e| e.entity)
        .collect()
}

/// The first item of an opened corpse, or `None` when it is empty.
async fn inside(
    c: &mut Client,
    corpse: ItemHandle,
) -> TestResult<Option<oteryn_dev_client::ItemEntry>> {
    let used = c.use_item(corpse).await?;
    require(
        used.status == CommandStatus::Accepted,
        ("corpse open expected Accepted", used),
    )?;
    prep::await_state(c, "the open corpse", |c, _| {
        c.open_container()
            .filter(|v| v.container_handle == Some(corpse))
            .map(|v| v.entries.first().copied())
    })
    .await
}

/// A corpse belongs to the party of the killer (player.cpp canOpenCorpse).
async fn corpse_race(
    p: &mut Pair,
    w: &BundleWorld,
    centre: TilePos,
    losers: &mut Vec<MoveResponse>,
) -> TestResult {
    let mut races = 0;
    for _ in 0..8 {
        let old = (corpses(&p.a), corpses(&p.b));
        let rat = keep_alive(
            &mut p.b,
            full_row_a18::place(&mut p.a, "oteryn:creature.rat", centre),
        )
        .await?;
        keep_alive(&mut p.b, full_row_a18::slay(&mut p.a, w, rat)).await?;
        let shared = (
            corpse(&mut p.a, &old.0).await?,
            corpse(&mut p.b, &old.1).await?,
        );
        let first = inside(&mut p.a, shared.0).await?;
        let second = inside(&mut p.b, shared.1).await?;
        let (Some(item), Some(same)) = (first, second) else {
            require(
                first.is_none() == second.is_none(),
                ("both see one corpse content", first, second),
            )?;
            continue;
        };
        p.rest(Duration::from_millis(250)).await?;
        let before = (carried(&p.a)?, carried(&p.b)?);
        let (won, loser) = one_winner(
            "corpse item",
            both_take(p, (item.handle, same.handle), None, races == 1).await?,
        )?;
        losers.push(loser);
        let id = u32::from(item.appearance_id);
        let gain = [(id, i64::from(item.count.get()))];
        let expected = if won {
            (changed(&before.0, &gain)?, before.1)
        } else {
            (before.0, changed(&before.1, &gain)?)
        };
        await_carried(&mut p.a, "corpse-race-first-player", &expected.0).await?;
        await_carried(&mut p.b, "corpse-race-second-player", &expected.1).await?;
        for (c, handle) in [(&mut p.a, item.handle), (&mut p.b, same.handle)] {
            prep::await_state(c, "the loot gone from the open corpse", |c, _| {
                c.open_container()
                    .is_none_or(|v| v.entries.iter().all(|e| e.handle != handle))
                    .then_some(())
            })
            .await?;
        }
        races += 1;
        if races == 2 {
            return Ok(());
        }
    }
    Err(format!("expected two rat corpses with loot in 8 kills, saw {races}").into())
}

struct Used {
    disposition: UseDisposition,
    text: Option<&'static str>,
}

async fn use_thing(c: &mut Client, target: WorldObjectTarget) -> TestResult<Used> {
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::WorldObject(target),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(|e| format!("use encoding: {e:?}"))?;
    let reply = prep::use_payload_unless_busy(c, &payload).await?;
    let text = split_refusal_detail(&reply.payload)
        .map_err(|e| format!("use refusal detail: {e:?}"))?
        .1
        .map(|d| d.reference_message());
    Ok(Used {
        disposition: crate::qualification::decode_use_reply(&reply.payload)?,
        text,
    })
}

/// The overlay revision and appearance of one authored object in this view.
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
        .ok_or_else(|| format!("expected {o:?} in view, absent").into())
}

async fn see_pose(c: &mut Client, o: Object, appearance: u16) -> TestResult {
    prep::await_state(c, "the used object", |c, _| {
        pose(c, o)
            .is_ok_and(|(_, id)| id == appearance)
            .then_some(())
    })
    .await
    .map_err(|e| format!("expected {appearance} at {o:?}: {e}").into())
}

/// Both use one object in its present state. Exactly one change may follow.
async fn both_use(p: &mut Pair, w: &BundleWorld, o: Object, flip: bool) -> TestResult<Used> {
    let (rev_a, id_a) = pose(&mut p.a, o)?;
    let (rev_b, id_b) = pose(&mut p.b, o)?;
    require(
        id_a == id_b,
        ("both expected one appearance", o, id_a, id_b),
    )?;
    let targets = (
        full_row_m08::target(w, o, rev_a)?,
        full_row_m08::target(w, o, rev_b)?,
    );
    let (a, b) = if flip {
        let (b, a) = tokio::join!(
            use_thing(&mut p.b, targets.1),
            use_thing(&mut p.a, targets.0)
        );
        (a?, b?)
    } else {
        let (a, b) = tokio::join!(
            use_thing(&mut p.a, targets.0),
            use_thing(&mut p.b, targets.1)
        );
        (a?, b?)
    };
    let won = (
        a.disposition == UseDisposition::Committed,
        b.disposition == UseDisposition::Committed,
    );
    require(
        won.0 != won.1,
        (
            "one use expected Committed",
            o,
            a.disposition,
            b.disposition,
        ),
    )?;
    Ok(if won.0 { b } else { a })
}

/// An ordinary closed door 1629 with open ground on both sides of it.
fn door(w: &BundleWorld) -> TestResult<(Object, TilePos, TilePos)> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let mut found = None;
    oteryn_world_bundle::bundle::visit(&bytes, |manifest, sector| {
        for t in sector.tiles {
            if found.is_some() || sector.floor != -7 {
                break;
            }
            let at = TilePos {
                x: t.x,
                y: t.y,
                floor: sector.floor,
            };
            if w.facts().house_id(at).is_some() {
                continue;
            }
            for (i, item) in t.items.iter().filter(|i| i.depth == 0).enumerate() {
                let id =
                    crate::map::palette_appearance(&manifest.palette[item.palette as usize].key);
                if id != Some(1629) || item.attrs.action.unwrap_or(0) != 0 {
                    continue;
                }
                let sides = (
                    town_actions::offset(at, -1, 0),
                    town_actions::offset(at, 1, 0),
                );
                if let (Ok(ordinal), (Some(west), Some(east))) = (u8::try_from(i), sides)
                    && open(w, west)
                    && open(w, east)
                {
                    found = Some((
                        Object {
                            at,
                            ordinal,
                            appearance: 1629,
                        },
                        west,
                        east,
                    ));
                }
            }
        }
        Ok(())
    })?;
    found.ok_or_else(|| "expected an ordinary door 1629 between open tiles, none found".into())
}

/// The door table pairs 1629 closed with 1630 open. The second request still
/// names the old item, which playerUseItem refuses (game.cpp:4197).
async fn door_race(p: &mut Pair, w: &BundleWorld, o: Object) -> TestResult {
    let mut losers = Vec::new();
    for (flip, after, sound) in [
        (false, 1630, 2674),
        (true, 1629, 2675),
        (true, 1630, 2674),
        (false, 1629, 2675),
    ] {
        p.rest(Duration::from_millis(250)).await?;
        let mut seen = (Seen::start(&mut p.a), Seen::start(&mut p.b));
        losers.push(both_use(p, w, o, flip).await?.text);
        see_pose_seen(&mut p.a, &mut seen.0, o, after).await?;
        see_pose_seen(&mut p.b, &mut seen.1, o, after).await?;
        let cue = [Cue::Sound(sound)];
        seen.0.require(&mut p.a, SETTLE, &cue).await?;
        seen.1.require(&mut p.b, SETTLE, &cue).await?;
    }
    require(
        losers
            .iter()
            .all(|t| *t == Some("You cannot use this object.")),
        (
            "door losers expected \"You cannot use this object.\"",
            losers,
        ),
    )
}

/// `see_pose` that keeps the events for the sound check.
async fn see_pose_seen(c: &mut Client, seen: &mut Seen, o: Object, appearance: u16) -> TestResult {
    let limit = Instant::now() + Duration::from_secs(5);
    loop {
        seen.note(&c.take_events());
        let now = pose(c, o)?.1;
        if now == appearance {
            return Ok(());
        }
        if Instant::now() >= limit {
            return Err(format!("expected {appearance} at {o:?}, saw {now}").into());
        }
        c.service_liveness(Duration::from_millis(50)).await?;
    }
}

/// dark_cathedral_teleports.lua: 2772 turns to 2773 for 10 minutes, and a used
/// lever only says "It doesn't move.". The last lever of its table is free of A24.
fn lever(w: &BundleWorld) -> TestResult<(Object, TilePos, TilePos)> {
    let at = TilePos {
        x: 32584,
        y: 32465,
        floor: -9,
    };
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let object = full_row_m08::objects(&bytes)?
        .into_iter()
        .find(|o| o.at == at && o.appearance == 2772)
        .ok_or_else(|| format!("expected lever 2772 at {at:?}, none authored"))?;
    let mut stands = full_row_a19::around(at).filter(|&p| open(w, p));
    let places = stands.next().zip(stands.next());
    let (a, b) = places.ok_or("expected two open tiles at the cathedral lever")?;
    Ok((object, a, b))
}

async fn lever_race(p: &mut Pair, w: &BundleWorld, o: Object) -> TestResult {
    let mut seen = (Seen::start(&mut p.a), Seen::start(&mut p.b));
    let loser = both_use(p, w, o, false).await?;
    see_pose_seen(&mut p.a, &mut seen.0, o, 2773).await?;
    see_pose_seen(&mut p.b, &mut seen.1, o, 2773).await?;
    p.rest(Duration::from_millis(250)).await?;
    let (revision, _) = pose(&mut p.b, o)?;
    let target = full_row_m08::target(w, o, revision)?;
    let mut seen = Seen::start(&mut p.b);
    let again = use_thing(&mut p.b, target).await?;
    if let Some(text) = again.text {
        seen.answered(text);
    }
    seen.require(
        &mut p.b,
        Duration::from_secs(1),
        &[Cue::Text("It doesn't move.".to_owned())],
    )
    .await?;
    see_pose(&mut p.a, o, 2773).await?;
    see_pose(&mut p.b, o, 2773).await?;
    require(
        loser.text == Some("You cannot use this object."),
        (
            "lever loser expected \"You cannot use this object.\"",
            loser.text,
        ),
    )
}

struct Chest {
    target: WorldObjectTarget,
    item: u32,
    count: i64,
    stands: (TilePos, TilePos),
}

/// The authored chest nearest to the temple that gives one plain item.
fn chest(w: &BundleWorld, from: TilePos) -> TestResult<Chest> {
    let items = provisioning::item_index()?;
    let report = crate::content::world_reward_claims::bind_embedded_reward_claims(
        w.base().as_ref(),
        &|item| {
            prep::item_id(item.key().as_str())
                .is_ok_and(|id| provisioning::item_reference(&items, id).is_ok())
        },
    )?;
    let mut best: Option<(u32, Chest)> = None;
    for claim in report.served {
        if claim.requires_premium || claim.cooldown_hours.is_some() || claim.placements.len() != 1 {
            continue;
        }
        for bound in claim.placements {
            let [only] = bound.placement.items.as_slice() else {
                continue;
            };
            if bound.placement.quest_transition.is_some()
                || bound.reward_callback.is_some()
                || !bound.contents.is_empty()
            {
                continue;
            }
            let at = TilePos {
                x: bound.cell.x,
                y: bound.cell.y,
                floor: bound.cell.floor,
            };
            let mut free = full_row_a19::around(at).filter(|&p| open(w, p));
            let Some(stands) = free.next().zip(free.next()) else {
                continue;
            };
            let far = u32::from(at.x.abs_diff(from.x))
                + u32::from(at.y.abs_diff(from.y))
                + 100 * u32::from(at.floor.abs_diff(from.floor));
            if best.as_ref().is_some_and(|(d, _)| *d <= far) {
                continue;
            }
            let mut placement = w.base().digest().to_vec();
            placement.extend_from_slice(&bound.bundle_placement_key.to_be_bytes());
            best = Some((
                far,
                Chest {
                    target: WorldObjectTarget {
                        placement,
                        expected_revision: 0,
                    },
                    item: prep::item_id(only.item.key().as_str())?,
                    count: i64::from(only.count),
                    stands,
                },
            ));
        }
    }
    best.map(|(_, chest)| chest)
        .ok_or_else(|| "expected an authored chest with one plain item, none found".into())
}

/// quest_reward_common.lua:270-365 keeps the reward per player, so both get it.
async fn chest_race(p: &mut Pair, chest: &Chest) -> TestResult {
    let before = (carried(&p.a)?, carried(&p.b)?);
    let mut seen = (Seen::start(&mut p.a), Seen::start(&mut p.b));
    let (a, b) = tokio::join!(
        use_thing(&mut p.a, chest.target.clone()),
        use_thing(&mut p.b, chest.target.clone())
    );
    let (a, b) = (a?, b?);
    require(
        a.disposition == UseDisposition::Committed && b.disposition == UseDisposition::Committed,
        (
            "both chest uses expected Committed",
            chest.item,
            a.disposition,
            b.disposition,
        ),
    )?;
    seen.0.watch(&mut p.a, SETTLE).await?;
    seen.1.watch(&mut p.b, SETTLE).await?;
    for (who, seen) in [("first", &seen.0), ("second", &seen.1)] {
        let found = seen
            .texts
            .iter()
            .filter(|(kind, text)| kind == "advance" && text.starts_with("You have found "))
            .count();
        require(
            found == 1,
            (who, "expected one \"You have found …\"", chest.item, seen),
        )?;
    }
    let gain = [(chest.item, chest.count)];
    let after = (changed(&before.0, &gain)?, changed(&before.1, &gain)?);
    await_carried(&mut p.a, "chest-race-first-player", &after.0).await?;
    await_carried(&mut p.b, "chest-race-second-player", &after.1).await?;
    p.rest(Duration::from_millis(250)).await?;
    for (c, after) in [(&mut p.a, &after.0), (&mut p.b, &after.1)] {
        let mut seen = Seen::start(c);
        let again = use_thing(c, chest.target.clone()).await?;
        if let Some(text) = again.text {
            seen.answered(text);
        }
        seen.watch(c, SETTLE).await?;
        require(
            again.disposition != UseDisposition::Committed
                && seen
                    .texts
                    .iter()
                    .any(|(_, t)| t.starts_with("The ") && t.ends_with(" is empty.")),
            (
                "second chest use expected \"The … is empty.\"",
                again.disposition,
                seen,
            ),
        )?;
        await_carried(c, "chest-second-use", after).await?;
    }
    Ok(())
}

async fn trade_command(c: &mut Client, intent: trade::Intent) -> TestResult<ResultCode> {
    let limit = Instant::now() + Duration::from_secs(10);
    let command =
        PlayerTradeCommand::new(intent).ok_or_else(|| format!("trade encoding of {intent:?}"))?;
    loop {
        let reply = trade_runtime::send(c.session_mut(), &command).await?;
        // An empty refusal is the busy answer; a decided refusal is Accepted with a code.
        if reply.status == CommandStatus::Accepted || Instant::now() >= limit {
            return Ok(reply.result);
        }
        c.service_liveness(Duration::from_millis(50)).await?;
    }
}

/// Wait until this player's own trade window reached a phase (2 both offered, 4 closed).
async fn trade_phase(c: &mut Client, phase: u32) -> TestResult<trade::State> {
    prep::await_state(c, "the trade window", |c, _| {
        c.session_mut()
            .player_trade_state()
            .filter(|s| u32::from(s.phase) == phase)
    })
    .await
    .map_err(|e| format!("trade expected phase {phase}: {e}").into())
}

/// Offer `mine` and `theirs` to each other and return the pair's trade id.
async fn open_trade(p: &mut Pair, mine: u32, theirs: u32) -> TestResult<[u8; 16]> {
    let (a, b) = (own_actor(&p.a)?, own_actor(&p.b)?);
    let item = handle(&p.a, mine)?.get();
    let offered = trade_command(&mut p.a, trade::Intent::Offer { partner: b, item }).await?;
    require(
        offered == ResultCode::Offered,
        ("offer", mine, "expected Offered", offered),
    )?;
    trade_phase(&mut p.b, 1).await?;
    let item = handle(&p.b, theirs)?.get();
    let offered = trade_command(&mut p.b, trade::Intent::Offer { partner: a, item }).await?;
    require(
        offered == ResultCode::Offered,
        ("counter offer", theirs, "expected Offered", offered),
    )?;
    let (first, second) = (
        trade_phase(&mut p.a, 2).await?.trade_id,
        trade_phase(&mut p.b, 2).await?.trade_id,
    );
    require(
        first.is_some() && first == second,
        ("both expected one trade id", first, second),
    )?;
    first.ok_or_else(|| "ready trade without id".into())
}

/// Both press accept together: game.cpp:5393-5493 swaps once, on the later one.
async fn trade_race(p: &mut Pair) -> TestResult {
    // The goods may lie with either player after the floor races.
    let a_has = carried(&p.a)?.contains_key(&SHOVEL);
    let goods = |first: bool| if first { SHOVEL } else { MUSHROOM };
    let (mine, theirs) = (goods(a_has), goods(!a_has));
    let before = (carried(&p.a)?, carried(&p.b)?);
    let count = |bag: &BTreeMap<u32, u64>, id| bag.get(&id).copied().unwrap_or(0);
    let sent = i64::try_from(count(&before.0, mine))?;
    let got = i64::try_from(count(&before.1, theirs))?;
    require(
        sent > 0 && got > 0,
        ("trade race needs", mine, theirs, &before),
    )?;
    // Only the first stack is offered, so merge-free single stacks are required.
    let id = open_trade(p, mine, theirs).await?;
    let (a, b) = tokio::join!(
        trade_command(&mut p.a, trade::Intent::Accept { trade_id: id }),
        trade_command(&mut p.b, trade::Intent::Accept { trade_id: id })
    );
    let (a, b) = (a?, b?);
    require(
        matches!(
            (a, b),
            (ResultCode::Accepted, ResultCode::Completed)
                | (ResultCode::Completed, ResultCode::Accepted)
        ),
        ("one accept expected to complete the trade", a, b),
    )?;
    let expected = (
        changed(&before.0, &[(mine, -sent), (theirs, got)])?,
        changed(&before.1, &[(theirs, -got), (mine, sent)])?,
    );
    await_carried(&mut p.a, "trade-race-first-player", &expected.0).await?;
    await_carried(&mut p.b, "trade-race-second-player", &expected.1).await
}

async fn races(steps: &mut Steps, clients: &SeamClients<'_>) {
    let Some((world, temple, accounts, characters)) = steps
        .check("players", 150, async {
            prep::declare_seeded(
                ROW,
                "two level 100 knights, 50 mushrooms and a shovel",
                "contested goods of a known count",
            );
            let world = full_e2ef7::qualification_world(clients)?;
            let (accounts, characters) = prep::dedicated_slots(
                clients,
                &[(0, "NODE_BOOT_P01_ACCOUNT"), (1, "NODE_BOOT_P02_ACCOUNT")],
            )
            .await?;
            let scoped = &SeamClients {
                accounts: &accounts,
                characters: &characters,
                ..*clients
            };
            for slot in [0, 1] {
                prep::prepare_build(scoped, slot, 100, "knight").await?;
            }
            kit(scoped, 0, &[(SHOVEL, 1)]).await?;
            kit(scoped, 1, &[(MUSHROOM, 50)]).await?;
            let temple = prep::home_temple(scoped, 1, world).await?;
            Ok((world, temple, accounts, characters))
        })
        .await
    else {
        steps.blocked(
            &[
                "floor-item",
                "floor-stack",
                "floor-split",
                "trade-accept",
                "corpse",
                "gone-text",
                "door",
                "chest",
                "lever",
                "after-relog",
            ],
            "players",
        );
        return;
    };
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let mut losers = Vec::new();
    Box::pin(floor_races(steps, clients, world, temple, &mut losers)).await;
    Box::pin(corpse_races(steps, clients, world, temple, &mut losers)).await;
    steps
        .check("gone-text", 1, async {
            loser_text("thing taken by another player", &losers)
        })
        .await;
    Box::pin(object_races(steps, clients, world, temple)).await;
}

async fn floor_races(
    steps: &mut Steps,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    temple: TilePos,
    losers: &mut Vec<MoveResponse>,
) {
    let Some((mut p, at)) = steps
        .check("floor-players", 90, async {
            let at = square(world, temple, true)?;
            Ok((pair(clients, beside(at, -1)?, beside(at, 1)?).await?, at))
        })
        .await
    else {
        steps.blocked(
            &[
                "floor-item",
                "floor-stack",
                "floor-split",
                "trade-accept",
                "after-relog",
            ],
            "floor-players",
        );
        return;
    };
    steps
        .check("floor-item", 60, floor(&mut p, at, SHOVEL, 1, losers))
        .await;
    steps
        .check("floor-stack", 60, floor(&mut p, at, MUSHROOM, 50, losers))
        .await;
    // The same goods once more, now with the shovel and stack of known owners.
    steps
        .check("trade-accept", 40, trade_ready(&mut p, at))
        .await;
    steps
        .check("floor-split", 60, split(&mut p, at, losers))
        .await;
    let bags = steps
        .check("floor-out", 80, async {
            let bags = (carried(&p.a)?, carried(&p.b)?);
            let sum =
                |id| bags.0.get(&id).copied().unwrap_or(0) + bags.1.get(&id).copied().unwrap_or(0);
            require(
                sum(SHOVEL) == 1 && sum(MUSHROOM) == 50,
                (
                    "both bags expected 1 shovel and 50 mushrooms",
                    sum(SHOVEL),
                    sum(MUSHROOM),
                ),
            )?;
            p.leave().await?;
            Ok(bags)
        })
        .await;
    let Some(bags) = bags else {
        steps.blocked(&["after-relog"], "floor-out");
        return;
    };
    steps
        .check("after-relog", 90, async {
            let mut p = pair(clients, beside(at, -1)?, beside(at, 1)?).await?;
            let now = (carried(&p.a)?, carried(&p.b)?);
            let floor = (lying(&mut p.a, at, MUSHROOM), lying(&mut p.a, at, SHOVEL));
            p.leave().await?;
            require(
                now == bags && floor.0.is_empty() && floor.1.is_empty(),
                ("relog expected the same bags", bags, now, floor),
            )
        })
        .await;
}

/// Give the two goods to different players, then race the accepts.
async fn trade_ready(p: &mut Pair, at: TilePos) -> TestResult {
    let bags = (carried(&p.a)?, carried(&p.b)?);
    if bags.0.contains_key(&SHOVEL) == bags.0.contains_key(&MUSHROOM) {
        let (from, to) = if bags.0.contains_key(&SHOVEL) {
            (&mut p.a, &mut p.b)
        } else {
            (&mut p.b, &mut p.a)
        };
        let thing = handle(from, SHOVEL)?;
        let moved = full_row_e09::post(from, thing, at).await?;
        require(
            moved == ItemMoveOutcome::Moved,
            ("shovel drop expected Moved", moved),
        )?;
        let source = see_floor(to, at, SHOVEL, 1).await?;
        let taken = take(to, source, None).await?;
        require(
            taken.outcome == ItemMoveOutcome::Moved,
            ("shovel pick up expected Moved", taken),
        )?;
        prep::await_state(to, "the shovel in the bag", |c, _| {
            carried(c).ok()?.contains_key(&SHOVEL).then_some(())
        })
        .await?;
    }
    trade_race(p).await
}

async fn corpse_races(
    steps: &mut Steps,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    temple: TilePos,
    losers: &mut Vec<MoveResponse>,
) {
    let Some((mut p, at)) = steps
        .check("corpse-players", 100, async {
            let at = square(world, temple, false)?;
            let mut p = pair(clients, beside(at, -1)?, beside(at, 1)?).await?;
            form_party(&mut p.a, &mut p.b).await?;
            Ok((p, at))
        })
        .await
    else {
        steps.blocked(&["corpse"], "corpse-players");
        return;
    };
    steps
        .check("corpse", 240, corpse_race(&mut p, world, at, losers))
        .await;
    steps.check("corpse-out", 80, p.leave()).await;
}

async fn object_races(
    steps: &mut Steps,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    temple: TilePos,
) {
    steps
        .check("door", 130, async {
            let (object, west, east) = door(world)?;
            let mut p = pair(clients, west, east).await?;
            let result = door_race(&mut p, world, object).await;
            let out = p.leave().await;
            result.and(out)
        })
        .await;
    steps
        .check("chest", 150, async {
            let chest = chest(world, temple)?;
            evidence(&format!(
                "A34 chest item={} stands={:?}",
                chest.item, chest.stands
            ));
            let mut p = pair(clients, chest.stands.0, chest.stands.1).await?;
            let result = chest_race(&mut p, &chest).await;
            let out = p.leave().await;
            result.and(out)
        })
        .await;
    steps
        .check("lever", 150, async {
            let (object, a, b) = lever(world)?;
            require(within(a, b, 2), ("lever stands", a, b))?;
            let mut p = pair(clients, a, b).await?;
            let result = lever_race(&mut p, world, object).await;
            let out = p.leave().await;
            result.and(out)
        })
        .await;
}
