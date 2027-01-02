//! A35 part 1. Fields, a bomb, an area rune and a magic wall between a caster
//! and a player who stands in a protection zone, in the Open PvP World.
use super::pvp::secure;
use super::*;
use oteryn_protocol_oteryn::{
    actor_spell::SpellTargetPosition,
    condition_status as condition,
    item_view::WorldTilePosition,
    presentation::PresentationValueKind as Kind,
    world_spatial::{ActorPosition, StepDisposition},
};
use pvp_fixture::{PvpWorld, RUNE_CASTER, SERVICES_VICTIM};

const ROW: &str = "A35.surroundings";
const AVALANCHE: u32 = 3161;
const DESTROY: u32 = 3148;
const FIRE_BOMB: u32 = 3192;
const MAGIC_WALL: u32 = 3180;
const FIRE: u32 = 2118;
/// items.xml:4361, 26544: the walls of an open and of an optional PvP world.
const WALLS: [u32; 2] = [2128, 10181];
/// A rune group cools down for 2 s.
const COOLDOWN: Duration = Duration::from_millis(2100);

/// One field rune (data/scripts/runes/*_field.lua) and the field it lays.
struct Field {
    rune: u32,
    item: u32,
    missile: u32,
    effect: u32,
    /// First hit of a player's field on a player: 20, 30 and 4, which the owner measured in
    /// Tibia (field_condition_crystal_parity_tests.rs:209-232), halved as condition.cpp:1857
    /// does. Crystal's items.xml:4300 and 33 have 25 and 5 for energy and poison.
    hit: u64,
    icon: u8,
    /// The rest of the condition after that hit.
    longest_ms: i64,
}

const FIELDS: [(&str, Field); 3] = [
    (
        "fire-field",
        Field {
            rune: 3188,
            item: FIRE,
            missile: 4,
            effect: 16,
            hit: 10,
            icon: 2,
            longest_ms: 70_000,
        },
    ),
    (
        "energy-field",
        Field {
            rune: 3164,
            item: 2122,
            missile: 36,
            effect: 12,
            hit: 15,
            icon: 3,
            longest_ms: 11_000,
        },
    ),
    (
        "poison-field",
        Field {
            rune: 3172,
            item: 105,
            missile: 15,
            effect: 9,
            hit: 2,
            icon: 1,
            longest_ms: 200_000,
        },
    ),
];

/// Caster, target and sheltered tile in one line; only the last is protected.
#[derive(Debug, Clone, Copy)]
struct Line {
    caster: TilePos,
    target: TilePos,
    shelter: TilePos,
    /// From the shelter to the target, and back.
    out: StepDirection,
    home: StepDirection,
}

pub(super) async fn run(steps: &mut Steps, clients: &SeamClients<'_>) {
    prep::declare_seeded(
        ROW,
        "a level 100 druid with runes and a level 25 sorcerer",
        "the two reused fighters of the Open PvP World",
    );
    let ready = steps
        .check("field-players", 260, async {
            let world = full_e2ef7::qualification_world(clients)?;
            let fixture = PvpWorld::prepared(clients, ROW, &[RUNE_CASTER, SERVICES_VICTIM]).await?;
            let scope = &fixture.clients(clients);
            let mut c = connect_character(scope, 0x34, 0).await?;
            let runes = [
                (DESTROY, 3),
                (AVALANCHE, 1),
                (3164, 1),
                (3172, 1),
                (MAGIC_WALL, 1),
                (3188, 1),
                (FIRE_BOMB, 1),
                (MUSHROOM, 1),
            ];
            prep::grant_items_at(pvp_fixture::control_socket_env(scope.world), &c, &runes).await?;
            harness_support::seed_logout(&mut c).await?;
            let line = line(world, prep::home_temple(scope, 0, world).await?)?;
            let mut p = pair(scope, line.caster, line.shelter).await?;
            // A player's field hurts an unmarked player only without secure mode
            // (combat.cpp:407).
            secure(&mut p.a, false).await?;
            // The protection after an admission lasts 10 s.
            p.rest(Duration::from_secs(11)).await?;
            Ok((p, line, world))
        })
        .await;
    let Some((mut p, line, world)) = ready else {
        steps.blocked(
            &[
                "area-spares-shelter",
                "fire-field",
                "energy-field",
                "poison-field",
                "magic-wall",
                "fire-bomb",
                "field-logout",
            ],
            "field-players",
        );
        return;
    };
    steps
        .check("area-spares-shelter", 30, shelter(&mut p, line))
        .await;
    for (name, field) in &FIELDS {
        steps.check(*name, 60, lay(&mut p, line, field)).await;
    }
    steps.check("magic-wall", 70, wall(&mut p, line)).await;
    steps
        .check("fire-bomb", 30, bomb(&mut p, line, world))
        .await;
    steps.check("field-logout", 90, p.leave()).await;
}

