//! Part 1 of A37. The quest log and the tracker for every stage of every mission, with the texts
//! of Crystal (a37_log.tsv of build_a37.py, its Crystal line in each row), and a way on from
//! every place to which a quest object carries the player (a37_ways.tsv).
use super::*;
use oteryn_dev_client::client_runtime::quest_log as journal;
use oteryn_gameplay_quests::quest::{loader, log};
use oteryn_protocol_oteryn::quest_log as wire;

const ICE_LOG: &str = "oteryn:quest.the_ice_islands_quest";
/// Two reads of the log per second (connection/routing/quest_log.rs:21).
const READ_PACE: Duration = Duration::from_millis(550);
/// Walking this far from a landing leaves every closed quest room.
const AWAY: u16 = 30;
/// Stairs, ladders, holes, rope spots, sewer grates and magic forcefields.
const EXITS: &[u16] = &[386, 421, 435, 469, 1948, 1949, 1968, 5542, 7771, 12202];

/// One text of one mission.
struct Entry {
    quest: &'static str,
    start_track: &'static str,
    start_owner: &'static str,
    at_least: i64,
    mission: &'static str,
    track: &'static str,
    owner: &'static str,
    low: i64,
    high: i64,
    value: i64,
    crystal: &'static str,
    status: &'static str,
    text: String,
}

fn entries() -> TestResult<Vec<Entry>> {
    include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tools/qualification/cue_audit/a37_log.tsv"
    ))
    .lines()
    .skip(1)
    .map(|line| {
        let fields: Vec<&'static str> = line.split('\t').collect();
        let [
            quest,
            start_track,
            start_owner,
            at_least,
            mission,
            track,
            owner,
            low,
            high,
            value,
            crystal,
            status,
            text,
        ] = fields[..]
        else {
            return Err(format!("expected 13 columns in {line:?}").into());
        };
        Ok(Entry {
            quest,
            start_track,
            start_owner,
            at_least: at_least.parse()?,
            mission,
            track,
            owner,
            low: low.parse()?,
            high: high.parse()?,
            value: value.parse()?,
            crystal,
            status,
            text: serde_json::from_str(text)?,
        })
    })
    .collect()
}

/// The quests of one mission line, each with its stages in ascending value.
type Lines<'a> = BTreeMap<(&'a str, &'a str, &'a str), Vec<&'a Entry>>;

fn lines(entries: &[Entry]) -> Lines<'_> {
    let mut lines = Lines::new();
    for entry in entries.iter().filter(|entry| entry.status == "case") {
        lines
            .entry((entry.quest, entry.mission, entry.track))
            .or_default()
            .push(entry);
    }
    lines
}

/// The progress of pass `pass`: every mission at its stage of that number, or at its last one.
/// A track of two missions has the value of the first one.
fn stage(lines: &Lines<'_>, pass: usize) -> BTreeMap<String, (String, i64)> {
    let mut values = BTreeMap::new();
    for stages in lines.values() {
        if let Some(entry) = stages.get(pass.min(stages.len().saturating_sub(1))) {
            values
                .entry(entry.track.to_owned())
                .or_insert_with(|| (entry.owner.to_owned(), entry.value));
        }
    }
    for entry in lines.values().flatten() {
        values
            .entry(entry.start_track.to_owned())
            .or_insert_with(|| (entry.start_owner.to_owned(), entry.at_least));
    }
    values
}

fn quest_indexes() -> TestResult<BTreeMap<String, u32>> {
    let pin: serde_json::Value =
        serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let revision = pin["content_revision"]
        .as_str()
        .ok_or("expected a content revision in the World pin")?;
    let lowered = loader::load_embedded_quest_state(revision)
        .map_err(|error| format!("quest state catalogue: {error:?}"))?;
    let content = oteryn_gameplay_dispatch::gameplay_transport::quest_log::with_shared_seasons(
        log::loader::load_embedded_quest_log(&lowered)?.content,
    )
    .map_err(|error| format!("seasonal quest catalogue: {error:?}"))?;
    content
        .active()
        .quests()
        .iter()
        .enumerate()
        .map(|(index, quest)| Ok((quest.key.clone(), u32::try_from(index)?)))
        .collect()
}

