//! Independent callback probes. A fresh quest state per case keeps refusal,
//! replay and random branches independent of a previous journey's verdict.
use super::super::seen::{Cue, Seen};
use super::*;
use crate::map::view::MapFacts;
use oteryn_protocol_oteryn::world_spatial::ActorPosition;

pub(super) struct Probe {
    callback: Value,
    audit: String,
    fixture: String,
    expected: Vec<(String, String)>,
}

pub(super) fn entries(root: &Path) -> TestResult<BTreeMap<String, Entry>> {
    let mut callbacks = BTreeMap::new();
    let mut register = |callback: &Value| {
        if let Some(key) = callback["key"].as_str()
            && callback["selector"].is_object()
        {
            callbacks.insert(key.to_owned(), callback.clone());
        }
    };
    for file in std::fs::read_dir(root.join("quests"))? {
        let path = file?.path();
        if path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().ends_with("callbacks.json"))
        {
            let doc: Value = serde_json::from_slice(&std::fs::read(path)?)?;
            for callback in doc["callbacks"].as_array().into_iter().flatten() {
                register(callback);
            }
        }
    }
    for doc in shards(&root.join("quests/world-callbacks"), "")? {
        for callback in doc
            .get("callbacks")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            register(callback);
        }
    }
    for doc in shards(&root.join("quests/authored-bindings"), "")? {
        for quest in array(&doc["quests"])? {
            for stage in array(&quest["stages"])? {
                register(&stage["trigger"]["callback"]);
            }
        }
    }
    let mut entries = BTreeMap::new();
    for line in include_str!("../../../../../tools/qualification/cue_audit/quest_cues.tsv").lines()
    {
        let Some(rest) = line.strip_prefix("probe\t") else {
            continue;
        };
        let fields: Vec<_> = rest.split('\t').collect();
        let [fixture, key, audit, expected] = fields.as_slice() else {
            return Err(format!("invalid probe {line}").into());
        };
        let (binding, point) = key
            .split_once('@')
            .map_or((*key, None), |(binding, point)| (binding, Some(point)));
        let mut callback = callbacks
            .get(binding)
            .ok_or_else(|| format!("unknown callback {key}"))?
            .clone();
        // The treasure binding identifies the chest, not the adjacent approach tile.
        if let Some(point) = point.filter(|_| !binding.contains("/first-dragon-treasure-")) {
            let at = coordinates(point)?;
            let selector = &mut callback["selector"];
            selector["position"] = serde_json::json!({"x":at.x,"y":at.y,"floor":-at.floor});
            // An ordinal from a different native placement is not portable.
            selector["native"] = Value::Null;
            selector["ordinal"] = Value::Null;
        }
        let probe = Probe {
            callback,
            audit: (*audit).into(),
            fixture: (*fixture).into(),
            expected: serde_json::from_str(expected)?,
        };
        let name = format!("probe.{fixture}.{key}");
        if probe.expected.is_empty()
            || entries
                .insert(name, Entry::Probe(Box::new(probe)))
                .is_some()
        {
            return Err(format!("empty or duplicate probe {line}").into());
        }
    }
    if entries.is_empty() {
        return Err("empty quest probe table".into());
    }
    Ok(entries)
}

fn coordinates(point: &str) -> TestResult<ActorPosition> {
    let mut fields = point.split(',');
    Ok(ActorPosition {
        x: fields.next().ok_or("missing x")?.parse()?,
        y: fields.next().ok_or("missing y")?.parse()?,
        floor: fields.next().ok_or("missing floor")?.parse()?,
    })
}

fn actor(at: TilePos) -> ActorPosition {
    ActorPosition {
        x: i32::from(at.x),
        y: i32::from(at.y),
        floor: -i16::from(at.floor),
    }
}