fn line(w: &BundleWorld, temple: TilePos) -> TestResult<Line> {
    use StepDirection::{East, North, South, West};
    let free = |p: TilePos, protected| open(w, p) && full_row_a18::protected(w, p) == protected;
    for target in full_row_a18::reachable(w, temple) {
        if !free(target, false) {
            continue;
        }
        for (dx, dy, home, out) in [
            (1, 0, East, West),
            (-1, 0, West, East),
            (0, 1, South, North),
            (0, -1, North, South),
        ] {
            if let (Some(shelter), Some(caster)) = (
                town_actions::offset(target, dx, dy),
                town_actions::offset(target, -dx, -dy),
            ) && free(shelter, true)
                && free(caster, false)
            {
                return Ok(Line {
                    caster,
                    target,
                    shelter,
                    out,
                    home,
                });
            }
        }
    }
    Err(format!("expected two open tiles beside a protection zone near {temple:?}, none").into())
}

fn actor(p: TilePos) -> ActorPosition {
    ActorPosition {
        x: p.x.into(),
        y: p.y.into(),
        floor: -i16::from(p.floor),
    }
}

/// This client sees one of `ids` on the floor at `p`.
fn lies(c: &mut Client, p: TilePos, ids: &[u32]) -> bool {
    c.session_mut()
        .world_map_snapshot()
        .into_iter()
        .flat_map(|m| m.tiles)
        .filter(|t| tile(t.position).ok() == Some(p))
        .flat_map(|t| t.items)
        .any(|i| ids.contains(&u32::from(i.appearance_id)))
}

/// Both clients; `.0` is the caster's view.
fn both_lie(p: &mut Pair, at: TilePos, ids: &[u32]) -> (bool, bool) {
    (lies(&mut p.a, at, ids), lies(&mut p.b, at, ids))
}

/// Throws one rune after the cooldown, pays one piece, and shows what both saw.
async fn cast(p: &mut Pair, rune: u32, at: TilePos) -> TestResult<(Seen, Seen)> {
    p.rest(COOLDOWN).await?;
    let bag = carried(&p.a)?;
    let goal = actor(at);
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(handle(&p.a, rune)?),
        use_with: None,
        use_with_map_item: None,
        use_with_position: Some(SpellTargetPosition {
            x: goal.x,
            y: goal.y,
            floor: goal.floor,
        }),
    })
    .map_err(|e| format!("rune {rune}: {e:?}"))?;
    let mut seen = (Seen::start(&mut p.a), Seen::start(&mut p.b));
    let reply = prep::use_payload_unless_busy(&mut p.a, &payload).await?;
    let answer = crate::qualification::decode_use_reply(&reply.payload)?;
    require(
        answer == UseDisposition::Committed,
        ("rune expected Committed", rune, at, answer),
    )?;
    watch(p, &mut seen).await?;
    await_carried(&mut p.a, "rune-caster", &changed(&bag, &[(rune, -1)])?).await?;
    Ok(seen)
}

async fn watch(p: &mut Pair, seen: &mut (Seen, Seen)) -> TestResult {
    let (a, b) = tokio::join!(
        seen.0.watch(&mut p.a, SETTLE),
        seen.1.watch(&mut p.b, SETTLE)
    );
    a?;
    b
}

