//! A36: quest objects and effects that no sweep reaches. Every case, with its expected texts,
//! effects, items, moves and progress, is what the Crystal script of its `crystal` column does
//! (tools/qualification/cue_audit/build_a36.py runs it). Crystal tree 201189f8.
//! `OTERYN_E2E_ROW_PART` 0 (default) plays the callbacks of this game, 1 the Crystal objects that
//! this game does not name at all. `OTERYN_E2E_A36_BATCH=start:len` selects cases; the first
//! object of every script comes first.
use super::*;
use full_row_a17::Steps;
use oteryn_dev_client::DevClientSession;
use seen::{Cue, Seen};
use serde::Deserialize;

#[path = "full_row_a36_scene.rs"]
pub(super) mod scene;
use scene::{Holdings, Progress, Scene};

const BATCH: &str = "OTERYN_E2E_A36_BATCH";
const BATCH_DEFAULT: (usize, usize) = (0, 40);
/// A row job ends after an hour; what does not fit is reported and not started.
const ROW_TIME: Duration = Duration::from_secs(50 * 60);
/// `os.time()` of the simulated script (`NOW` in build_a36.py).
const SIMULATED_NOW: i64 = 1_800_000_000;
const CLOCK_VALUES: std::ops::Range<i64> = 1_700_000_000..1_900_000_000;
const TALL: usize = 0;
const SMALL: usize = 1;
const WATCHER: usize = 2;

type Pairs = Vec<(u32, i64)>;

#[derive(Debug, Deserialize)]
struct Expected {
    level: u32,
    /// Quest, track and value before the action.
    seeds: Vec<(String, String, i64)>,
    /// Crystal progress without a track of this game, and other state the fixture cannot give.
    lost: Vec<String>,
    items: Vec<(u32, u32)>,
    /// Delay in milliseconds, kind and its arguments.
    cues: Vec<Vec<serde_json::Value>>,
    give: Pairs,
    end: Option<(u16, u16, i8)>,
    progress: Vec<(String, String, Option<i64>)>,
    untracked: Vec<String>,
    random: bool,
    /// Item changes and end tiles of other rolls of a random script.
    also: Vec<(BTreeMap<String, i64>, (u16, u16, i8))>,
    /// The object with the ids that the script asks for, when the map lacks them.
    #[serde(rename = "as")]
    alias: Option<[u32; 3]>,
}

struct Case {
    name: &'static str,
    site: u32,
    step: bool,
    at: TilePos,
    object: [u16; 3],
    tool: u32,
    crystal: &'static str,
    expected: Expected,
}

struct Blocked {
    key: &'static str,
    crystal: &'static str,
    reason: String,
}

fn numbers<const N: usize>(text: &str, separator: char) -> TestResult<[i32; N]> {
    let fields = text
        .split(separator)
        .map(str::parse::<i32>)
        .collect::<Result<Vec<_>, _>>()?;
    fields
        .try_into()
        .map_err(|_| format!("expected {N} numbers in {text:?}").into())
}

/// A Crystal position, whose surface is 7, as a served tile, whose surface is -7.
fn spot(text: &str) -> TestResult<TilePos> {
    let [x, y, z] = numbers(text, ',')?;
    Ok(TilePos {
        x: u16::try_from(x)?,
        y: u16::try_from(y)?,
        floor: -i8::try_from(z)?,
    })
}