/// The answer to one log command, or why the server refused it.
async fn ask(
    client: &mut DevClientSession,
    query: &wire::QuestLogQuery,
) -> TestResult<Result<wire::QuestLog, String>> {
    client.service_liveness(READ_PACE).await?;
    let payload = wire::encode_quest_log_query(query)
        .map_err(|error| format!("quest log query: {error:?}"))?;
    let reply = character_prep::command_unless_busy(
        client,
        journal::CAPABILITY_QUEST_LOG_V1,
        journal::COMMAND_TYPE_QUEST_LOG_QUERY,
        &payload,
    )
    .await?;
    if reply.status != CommandStatus::Accepted || !reply.payload.is_empty() {
        return Ok(Err(format!("{query:?} refused: {:?}", reply.status)));
    }
    let delta = client
        .session_mut()
        .read_gated_delta(journal::STATE_DOMAIN_QUEST_LOG, 1)
        .await?;
    wire::decode_quest_log(&delta.payload)
        .map(Ok)
        .map_err(|error| format!("quest log: {error:?}").into())
}

pub(super) async fn run(
    steps: &mut Steps,
    scene: &Scene<'_, '_>,
    (start, len): (usize, usize),
    started: std::time::Instant,
) {
    let Some((entries, indexes)) = steps
        .check("log-table", 60, async {
            Ok((entries()?, quest_indexes()?))
        })
        .await
    else {
        return;
    };
    let lines = lines(&entries);
    let passes = lines.values().map(Vec::len).max().unwrap_or(0);
    evidence(&format!(
        "a37 log-passes={passes} texts={} batch={start}:{len}",
        entries.len()
    ));
    if start == 0 {
        let mut without = false;
        for entry in entries.iter().filter(|entry| entry.status != "case") {
            without = true;
            evidence(&format!(
                "A37_BLOCKED quest={} mission={:?} track={} value={} reason={:?}",
                entry.quest, entry.mission, entry.track, entry.value, entry.status
            ));
        }
        if without {
            steps.blocked(
                &["log-texts-without-an-oracle"],
                "see the A37_BLOCKED lines",
            );
        }
    }
    for pass in (0..passes).skip(start).take(len) {
        let name: &'static str = Box::leak(format!("log/stage-{pass}").into_boxed_str());
        if started.elapsed() > ROW_TIME {
            steps.blocked(&[name], "the row time ended; start a batch here");
            continue;
        }
        let read = Box::pin(read_stage(scene, &lines, &indexes, pass));
        steps.check(name, 240, read).await;
    }
    if start + len > passes {
        ways(steps, scene.world).await;
    }
}

/// Seeds one stage of all missions, then compares every line of the log, and the tracked
/// missions of ten of the quests.
async fn read_stage(
    scene: &Scene<'_, '_>,
    lines: &Lines<'_>,
    indexes: &BTreeMap<String, u32>,
    pass: usize,
) -> TestResult {
    let values = stage(lines, pass);
    let seeds: Vec<Progress> = values
        .iter()
        .map(|(track, (quest, value))| Progress {
            quest: quest.clone(),
            track: track.clone(),
            value: *value,
        })
        .collect();
    let start = character_prep::home_temple(scene.clients, TALL, scene.world).await?;
    scene.reset(TALL, &seeds).await?;
    let wrong = visit(scene, TALL, start, &[], async |client| {
        let mut wrong = Vec::new();
        let quests: std::collections::BTreeSet<&str> =
            lines.keys().map(|(quest, ..)| *quest).collect();
        for &quest in &quests {
            let expected = visible(lines, &values, quest);
            let Some(&quest_index) = indexes.get(quest) else {
                wrong.push(format!(
                    "{quest}: expected in the log, this game has no such entry"
                ));
                continue;
            };
            match ask(client, &wire::QuestLogQuery::Quest { quest_index }).await? {
                Ok(log) => match log.view {
                    Some(wire::QuestLogView::Line(line)) => {
                        compare(quest, &expected, &line, &mut wrong);
                    }
                    other => wrong.push(format!("{quest}: expected its line, seen {other:?}")),
                },
                Err(why) if expected.is_empty() => evidence(&format!("a37 {quest}: {why}")),
                Err(why) => wrong.push(format!("{quest}: {why}")),
            }
        }
        let chosen: Vec<(u32, &str)> = quests
            .iter()
            .filter_map(|quest| Some((*indexes.get(*quest)?, *quest)))
            .filter(|(_, quest)| !visible(lines, &values, quest).is_empty())
            .cycle()
            .skip(pass * 10)
            .take(10.min(quests.len()))
            .collect::<BTreeMap<_, _>>()
            .into_iter()
            .collect();
        tracker(client, lines, &values, &chosen, &mut wrong).await?;
        Ok(wrong)
    })
    .await?;
    for error in &wrong {
        evidence(&format!("A37_LOG_WRONG stage={pass} {error}"));
    }
    if wrong.is_empty() {
        return Ok(());
    }
    Err(format!(
        "{} wrong lines at stage {pass} (A37_LOG_WRONG), first: {}",
        wrong.len(),
        wrong[0]
    )
    .into())
}