impl Probe {
    async fn prepare(&self, journey: &mut Journey<'_, '_>) -> TestResult {
        let quest = text(&self.callback["quest"])?;
        journey.reset_quest(quest, &[], &[]).await?;
        let mut branch = self.callback.clone();
        let mut needs = branch_item_needs(&branch)?;
        match self.fixture.as_str() {
            "fresh" | "exit-locked" => return Ok(()),
            "unmapped" => {
                branch["storage"][1]["minimum"] = 0.into();
                branch["storage"][1]["maximum"] = 0.into();
            }
            "wash" => {
                let track = branch["storage"]
                    .as_array_mut()
                    .and_then(|tracks| tracks.iter_mut().find(|t| t["set"] == 2))
                    .ok_or("missing trial track")?;
                track["minimum"] = 1.into();
                track["maximum"] = 1.into();
            }
            "rank" => {
                branch["storage"] = serde_json::json!([{
                    "track":"oteryn:quest-progress/quest/u9_60/bigfoots_burden/quest_line",
                    "minimum":1,"maximum":1
                }]);
            }
            "claimed" => {
                let storage = branch["storage"]
                    .as_array_mut()
                    .ok_or("missing replay storage")?;
                let first = storage
                    .iter_mut()
                    .find(|track| track["preserve"] != true && track["increment"] != true)
                    .ok_or("missing replay claim")?;
                let value = first["set"].as_i64().ok_or("missing replay value")?;
                first["minimum"] = value.into();
                first["maximum"] = value.into();
            }
            "flower" | "no-flower" | "crystal" | "no-crystal" => {
                let id = if self.fixture.ends_with("flower") {
                    34008
                } else {
                    16167
                };
                let count = u64::from(!self.fixture.starts_with("no-"));
                needs.insert(
                    format!("oteryn:item.tibia.i{id}"),
                    (count, if count == 0 { 0 } else { u64::MAX }),
                );
            }
            "exit-open" | "enter" | "finish" | "station" | "ready" | "machine" | "carried" => {}
            _ => return Err(format!("unknown quest fixture {}", self.fixture).into()),
        }
        let stock = journey.carried(needs.keys())?;
        for request in grant_requests(&item_shortfall(&needs, &stock)?)? {
            journey.grant_items(&request).await?;
        }
        journey.seed_isolated(quest, &[], Some(&branch)).await
    }

    async fn activate(&self, journey: &mut Journey<'_, '_>, target: TilePos) -> TestResult<String> {
        use oteryn_protocol_oteryn::world_object as wire;
        let tool = &self.callback["item_on_target"];
        let handle = if tool.is_object() {
            let id = item_id(text(&tool["item"])?)?;
            let reference = provisioning::item_reference(journey.items, id)?;
            let inventory = journey
                .client
                .inventory()
                .ok_or("missing-inventory-snapshot")?;
            Some(
                inventory
                    .entries
                    .iter()
                    .chain(inventory.equipment.iter().map(|slot| &slot.item))
                    .find(|item| item.item_definition_ref == reference)
                    .ok_or_else(|| {
                        format!("{} expected tool {id}, absent from inventory", self.audit)
                    })?
                    .handle,
            )
        } else {
            None
        };
        if self.fixture == "carried" {
            let (_, disposition, _) = character_prep::use_item_unless_busy(
                journey.client,
                handle.ok_or("missing carried tool")?,
                Duration::from_secs(5),
            )
            .await?;
            return Ok(format!("{disposition:?}"));
        }
        let ordinal = target_ordinal(journey.world, target, &self.callback["selector"])?;
        let placement =
            crate::map::view::placement_key(target, ordinal).ok_or("invalid probe placement")?;
        let mut key = journey.world.base().digest().to_vec();
        key.extend_from_slice(&placement.to_be_bytes());
        if let Some(handle) = handle {
            let intent = wire::UseIntent {
                target: wire::UseTarget::Item(handle),
                use_with: None,
                use_with_map_item: Some(wire::MapUseTarget::Object(wire::WorldObjectTarget {
                    placement: key,
                    expected_revision: 0,
                })),
                use_with_position: None,
            };
            let payload = wire::encode_item_use_intent(&intent)
                .map_err(|error| format!("tool intent {error:?}"))?;
            let result = character_prep::use_payload_unless_busy(journey.client, &payload).await?;
            return Ok(format!("{:?}", result.status));
        }
        Ok(format!(
            "{:?}",
            journey
                .client
                .session_mut()
                .use_object(&key, 0)
                .await?
                .disposition
        ))
    }