fn table(keyed: bool) -> TestResult<(Vec<Case>, Vec<Blocked>)> {
    let (mut cases, mut blocked) = (Vec::new(), Vec::new());
    let text = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tools/qualification/cue_audit/a36.tsv"
    ));
    for line in text.lines().skip(1) {
        let fields: Vec<&'static str> = line.split('\t').collect();
        let [
            site,
            variant,
            key,
            _,
            trigger,
            at,
            object,
            tool,
            crystal,
            status,
            expected,
        ] = fields[..]
        else {
            return Err(format!("expected 11 columns in {line:?}").into());
        };
        if (key != "-") != keyed {
            continue;
        }
        if status == "blocked" {
            let why: serde_json::Value = serde_json::from_str(expected)?;
            blocked.push(Blocked {
                key,
                crystal,
                reason: why["why"].as_str().unwrap_or_default().to_owned(),
            });
            continue;
        }
        let short = key.strip_prefix("oteryn:quest-callback/").unwrap_or(key);
        let name = if keyed {
            format!("{short}#{variant}")
        } else {
            let script = crystal.rsplit('/').next().unwrap_or(crystal);
            format!("{script}@{at}#{variant}")
        };
        let [id, action, unique] = numbers(object, '/')?;
        cases.push(Case {
            name: Box::leak(name.into_boxed_str()),
            site: site.parse()?,
            step: trigger == "step_in",
            at: spot(at)?,
            object: [
                u16::try_from(id)?,
                u16::try_from(action)?,
                u16::try_from(unique)?,
            ],
            tool: tool.parse()?,
            crystal,
            expected: serde_json::from_str(expected)
                .map_err(|error| format!("{key} at {at}: {error}"))?,
        });
    }
    Ok((cases, blocked))
}

fn batch(value: Option<&str>) -> TestResult<(usize, usize)> {
    let Some(text) = value else {
        return Ok(BATCH_DEFAULT);
    };
    text.split_once(':')
        .and_then(|(start, len)| Some((start.parse().ok()?, len.parse().ok()?)))
        .filter(|&(_, len)| len > 0)
        .ok_or_else(|| format!("{BATCH}: expected start:len, seen {text:?}").into())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut steps = Steps::new("A36");
    Box::pin(journey(&mut steps, clients)).await;
    steps.finish("a36");
}

async fn journey(steps: &mut Steps, clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let Some((cases, blocked, start)) = steps
        .check("table", 60, async {
            let keyed = match std::env::var("OTERYN_E2E_ROW_PART").as_deref() {
                Ok("0") | Err(std::env::VarError::NotPresent) => true,
                Ok("1") => false,
                other => return Err(format!("expected part 0 or 1, seen {other:?}").into()),
            };
            let (start, len) = batch(std::env::var(BATCH).ok().as_deref())?;
            let (cases, blocked) = table(keyed)?;
            evidence(&format!(
                "a36 cases={} blocked={} batch={start}:{len}",
                cases.len(),
                blocked.len()
            ));
            let cases: Vec<Case> = cases.into_iter().skip(start).take(len).collect();
            Ok((cases, blocked, start))
        })
        .await
    else {
        return;
    };
    if start == 0 && !blocked.is_empty() {
        for row in &blocked {
            evidence(&format!(
                "A36_BLOCKED key={} crystal={} reason={:?}",
                row.key, row.crystal, row.reason
            ));
        }
        steps.blocked(&["cases-without-an-oracle"], "see the A36_BLOCKED lines");
    }
    let Some((accounts, characters)) = steps
        .check("characters", 60, async {
            character_prep::dedicated_slots(
                clients,
                &[
                    (TALL, "NODE_BOOT_P01_ACCOUNT"),
                    (SMALL, "NODE_BOOT_P02_ACCOUNT"),
                    (WATCHER, "NODE_BOOT_C19B_PALADIN_ACCOUNT"),
                ],
            )
            .await
        })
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
        "A36.full",
        "a level 1000 and a level 8 knight with Premium, a watcher, quest progress, items, a start beside the object",
        "play one step of each quest without the steps before it",
    );
    for (name, index, level, profile) in [
        ("tall-build", TALL, 1000, "sweep-knight"),
        ("small-build", SMALL, 8, "knight-level8"),
        ("watcher-build", WATCHER, 1000, "sweep-paladin"),
    ] {
        let built = steps.check(name, 120, async {
            character_prep::prepare_build(clients, index, level, profile).await?;
            wait_character_released(clients, index).await?;
            // The stack boots both knight accounts with Premium; the fixture refuses them.
            if index != WATCHER {
                return Ok(());
            }
            let mut client = connect_character(clients, 0xa3, index).await?;
            let premium = character_prep::grant_premium(&client).await;
            harness_support::seed_logout(&mut client).await?;
            premium
        });
        if built.await.is_none() {
            return;
        }
    }
    let Some(world) = steps.check("map", 90, async { scene::load(clients) }).await else {
        return;
    };
    let scene = Scene {
        clients,
        world,
        row: "A36.full",
    };
    for case in &cases {
        if started.elapsed() > ROW_TIME {
            steps.blocked(&[case.name], "the row time ended; start a batch here");
            continue;
        }
        if !case.expected.lost.is_empty() {
            let why = format!(
                "the fixture cannot give {:?} of {}",
                case.expected.lost, case.crystal
            );
            steps.blocked(&[case.name], &why);
            continue;
        }
        steps
            .check(case.name, 240, Box::pin(play(&scene, case)))
            .await;
    }
}