/// The entries that the log shows with these values (data/libs/functions/quests.lua:217-236).
fn visible<'a>(
    lines: &Lines<'a>,
    values: &BTreeMap<String, (String, i64)>,
    quest: &str,
) -> Vec<&'a Entry> {
    lines
        .iter()
        .filter(|(key, _)| key.0 == quest)
        .flat_map(|(_, stages)| stages)
        .filter(|entry| {
            let value = |track: &str| values.get(track).map_or(0, |row| row.1);
            value(entry.start_track) >= entry.at_least
                && value(entry.track) == entry.value
                && (entry.low..=entry.high).contains(&entry.value)
        })
        .copied()
        .collect()
}

fn compare(quest: &str, expected: &[&Entry], line: &wire::QuestLine, wrong: &mut Vec<String>) {
    for entry in expected {
        let right = line.missions.iter().any(|mission| {
            mission.name == entry.mission
                && mission.text == entry.text
                && mission.done == (entry.value == entry.high)
        });
        if !right {
            let seen: Vec<_> = line
                .missions
                .iter()
                .filter(|mission| mission.name == entry.mission)
                .collect();
            wrong.push(format!(
                "{quest} mission {:?} at {} of {}..{}: expected {:?} ({}), seen {seen:?}",
                entry.mission, entry.value, entry.low, entry.high, entry.text, entry.crystal
            ));
        }
    }
}

async fn tracker(
    client: &mut DevClientSession,
    lines: &Lines<'_>,
    values: &BTreeMap<String, (String, i64)>,
    chosen: &[(u32, &str)],
    wrong: &mut Vec<String>,
) -> TestResult {
    let quest_indexes = chosen.iter().map(|(index, _)| *index).collect();
    let tracked = match ask(client, &wire::QuestLogQuery::Track { quest_indexes }).await? {
        Ok(log) => log.tracked,
        Err(why) => {
            wrong.push(format!("tracker: {why}"));
            return Ok(());
        }
    };
    for &(index, quest) in chosen {
        let expected = visible(lines, values, quest);
        let Some(line) = tracked.iter().find(|line| line.quest_index == index) else {
            wrong.push(format!("tracker: expected {quest}, seen none"));
            continue;
        };
        let open = expected.iter().any(|entry| entry.value != entry.high);
        if open && line.missions.is_empty() {
            wrong.push(format!("tracker: expected a mission of {quest}, seen none"));
        }
        for mission in &line.missions {
            let named: Vec<_> = expected
                .iter()
                .filter(|entry| entry.mission == mission.name)
                .collect();
            if !named.is_empty() && !named.iter().any(|entry| entry.text == mission.text) {
                wrong.push(format!(
                    "tracker: {quest} mission {:?}: expected {:?}, seen {:?}",
                    mission.name, named[0].text, mission.text
                ));
            }
        }
    }
    Ok(())
}

/// Tracks the Ice Islands and paints three seals: the tracker and the log follow each step.
pub(super) async fn tracked_steps(scene: &Scene<'_, '_>) -> TestResult {
    const MISSION: &str = "/mission04";
    let entries = entries()?;
    let text = |value: i64| {
        entries
            .iter()
            .find(|entry| {
                entry.quest == ICE_LOG && entry.track.ends_with(MISSION) && entry.value == value
            })
            .map(|entry| (entry.mission, entry.text.clone(), entry.crystal))
            .ok_or_else(|| format!("expected a log text for mission04 = {value} in the table"))
    };
    let (painting, done) = (text(1)?, text(2)?);
    let index = *quest_indexes()?
        .get(ICE_LOG)
        .ok_or("expected the Ice Islands in the quest log of this game")?;
    let seals = MISSIONS
        .iter()
        .find(|mission| mission.name == "three-seals")
        .ok_or("expected the mission three-seals in the table")?;
    scene
        .reset(TALL, &progress(seals.quest, seals.prefix, seals.seeds))
        .await?;
    let last = seals.parts.len() - 1;
    for (step, part) in seals.parts.iter().enumerate() {
        let at = spot(part.at);
        let object = scene::find(scene.world, at, part.object)?;
        let start = scene::approach(scene.world, at, false)?;
        let items: &[(u32, u32)] = if step == 0 { &[(7253, 1)] } else { &[] };
        visit(scene, TALL, start, items, async |client| {
            scene.come_beside(client, at, false).await?;
            let track = wire::QuestLogQuery::Track {
                quest_indexes: vec![index],
            };
            let before = ask(client, &track).await??;
            shows(&before, index, &painting, false)
                .map_err(|error| format!("after {step} seals: {error}"))?;
            let mut seen = Seen::start(client);
            scene::use_object(client, scene.world, object, seals.tool, &mut seen).await?;
            seen.watch(client, Duration::from_secs(1)).await?;
            let (want, noted) = if step == last {
                (&done, true)
            } else {
                (&painting, false)
            };
            let line = wire::QuestLogQuery::Quest { quest_index: index };
            // The change itself can publish the log before the answer to this query.
            let mut result = Ok(());
            for _ in 0..3 {
                result = shows(&ask(client, &line).await??, index, want, noted);
                if result.is_ok() {
                    break;
                }
            }
            result.map_err(|error| format!("after {} seals: {error}", step + 1))?;
            let notice = "Your questlog has been updated.";
            if noted && !said(&seen, notice) {
                return Err(format!(
                    "expected {notice:?} (data/libs/functions/quests.lua:504), seen {seen:?}"
                )
                .into());
            }
            Ok(())
        })
        .await?;
    }
    Ok(())
}