    async fn run_action(&self, journey: &mut Journey<'_, '_>, target: TilePos) -> TestResult {
        let selector = &self.callback["selector"];
        let step = self.callback["trigger"] == "step_in";
        let world = journey.world;
        let range = u16::try_from(self.callback["use_range"].as_u64().unwrap_or(1))?;
        let area = &self.callback["effects"]["direct_use_area"];
        let bounds = if self.fixture == "carried" && area.is_array() {
            Some((authored_tile(&area[0])?, authored_tile(&area[1])?))
        } else {
            None
        };
        let goal = |at: TilePos| {
            let dx = at.x.abs_diff(target.x);
            let dy = at.y.abs_diff(target.y);
            at.floor == target.floor
                && if let Some((lo, hi)) = bounds {
                    (lo.x..=hi.x).contains(&at.x) && (lo.y..=hi.y).contains(&at.y)
                } else if step {
                    u32::from(dx) + u32::from(dy) == 1
                } else if self.fixture == "carried" {
                    at == target
                } else {
                    dx <= range && dy <= range.min(5)
                }
        };
        let safe = |at: TilePos| {
            world
                .base()
                .tile(at.x, at.y, at.floor)
                .is_some_and(|tile| tile.walkable() && !tile.no_logout())
                && !world.facts().house_tile(at)
        };
        let direct_start = |excluded: Option<TilePos>| {
            let valid = |at: TilePos| Some(at) != excluded && safe(at) && goal(at);
            character_prep::nearby_start(world, target, valid)
                .or_else(|| (valid(target) && world.enterable(target)).then_some(target))
                .or_else(|| {
                    let (lo, hi) = bounds?;
                    (lo.x..=hi.x).find_map(|x| {
                        (lo.y..=hi.y)
                            .map(|y| TilePos {
                                x,
                                y,
                                floor: target.floor,
                            })
                            .find(|&at| valid(at) && world.enterable(at))
                    })
                })
        };
        let mut routed = false;
        let exit = self.fixture.starts_with("exit-");
        let start = if self.fixture == "enter" {
            TilePos {
                y: target.y - 1,
                ..target
            }
        } else if exit {
            target
        } else if self.fixture == "station" {
            TilePos {
                x: if target.x == 33273 { 33272 } else { 33263 },
                ..target
            }
        } else if self.fixture == "machine" {
            TilePos {
                x: 32870,
                y: 32723,
                floor: target.floor,
            }
        } else {
            routed = true;
            direct_start(None)
                .or_else(|| {
                    // A step-in still needs a real final STEP, even when the only
                    // admission tile is the trigger itself.
                    (step
                        && safe(target)
                        && world.enterable(target)
                        && route(world, target, goal).is_some())
                    .then_some(target)
                })
                .or_else(|| {
                    [0, -1, 1].into_iter().find_map(|offset| {
                        let center = TilePos {
                            floor: target.floor.checked_add(offset)?,
                            ..target
                        };
                        character_prep::nearby_start(world, center, |at| {
                            safe(at) && route(world, at, goal).is_some()
                        })
                    })
                })
                .ok_or("no walkable approach to quest callback")?
        };
        journey.relocate(start).await?;
        let mut admitted = tile(journey.client.world_spatial().actor_position)?;
        if routed
            && admitted != start
            && !goal(admitted)
            && let Some(alternate) = direct_start(Some(start))
        {
            journey.relocate(alternate).await?;
            admitted = tile(journey.client.world_spatial().actor_position)?;
        }
        let start = if routed && !goal(admitted) {
            let path = route(world, admitted, goal).ok_or_else(|| {
                format!(
                    "{} no route from admission {admitted:?} seeded {start:?}",
                    self.audit
                )
            })?;
            walk(journey.client, world, &path).await?;
            let reached = tile(journey.client.world_spatial().actor_position)?;
            if !goal(reached) {
                return Err(format!("{} missed approach {reached:?}", self.audit).into());
            }
            reached
        } else if routed {
            admitted
        } else {
            start
        };
        let direction = if exit {
            Some(StepDirection::West)
        } else if !step {
            None
        } else if start.x < target.x {
            Some(StepDirection::East)
        } else if start.x > target.x {
            Some(StepDirection::West)
        } else if start.y < target.y {
            Some(StepDirection::South)
        } else {
            Some(StepDirection::North)
        };
        journey
            .client
            .service_liveness(Duration::from_millis(200))
            .await?;
        let before = journey.client.world_spatial().actor_position;
        if before != actor(start) {
            return Err(format!("{} expected start {start:?} seen {before:?}", self.audit).into());
        }
        let held = inventory(journey.client)?;
        let mut seen = Seen::start(journey.client);
        let disposition = if let Some(direction) = direction {
            format!(
                "{:?}",
                journey.client.step_retrying(direction).await?.disposition
            )
        } else {
            self.activate(journey, target).await?
        };
        seen.watch(journey.client, Duration::from_millis(350))
            .await?;
        let after = journey.client.world_spatial().actor_position;
        let mut destination = None;
        let mut groups = BTreeMap::<String, Vec<Cue>>::new();
        for (kind, value) in &self.expected {
            let (group, kind) = kind.split_once('/').unwrap_or(("all", kind.as_str()));
            let cue = match kind {
                "west" => Cue::EffectAt(
                    ActorPosition {
                        x: before.x - 1,
                        ..before
                    },
                    value.parse()?,
                ),
                point if point.starts_with("arrival:") => {
                    let at = coordinates(&point[8..])?;
                    destination = Some(at);
                    Cue::EffectAt(at, value.parse()?)
                }
                point if point.starts_with("at:") => {
                    Cue::EffectAt(coordinates(&point[3..])?, value.parse()?)
                }
                "effect" => Cue::Effect(value.parse()?),
                "target" => Cue::EffectAt(actor(target), value.parse()?),
                "from" => Cue::EffectAt(before, value.parse()?),
                "player" => Cue::EffectAt(after, value.parse()?),
                "text" => Cue::Text(value.clone()),
                "advance" | "local:MonsterSay" | "local:MonsterYell" => {
                    Cue::TextAs(kind.to_owned(), value.clone())
                }
                _ => return Err(format!("unknown probe cue {kind}").into()),
            };
            groups.entry(group.to_owned()).or_default().push(cue);
        }
        let common = groups.remove("all").unwrap_or_default();
        let missing = seen.missing(&common);
        // Inventory independently identifies the random outcome. Do not
        // accept an utterance and effect taken from different rolls.
        let gained = inventory(journey.client)?;
        let mut valid = Vec::new();
        for (group, cues) in &groups {
            let mut matches = seen.missing(cues).is_empty();
            for (branch, item) in [("heart", 19077), ("stone", 15826)] {
                if groups.contains_key(branch) {
                    let reference = provisioning::item_reference(journey.items, item)?.get();
                    let quantity = held.get(&reference).copied().unwrap_or_default()
                        + u64::from(group == branch);
                    matches &= gained.get(&reference).copied().unwrap_or_default() == quantity;
                }
            }
            if matches {
                valid.push(group);
            }
        }
        let mixed = groups
            .iter()
            .any(|(group, cues)| !valid.contains(&group) && seen.missing(cues).len() != cues.len());
        let subject = format!(
            "audit={} fixture={} callback={} target={target:?} selector={selector} disposition={disposition} before={before:?} after={after:?}",
            self.audit, self.fixture, self.callback["key"]
        );
        evidence(&format!(
            "quest_probe {subject} expected={:?} seen={seen:?}",
            self.expected
        ));
        if destination.is_some_and(|at| at != after)
            || !missing.is_empty()
            || (!groups.is_empty() && (valid.len() != 1 || mixed))
        {
            return Err(format!(
                "missing={missing:?} disposition={disposition} destination={destination:?} {subject} expected one of {groups:?} seen={seen:?} inventory={held:?}->{gained:?}"
            )
            .into());
        }
        Ok(())
    }

    pub(super) async fn run(&self, journey: &mut Journey<'_, '_>) -> TestResult {
        let target = callback_target(journey.world, &self.callback["selector"])?;
        self.prepare(journey).await?;
        let result = self.run_action(journey, target).await;
        // The next seed logout cannot settle on a no-logout landing.
        let world = journey.world;
        let allowed = |at: TilePos| {
            world
                .base()
                .tile(at.x, at.y, at.floor)
                .is_some_and(|tile| !tile.no_logout())
        };
        let at = tile(journey.client.world_spatial().actor_position)?;
        if !allowed(at)
            && let Some(path) = route(world, at, allowed)
        {
            let exit = walk(journey.client, world, &path).await;
            return result.and(exit);
        }
        result
    }
}