fn shifted(value: i64) -> TestResult<i64> {
    if CLOCK_VALUES.contains(&value) {
        return Ok(now_seconds()? + value - SIMULATED_NOW);
    }
    Ok(value)
}

async fn play(scene: &Scene<'_, '_>, case: &Case) -> TestResult {
    let index = if case.expected.level < 999 {
        SMALL
    } else {
        TALL
    };
    let object = scene::find(scene.world, case.at, case.object)?;
    let start = scene::approach(scene.world, case.at, case.step)?;
    let seeds = case
        .expected
        .seeds
        .iter()
        .map(|(quest, track, value)| {
            Ok(Progress {
                quest: quest.clone(),
                track: track.clone(),
                value: shifted(*value)?,
            })
        })
        .collect::<TestResult<Vec<_>>>()?;
    let mut items: BTreeMap<u32, u32> = case.expected.items.iter().copied().collect();
    if case.tool != 0 {
        items.entry(case.tool).or_insert(1);
    }
    let items: Vec<(u32, u32)> = items.into_iter().collect();
    scene.reset(index, &seeds).await?;
    let mut client = scene.enter(index, start, &items).await?;
    let watched = case.site == 0 && case.expected.cues.iter().any(|cue| public(cue));
    let played = Box::pin(async {
        let mut watcher = if watched {
            let at = character_prep::nearby_start(scene.world, case.at, |at| {
                at != start && at != case.at && full_row_a19::plain(scene.world, at)
            })
            .ok_or("PREREQUISITE no tile for the second player")?;
            let joined = async {
                scene.reset(WATCHER, &[]).await?;
                scene.enter(WATCHER, at, &[]).await
            };
            Some(full_e2ef4::keep_alive(&mut client, joined).await?)
        } else {
            None
        };
        let result = act(scene, case, object, &mut client, watcher.as_mut()).await;
        if let Some(watcher) = &mut watcher {
            full_e2ef4::keep_alive(&mut client, scene.leave(watcher))
                .await
                .ok();
        }
        result
    })
    .await;
    let left = scene.leave(&mut client).await;
    drop(client);
    let after = played.map_err(|error| describe(case, &error.to_string()))?;
    left?;
    if case.site != 0 || after.items.is_empty() && after.tracks.is_empty() {
        return Ok(());
    }
    // The result belongs to the character and not to its session.
    wait_character_released(scene.clients, index).await?;
    let mut again = connect_character(scene.clients, 0xa4, index).await?;
    let held = scene.holdings(&again, index).await;
    scene.leave(&mut again).await?;
    let held = held?;
    if held != after {
        let error = format!("after a new login expected {after:?}, seen {held:?}");
        return Err(describe(case, &error).into());
    }
    Ok(())
}

fn describe(case: &Case, error: &str) -> String {
    format!(
        "{} at {:?} object {:?} tool {} crystal {} seeds {:?} items {:?}: {error}",
        case.name,
        case.at,
        case.object,
        case.tool,
        case.crystal,
        case.expected.seeds,
        case.expected.items
    )
}