fn shows(
    log: &wire::QuestLog,
    index: u32,
    (name, text, crystal): &(&str, String, &str),
    finished: bool,
) -> TestResult {
    // The tracker of this game goes on to the next mission, the log line keeps a finished one.
    let opened = match &log.view {
        Some(wire::QuestLogView::Line(line)) if finished => Some(line),
        _ => None,
    };
    let tracked = log.tracked.iter().chain(opened).any(|line| {
        line.quest_index == index
            && line
                .missions
                .iter()
                .any(|mission| mission.name == *name && mission.text == *text)
    });
    if tracked {
        return Ok(());
    }
    Err(format!("expected {name:?}: {text:?} in the tracker ({crystal}), seen {log:?}").into())
}

struct Way {
    key: &'static str,
    step: bool,
    from: TilePos,
    to: TilePos,
    crystal: &'static str,
}

fn position(text: &str) -> TestResult<TilePos> {
    let mut fields = text.split(',');
    let mut next = || fields.next().ok_or("expected x,y,z");
    Ok(TilePos {
        x: next()?.parse()?,
        y: next()?.parse()?,
        floor: -next()?.parse::<i8>()?,
    })
}

fn travel() -> TestResult<Vec<Way>> {
    include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tools/qualification/cue_audit/a37_ways.tsv"
    ))
    .lines()
    .skip(1)
    .map(|line| {
        let fields: Vec<&'static str> = line.split('\t').collect();
        let [key, trigger, from, to, crystal] = fields[..] else {
            return Err(format!("expected 5 columns in {line:?}").into());
        };
        Ok(Way {
            key,
            step: trigger == "step_in",
            from: position(from)?,
            to: position(to)?,
            crystal,
        })
    })
    .collect()
}

fn has_exit(world: &BundleWorld, at: TilePos) -> bool {
    world.base().tile(at.x, at.y, at.floor).is_some_and(|cell| {
        (0..16)
            .filter_map(|ordinal| cell.appearance(ordinal))
            .any(|id| EXITS.contains(&id))
    })
}

/// From every landing the served map has to lead on: to a far place, stairs or a ladder, or an
/// object of the table that carries the player away again. Nobody walks here; A32 plays the
/// travel itself, and the turtles and rooms of part 0 are played.
async fn ways(steps: &mut Steps, world: &BundleWorld) {
    let Some(travel) = steps.check("way-table", 20, async { travel() }).await else {
        return;
    };
    let mut landings: BTreeMap<TilePos, &Way> = BTreeMap::new();
    for way in &travel {
        landings.entry(way.to).or_insert(way);
    }
    for (landing, way) in landings {
        let name = format!("way/from-{}-{}-{}", landing.x, landing.y, -landing.floor);
        let checked = async {
            let out = route(world, landing, |at| {
                !near_floors(at, landing)
                    || has_exit(world, at)
                    || travel.iter().any(|other| {
                        let range = u16::from(!other.step);
                        near(at, other.from, range) && !near(other.to, landing, AWAY)
                    })
            });
            require(
                out.is_some(),
                (
                    "expected a way on from",
                    landing,
                    "where",
                    way.key,
                    "at",
                    way.from,
                    "leads, seen none on foot",
                    way.crystal,
                ),
            )
        };
        steps
            .check(Box::leak(name.into_boxed_str()), 20, checked)
            .await;
    }
}

fn near_floors(at: TilePos, landing: TilePos) -> bool {
    at.x.abs_diff(landing.x).max(at.y.abs_diff(landing.y)) <= AWAY
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tables_are_read() -> TestResult {
        let entries = entries()?;
        let lines = lines(&entries);
        assert!(!lines.is_empty() && !travel()?.is_empty());
        let values = stage(&lines, 0);
        assert!(
            lines
                .keys()
                .any(|(quest, ..)| !visible(&lines, &values, quest).is_empty())
        );
        Ok(())
    }
}