fn shown(what: &str, seen: &(Seen, Seen), cues: &[Cue]) -> TestResult {
    let missing = (seen.0.missing(cues), seen.1.missing(cues));
    require(
        missing.0.is_empty() && missing.1.is_empty(),
        (what, "caster and neighbour miss", missing),
    )
}

fn health(c: &Client) -> TestResult<u32> {
    Ok(c.actor_vitals().ok_or("expected own vitals, none")?.health)
}

async fn step(c: &mut Client, direction: StepDirection, to: TilePos) -> TestResult {
    let outcome = c.step_retrying(direction).await?;
    let at = here(c)?;
    require(
        outcome.disposition == StepDisposition::Moved && at == to,
        ("step expected Moved to", to, outcome.disposition, at),
    )
}

/// The neighbour waits in the shelter, also after a failed case.
async fn go_home(p: &mut Pair, line: Line) -> TestResult {
    if here(&p.b)? != line.shelter {
        step(&mut p.b, line.home, line.shelter).await?;
    }
    Ok(())
}

/// combat.cpp:415: an area rune has neither effect nor harm on a protected tile.
async fn shelter(p: &mut Pair, line: Line) -> TestResult {
    let before = health(&p.b)?;
    let seen = cast(p, AVALANCHE, line.target).await?;
    // avalanche.lua: CONST_ME_ICEAREA.
    shown("avalanche", &seen, &[Cue::EffectAt(actor(line.target), 42)])?;
    let after = health(&p.b)?;
    let inside = actor(line.shelter);
    let effects: Vec<_> = [&seen.0, &seen.1]
        .into_iter()
        .flat_map(|s| &s.effects)
        .filter(|(at, _)| *at == inside)
        .collect();
    require(
        after >= before && effects.is_empty(),
        (
            "protected neighbour expected unhurt and without an effect",
            before,
            after,
            effects,
        ),
    )
}

/// Lay, step on, burn, step off and destroy one field.
async fn lay(p: &mut Pair, line: Line, field: &Field) -> TestResult {
    go_home(p, line).await?;
    let at = line.target;
    let seen = cast(p, field.rune, at).await?;
    shown(
        "field rune",
        &seen,
        &[
            Cue::Missile(field.missile),
            Cue::EffectAt(actor(at), field.effect),
        ],
    )?;
    let laid = both_lie(p, at, &[field.item]);
    require(
        laid == (true, true),
        ("field expected in both views", field.item, at, laid),
    )?;
    let before = health(&p.b)?;
    let mut seen = (Seen::start(&mut p.a), Seen::start(&mut p.b));
    step(&mut p.b, line.out, at).await?;
    watch(p, &mut seen).await?;
    let after = health(&p.b)?;
    let conditions = conditions(&mut p.b).await?;
    go_home(p, line).await?;
    let number = |s: &Seen, wanted: Kind| {
        s.values
            .iter()
            .any(|(kind, n, _)| *kind == wanted && *n == field.hit)
    };
    require(
        number(&seen.1, Kind::DamageReceived)
            && number(&seen.0, Kind::DamageDealt)
            && after < before,
        (
            "first field hit expected at both with",
            field.hit,
            (before, after),
            &seen.0.values,
            &seen.1.values,
        ),
    )?;
    require(
        conditions
            .iter()
            .any(|c| c.icon == field.icon && (1..=field.longest_ms).contains(&c.remaining_ms)),
        (
            "condition expected: icon and longest time",
            field.icon,
            field.longest_ms,
            conditions,
        ),
    )?;
    // destroy_field_rune.lua: the field goes away with CONST_ME_POFF.
    let seen = cast(p, DESTROY, at).await?;
    shown("destroy field", &seen, &[Cue::EffectAt(actor(at), 3)])?;
    let left = both_lie(p, at, &[field.item]);
    require(
        left == (false, false),
        ("destroyed field expected gone", field.item, at, left),
    )
}