fn word(cue: &[serde_json::Value], index: usize) -> &str {
    cue.get(index)
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
}

/// Shown to everyone near the object.
fn public(cue: &[serde_json::Value]) -> bool {
    matches!(word(cue, 1), "effect" | "missile" | "sound")
        || word(cue, 1) == "text" && word(cue, 2).starts_with("local:")
}

fn in_view(here: TilePos, at: TilePos) -> bool {
    here.floor == at.floor && here.x.abs_diff(at.x) <= 8 && here.y.abs_diff(at.y) <= 6
}

/// Everything that the case must show, and what this row does not compare.
#[derive(Default)]
struct Picture {
    own: Vec<Cue>,
    others: Vec<Cue>,
    /// Per tile: the items that must lie there and those that must be gone.
    tiles: BTreeMap<TilePos, (Vec<u16>, Vec<u16>)>,
    creatures: Vec<String>,
    looks: bool,
    experience: i64,
    unchecked: Vec<String>,
    wait: u64,
}

fn picture(case: &Case, start: TilePos, name: &str) -> TestResult<Picture> {
    // The simulated player stands south of the object; the served one where there is room.
    let simulated = TilePos {
        y: case.at.y + 1,
        ..case.at
    };
    let real = |at: TilePos| if at == simulated { start } else { at };
    let mut here = if case.step { case.at } else { start };
    let mut view = Picture::default();
    for cue in &case.expected.cues {
        let delay = cue.first().and_then(serde_json::Value::as_u64).unwrap_or(0);
        let (kind, first) = (word(cue, 1), word(cue, 2));
        if kind != "later" {
            view.wait = view.wait.max(delay);
        }
        let shown = match kind {
            "teleport" => {
                here = real(spot(first)?);
                continue;
            }
            "effect" => {
                let at = real(spot(first)?);
                if !in_view(here, at) {
                    continue;
                }
                Cue::EffectAt(
                    spatial_basis::Basis::Native.position(at),
                    word(cue, 3).parse()?,
                )
            }
            "missile" => Cue::Missile(word(cue, 4).parse()?),
            "sound" => Cue::Sound(word(cue, 3).parse()?),
            "achievement" => Cue::TextAs("achievement".to_owned(), first.to_owned()),
            "text" if first == "returnvalue" => {
                view.unchecked
                    .push(format!("return value {}", word(cue, 3)));
                continue;
            }
            "text" => {
                let words = word(cue, 3).replace("$NAME", name);
                if first == "advance" || first.starts_with("local:") {
                    Cue::TextAs(first.to_owned(), words)
                } else {
                    Cue::Text(words)
                }
            }
            "transform" => {
                let (before, after) = (word(cue, 3).parse()?, word(cue, 4).parse()?);
                let tile = view.tiles.entry(spot(first)?).or_default();
                tile.0.retain(|id| *id != before);
                tile.1.retain(|id| *id != after);
                tile.0.push(after);
                if case.expected.alias.is_none() && before != after {
                    tile.1.push(before);
                }
                continue;
            }
            "appear" => {
                let id = word(cue, 3).parse()?;
                let tile = view.tiles.entry(spot(first)?).or_default();
                tile.1.retain(|gone| *gone != id);
                tile.0.push(id);
                continue;
            }
            "vanish" => {
                let id = word(cue, 3).parse()?;
                let tile = view.tiles.entry(spot(first)?).or_default();
                tile.0.retain(|lies| *lies != id);
                if case.expected.alias.is_none() {
                    tile.1.push(id);
                }
                continue;
            }
            "monster" | "npc" => {
                if in_view(here, spot(word(cue, 3))?) {
                    view.creatures.push(first.to_owned());
                }
                continue;
            }
            "outfit" | "mount" => {
                view.looks = true;
                continue;
            }
            "experience" => {
                view.experience += first.parse::<i64>()?;
                continue;
            }
            _ => {
                view.unchecked.push(format!("{kind} {first}"));
                continue;
            }
        };
        if public(cue) {
            view.others.push(shown.clone());
        }
        view.own.push(shown);
    }
    Ok(view)
}

async fn act(
    scene: &Scene<'_, '_>,
    case: &Case,
    object: full_row_m08::Object,
    client: &mut DevClientSession,
    watcher: Option<&mut DevClientSession>,
) -> TestResult<Holdings> {
    let index = if case.expected.level < 999 {
        SMALL
    } else {
        TALL
    };
    let start = scene.come_beside(client, case.at, case.step).await?;
    let view = picture(case, start, &full_row_a07::own_name(client)?)?;
    scene::await_object(client, object).await?;
    client.service_liveness(Duration::from_millis(250)).await?;
    let before = scene.holdings(client, index).await?;
    let mut seen = Seen::start(client);
    let mut other = Seen::default();
    let mut watcher = watcher;
    if let Some(watcher) = &mut watcher {
        other = Seen::start(watcher);
    }
    let answer = if case.step {
        scene::step_onto(client, case.at).await?
    } else {
        scene::use_object(client, scene.world, object, case.tool, &mut seen).await?
    };
    seen.watch(client, Duration::from_millis(600 + view.wait))
        .await?;
    let mut wrong = Vec::new();
    if let Err(error) = seen
        .require(client, Duration::from_secs(2), &view.own)
        .await
    {
        wrong.push(error.to_string());
    }
    if let Some(watcher) = watcher {
        let shown = other.require(watcher, Duration::from_secs(2), &view.others);
        if let Err(error) = shown.await {
            wrong.push(format!("the second player: {error}"));
        }
    }
    let landed = tile(client.world_spatial().actor_position)?;
    moved(case, start, landed, &mut wrong);
    for (&at, (lies, gone)) in &view.tiles {
        if !in_view(landed, at) {
            continue;
        }
        let stack = scene::shown(client, at).unwrap_or_default();
        if !lies.iter().all(|id| stack.contains(id)) || gone.iter().any(|id| stack.contains(id)) {
            wrong.push(format!(
                "expected {lies:?} and no {gone:?} at {at:?}, seen {stack:?}"
            ));
        }
    }
    for name in &view.creatures {
        let here = client
            .world_entities()
            .is_some_and(|all| all.iter().any(|e| creature_sweep::creature_named(e, name)));
        if !here {
            wrong.push(format!("expected a {name} in view, seen none"));
        }
    }
    let references = provisioning::item_index()?;
    // The store of the result can end after the first frames of the answer.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(4);
    let after = loop {
        let after = scene.holdings(client, index).await?;
        let stored = changes(case, &view, &before, &after, &references)?;
        if stored.is_empty() {
            break after;
        }
        if tokio::time::Instant::now() >= deadline {
            wrong.extend(stored);
            break after;
        }
        client.service_liveness(Duration::from_millis(250)).await?;
    };
    evidence(&format!(
        "a36 case={} crystal={} answer={answer} start={start:?} landed={landed:?} not_compared={:?} no_track={:?} seen={seen:?}",
        case.name, case.crystal, view.unchecked, case.expected.untracked
    ));
    if wrong.is_empty() {
        Ok(after)
    } else {
        Err(format!("answer {answer}; {}", wrong.join("; ")).into())
    }
}

/// Only whether the script moves the player: A32 compares the landing tiles of travel.
fn moved(case: &Case, start: TilePos, landed: TilePos, wrong: &mut Vec<String>) {
    let rest = if case.step { case.at } else { start };
    let end = case.expected.end;
    let pushed_back = case.step && end == Some((case.at.x, case.at.y + 1, -case.at.floor));
    let right = match end {
        _ if case.expected.random && !case.expected.also.is_empty() => true,
        None => landed == rest,
        Some(_) if pushed_back => landed == start,
        Some(_) => landed != rest,
    };
    if !right {
        wrong.push(format!(
            "expected end {end:?} (none: no move) from {rest:?}, seen {landed:?}"
        ));
    }
}