async fn conditions(c: &mut Client) -> TestResult<Vec<condition::ActiveCondition>> {
    let reply = c
        .session_mut()
        .settled_reply(
            condition::CAPABILITY_CONDITION_STATUS_V1,
            condition::COMMAND_TYPE_CONDITION_STATUS_QUERY,
            &[],
        )
        .await?;
    Ok(condition::ConditionStatus::decode(&reply.payload)
        .ok_or_else(|| format!("condition answer expected, saw {reply:?}"))?
        .conditions)
}

/// The wall stops the step and the throw, and is gone after 16 to 24 s.
async fn wall(p: &mut Pair, line: Line) -> TestResult {
    go_home(p, line).await?;
    let at = line.target;
    let cast_at = Instant::now();
    let seen = cast(p, MAGIC_WALL, at).await?;
    shown("magic wall", &seen, &[Cue::Missile(5)])?;
    let built = both_lie(p, at, &WALLS);
    require(
        built == (true, true),
        ("magic wall expected in both views", at, built),
    )?;
    let blocked = p.b.step_retrying(line.out).await?.disposition;
    let stands = here(&p.b)?;
    let thrown = throw(&mut p.a, MUSHROOM, line.shelter).await?;
    let text = inventory::feedback(Some(thrown));
    let limit = cast_at + Duration::from_secs(40);
    while both_lie(p, at, &WALLS) != (false, false) && Instant::now() < limit {
        p.rest(Duration::from_millis(250)).await?;
    }
    // The cooldown wait lies before the cast.
    let lasted = cast_at.elapsed().saturating_sub(COOLDOWN);
    step(&mut p.b, line.out, at).await?;
    go_home(p, line).await?;
    require(
        blocked == StepDisposition::Blocked && stands == line.shelter,
        ("step into the wall expected Blocked", blocked, stands),
    )?;
    require(
        (Duration::from_millis(15_500)..=Duration::from_millis(25_500)).contains(&lasted),
        ("magic wall expected for 16 to 24 s", lasted),
    )?;
    // game.cpp:2060: a wall stops a thrown thing.
    require(
        thrown.outcome != ItemMoveOutcome::Moved && text == "You cannot throw there.",
        (
            "throw through the wall expected \"You cannot throw there.\"",
            thrown,
            text,
        ),
    )
}

async fn throw(c: &mut Client, id: u32, to: TilePos) -> TestResult<MoveResponse> {
    let goal = actor(to);
    let limit = Instant::now() + Duration::from_secs(5);
    loop {
        let source = handle(c, id)?;
        let answer = c
            .session_mut()
            .move_item_counted(MoveRequest {
                source,
                destination: To::Ground(WorldTilePosition {
                    x: goal.x,
                    y: goal.y,
                    floor: goal.floor,
                }),
                count: None,
            })
            .await?;
        // A busy character is no answer.
        if answer.outcome != ItemMoveOutcome::Rejected
            || answer.detail.is_some()
            || Instant::now() >= limit
        {
            return Ok(answer);
        }
        c.service_liveness(Duration::from_millis(25)).await?;
    }
}

/// fire_bomb.lua: AREA_SQUARE1X1, but no fire in the protection zone.
async fn bomb(p: &mut Pair, line: Line, world: &BundleWorld) -> TestResult {
    go_home(p, line).await?;
    let seen = cast(p, FIRE_BOMB, line.target).await?;
    shown(
        "fire bomb",
        &seen,
        &[Cue::Missile(4), Cue::EffectAt(actor(line.target), 16)],
    )?;
    let mut wrong = Vec::new();
    for at in full_row_a19::around(line.target).chain([line.target]) {
        let protected = full_row_a18::protected(world, at);
        if !protected && !open(world, at) {
            continue;
        }
        let saw = both_lie(p, at, &[FIRE]);
        if saw != (!protected, !protected) {
            wrong.push((at, protected, saw));
        }
    }
    require(
        wrong.is_empty(),
        (
            "fire expected on all open tiles and on no protected one; wrong (tile, protected, seen)",
            wrong,
        ),
    )
}