fn changes(
    case: &Case,
    view: &Picture,
    before: &Holdings,
    after: &Holdings,
    index: &crate::content::item_ref::ItemDefinitionIndex,
) -> TestResult<Vec<String>> {
    let expected = &case.expected;
    let mut wrong = Vec::new();
    let mut delta: BTreeMap<u32, i64> = BTreeMap::new();
    for (&item, &count) in &after.items {
        *delta.entry(item).or_default() += i64::try_from(count)?;
    }
    for (&item, &count) in &before.items {
        *delta.entry(item).or_default() -= i64::try_from(count)?;
    }
    delta.retain(|_, count| *count != 0);
    let resolve = |rows: &mut dyn Iterator<Item = (u32, i64)>| -> TestResult<BTreeMap<u32, i64>> {
        rows.map(|(id, count)| Ok((provisioning::item_reference(index, id)?.get(), count)))
            .collect()
    };
    let mut allowed = vec![resolve(&mut expected.give.iter().copied())?];
    for (items, _) in &expected.also {
        let rows = items
            .iter()
            .map(|(id, count)| Ok((id.parse()?, *count)))
            .collect::<TestResult<Pairs>>()?;
        allowed.push(resolve(&mut rows.into_iter())?);
    }
    if !allowed.contains(&delta) {
        wrong.push(format!(
            "expected item change {:?} (or one of {:?}), seen {delta:?} (references of this build)",
            expected.give, expected.also
        ));
    }
    for (_, track, value) in &expected.progress {
        let seen = after.tracks.get(track).copied();
        let right = match value {
            None => seen != before.tracks.get(track).copied(),
            // Crystal reads a missing storage as -1, this game a missing track as its start.
            Some(value) if *value <= 0 => seen.is_none_or(|seen| seen <= 0),
            Some(value) if CLOCK_VALUES.contains(value) => {
                seen.is_some_and(|seen| seen.abs_diff(shifted(*value).unwrap_or(0)) <= 120)
            }
            Some(value) => seen == Some(*value),
        };
        if !right {
            wrong.push(format!("expected {track} = {value:?}, seen {seen:?}"));
        }
    }
    let other: Vec<_> = after
        .tracks
        .iter()
        .filter(|(track, value)| {
            before.tracks.get(*track).copied().unwrap_or(0) != **value
                && !expected.progress.iter().any(|row| row.1 == **track)
        })
        .collect();
    // A script whose progress has no track here may keep it elsewhere.
    if !other.is_empty() && expected.untracked.is_empty() && !expected.random {
        wrong.push(format!("expected no other progress, seen {other:?}"));
    }
    let gained = after.experience - before.experience;
    if gained != view.experience {
        wrong.push(format!(
            "expected {} experience, seen {gained}",
            view.experience
        ));
    }
    if (after.looks > before.looks) != view.looks {
        wrong.push(format!(
            "expected a new outfit or mount: {}, seen {} before and {} after",
            view.looks, before.looks, after.looks
        ));
    }
    Ok(wrong)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_line_of_the_table_is_read() -> TestResult {
        for keyed in [true, false] {
            let (cases, blocked) = table(keyed)?;
            assert!(!cases.is_empty() && !blocked.is_empty());
            for case in &cases {
                picture(case, case.at, "Nobody")
                    .map_err(|error| describe(case, &error.to_string()))?;
            }
        }
        Ok(())
    }

    #[test]
    fn a_batch_needs_a_start_and_a_length() -> TestResult {
        assert_eq!(batch(None)?, BATCH_DEFAULT);
        assert_eq!(batch(Some("40:20"))?, (40, 20));
        for bad in ["", "4", "4:0", ":3", "a:b"] {
            assert!(batch(Some(bad)).is_err());
        }
        Ok(())
    }
}
