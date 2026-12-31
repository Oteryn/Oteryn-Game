//! Opt-in quest census and real-wire journey checks.
//! Quest state evidence comes from the receipt owner (0056_character_quest_state.sql:28).
//! Track deltas use the checked transition evaluator (crates/gameplay/quests/src/quest/mod.rs:775).
//! Journal expectations use the same projection as the server (crates/gameplay/quests/src/quest/log.rs:346).
//! Fixed chest reward placement and counts come from world_reward_claims.rs:119 and
//! the once-only claim owner (0012_reward_claim_backpack_mint.sql:18).
use super::*;
use crate::content::world_reward_claims::{self, BoundPlacement};
use oteryn_dev_client::{DevClientSession, client_runtime::npc_shop};
use oteryn_gameplay_quests::quest::{
    QuestStateCatalogue, QuestTransition,
    completion_sets::CompletionSet,
    loader::load_embedded_quest_state,
    log::{QuestLogContent, QuestLogFacts, QuestLogState},
};
use oteryn_protocol_oteryn::{attack, npc_service, world_object::UseDisposition};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeSet;

#[path = "full_row_quest_sweep_more.rs"]
mod more;

const BATCH_VARIABLE: &str = "OTERYN_E2E_QUEST_SWEEP_BATCH";
const BATCH_DEFAULT: (usize, usize) = (0, 3);
const CHARACTER: usize = 1;
const RECOVERY_CHARACTER: usize = 0;
/// One refused admission fails its own entry; this many in a row end the sweep.
const LOST_ADMISSIONS: u32 = 3;

fn quest_batch(value: Option<&str>) -> TestResult<(usize, usize)> {
    let Some(text) = value else {
        return Ok(BATCH_DEFAULT);
    };
    let number = |part: &str| {
        (!part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| part.parse::<usize>().ok())
            .flatten()
    };
    match text
        .split_once(':')
        .and_then(|(start, len)| Some((number(start)?, number(len)?)))
    {
        Some((start, len)) if len > 0 => Ok((start, len)),
        _ => Err(format!("invalid {BATCH_VARIABLE}: expected start:len with len > 0").into()),
    }
}

#[derive(Default)]
struct Tally {
    pass: usize,
    fail: usize,
    blocked: usize,
    skipped: usize,
    entries_pass: usize,
    entries_fail: usize,
    entries_blocked: usize,
    entries_skipped: usize,
    entry: EntryRows,
}

/// What the rows of the running entry showed; `Tally::close_entry` turns it into one verdict.
#[derive(Default)]
struct EntryRows {
    passed: bool,
    failed: Option<String>,
    gap: Option<String>,
    blocked: Option<String>,
    skipped: Option<String>,
}

impl EntryRows {
    /// A real failure wins over a harness limit, which wins over any step that passed.
    fn verdict(&self) -> (&'static str, &str) {
        if let Some(cause) = &self.failed {
            ("FAIL", cause)
        } else if let Some(cause) = self.gap.as_ref().or(self.blocked.as_ref()) {
            ("BLOCKED", cause)
        } else if self.passed {
            ("PASS", "none")
        } else {
            ("SKIPPED", self.skipped.as_deref().unwrap_or("no-step-ran"))
        }
    }
}

/// A limit of this harness (no driver, route, item or oracle), not a game or content failure.
fn harness_gap(cause: &str) -> bool {
    [
        "unsupported-",
        "missing-wire-",
        "fixture-",
        "branch-item-must-be-absent",
    ]
    .iter()
    .any(|prefix| cause.starts_with(prefix))
        || [
            "missing-authored-stage-driver",
            "classic-branch-input-unmapped",
            "access-reward-oracle-unavailable",
            "nested-reward-oracle-unavailable",
            "reward-trigger-replay-unsupported",
            "no-authored-predecessors-to-seed",
            "isolated-check-unsupported",
            "npc-topic-route-missing",
            "no-wire-route-in-served-bundle",
            "step-in-already-on-target",
            "branch-item-grant-too-large",
            "branch-item-giver-without-callback",
            "chest-prerequisite-stages-unreachable",
        ]
        .contains(&cause)
}

impl Tally {
    fn blocked(&mut self, key: &str, step: &str, root: &str) {
        self.blocked += 1;
        self.entry
            .blocked
            .get_or_insert_with(|| format!("blocked-by-QS.{key}.{root}"));
        evidence(&format!(
            "e2e_all scenario=QS.{key}.{step} status=FAIL seconds=0.000 evidence=mode=seeded,blocked-by-root cause=blocked-by-QS.{key}.{root}"
        ));
    }

    /// A step with no oracle for this quest is reported as not covered, never as PASS.
    fn skipped(&mut self, key: &str, step: &str, reason: &str) {
        self.skipped += 1;
        self.entry.skipped.get_or_insert_with(|| reason.to_owned());
        evidence(&format!(
            "e2e_all scenario=QS.{key}.{step} status=SKIPPED seconds=0.000 evidence=mode=seeded,content:{reason}"
        ));
    }

    fn row(&mut self, key: &str, step: &str, result: Result<(), &str>, seconds: f64) {
        let gap = result
            .err()
            .filter(|cause| harness_gap(cause))
            .map(|cause| format!("harness-gap.{cause}"));
        match (result, &gap) {
            (Ok(()), _) => self.entry.passed = true,
            (Err(_), Some(gap)) => {
                self.entry.gap.get_or_insert_with(|| gap.clone());
            }
            (Err(cause), None) => {
                self.entry.failed.get_or_insert_with(|| cause.to_owned());
            }
        }
        let result = result.map_err(|cause| gap.as_deref().unwrap_or(cause));
        let (status, detail) = match result {
            Ok(()) => {
                self.pass += 1;
                ("PASS", "wire-and-owner-oracles")
            }
            Err(cause) => {
                self.fail += 1;
                ("FAIL", cause)
            }
        };
        let cause = result
            .err()
            .map_or_else(String::new, |cause| format!(" cause={cause}"));
        evidence(&format!(
            "e2e_all scenario=QS.{key}.{step} status={status} seconds={seconds:.3} evidence=mode=seeded,{detail}{cause}"
        ));
    }

    fn begin_entry(&mut self) {
        self.entry = EntryRows::default();
    }

    /// The one verdict of the entry, counted so that the four totals add up to the entries.
    fn close_entry(&mut self, key: &str) {
        let entry = std::mem::take(&mut self.entry);
        let (verdict, cause) = entry.verdict();
        match verdict {
            "PASS" => self.entries_pass += 1,
            "FAIL" => self.entries_fail += 1,
            "BLOCKED" => self.entries_blocked += 1,
            _ => self.entries_skipped += 1,
        }
        evidence(&format!(
            "quest_sweep entry=QS.{key} verdict={verdict} cause={cause}"
        ));
    }
}

#[derive(Default)]
struct Quest {
    claims: Vec<String>,
    stages: Vec<Stage>,
    recipe_stages: Vec<String>,
    /// Callbacks the census cannot drive: key to the harness gap and, for a shared claim
    /// binding, the claim whose chest check would drive it instead.
    gaps: BTreeMap<String, (&'static str, Option<String>)>,
}

/// Callbacks whose quest is not in the census at all: key to the quest they name.
type Orphans = BTreeMap<String, String>;

enum Entry {
    Probe(Box<more::Probe>),
    Quest(Quest),
    ClassicReply {
        npc: String,
        branch: String,
        reply: Vec<String>,
    },
}

#[derive(Deserialize)]
struct Stage {
    key: String,
    completes: bool,
    trigger: Trigger,
}

#[derive(Deserialize)]
struct Trigger {
    kind: String,
    callback: Option<Value>,
    usage: Option<Value>,
    counter: Option<Value>,
    collection: Option<Value>,
    #[serde(default)]
    alternatives: Vec<Value>,
}

fn shards(root: &Path, prefix: &str) -> TestResult<Vec<Value>> {
    let mut paths = std::fs::read_dir(root)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<Vec<_>, _>>()?;
    paths.sort();
    paths
        .into_iter()
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
                && path
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with(prefix))
        })
        .map(|path| Ok(serde_json::from_slice(&std::fs::read(path)?)?))
        .collect()
}

fn text(value: &Value) -> TestResult<&str> {
    value
        .as_str()
        .ok_or_else(|| "missing content string".into())
}

fn array(value: &Value) -> TestResult<&[Value]> {
    value
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| "missing content array".into())
}

fn census(root: &Path) -> TestResult<(BTreeMap<String, Entry>, Orphans)> {
    let mut orphans = Orphans::new();
    let mut quests = BTreeMap::<String, Quest>::new();
    for shard in shards(&root.join("quests/definitions"), "quests-")? {
        for record in array(&shard["records"])? {
            let definition = &record["definition"];
            let key = text(&definition["identity"]["key"])?;
            let mut quest = Quest::default();
            for claim in definition["claims"].as_array().into_iter().flatten() {
                quest.claims.push(text(&claim["key"])?.to_owned());
            }
            for stage in definition["oteryn_recipe"]["payload"]["recipe"]["stages"]
                .as_array()
                .into_iter()
                .flatten()
            {
                quest.recipe_stages.push(text(&stage["key"])?.to_owned());
            }
            if quests.insert(key.to_owned(), quest).is_some() {
                return Err(format!("duplicate quest definition {key}").into());
            }
        }
    }
    for shard in shards(&root.join("quests/authored-bindings"), "")? {
        for binding in array(&shard["quests"])? {
            let quest = quests
                .entry(text(&binding["quest"])?.to_owned())
                .or_default();
            let stages: Vec<Stage> = serde_json::from_value(binding["stages"].clone())?;
            quest.stages.extend(stages);
        }
    }
    for name in [
        "authored-world-callbacks.json",
        "shared-access-callbacks.json",
        "shared-outfit-callbacks.json",
        "chosen-reward-callbacks.json",
        "shared-reward-callbacks.json",
        "questpc7-world-callbacks.json",
        "world-callbacks.json",
    ] {
        let document: Value =
            serde_json::from_slice(&std::fs::read(root.join("quests").join(name))?)?;
        for callback in array(&document["callbacks"])? {
            let Some(quest) = quests.get_mut(text(&callback["quest"])?) else {
                orphans.insert(
                    text(&callback["key"])?.to_owned(),
                    text(&callback["quest"])?.to_owned(),
                );
                continue;
            };
            let gap = match callback["trigger"].as_str() {
                Some("use" | "step_in") => None,
                None if callback["npc"].is_string() => None,
                None => Some("missing-wire-npc-driver"),
                Some(_) => Some("unsupported-wire-trigger"),
            };
            if let Some(gap) = gap {
                quest
                    .gaps
                    .insert(text(&callback["key"])?.to_owned(), (gap, None));
                continue;
            }
            let kind = match callback["trigger"].as_str() {
                Some("use") => "map_use",
                Some("step_in") => "step_in",
                _ => "npc_dialogue",
            };
            add_callback(quest, kind, callback.clone())?;
        }
    }
    // reward_callbacks.rs:546 lists the retained NPC registries admitted by the owner.
    for callback in oteryn_gameplay_quests::quest::reward_callbacks::load()? {
        let Some(quest) = quests.get_mut(&callback.quest) else {
            orphans.insert(callback.key.clone(), callback.quest.clone());
            continue;
        };
        if callback.carried_item.is_some() {
            quest.gaps.insert(
                callback.key.clone(),
                ("missing-wire-carried-item-driver", None),
            );
        } else if let Some(claim) = &callback.world_claim {
            quest.gaps.insert(
                callback.key.clone(),
                ("missing-wire-world-claim-driver", Some(claim.key.clone())),
            );
        } else if callback.npc.is_empty() {
            quest
                .gaps
                .insert(callback.key.clone(), ("missing-wire-npc-driver", None));
        } else {
            add_callback(quest, "npc_dialogue", serde_json::to_value(callback)?)?;
        }
    }
    let sets: BTreeMap<String, CompletionSet> =
        serde_json::from_slice(&std::fs::read(root.join("quests/claim-sets.json"))?)?;
    for (quest, set) in sets {
        quests.entry(quest).or_default().claims.extend(
            set.groups
                .iter()
                .flatten()
                .map(|marker| format!("oteryn:reward-claim.{}", marker.replace('/', "."))),
        );
    }
    let mut entries: BTreeMap<_, _> = quests
        .into_iter()
        .map(|(key, mut quest)| {
            quest.claims.sort();
            quest.claims.dedup();
            // A gap another source drives (a stage or a chest of the claim) is not one.
            let Quest {
                stages,
                claims,
                gaps,
                ..
            } = &mut quest;
            gaps.retain(|key, (_, claim)| {
                !claim.as_ref().is_some_and(|claim| claims.contains(claim))
                    && !stages.iter().any(|stage| {
                        stage
                            .trigger
                            .callback
                            .iter()
                            .chain(&stage.trigger.alternatives)
                            .any(|callback| callback["key"].as_str() == Some(key.as_str()))
                    })
            });
            (key, Entry::Quest(quest))
        })
        .collect();
    let classic: Value = serde_json::from_slice(&std::fs::read(
        root.join("dialogues/classic-quest-branches.json"),
    )?)?;
    for npc in array(&classic["npcs"])? {
        let npc_key = text(&npc["npc"])?;
        for branch in array(&npc["branches"])? {
            let branch_key = text(&branch["key"])?;
            let key = format!(
                "oteryn:reply.{}.{}",
                npc_key.trim_start_matches("oteryn:npc."),
                branch_key
            );
            let reply = Entry::ClassicReply {
                npc: npc_key.to_owned(),
                branch: branch_key.to_owned(),
                reply: serde_json::from_value(branch["reply"].clone())?,
            };
            if entries.insert(key.clone(), reply).is_some() {
                return Err(format!("duplicate classic dialogue branch {key}").into());
            }
        }
    }
    Ok((entries, orphans))
}

fn add_callback(quest: &mut Quest, kind: &str, callback: Value) -> TestResult {
    let key = text(&callback["key"])?;
    if quest.stages.iter().any(|stage| {
        stage
            .trigger
            .callback
            .iter()
            .chain(&stage.trigger.alternatives)
            .any(|existing| existing["key"].as_str() == Some(key))
    }) {
        return Ok(());
    }
    quest.stages.push(Stage {
        key: row_key(key),
        completes: callback["completes"].as_bool().unwrap_or(false),
        trigger: Trigger {
            kind: kind.to_owned(),
            callback: Some(callback),
            usage: None,
            counter: None,
            collection: None,
            alternatives: Vec::new(),
        },
    });
    Ok(())
}

#[derive(Deserialize)]
struct Offers {
    offers: Vec<Offer>,
}

#[derive(Deserialize)]
struct Offer {
    npc: String,
    keywords: Vec<String>,
    topic: u16,
    next_topic: u16,
}

fn load_offers(root: &Path) -> TestResult<Vec<Offer>> {
    let mut documents = shards(&root.join("quests/npc-offers"), "")?;
    for name in ["chosen-reward-offers.json", "shared-reward-offers.json"] {
        documents.push(serde_json::from_slice(&std::fs::read(
            root.join("quests").join(name),
        )?)?);
    }
    let mut offers = Vec::new();
    for document in documents {
        let document: Offers = serde_json::from_value(document)?;
        offers.extend(document.offers);
    }
    Ok(offers)
}

/// Authored callbacks also move the conversation (talk, then yes): their own topic edges.
fn callback_offers(entries: &BTreeMap<String, Entry>) -> Vec<Offer> {
    let mut offers = Vec::new();
    for entry in entries.values() {
        let Entry::Quest(quest) = entry else { continue };
        for stage in &quest.stages {
            for callback in stage
                .trigger
                .callback
                .iter()
                .chain(&stage.trigger.alternatives)
            {
                let (Some(npc), Some(topic), Some(next)) = (
                    callback["npc"].as_str(),
                    callback["topic"]
                        .as_u64()
                        .and_then(|n| u16::try_from(n).ok()),
                    callback["next_topic"]
                        .as_u64()
                        .and_then(|n| u16::try_from(n).ok()),
                ) else {
                    continue;
                };
                let Ok(keywords) =
                    serde_json::from_value::<Vec<String>>(callback["keywords"].clone())
                else {
                    continue;
                };
                offers.push(Offer {
                    npc: npc.to_owned(),
                    keywords,
                    topic,
                    next_topic: next,
                });
            }
        }
    }
    offers
}

// The conversation owner matches an offer's current topic before advancing it
// (dispatch/gameplay_transport/npc_command/reward_callbacks.rs).
fn offer_route<'a>(offers: &'a [Offer], npc: &str, target: u16) -> Option<Vec<&'a str>> {
    let mut queue = VecDeque::from([(0, Vec::new())]);
    let mut visited = std::collections::BTreeSet::from([0]);
    while let Some((topic, messages)) = queue.pop_front() {
        if topic == target {
            return Some(messages);
        }
        for offer in offers
            .iter()
            .filter(|offer| offer.npc == npc && offer.topic == topic)
        {
            if let Some(keyword) = offer.keywords.first()
                && visited.insert(offer.next_topic)
            {
                let mut next = messages.clone();
                next.push(keyword.as_str());
                queue.push_back((offer.next_topic, next));
            }
        }
    }
    None
}

#[derive(Default)]
struct Facts {
    state: Option<(String, bool)>,
    tracks: BTreeMap<String, i64>,
}

impl QuestLogFacts for Facts {
    fn track_value(&self, track: &str) -> Option<i64> {
        self.tracks.get(track).copied()
    }

    fn quest_state(&self, _: &str) -> Option<QuestLogState<'_>> {
        self.state
            .as_ref()
            .map(|(revision, completed)| QuestLogState {
                pinned_content_revision: revision,
                completed: *completed,
            })
    }
}

struct Journey<'a, 'scope> {
    clients: &'a SeamClients<'scope>,
    world: &'a BundleWorld,
    npcs: &'a oteryn_world_bundle::npc::Table,
    offers: &'a [Offer],
    talk_book: &'a oteryn_gameplay_npc::npc_talk::NpcTalkBook,
    db: &'a mut sqlx::PgConnection,
    character: &'a [u8],
    fixture_index: usize,
    log: &'a QuestLogContent,
    catalogue: &'a QuestStateCatalogue,
    items: &'a crate::content::item_ref::ItemDefinitionIndex,
    client: &'a mut DevClientSession,
    last_journal_query: &'a mut Option<tokio::time::Instant>,
    cue_failures: usize,
    reconnect: bool,
    /// Foreign-quest tracks an isolated run seeded and `run_entry` has yet to put back. `run`
    /// owns it, so a step cancelled by its deadline or a lost session cannot drop it.
    pending_undo: &'a mut ForeignUndo,
}

type Receipt = (bool, Vec<String>, Vec<i64>, Vec<i64>, i64);

impl Journey<'_, '_> {
    async fn receipts(&mut self, quest: &str, transition: &str) -> TestResult<Vec<Receipt>> {
        Ok(sqlx::query_as(
            "SELECT completes,track_keys,values_before,values_after,committed_at FROM game_character_quest_receipts
             WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2 AND transition_key=$3
             ORDER BY committed_character_revision DESC LIMIT 2",
        )
        .bind(self.character)
        .bind(quest)
        .bind(transition)
        .fetch_all(&mut *self.db)
        .await?)
    }

    async fn tracks(&mut self, quest: &str) -> TestResult<BTreeMap<String, i64>> {
        Ok(sqlx::query_as::<_, (String, i64)>(
            "SELECT track_key,value FROM game_character_quest_tracks
             WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2 ORDER BY track_key LIMIT 512",
        )
        .bind(self.character)
        .bind(quest)
        .fetch_all(&mut *self.db)
        .await?
        .into_iter()
        .collect())
    }

    async fn journal(
        &mut self,
    ) -> TestResult<Vec<oteryn_protocol_oteryn::quest_log::QuestListEntry>> {
        use oteryn_dev_client::client_runtime::quest_log as wire;
        let command = oteryn_protocol_oteryn::quest_log::encode_quest_log_query(
            &wire::QuestLogQuery::ListOnly,
        )
        .map_err(|error| format!("quest-list-command-{error:?}"))?;
        // connection/routing/quest_log.rs:21 admits two reads per one-second sliding window.
        if let Some(previous) = *self.last_journal_query {
            self.client
                .service_liveness(
                    (previous + Duration::from_millis(550))
                        .saturating_duration_since(tokio::time::Instant::now()),
                )
                .await?;
        }
        *self.last_journal_query = Some(tokio::time::Instant::now());
        let mut seen = seen::Seen::start(self.client);
        let reply = wire::send(self.client.session_mut(), &command).await?;
        seen.note(&self.client.take_events());
        evidence(&format!("quest_journal seen={seen:?}"));
        if reply.status != CommandStatus::Accepted {
            return Err("quest-list-refused".into());
        }
        match wire::decode_quest_log(&reply.payload)
            .map_err(|error| format!("quest-list-payload-{error:?}"))?
            .view
        {
            Some(wire::QuestLogView::List(list)) => Ok(list),
            _ => Err("quest-list-view-missing".into()),
        }
    }

    async fn check_log(&mut self, quest: &str) -> TestResult {
        let Some(index) = self
            .log
            .active()
            .quests()
            .iter()
            .position(|entry| entry.key == quest)
        else {
            self.journal().await?;
            return Ok(());
        };
        let entry = &self.log.active().quests()[index];
        let state = sqlx::query_as(
            "SELECT pinned_content_revision,completed_character_revision IS NOT NULL
             FROM game_character_quest_states WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2",
        )
        .bind(self.character)
        .bind(quest)
        .fetch_optional(&mut *self.db)
        .await?;
        let mut facts = Facts {
            state,
            tracks: BTreeMap::new(),
        };
        if let Some((track, _)) = &entry.start {
            let value: Option<i64> = sqlx::query_scalar(
                "SELECT value FROM game_character_quest_tracks
                 WHERE character_id=encode($1,'hex')::uuid AND track_key=$2",
            )
            .bind(self.character)
            .bind(track)
            .fetch_optional(&mut *self.db)
            .await?;
            facts
                .tracks
                .extend(value.map(|value| (track.clone(), value)));
        }
        let index = u32::try_from(index)?;
        let expected = self
            .log
            .list(&facts)
            .into_iter()
            .find(|entry| entry.index == index)
            .map(|entry| entry.completed);
        let actual = self
            .journal()
            .await?
            .into_iter()
            .find(|entry| entry.quest_index == index)
            .map(|entry| entry.completed);
        if actual != expected {
            return Err("quest-log-state-mismatch".into());
        }
        Ok(())
    }

    async fn approach(&mut self, target: TilePos, distance: u16) -> TestResult {
        let path = self
            .path_to(target, |at| {
                at.floor == target.floor
                    && at.x.abs_diff(target.x).max(at.y.abs_diff(target.y)) <= distance
            })
            .await?;
        walk(self.client, self.world, &path).await
    }

    /// The steps to `goal`. A target that no short walk reaches from here (another town, a door
    /// or a level gate on the way) gets a declared start a few tiles away; the last steps and
    /// the action itself still go over the wire.
    async fn path_to(
        &mut self,
        target: TilePos,
        goal: impl Fn(TilePos) -> bool,
    ) -> TestResult<Vec<StepDirection>> {
        let from = tile(self.client.world_spatial().actor_position)?;
        if let Some(path) = route(self.world, from, &goal)
            && path.len() <= LONGEST_WALK
        {
            return Ok(path);
        }
        let start = character_prep::placement_start(self.world, target, &goal)
            .or_else(|| character_prep::nearby_start(self.world, target, &goal))
            .ok_or("no-wire-route-in-served-bundle")?;
        self.relocate(start).await?;
        let from = tile(self.client.world_spatial().actor_position)?;
        route(self.world, from, &goal).ok_or_else(|| "no-wire-route-in-served-bundle".into())
    }

    async fn relocate(&mut self, start: TilePos) -> TestResult {
        harness_support::seed_logout(self.client).await?;
        character_prep::place_released_character(
            self.clients,
            self.fixture_index,
            "quest_sweep",
            start,
            "beside-the-step",
        )
        .await?;
        *self.client = connect_character(self.clients, 0x79, self.fixture_index).await?;
        Ok(())
    }

    /// Drive a counted kill or a carried collection. The stages before it and all but the last
    /// kill are seeded; the last kill, or the settlement of the granted items, is the server's.
    async fn goal(
        &mut self,
        quest: &str,
        stages: &[Stage],
        stage: &Stage,
        goal: &Value,
    ) -> TestResult {
        let index = stages
            .iter()
            .position(|candidate| std::ptr::eq(candidate, stage))
            .unwrap_or(0);
        if stage.trigger.counter.is_some() {
            self.last_kill(quest, &stages[..index], goal).await?;
        } else {
            self.collection(quest, &stages[..index], goal).await?;
        }
        self.check_log(quest).await
    }

    async fn collection(&mut self, quest: &str, before: &[Stage], goal: &Value) -> TestResult {
        let key = text(&goal["key"])?;
        if self.receipts(quest, key).await?.is_empty() {
            self.seed_isolated(quest, before, Some(goal)).await?;
            let mut plain = Vec::new();
            for item in array(&goal["items"])? {
                let name = text(&item["item"])?.to_owned();
                let count = item["count"].as_u64().ok_or("collection-count-missing")?;
                let Some(number) = item["key_number"].as_u64() else {
                    plain.push((name, count));
                    continue;
                };
                character_prep::seed_numbered_key(
                    self.clients,
                    self.fixture_index,
                    self.client,
                    item_id(&name)?,
                    u16::try_from(number)?,
                )
                .await?;
                *self.client = connect_character(self.clients, 0x7a, self.fixture_index).await?;
            }
            for request in grant_requests(&plain)? {
                self.grant_items(&request).await?;
            }
        }
        let tracks: BTreeMap<String, i64> = array(&goal["storage"])?
            .iter()
            .filter(|entry| entry["preserve"].as_bool() != Some(true))
            .filter_map(|entry| Some((entry["track"].as_str()?.to_owned(), entry["set"].as_i64()?)))
            .collect();
        self.await_tracks(&tracks, "collection-not-settled").await?;
        if self.receipts(quest, key).await?.len() != 1 {
            return Err("expected-collection-receipt-missing".into());
        }
        Ok(())
    }

    async fn await_tracks(
        &mut self,
        expected: &BTreeMap<String, i64>,
        cause: &'static str,
    ) -> TestResult {
        let keys: Vec<String> = expected.keys().cloned().collect();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
        while self.tracks_by_key(&keys).await? != *expected {
            if tokio::time::Instant::now() >= deadline {
                return Err(cause.into());
            }
            self.client
                .service_liveness(Duration::from_millis(100))
                .await?;
            self.client.take_events();
        }
        Ok(())
    }

    async fn last_kill(&mut self, quest: &str, before: &[Stage], goal: &Value) -> TestResult {
        if goal["encounter_source"].is_string() {
            // Only the boss room itself opens this counter.
            return Err("unsupported-wire-encounter-kill".into());
        }
        let creature = text(&goal["creature"])?;
        let track = text(&goal["track"])?;
        let gate = text(&goal["gate"])?;
        let gate_value = goal["gate_value"].as_i64().ok_or("kill-gate-missing")?;
        let maximum = goal["maximum"].as_i64().ok_or("kill-maximum-missing")?;
        let open = serde_json::json!({"storage": [
            {"track": gate, "minimum": gate_value, "maximum": gate_value},
            {"track": track, "minimum": maximum - 1, "maximum": maximum - 1},
        ]});
        self.seed_isolated(quest, before, Some(&open)).await?;
        if goal["death_area"].is_object() {
            let start = kill_ground(self.world, &goal["death_area"])?;
            self.relocate(start).await?;
        } else {
            creature_sweep::leave_protection_zone(self.client, self.world).await?;
        }
        creature_sweep::restore_fixture_health(self.client).await?;
        let session = uuid_text(self.client.join_snapshot().game_session_id.as_bytes());
        let answer = request_spawn(session, creature.to_owned()).await?;
        let foe = parse_spawned_entity(&answer)?;
        let modes = attack::FightModes {
            chase: attack::ChaseMode::Chase,
            ..attack::FightModes::DEFAULT
        };
        self.client.session_mut().set_fight_modes(&modes).await?;
        let mut combat = seen::Seen::start(self.client);
        let mut seen = false;
        let mut attacked = false;
        let deadline = tokio::time::Instant::now() + KILL_WINDOW;
        loop {
            self.client
                .service_liveness(Duration::from_millis(100))
                .await?;
            combat.note(&self.client.take_events());
            verdict::Harness::global().progress("quest-sweep-kill");
            let visible = self
                .client
                .world_entities()
                .is_some_and(|entities| entities.get(&foe).is_some());
            if seen && !visible {
                break;
            }
            seen |= visible;
            if visible && !attacked {
                let reply = self.client.session_mut().attack_target(Some(&foe)).await?;
                attacked = reply.disposition == attack::AttackIntentDisposition::Ok;
            }
            if tokio::time::Instant::now() >= deadline {
                let _ = self.client.session_mut().attack_target(None).await;
                return Err(if seen {
                    "quest-creature-not-killed"
                } else {
                    "quest-creature-not-visible"
                }
                .into());
            }
        }
        let _ = self.client.session_mut().attack_target(None).await;
        evidence(&format!("quest_kill quest={quest} seen={combat:?}"));
        let after = goal["advance_gate_to"].as_i64().unwrap_or(gate_value);
        self.await_tracks(
            &BTreeMap::from([(track.to_owned(), maximum), (gate.to_owned(), after)]),
            "last-kill-not-counted",
        )
        .await
    }

    async fn use_object(&mut self, placement: u64, trigger: &str) -> TestResult<UseDisposition> {
        let mut key = self.world.base().digest().to_vec();
        key.extend_from_slice(&placement.to_be_bytes());
        self.client.service_liveness(USE_PACE).await?;
        let seen = seen::Seen::start(self.client);
        let reply = self.client.session_mut().use_object(&key, 0).await?;
        interaction_sweep::observe(
            self.client,
            self.world,
            placement,
            trigger,
            true,
            seen,
            &mut self.cue_failures,
        )
        .await?;
        Ok(reply.disposition)
    }

    async fn use_terrain_tool(&mut self, placement: u64, tools: &[Value]) -> TestResult {
        let inventory = self
            .client
            .inventory()
            .ok_or("missing-inventory-snapshot")?;
        let mut handle = None;
        for tool in tools {
            let reference =
                provisioning::item_reference(self.items, item_id(text(&tool["key"])?)?)?;
            handle = inventory
                .entries
                .iter()
                .chain(inventory.equipment.iter().map(|entry| &entry.item))
                .find(|item| item.item_definition_ref == reference)
                .map(|item| item.handle);
            if handle.is_some() {
                break;
            }
        }
        self.use_carried_on_placement(placement, handle.ok_or("fixture-terrain-tool-missing")?)
            .await
    }

    async fn use_carried_on_placement(
        &mut self,
        placement: u64,
        handle: oteryn_protocol_oteryn::item_view::ItemHandle,
    ) -> TestResult {
        use oteryn_protocol_oteryn::world_object as wire;
        let mut key = self.world.base().digest().to_vec();
        key.extend_from_slice(&placement.to_be_bytes());
        let intent = wire::UseIntent {
            target: wire::UseTarget::Item(handle),
            use_with: None,
            use_with_map_item: Some(wire::MapUseTarget::Object(wire::WorldObjectTarget {
                placement: key,
                expected_revision: 0,
            })),
            use_with_position: None,
        };
        let payload =
            wire::encode_item_use_intent(&intent).map_err(|error| format!("{error:?}"))?;
        self.client.service_liveness(USE_PACE).await?;
        let seen = seen::Seen::start(self.client);
        let result = self
            .client
            .session_mut()
            .world_context_use(&payload)
            .await?;
        interaction_sweep::observe(
            self.client,
            self.world,
            placement,
            "tool",
            true,
            seen,
            &mut self.cue_failures,
        )
        .await?;
        let disposition = crate::qualification::decode_use_reply(&result.payload)
            .map_err(|error| format!("{error:?}"))?;
        if result.status != CommandStatus::Accepted || disposition != UseDisposition::Committed {
            return Err(format!("carried-use-refused-{:?}-{disposition:?}", result.status).into());
        }
        Ok(())
    }

    async fn npc_actor(&mut self, npc_key: &str) -> TestResult<oteryn_dev_client::EntityRef> {
        let npc = self
            .npcs
            .npcs
            .iter()
            .find(|npc| npc.key == npc_key)
            .ok_or("npc-not-in-served-bundle")?;
        let from = tile(self.client.world_spatial().actor_position)?;
        let placement = npc
            .placements
            .iter()
            .min_by_key(|p| {
                (
                    i16::from(p.floor).abs_diff(i16::from(from.floor)),
                    p.x.abs_diff(from.x).max(p.y.abs_diff(from.y)),
                )
            })
            .ok_or("npc-has-no-placement")?;
        let target = TilePos {
            x: placement.x,
            y: placement.y,
            floor: placement.floor,
        };
        let placements: Vec<TilePos> = npc
            .placements
            .iter()
            .map(|p| TilePos {
                x: p.x,
                y: p.y,
                floor: p.floor,
            })
            .collect();
        let name = self.talk_book.display_name(npc_key);
        self.approach(target, 3).await?;
        // A walking NPC is not on its placement tile: wait for the nearest one within the radius.
        let client = &mut *self.client;
        let mut found = None;
        wait_until(
            async || {
                let seen: Vec<_> = client
                    .world_entities()
                    .into_iter()
                    .flat_map(|entities| entities.iter())
                    .filter(|entity| entity.kind == oteryn_dev_client::EntityKind::Npc)
                    // Another NPC standing nearer is not this one.
                    .filter(|entity| {
                        let shown = entity
                            .display_name
                            .as_ref()
                            .and_then(|shown| shown.as_str().ok());
                        name.zip(shown).is_none_or(|(name, shown)| name == shown)
                    })
                    .map(|entity| {
                        (
                            entity.entity,
                            entity.position.x,
                            entity.position.y,
                            -entity.position.floor,
                        )
                    })
                    .collect();
                found = nearest_visible(&seen, &placements, NPC_RADIUS);
                if found.is_some() {
                    return Ok(true);
                }
                client.service_liveness(Duration::from_millis(50)).await?;
                client.take_events();
                Ok(false)
            },
            Duration::from_secs(5),
            "npc-not-visible",
        )
        .await?;
        found.ok_or_else(|| "npc-not-visible".into())
    }

    async fn talk(
        &mut self,
        actor: oteryn_dev_client::EntityRef,
        message: &str,
    ) -> TestResult<Vec<String>> {
        self.client.service_liveness(TALK_PACE).await?;
        let mut seen = seen::Seen::start(self.client);
        let result = npc_shop::talk(
            self.client.session_mut(),
            &npc_service::NpcTalkIntent {
                npc_actor: actor,
                text: message.to_owned(),
            },
        )
        .await?;
        if result != npc_service::NpcIntentDisposition::Ok {
            return Err("npc-talk-refused".into());
        }
        let delta = self
            .client
            .session_mut()
            .read_gated_delta(npc_service::STATE_DOMAIN_NPC_CONVERSATION, 1)
            .await?;
        let conversation = npc_service::decode_npc_conversation(&delta.payload)
            .map_err(|error| format!("npc-conversation-{error:?}"))?;
        seen.note(&self.client.take_events());
        for line in &conversation.lines {
            seen.answered(line.clone());
        }
        if seen.is_empty() {
            evidence(&format!(
                "UNEXPLAINED_SILENCE talk actor={actor:?} position={:?} message={message:?}",
                self.client.world_spatial().actor_position
            ));
        }
        evidence(&format!(
            "quest_talk actor={actor:?} message={message:?} seen={seen:?}"
        ));
        Ok(conversation.lines)
    }

    async fn classic(&mut self, npc: &str, branch: &str, expected: &[String]) -> TestResult {
        let seeded = classic_seeded_input(npc, branch);
        let messages = match &seeded {
            Some((messages, _)) => messages.as_slice(),
            None => classic_input(npc, branch).ok_or("classic-branch-input-unmapped")?,
        };
        if let Some((_, tracks)) = &seeded {
            if !self.npcs.npcs.iter().any(|candidate| candidate.key == npc) {
                return Err("npc-not-in-served-bundle".into());
            }
            let mut by_quest = BTreeMap::<_, BTreeMap<_, _>>::new();
            for (key, &value) in tracks {
                let declaration = self
                    .catalogue
                    .track(key)
                    .ok_or("classic-seed-track-absent")?;
                if !(declaration.min..=declaration.max).contains(&value) {
                    return Err("classic-seed-track-out-of-range".into());
                }
                by_quest
                    .entry(declaration.quest.clone())
                    .or_default()
                    .insert(key.clone(), value);
            }
            harness_support::seed_logout(self.client).await?;
            self.reconnect = true;
            wait_character_released(self.clients, self.fixture_index).await?;
            for (quest, expected) in by_quest {
                self.write_predecessor_tracks(&quest, &expected).await?;
            }
            *self.client = connect_character(self.clients, 0x72, self.fixture_index).await?;
            self.reconnect = false;
            evidence(&format!(
                "quest_sweep prerequisites mode=seeded npc={} branch={branch} seeded_tracks={}",
                row_key(npc),
                tracks.len()
            ));
        }
        let actor = self.npc_actor(npc).await?;
        self.talk(actor, npc_sweep::greeting(self.talk_book, npc))
            .await?;
        let mut lines = Vec::new();
        for message in messages {
            lines = self.talk(actor, message).await?;
        }
        if expected.is_empty()
            || !lines
                .windows(expected.len())
                .any(|window| window == expected)
        {
            return Err("classic-reply-mismatch".into());
        }
        Ok(())
    }

    async fn outfit_receipts(&mut self, keys: &[String]) -> TestResult<BTreeMap<String, i64>> {
        if keys.is_empty() {
            return Ok(BTreeMap::new());
        }
        Ok(sqlx::query_as::<_, (String, i64)>(
            "SELECT r.unlock_key, count(*) FROM game_account_appearance_unlock_receipts r
             JOIN game_account_appearance_unlocks u ON u.account_id = r.account_id
                 AND u.unlock_key = r.unlock_key
             WHERE r.account_id = (SELECT account_id FROM game_character_roots
                 WHERE character_id = encode($1, 'hex')::uuid)
                 AND r.unlock_key = ANY($2) AND r.source_kind = 'quest'
             GROUP BY r.unlock_key",
        )
        .bind(self.character)
        .bind(keys)
        .fetch_all(&mut *self.db)
        .await?
        .into_iter()
        .collect())
    }

    async fn drive_map_callback(
        &mut self,
        step_in: bool,
        callback: &Value,
    ) -> TestResult<Option<Replay<'static>>> {
        let selector = &callback["selector"];
        let target = callback_target(self.world, selector)?;
        let arrival = if callback["teleport"].is_object() {
            Some(authored_tile(&callback["teleport"])?)
        } else {
            None
        };
        if step_in {
            if tile(self.client.world_spatial().actor_position)? == target {
                return Err("step-in-already-on-target".into());
            }
            let mut path = self.path_to(target, |at| at == target).await?;
            let final_step = path.pop().ok_or("step-in-already-on-target")?;
            walk(self.client, self.world, &path).await?;
            let seen = seen::Seen::start(self.client);
            let outcome = self.client.step_retrying(final_step).await?;
            let (ordinal, event) = match target_ordinal(self.world, target, selector) {
                Ok(index) => (index, "step"),
                Err(_) => (0, "tile"),
            };
            let placement =
                crate::map::view::placement_key(target, ordinal).ok_or("invalid-step-placement")?;
            interaction_sweep::observe(
                self.client,
                self.world,
                placement,
                event,
                true,
                seen,
                &mut self.cue_failures,
            )
            .await?;
            step_in_moved(outcome.disposition)?;
            if let Some(arrival) = arrival {
                wait_arrival(self.client, arrival).await?;
            } else if tile(self.client.world_spatial().actor_position)? != target {
                return Err(format!(
                    "step expected {target:?} seen {:?}",
                    self.client.world_spatial().actor_position
                )
                .into());
            }
            Ok(None)
        } else {
            let ordinal = target_ordinal(self.world, target, selector)?;
            let placement = crate::map::view::placement_key(target, ordinal)
                .ok_or("invalid-target-placement")?;
            self.approach(target, 1).await?;
            if self.use_object(placement, "use").await? != UseDisposition::Committed {
                return Err("map-use-refused".into());
            }
            if let Some(arrival) = arrival {
                wait_arrival(self.client, arrival).await?;
            }
            Ok(Some(Replay::Use(placement)))
        }
    }

    async fn stage(&mut self, quest: &str, stage: &Stage, callback: &Value) -> TestResult {
        let transition = text(&callback["key"])?;
        let Some(definition) = self.catalogue.transition(transition) else {
            if stage.completes || !is_stateless_travel(stage, callback) {
                return Err("transition-not-admitted".into());
            }
            self.drive_map_callback(stage.trigger.kind == "step_in", callback)
                .await?;
            return self.check_log(quest).await;
        };
        if definition.quest != quest || definition.completes != stage.completes {
            return Err("authored-transition-mismatch".into());
        }
        let before = self.receipts(quest, transition).await?;
        if !before.is_empty() {
            // Starting a weekly programme can advance several quest bindings
            // in one server transaction. Verify the saved transition for each.
            if stage.trigger.kind == "task_board_use"
                && let [receipt] = before.as_slice()
            {
                let (_, keys, old, after, _) = receipt;
                let mut stored = self.tracks(quest).await?;
                if keys
                    .iter()
                    .zip(after)
                    .all(|(track, value)| stored.get(track) == Some(value))
                {
                    stored.extend(keys.iter().cloned().zip(old.iter().copied()));
                    if receipt_matches(receipt, self.catalogue, definition, &stored) {
                        return self.check_log(quest).await;
                    }
                }
            }
            return Err("stage-already-driven".into());
        }
        let before_tracks = self.tracks(quest).await?;
        let item_delta = stage_item_delta(self.items, callback);
        let outfit_keys = outfit_grant_keys(callback)?;
        let before_outfits = self.outfit_receipts(&outfit_keys).await?;
        if !before_outfits.is_empty() {
            return Err("fixture-outfit-already-granted".into());
        }
        let before_items = inventory(self.client)?;
        let before_xp = if definition.experience.is_some() {
            Some(experience(self.client).await?)
        } else {
            None
        };
        let replay = match stage.trigger.kind.as_str() {
            "npc_dialogue" => {
                let npc = text(&callback["npc"])?;
                let actor = self.npc_actor(npc).await?;
                let topic = u16::try_from(callback["topic"].as_u64().ok_or("missing-npc-topic")?)?;
                let route =
                    offer_route(self.offers, npc, topic).ok_or("npc-topic-route-missing")?;
                let keyword = array(&callback["keywords"])?
                    .first()
                    .ok_or("missing-npc-keyword")?;
                self.talk(actor, npc_sweep::greeting(self.talk_book, npc))
                    .await?;
                for message in route {
                    self.talk(actor, message).await?;
                }
                let keyword = text(keyword)?;
                let observed = self.talk(actor, keyword).await?;
                let expected: Vec<String> = serde_json::from_value(callback["reply"].clone())?;
                if expected.is_empty()
                    || !observed
                        .windows(expected.len())
                        .any(|window| window == expected)
                {
                    return Err("authored-reply-mismatch".into());
                }
                Some(Replay::Talk(actor, keyword))
            }
            "task_board_use" => {
                use oteryn_dev_client::client_runtime::task_board::task_board as wire;
                if callback["programme"].as_str() != Some("weekly") {
                    return Err("unsupported-task-board-programme".into());
                }
                let payload = wire::full::encode_request(&wire::full::Request {
                    action: 5,
                    selection: 0,
                    race: String::new(),
                })
                .map_err(|error| format!("task-board-request-{error:?}"))?;
                let mut seen = seen::Seen::start(self.client);
                let result = self
                    .client
                    .session_mut()
                    .settled_reply(
                        wire::CAPABILITY_TASK_BOARD_V1,
                        wire::COMMAND_TYPE_TASK_BOARD,
                        &payload,
                    )
                    .await?;
                seen.note(&self.client.take_events());
                evidence(&format!("quest_task_board quest={quest} seen={seen:?}"));
                if result.status != CommandStatus::Accepted {
                    return Err(format!("task-board-command-refused-{:?}", result.status).into());
                }
                let reply = wire::full::decode_reply(&result.payload)
                    .map_err(|error| format!("task-board-reply-{error:?}"))?;
                if reply.refusal != 0 || !reply.weekly.started {
                    return Err(format!("task-board-weekly-refused-{}", reply.refusal).into());
                }
                None
            }
            "door_use" => {
                let placement = callback["native_placement_key"]
                    .as_u64()
                    .ok_or("missing-door-placement")?;
                let (target, _) =
                    crate::map::view::placement_of(placement).ok_or("invalid-door-placement")?;
                let number = i64::from(u16::try_from(
                    callback["key_number"]
                        .as_u64()
                        .ok_or("missing-door-key-number")?,
                )?);
                let definitions: Vec<String> = sqlx::query_scalar(
                    "SELECT i.definition_production_key
                     FROM game_quest_callback_carried(encode($1, 'hex')::uuid, encode($2, 'hex')::uuid) c
                     JOIN game_item_instances i ON i.item_instance_id = c.item
                     JOIN game_item_keys k ON k.item_instance_id = c.item
                     WHERE k.key_number = $3 AND i.lifecycle = 1 LIMIT 2",
                )
                .bind(self.character)
                .bind(self.clients.world.as_slice())
                .bind(number)
                .fetch_all(&mut *self.db)
                .await?;
                let [key] = definitions.as_slice() else {
                    return Err("fixture-door-key-missing-or-ambiguous".into());
                };
                let reference = provisioning::item_reference(self.items, item_id(key)?)?;
                self.approach(target, 1).await?;
                let inventory = self
                    .client
                    .inventory()
                    .ok_or("missing-inventory-snapshot")?;
                let mut matches = inventory
                    .entries
                    .iter()
                    .chain(inventory.equipment.iter().map(|entry| &entry.item))
                    .filter(|item| item.item_definition_ref == reference);
                let handle = matches.next().ok_or("fixture-door-key-not-visible")?.handle;
                if matches.next().is_some() {
                    return Err("fixture-door-key-wire-handle-ambiguous".into());
                }
                self.use_carried_on_placement(placement, handle).await?;
                None
            }
            "terrain_use" => {
                let placement = callback["placement_key"]
                    .as_u64()
                    .ok_or("missing-terrain-placement")?;
                let (target, _) =
                    crate::map::view::placement_of(placement).ok_or("invalid-terrain-placement")?;
                self.approach(target, 1).await?;
                self.use_terrain_tool(placement, array(&callback["tools"])?)
                    .await?;
                None
            }
            "map_use" | "step_in" => {
                self.drive_map_callback(stage.trigger.kind == "step_in", callback)
                    .await?
            }
            _ => return Err("unsupported-wire-trigger".into()),
        };
        let receipts = self.receipts(quest, transition).await?;
        if !matches!(receipts.as_slice(), [receipt] if receipt_matches(receipt, self.catalogue, definition, &before_tracks))
        {
            return Err("expected-stage-receipt-missing".into());
        }
        self.check_log(quest).await?;
        let item_delta = item_delta?;
        let xp_delta = definition.experience;
        if item_delta.is_empty() && xp_delta.is_none() && outfit_keys.is_empty() {
            return Ok(());
        }
        let after_outfits = self.outfit_receipts(&outfit_keys).await?;
        if outfit_keys
            .iter()
            .any(|key| after_outfits.get(key) != Some(&1))
        {
            return Err("exact-quest-outfit-reward-missing".into());
        }
        let after_items = wait_inventory(self.client, &before_items, &item_delta).await?;
        let after_xp = match before_xp.zip(xp_delta) {
            Some((before, delta)) => {
                let actual = experience(self.client).await?;
                if actual.checked_sub(before) != Some(u64::try_from(delta)?) {
                    return Err("exact-quest-xp-reward-missing".into());
                }
                Some(actual)
            }
            None => None,
        };
        let replay = replay.ok_or("reward-trigger-replay-unsupported")?;
        let refused = match replay {
            Replay::Use(placement) => {
                self.use_object(placement, "repeat").await? == UseDisposition::NothingToUse
            }
            Replay::Talk(actor, keyword) => {
                self.client.service_liveness(TALK_PACE).await?;
                let mut seen = seen::Seen::start(self.client);
                let reply = npc_shop::talk(
                    self.client.session_mut(),
                    &npc_service::NpcTalkIntent {
                        npc_actor: actor,
                        text: keyword.to_owned(),
                    },
                )
                .await?;
                seen.note(&self.client.take_events());
                evidence(&format!("quest_talk_replay actor={actor:?} seen={seen:?}"));
                reply == npc_service::NpcIntentDisposition::Rejected
            }
        };
        self.check_log(quest).await?;
        if !refused
            || self.outfit_receipts(&outfit_keys).await? != after_outfits
            || inventory(self.client)? != after_items
            || self.receipts(quest, transition).await? != receipts
        {
            return Err("duplicate-authored-reward-not-refused".into());
        }
        if let Some(after) = after_xp
            && experience(self.client).await? != after
        {
            return Err("duplicate-quest-xp-awarded".into());
        }
        Ok(())
    }

    async fn tracks_by_key(&mut self, keys: &[String]) -> TestResult<BTreeMap<String, i64>> {
        Ok(sqlx::query_as::<_, (String, i64)>(
            "SELECT track_key,value FROM game_character_quest_tracks
             WHERE character_id=encode($1,'hex')::uuid AND track_key=ANY($2) ORDER BY track_key LIMIT 512",
        )
        .bind(self.character)
        .bind(keys)
        .fetch_all(&mut *self.db)
        .await?
        .into_iter()
        .collect())
    }

    /// The carried count of each item key, as the session sees its inventory.
    fn carried<'k>(
        &self,
        keys: impl Iterator<Item = &'k String>,
    ) -> TestResult<BTreeMap<String, u64>> {
        let held = inventory(self.client)?;
        keys.map(|key| {
            let reference = provisioning::item_reference(self.items, item_id(key)?)?.get();
            Ok((key.clone(), held.get(&reference).copied().unwrap_or(0)))
        })
        .collect()
    }

    // As in postgres_tests/grizzly_durability.rs:277, only predecessor facts
    // use the disposable fixture connection. Admission and all final-step and
    // reward writes run with the node's normal owners and triggers enabled.
    // `branch` adds the prerequisites of one alternative, on tracks of any quest; the foreign
    // rows join `pending_undo` with their earlier value, for `run_entry` to restore.
    async fn seed_predecessors(
        &mut self,
        quest: &str,
        stages: &[Stage],
        branch: Option<&Value>,
    ) -> TestResult {
        let current = self.tracks(quest).await?;
        let mut receipted = BTreeSet::new();
        for stage in stages {
            if let Some(callback) = &stage.trigger.callback {
                let key = text(&callback["key"])?;
                if !self.receipts(quest, key).await?.is_empty() {
                    receipted.insert(key.to_owned());
                }
            }
        }
        let mut original = BTreeMap::new();
        if let Some(branch) = branch {
            let keys: Vec<String> = branch_ranges(branch)?.into_keys().collect();
            original = self.tracks_by_key(&keys).await?;
        }
        let (rows, undo) = seed_plan(
            self.catalogue,
            quest,
            stages,
            branch,
            &current,
            &receipted,
            &original,
            now_seconds()?,
        )?;
        if rows.is_empty() {
            return Err("no-authored-predecessors-to-seed".into());
        }
        harness_support::seed_logout(self.client).await?;
        wait_character_released(self.clients, self.fixture_index).await?;
        // Recorded before the write, so a failed commit, reconnect or deadline after it cannot
        // lose the restore; putting back a row the write never reached leaves it as it is.
        let foreign = undo.len();
        record_foreign_undo(self.pending_undo, undo);
        let result = self
            .write_seed_rows(&rows.values().cloned().collect::<Vec<_>>())
            .await;
        *self.client = connect_character(self.clients, 0x72, self.fixture_index).await?;
        result?;
        evidence(&format!(
            "quest_sweep prerequisites mode=seeded quest={} seeded_tracks={} foreign_tracks={foreign}",
            row_key(quest),
            rows.len(),
        ));
        Ok(())
    }

    /// `seed_predecessors` for an isolated run, where nothing to seed is not an error.
    async fn seed_isolated(
        &mut self,
        quest: &str,
        stages: &[Stage],
        branch: Option<&Value>,
    ) -> TestResult {
        match self.seed_predecessors(quest, stages, branch).await {
            Err(error) if error.to_string() == "no-authored-predecessors-to-seed" => Ok(()),
            other => other,
        }
    }

    async fn write_predecessor_tracks(
        &mut self,
        quest: &str,
        expected: &BTreeMap<String, i64>,
    ) -> TestResult {
        let rows: Vec<SeedRow> = expected
            .iter()
            .map(|(track, value)| SeedRow {
                quest: quest.to_owned(),
                track: track.clone(),
                value: *value,
            })
            .collect();
        self.write_seed_rows(&rows).await
    }

    async fn write_seed_rows(&mut self, rows: &[SeedRow]) -> TestResult {
        let mut tx = self.db.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        for row in rows {
            write_track(&mut tx, self.character, row).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Puts the tracks of other quests that an isolated run seeded back as they were, so they do
    /// not leak into the sweep entry of the quest that owns them. A session that a deadline or a
    /// failed reconnect left logged out or unusable cannot log out: its release is awaited
    /// instead. What is not restored stays pending.
    async fn restore_foreign_tracks(&mut self) -> TestResult {
        if self.pending_undo.is_empty() {
            return Ok(());
        }
        let logout = tokio::time::timeout(
            Duration::from_secs(10),
            harness_support::seed_logout(self.client),
        )
        .await;
        if let Ok(Err(_)) = logout {
            return Err("restore-logout-refused".into());
        }
        wait_character_released(self.clients, self.fixture_index).await?;
        // Cloned, not taken: a deadline that drops this future mid-write keeps the list pending.
        let undo = self.pending_undo.clone();
        let restored = async {
            let mut tx = self.db.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            for (row, before) in &undo {
                match before {
                    Some(value) => {
                        let row = SeedRow {
                            value: *value,
                            ..row.clone()
                        };
                        write_track(&mut tx, self.character, &row).await?;
                    }
                    None => {
                        sqlx::query(
                            "DELETE FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid
                             AND track_key=$2 AND quest_key=$3",
                        )
                        .bind(self.character)
                        .bind(&row.track)
                        .bind(&row.quest)
                        .execute(&mut *tx)
                        .await?;
                    }
                }
            }
            tx.commit().await?;
            TestResult::Ok(())
        }
        .await;
        if restored.is_ok() {
            self.pending_undo.clear();
        }
        match connect_character(self.clients, 0x76, self.fixture_index).await {
            Ok(client) => {
                *self.client = client;
                restored
            }
            Err(error) => restored.and(Err(error)),
        }
    }

    /// Gives an exclusive alternative a fresh quest state: the quest's receipts, tracks, state,
    /// shared claims and outfit grants are cleared while the character is offline, then the
    /// session is rebuilt.
    async fn reset_quest(
        &mut self,
        quest: &str,
        claims: &[String],
        outfits: &[String],
    ) -> TestResult {
        harness_support::seed_logout(self.client).await?;
        wait_character_released(self.clients, self.fixture_index).await?;
        let cleared = self.clear_quest_rows(quest, claims, outfits).await;
        *self.client = connect_character(self.clients, 0x75, self.fixture_index).await?;
        cleared
    }

    async fn clear_quest_rows(
        &mut self,
        quest: &str,
        claims: &[String],
        outfits: &[String],
    ) -> TestResult {
        let mut tx = self.db.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "DELETE FROM game_character_quest_receipts WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2",
        )
        .bind(self.character)
        .bind(quest)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "DELETE FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2",
        )
        .bind(self.character)
        .bind(quest)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "DELETE FROM game_character_quest_states WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2",
        )
        .bind(self.character)
        .bind(quest)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "DELETE FROM game_reward_claims WHERE character_id=encode($1,'hex')::uuid
             AND claim_family='RewardClaim' AND claim_production_key=ANY($2)",
        )
        .bind(self.character)
        .bind(claims)
        .execute(&mut *tx)
        .await?;
        // Exactly what `outfit_receipts` reads: the account's quest-sourced grants of this
        // quest's outfit and addon keys. The unlock rows go first; they reference the receipts.
        sqlx::query(
            "DELETE FROM game_account_appearance_unlocks u USING game_account_appearance_unlock_receipts r
             WHERE u.grant_occurrence_id = r.grant_occurrence_id AND u.account_id = r.account_id
                 AND u.unlock_key = r.unlock_key AND r.source_kind = 'quest' AND r.unlock_key = ANY($2)
                 AND r.account_id = (SELECT account_id FROM game_character_roots
                     WHERE character_id = encode($1, 'hex')::uuid)",
        )
        .bind(self.character)
        .bind(outfits)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "DELETE FROM game_account_appearance_unlock_receipts
             WHERE source_kind = 'quest' AND unlock_key = ANY($2)
                 AND account_id = (SELECT account_id FROM game_character_roots
                     WHERE character_id = encode($1, 'hex')::uuid)",
        )
        .bind(self.character)
        .bind(outfits)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Mints the items the quest never hands out again through the qualification fixture's
    /// audited control request, then reloads the session so it carries them.
    async fn grant_items(&mut self, items: &[(u32, u32)]) -> TestResult {
        let socket = required("NODE_BOOT_CONTROL_SOCKET")?;
        let session = uuid_text(self.client.join_snapshot().game_session_id.as_bytes());
        let script = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tools/qualification/node_boot/provision.py");
        let spec = items
            .iter()
            .map(|(id, count)| format!("{id}:{count}"))
            .collect::<Vec<_>>()
            .join(",");
        let status = tokio::task::spawn_blocking(move || {
            provision_python()
                .arg(script)
                .args(["--socket", &socket, "--session", &session, "--items", &spec])
                .status()
        })
        .await??;
        if !status.success() {
            return Err("branch-item-grant-refused".into());
        }
        harness_support::seed_logout(self.client).await?;
        wait_character_released(self.clients, self.fixture_index).await?;
        *self.client = connect_character(self.clients, 0x77, self.fixture_index).await?;
        Ok(())
    }

    /// Runs one exclusive alternative on a clean character for the quest: what the main journey
    /// consumed that this branch needs is handed back by replaying the authored stages that give
    /// it, then the earlier stages and the branch's own prerequisites are seeded.
    async fn isolate(&mut self, key: &str, quest: &Quest, check: &Check<'_>) -> TestResult {
        // The inventory is read before the reset, which leaves it as the main journey left it.
        let (prefix, givers, grants, branch) = match &check.action {
            Action::Stage(stage, callback) => {
                let index = quest
                    .stages
                    .iter()
                    .position(|candidate| std::ptr::eq(candidate, *stage))
                    .unwrap_or(0);
                let needs = branch_item_needs(callback)?;
                let stock = self.carried(plan_item_keys(&quest.stages, index, &needs).iter())?;
                let missing = item_shortfall(&needs, &stock)?;
                let (givers, grants) = replay_plan(&quest.stages, index, &missing, &stock)?;
                (index, givers, grant_requests(&grants)?, Some(*callback))
            }
            Action::Chest(_, chest) => (
                chest_prefix(
                    self.catalogue,
                    key,
                    &quest.stages,
                    chest.placement.quest_transition.as_deref(),
                    now_seconds()?,
                )?,
                Vec::new(),
                Vec::new(),
                None,
            ),
            _ => return Err("isolated-check-unsupported".into()),
        };
        self.reset_quest(key, &quest.claims, &quest_outfit_keys(quest)?)
            .await?;
        // The foreign tracks seeded below are put back by `run_entry`, outside this step's window.
        for request in &grants {
            self.grant_items(request).await?;
        }
        for giver in givers {
            let stage = &quest.stages[giver];
            let callback = stage
                .trigger
                .callback
                .as_ref()
                .ok_or("branch-item-giver-without-callback")?;
            let (scope, own) = giver_seed_scope(&quest.stages, giver, callback);
            self.seed_isolated(key, scope, own).await?;
            self.stage(key, stage, callback).await?;
        }
        self.seed_isolated(key, &quest.stages[..prefix], branch)
            .await?;
        match &check.action {
            Action::Stage(stage, callback) => self.stage(key, stage, callback).await,
            Action::Chest(claim, chest) => self.chest(key, claim, chest).await,
            _ => Err("isolated-check-unsupported".into()),
        }
    }

    async fn claimed(&mut self, claim: &str) -> TestResult<bool> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM game_reward_claims WHERE character_id=encode($1,'hex')::uuid
             AND claim_family='RewardClaim' AND claim_production_key=$2)",
        )
        .bind(self.character)
        .bind(claim)
        .fetch_one(&mut *self.db)
        .await?)
    }

    async fn chest(&mut self, quest: &str, claim: &str, chest: &BoundPlacement) -> TestResult {
        if chest.reward_callback.is_some() || !chest.contents.is_empty() {
            return Err("unsupported-chest-reward-shape".into());
        }
        let [reward] = chest.placement.items.as_slice() else {
            return Err("unsupported-chest-reward-shape".into());
        };
        let reference =
            provisioning::item_reference(self.items, item_id(reward.item.key().as_str())?)?.get();
        let target = TilePos {
            x: chest.cell.x,
            y: chest.cell.y,
            floor: chest.cell.floor,
        };
        self.approach(target, 1).await?;
        if self.claimed(claim).await? {
            return Err("shared-claim-already-consumed".into());
        }
        let before_tracks = self.tracks(quest).await?;
        let before = inventory(self.client)?;
        if self.use_object(chest.bundle_placement_key, "use").await? != UseDisposition::Committed {
            return Err("first-chest-use-refused".into());
        }
        let delta = BTreeMap::from([(reference, i64::from(reward.count))]);
        let after = wait_inventory(self.client, &before, &delta).await?;
        if !self.claimed(claim).await? {
            return Err("durable-claim-missing".into());
        }
        let transition = chest.placement.quest_transition.as_deref();
        if let Some(transition) = transition {
            let expected = self
                .catalogue
                .transition(transition)
                .ok_or("chest-transition-not-admitted")?;
            let receipts = self.receipts(quest, transition).await?;
            if !matches!(receipts.as_slice(), [receipt] if receipt_matches(receipt, self.catalogue, expected, &before_tracks))
            {
                return Err("expected-chest-transition-missing".into());
            }
        }
        self.check_log(quest).await?;

        if self
            .use_object(chest.bundle_placement_key, "repeat")
            .await?
            != UseDisposition::NothingToUse
            || inventory(self.client)? != after
            || !self.claimed(claim).await?
        {
            return Err("duplicate-chest-claim-not-refused".into());
        }
        if let Some(transition) = transition
            && self.receipts(quest, transition).await?.len() != 1
        {
            return Err("duplicate-chest-transition".into());
        }
        self.check_log(quest).await
    }
}

/// Put the released fixture at the authored start of `quest` and return its journal index.
pub(super) async fn seed_started_quest(
    clients: &SeamClients<'_>,
    index: usize,
    quest: &str,
) -> TestResult<u32> {
    let lowered = load_embedded_quest_state(SERVED_CONTENT_REVISION)
        .map_err(|error| format!("quest state catalogue: {error:?}"))?;
    let log =
        oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&lowered)?.content;
    let (journal, entry) = log
        .active()
        .quests()
        .iter()
        .enumerate()
        .find(|(_, entry)| entry.key == quest)
        .ok_or("seeded quest has no journal")?;
    let (track, value) = entry.start.clone().ok_or("seeded quest has no start")?;
    wait_character_released(clients, index).await?;
    let row = SeedRow {
        quest: quest.to_owned(),
        track,
        value,
    };
    let write = async {
        let mut db = sqlx::PgConnection::connect(clients.url).await?;
        let mut tx = db.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        write_track(&mut tx, clients.characters[index].as_slice(), &row).await?;
        tx.commit().await?;
        TestResult::Ok(())
    };
    within_fixture_database("started quest seed", write).await??;
    Ok(u32::try_from(journal)?)
}

pub(super) async fn write_track(
    tx: &mut sqlx::PgConnection,
    character: &[u8],
    row: &SeedRow,
) -> TestResult {
    let changed = sqlx::query(
        "INSERT INTO game_character_quest_tracks(character_id,track_key,quest_key,value,committed_character_revision)
         SELECT character_id,$2,$3,$4,character_revision FROM game_character_roots
         WHERE character_id=encode($1,'hex')::uuid
         ON CONFLICT(character_id,track_key) DO UPDATE SET value=EXCLUDED.value,
         committed_character_revision=EXCLUDED.committed_character_revision
         WHERE game_character_quest_tracks.quest_key=EXCLUDED.quest_key",
    )
    .bind(character)
    .bind(&row.track)
    .bind(&row.quest)
    .bind(row.value)
    .execute(tx)
    .await?;
    if changed.rows_affected() != 1 {
        return Err("fixture-predecessor-write-refused".into());
    }
    Ok(())
}

// world_callbacks/clock.rs:46 distinguishes travel from callbacks that need a durable receipt.
fn is_stateless_travel(stage: &Stage, callback: &Value) -> bool {
    matches!(stage.trigger.kind.as_str(), "map_use" | "step_in")
        && serde_json::from_value::<oteryn_gameplay_quests::quest::world_callbacks::Callback>(
            callback.clone(),
        )
        .is_ok_and(|callback| callback.teleport.is_some() && !callback.requires_durable_commit())
}

/// The open tile nearest to the middle of the area in which a kill counts.
fn kill_ground(world: &BundleWorld, area: &Value) -> TestResult<TilePos> {
    let corner =
        |name: &str| -> TestResult<[u16; 3]> { Ok(serde_json::from_value(area[name].clone())?) };
    let [x0, y0, z0] = corner("minimum")?;
    let [x1, y1, z1] = corner("maximum")?;
    let (middle_x, middle_y) = (x0.midpoint(x1), y0.midpoint(y1));
    let mut best = None;
    for z in z0..=z1 {
        let floor = -i8::try_from(z)?;
        for (x, y) in (x0..=x1).flat_map(|x| (y0..=y1).map(move |y| (x, y))) {
            let at = TilePos { x, y, floor };
            let far = x.abs_diff(middle_x).max(y.abs_diff(middle_y));
            if best.is_none_or(|(nearest, _)| far < nearest)
                && world.enterable(at)
                && world
                    .base()
                    .tile(x, y, floor)
                    .is_some_and(|tile| !tile.protection_zone())
                && CARDINAL_STEPS
                    .into_iter()
                    .filter(|step| destination(world, at, *step).is_some())
                    .count()
                    >= 3
            {
                best = Some((far, at));
            }
        }
    }
    best.map(|(_, at)| at)
        .ok_or_else(|| "kill-area-has-no-open-ground".into())
}

fn authored_tile(position: &Value) -> TestResult<TilePos> {
    Ok(TilePos {
        x: u16::try_from(position["x"].as_u64().ok_or("missing-target-x")?)?,
        y: u16::try_from(position["y"].as_u64().ok_or("missing-target-y")?)?,
        floor: i8::try_from(position["floor"].as_i64().ok_or("missing-target-floor")?)?,
    })
}

fn callback_target(world: &BundleWorld, selector: &Value) -> TestResult<TilePos> {
    if let Some(position) = [&selector["position"], &selector["native"]["position"]]
        .into_iter()
        .find(|position| position.is_object())
    {
        return authored_tile(position);
    }
    let unique = selector["unique"].as_u64().map(u16::try_from).transpose()?;
    let action = selector["action"].as_u64().map(u16::try_from).transpose()?;
    if unique.is_none() && action.is_none() {
        return Err("missing-target-selector".into());
    }
    // map/facts.rs:1013 resolves the action of each placement in the served bundle.
    let mut targets = world.base().tiles().filter_map(|(floor, x, y, tile)| {
        let at = TilePos { x, y, floor };
        let top_level = tile.depths().iter().filter(|&&depth| depth == 0).count();
        (0..top_level)
            .filter_map(|ordinal| u8::try_from(ordinal).ok())
            .any(|ordinal| {
                unique.is_none_or(|id| tile.unique(ordinal).is_some_and(|entry| entry.unique == id))
                    && action.is_none_or(|id| {
                        crate::map::view::placement_key(at, ordinal)
                            .and_then(|key| world.facts().action_at(key))
                            == Some(id)
                    })
            })
            .then_some(at)
    });
    let target = targets
        .next()
        .ok_or("action-target-outside-served-bundle")?;
    if targets.next().is_some() {
        return Err("action-target-ambiguous-in-served-bundle".into());
    }
    Ok(target)
}

fn target_ordinal(world: &BundleWorld, at: TilePos, selector: &Value) -> TestResult<u8> {
    if let Some(ordinal) = selector["ordinal"]
        .as_u64()
        .or(selector["native"]["ordinal"].as_u64())
    {
        return Ok(u8::try_from(ordinal)?);
    }
    let tile = world
        .base()
        .tile(at.x, at.y, at.floor)
        .ok_or("target-tile-outside-served-bundle")?;
    let appearance = selector["appearance"].as_u64();
    let unique = selector["unique"].as_u64();
    let action = selector["action"].as_u64();
    let mut candidates = (0..=u8::MAX).filter(|&ordinal| {
        tile.appearance(ordinal)
            .is_some_and(|actual| appearance.is_none_or(|expected| u64::from(actual) == expected))
            && unique.is_none_or(|expected| {
                tile.unique(ordinal)
                    .is_some_and(|entry| u64::from(entry.unique) == expected)
            })
            && action.is_none_or(|expected| {
                crate::map::view::placement_key(at, ordinal)
                    .and_then(|key| world.facts().action_at(key))
                    .is_some_and(|actual| u64::from(actual) == expected)
            })
    });
    let first = candidates.next().ok_or("target-placement-absent")?;
    if candidates.next().is_some() {
        return Err("target-placement-ambiguous".into());
    }
    Ok(first)
}

// Fresh-state inputs from quest/classic_talk.rs:218, :338, :381, :400 and :452.
fn classic_input(npc: &str, branch: &str) -> Option<&'static [&'static str]> {
    use oteryn_gameplay_quests::quest::classic_talk::{JEROM, MORRIS, QUEEN, WOBLIN};
    Some(match (npc, branch) {
        (MORRIS, "line-79") => &["amulet"],
        (MORRIS, "line-98") => &["log book"],
        (MORRIS, "line-120") => &["herbs"],
        (MORRIS, "line-140") => &["key"],
        (MORRIS, "line-154") => &["amulet", "yes"],
        (MORRIS, "line-164") => &["log book", "yes"],
        (MORRIS, "line-173") => &["herbs", "yes"],
        (MORRIS, "line-184") => &["key", "yes"],
        (MORRIS, "line-194") => &["trolls", "yes"],
        (MORRIS, "line-204") => &["goblins", "yes"],
        (MORRIS, "line-214") => &["minotaur", "yes"],
        (MORRIS, "line-228") => &["trolls"],
        (MORRIS, "line-246") => &["goblins"],
        (MORRIS, "line-264") => &["minotaur"],
        (WOBLIN, "line-65") => &["precious"],
        (JEROM, "line-69") => &["mission"],
        (JEROM, "line-82") => &["mission", "yes"],
        (QUEEN, "line-63") => &["seventh seal"],
        (QUEEN, "line-172") => &["seventh seal", "no"],
        _ => return None,
    })
}

// Classic branch state and topic order are owned by quest/classic_talk.rs:337 and :399.
fn classic_seeded_input(
    npc: &str,
    branch: &str,
) -> Option<(Vec<&'static str>, BTreeMap<String, i64>)> {
    use oteryn_gameplay_quests::quest::classic_talk::{QUEEN, ROTTIN};
    if npc == ROTTIN {
        return rottin_seeded_input(branch);
    }
    if npc != QUEEN {
        return None;
    }
    let seals = [
        ("fourth_seal", "line-91", "line-94"),
        ("first_seal", "line-99", "line-102"),
        ("second_seal", "line-107", "line-110"),
        ("third_seal", "line-115", "line-118"),
        ("fifth_seal", "line-123", "line-126"),
        ("sixth_seal", "line-131", "line-134"),
    ];
    let seal_key =
        |name| format!("oteryn:quest-progress/quest/u7_2/the_queen_of_the_banshees/{name}");
    let mut messages = vec!["seventh seal"];
    let mut tracks = BTreeMap::new();
    for (name, accepted, refused) in seals {
        messages.push("yes");
        tracks.insert(seal_key(name), i64::from(branch != refused));
        if branch == accepted || branch == refused {
            return Some((messages, tracks));
        }
    }
    let last_seal = match branch {
        "line-67" | "line-174" => 0,
        "line-70" => 1,
        _ => return None,
    };
    tracks.insert(seal_key("last_seal"), last_seal);
    messages.push("kiss");
    if branch == "line-174" {
        messages.push("no");
    }
    Some((messages, tracks))
}

// quest/classic_talk.rs:452 owns the Rottin topic and insufficient-progress replies.
fn rottin_seeded_input(branch: &str) -> Option<(Vec<&'static str>, BTreeMap<String, i64>)> {
    use oteryn_gameplay_quests::quest::classic_talk::{ROTTIN_STATE, ROTTIN_WALLCOUNT};
    let (questline, messages) = match branch {
        "line-91" => (0, vec!["mission"]),
        "line-94" => (1, vec!["mission"]),
        "line-98" => (2, vec!["mission"]),
        "line-107" => (3, vec!["mission"]),
        "line-111" => (4, vec!["mission"]),
        "line-141" => (6, vec!["mission"]),
        "line-149" => (0, vec!["mission", "yes"]),
        "line-175" => (2, vec!["mission", "yes"]),
        "line-192" => (3, vec!["mission", "yes"]),
        "line-197" => (4, vec!["mission", "yes"]),
        "line-297" => (0, vec!["mission", "no"]),
        "line-304" => (1, vec!["mission", "no"]),
        "line-307" => (2, vec!["mission", "no"]),
        "line-310" => (3, vec!["mission", "no"]),
        "line-313" => (4, vec!["mission", "no"]),
        "line-330" => (4, vec!["task"]),
        "line-333" => (2, vec!["task"]),
        "line-336" => (0, vec!["task"]),
        _ => return None,
    };
    let mut tracks = BTreeMap::from([(format!("{ROTTIN_STATE}questline"), questline)]);
    if branch == "line-192" {
        tracks.insert(ROTTIN_WALLCOUNT.to_owned(), 0);
    }
    Some((messages, tracks))
}

fn item_id(key: &str) -> TestResult<u32> {
    Ok(key
        .strip_prefix("oteryn:item.tibia.i")
        .ok_or("unsupported-reward-item-key")?
        .parse()?)
}

fn inventory(client: &DevClientSession) -> TestResult<BTreeMap<u32, u64>> {
    let inventory = client.inventory().ok_or("missing-inventory-snapshot")?;
    let mut counts = BTreeMap::new();
    for item in inventory
        .main_backpack
        .iter()
        .chain(&inventory.entries)
        .chain(inventory.equipment.iter().map(|entry| &entry.item))
    {
        *counts.entry(item.item_definition_ref.get()).or_default() += u64::from(item.count.get());
    }
    Ok(counts)
}

enum Replay<'a> {
    Use(u64),
    Talk(oteryn_dev_client::EntityRef, &'a str),
}

fn authored_item(callback: &Value) -> Option<&Value> {
    [&callback["give"], &callback["effects"]["item_reward"]]
        .into_iter()
        .find(|value| !value.is_null())
}

fn outfit_grant_keys(callback: &Value) -> TestResult<Vec<String>> {
    use oteryn_gameplay_quests::quest::reward_callbacks::OutfitReward;
    [&callback["outfit"], &callback["effects"]["outfit_reward"]]
        .into_iter()
        .filter(|reward| !reward.is_null())
        .map(|reward| serde_json::from_value::<OutfitReward>(reward.clone()))
        .collect::<Result<Vec<_>, _>>()
        .map(|rewards| {
            rewards
                .into_iter()
                .flat_map(|reward| {
                    (0..=2)
                        .filter(|addon| *addon == 0 || reward.addons & (1 << (addon - 1)) != 0)
                        .map(|addon| reward.grant_key(addon))
                        .collect::<Vec<_>>()
                })
                .collect()
        })
        .map_err(Into::into)
}

fn stage_item_delta(
    items: &crate::content::item_ref::ItemDefinitionIndex,
    callback: &Value,
) -> TestResult<BTreeMap<u32, i64>> {
    if !callback["access"].is_null() || !callback["effects"]["access"].is_null() {
        return Err("access-reward-oracle-unavailable".into());
    }
    let mut expected = BTreeMap::new();
    let mut record = |value: &Value, direction: i64| -> TestResult {
        let reference = provisioning::item_reference(items, item_id(text(&value["item"])?)?)?.get();
        let count = value["count"].as_u64().ok_or("reward-item-count-missing")?;
        *expected.entry(reference).or_default() += direction * i64::from(u32::try_from(count)?);
        Ok(())
    };
    if let Some(reward) = authored_item(callback) {
        if reward["contents"]
            .as_array()
            .is_some_and(|children| !children.is_empty())
        {
            return Err("nested-reward-oracle-unavailable".into());
        }
        record(reward, 1)?;
        for item in reward["additional"].as_array().into_iter().flatten() {
            record(item, 1)?;
        }
    }
    for item in callback["take"].as_array().into_iter().flatten() {
        record(item, -1)?;
    }
    Ok(expected)
}

fn exact_inventory_delta(
    before: &BTreeMap<u32, u64>,
    after: &BTreeMap<u32, u64>,
    delta: &BTreeMap<u32, i64>,
) -> bool {
    before
        .keys()
        .chain(after.keys())
        .chain(delta.keys())
        .all(|key| {
            before
                .get(key)
                .copied()
                .unwrap_or(0)
                .checked_add_signed(delta.get(key).copied().unwrap_or(0))
                == Some(after.get(key).copied().unwrap_or(0))
        })
}

/// NPC0-RL-04 admits four talk intents a second (npc_command.rs `admit_talk`).
const TALK_PACE: Duration = Duration::from_millis(260);

/// A repeated USE inside the 200 ms world action cooldown (map_door.rs:37) is refused unread.
const USE_PACE: Duration = Duration::from_millis(250);

/// How far from a placement a walking NPC may be and still be that NPC.
pub(super) const NPC_RADIUS: u16 = 6;

/// The seen NPC (identity, x, y, floor) nearest to any placement on its floor within `radius`.
pub(super) fn nearest_visible<T: Copy>(
    seen: &[(T, i32, i32, i16)],
    placements: &[TilePos],
    radius: u16,
) -> Option<T> {
    seen.iter()
        .filter_map(|&(id, x, y, floor)| {
            placements
                .iter()
                .filter(|at| i16::from(at.floor) == floor)
                .map(|at| x.abs_diff(i32::from(at.x)).max(y.abs_diff(i32::from(at.y))))
                .min()
                .filter(|distance| *distance <= u32::from(radius))
                .map(|distance| (distance, id))
        })
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, id)| id)
}

/// Polls `step` until it reports true or the window ends; `step` services the connection.
async fn wait_until(
    mut step: impl AsyncFnMut() -> TestResult<bool>,
    window: Duration,
    timeout: &'static str,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + window;
    loop {
        if step().await? {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            // The last poll may have serviced the arrival after the deadline: check it once more.
            return if step().await? {
                Ok(())
            } else {
                Err(timeout.into())
            };
        }
    }
}

/// Waits for the actor to stand on an access's arrival tile: session_exchange.rs:437 returns at
/// the command result, before the spatial delta.
async fn wait_arrival(client: &mut DevClientSession, arrival: TilePos) -> TestResult {
    wait_until(
        async || {
            if tile(client.world_spatial().actor_position)? == arrival {
                return Ok(true);
            }
            client.service_liveness(Duration::from_millis(50)).await?;
            client.take_events();
            Ok(false)
        },
        Duration::from_secs(5),
        "access-arrival-mismatch",
    )
    .await
}

async fn wait_inventory(
    client: &mut DevClientSession,
    before: &BTreeMap<u32, u64>,
    delta: &BTreeMap<u32, i64>,
) -> TestResult<BTreeMap<u32, u64>> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let observed = inventory(client)?;
        if exact_inventory_delta(before, &observed, delta) {
            return Ok(observed);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("exact-item-reward-missing".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
        client.take_events();
    }
}

// Quest XP uses the durable obligation settled by durability/quest_state.rs:684.
async fn experience(client: &mut DevClientSession) -> TestResult<u64> {
    use oteryn_dev_client::client_ui::cyclopedia_character as panel;
    use oteryn_protocol_oteryn::cyclopedia_character::CharacterTab;
    let selection = general_stats::selected(client);
    let mut view = panel::CyclopediaCharacterPanel {
        selected: true,
        extensions: panel::TabExtensions {
            vocation: selection.vocation,
            death_details: false,
        },
        movement_speed_selected: selection.movement_speed,
        ..Default::default()
    };
    let command = panel::request(
        &mut view,
        panel::Intent::SelectTab(CharacterTab::GeneralStats),
    )
    .ok_or("experience-command-unavailable")?;
    let reply = client
        .session_mut()
        .settled_reply(command.capability, command.kind, &command.payload)
        .await?;
    if reply.status != CommandStatus::Accepted || !panel::apply_result(&mut view, &reply) {
        return Err("experience-query-refused".into());
    }
    Ok(view.general.ok_or("experience-view-missing")?.experience)
}

fn receipt_matches(
    receipt: &Receipt,
    catalogue: &QuestStateCatalogue,
    transition: &QuestTransition,
    stored: &BTreeMap<String, i64>,
) -> bool {
    let (completed, keys, before, after, now) = receipt;
    if keys.len() != before.len() || keys.len() != after.len() {
        return false;
    }
    catalogue
        .evaluate(transition, stored, *now)
        .is_ok_and(|expected| {
            *completed == catalogue.completes_after_claim_sets(transition, stored, &expected)
                && expected.len() == keys.len()
                && expected.iter().zip(keys.iter().zip(before).zip(after)).all(
                    |(change, ((key, before), after))| {
                        change.track == *key && change.before == *before && change.after == *after
                    },
                )
        })
}

/// One offline track write of an isolated run: the quest that owns the track, the track, its value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SeedRow {
    pub(super) quest: String,
    pub(super) track: String,
    pub(super) value: i64,
}

/// The tracks that the earlier stages leave behind, as the checked evaluator folds them. Only the
/// values that differ from `current` are returned; a stage with a receipt already wrote its own.
fn predecessor_tracks(
    catalogue: &QuestStateCatalogue,
    quest: &str,
    stages: &[Stage],
    current: &BTreeMap<String, i64>,
    receipted: &BTreeSet<String>,
    now: i64,
) -> TestResult<BTreeMap<String, i64>> {
    let mut expected = current.clone();
    for stage in stages {
        let Some(callback) = &stage.trigger.callback else {
            continue;
        };
        let key = text(&callback["key"])?;
        let Some(transition) = catalogue.transition(key) else {
            continue;
        };
        if transition.quest != quest || transition.completes || receipted.contains(key) {
            continue;
        }
        if let Ok(changes) = catalogue.evaluate(transition, &expected, now) {
            expected.extend(
                changes
                    .into_iter()
                    .map(|change| (change.track, change.after)),
            );
        }
    }
    expected.retain(|key, value| current.get(key) != Some(value));
    Ok(expected)
}

/// Foreign-quest rows an isolated run seeded, with the value to put back.
type ForeignUndo = Vec<(SeedRow, Option<i64>)>;

/// Adds the foreign rows one seed write is about to change to the pending restore. A track
/// already pending keeps its first entry: a later seed reads the value an earlier one wrote, and
/// only the value before the first seed is the one to put back.
fn record_foreign_undo(pending: &mut ForeignUndo, seeded: ForeignUndo) {
    for (row, before) in seeded {
        if !pending.iter().any(|(held, _)| held.track == row.track) {
            pending.push((row, before));
        }
    }
}

/// A step-in access must move the actor before its arrival is awaited.
fn step_in_moved(disposition: StepDisposition) -> TestResult {
    if disposition == StepDisposition::Moved {
        return Ok(());
    }
    Err(format!("step-in-refused-{disposition:?}")
        .to_lowercase()
        .into())
}

/// The offline track rows an isolated run seeds: what the `stages` before it leave behind, then
/// the prerequisites of `branch` on tracks of any quest. The foreign rows come back with their
/// earlier value (`original`, the stored branch tracks) so the caller can restore them.
#[allow(clippy::too_many_arguments)] // The pure core of `seed_predecessors`, one input per source.
fn seed_plan(
    catalogue: &QuestStateCatalogue,
    quest: &str,
    stages: &[Stage],
    branch: Option<&Value>,
    current: &BTreeMap<String, i64>,
    receipted: &BTreeSet<String>,
    original: &BTreeMap<String, i64>,
    now: i64,
) -> TestResult<(BTreeMap<String, SeedRow>, ForeignUndo)> {
    let expected = predecessor_tracks(catalogue, quest, stages, current, receipted, now)?;
    let mut rows: BTreeMap<String, SeedRow> = expected
        .into_iter()
        .map(|(track, value)| {
            let row = SeedRow {
                quest: quest.to_owned(),
                track: track.clone(),
                value,
            };
            (track, row)
        })
        .collect();
    let mut undo = Vec::new();
    if let Some(branch) = branch {
        let mut stored = original.clone();
        stored.extend(rows.values().map(|row| (row.track.clone(), row.value)));
        for seed in branch_seeds(catalogue, branch, &stored)? {
            if seed.quest != quest {
                undo.push((seed.clone(), original.get(&seed.track).copied()));
            }
            rows.insert(seed.track.clone(), seed);
        }
    }
    Ok((rows, undo))
}

/// The inclusive range one branch needs on each track it reads: its `storage` entries, `requires`
/// and `activation`, intersected per track.
fn branch_ranges(callback: &Value) -> TestResult<BTreeMap<String, (i64, i64)>> {
    let mut ranges = BTreeMap::<String, (i64, i64)>::new();
    let mut add = |entry: &Value| -> TestResult {
        let track = text(&entry["track"])?;
        let low = entry["minimum"]
            .as_i64()
            .ok_or("branch-range-minimum-missing")?;
        let high = entry["maximum"]
            .as_i64()
            .ok_or("branch-range-maximum-missing")?;
        let range = ranges.entry(track.to_owned()).or_insert((low, high));
        range.0 = range.0.max(low);
        range.1 = range.1.min(high);
        if range.0 > range.1 {
            return Err(format!("contradictory-branch-prerequisites:{track}").into());
        }
        Ok(())
    };
    for list in [&callback["storage"], &callback["requires"]] {
        for entry in list.as_array().into_iter().flatten() {
            add(entry)?;
        }
    }
    if callback["activation"].is_object() {
        add(&callback["activation"])?;
    }
    Ok(ranges)
}

/// The rows that make the branch's own prerequisites hold on `stored` (a missing track reads as
/// its initial value). Each row belongs to the quest that owns the track, which may be another.
fn branch_seeds(
    catalogue: &QuestStateCatalogue,
    callback: &Value,
    stored: &BTreeMap<String, i64>,
) -> TestResult<Vec<SeedRow>> {
    let mut rows = Vec::new();
    for (track, (low, high)) in branch_ranges(callback)? {
        let definition = catalogue
            .track(&track)
            .ok_or_else(|| format!("branch-prerequisite-track-not-admitted:{track}"))?;
        let value = stored.get(&track).copied().unwrap_or(definition.initial);
        if (low..=high).contains(&value) {
            continue;
        }
        if !(definition.min..=definition.max).contains(&low) {
            return Err(format!("branch-prerequisite-outside-track-bounds:{track}").into());
        }
        rows.push(SeedRow {
            quest: definition.quest.clone(),
            track,
            value: low,
        });
    }
    Ok(rows)
}

/// The first stage prefix after which the chest's transition evaluates; none is needed without one.
fn chest_prefix(
    catalogue: &QuestStateCatalogue,
    quest: &str,
    stages: &[Stage],
    transition: Option<&str>,
    now: i64,
) -> TestResult<usize> {
    let Some(key) = transition else {
        return Ok(0);
    };
    let transition = catalogue
        .transition(key)
        .ok_or("chest-transition-not-admitted")?;
    for length in 0..=stages.len() {
        let tracks = predecessor_tracks(
            catalogue,
            quest,
            &stages[..length],
            &BTreeMap::new(),
            &BTreeSet::new(),
            now,
        )?;
        if catalogue.evaluate(transition, &tracks, now).is_ok() {
            return Ok(length);
        }
    }
    Err("chest-prerequisite-stages-unreachable".into())
}

/// The carried count range, per item key, that one branch needs: what it takes, requires in the
/// inventory or uses on a target.
fn branch_item_needs(callback: &Value) -> TestResult<BTreeMap<String, (u64, u64)>> {
    let mut needs = BTreeMap::<String, (u64, u64)>::new();
    let mut need = |item: &Value, low: u64, high: u64| -> TestResult {
        let item = text(item)?;
        let range = needs.entry(item.to_owned()).or_insert((0, u64::MAX));
        range.0 = range.0.max(low);
        range.1 = range.1.min(high);
        if range.0 > range.1 {
            return Err(format!("contradictory-branch-items:{item}").into());
        }
        Ok(())
    };
    for entry in callback["take"].as_array().into_iter().flatten() {
        let count = entry["count"].as_u64().ok_or("branch-take-count-missing")?;
        need(&entry["item"], count, u64::MAX)?;
    }
    for entry in callback["inventory"].as_array().into_iter().flatten() {
        let low = entry["minimum"]
            .as_u64()
            .ok_or("branch-inventory-minimum-missing")?;
        let high = entry["maximum"]
            .as_u64()
            .ok_or("branch-inventory-maximum-missing")?;
        need(&entry["item"], low, high)?;
    }
    if callback["item_on_target"].is_object() {
        need(&callback["item_on_target"]["item"], 1, u64::MAX)?;
    }
    Ok(needs)
}

/// What the character lacks for the branch. An item the branch needs absent cannot be removed.
fn item_shortfall(
    needs: &BTreeMap<String, (u64, u64)>,
    stock: &BTreeMap<String, u64>,
) -> Result<Vec<(String, u64)>, String> {
    let mut missing = Vec::new();
    for (item, (low, high)) in needs {
        let held = stock.get(item).copied().unwrap_or(0);
        if held > *high {
            return Err(format!("branch-item-must-be-absent:{item}"));
        }
        if held < *low {
            missing.push((item.clone(), low - held));
        }
    }
    Ok(missing)
}

/// The items one callback hands out: its reward, the item left by a use on a target.
fn produced_items(callback: &Value) -> Vec<(String, u64)> {
    fn reward(value: &Value, out: &mut Vec<(String, u64)>) {
        if let (Some(item), Some(count)) = (value["item"].as_str(), value["count"].as_u64()) {
            out.push((item.to_owned(), count));
        }
        for extra in value["additional"].as_array().into_iter().flatten() {
            reward(extra, out);
        }
    }
    let mut given = Vec::new();
    for value in [
        &callback["give"],
        &callback["effects"]["item_reward"],
        &callback["item_reward"],
    ] {
        reward(value, &mut given);
    }
    for key in ["replacement", "target_replacement"] {
        if let Some(item) = callback["item_on_target"][key].as_str() {
            given.push((item.to_owned(), 1));
        }
    }
    given
}

/// Every item key the replay plan can look at: the branch's own needs and, since a replayed
/// producer is held to its own inputs, the needs of every earlier stage. The inventory snapshot
/// covers all of them, so an item the fixture already holds is never minted a second time.
fn plan_item_keys(
    stages: &[Stage],
    index: usize,
    needs: &BTreeMap<String, (u64, u64)>,
) -> BTreeSet<String> {
    let mut keys: BTreeSet<String> = needs.keys().cloned().collect();
    for stage in &stages[..index.min(stages.len())] {
        if let Some(callback) = &stage.trigger.callback
            && let Ok(inputs) = branch_item_needs(callback)
        {
            keys.extend(inputs.into_keys());
        }
    }
    keys.retain(|key| item_id(key).is_ok());
    keys
}

/// Whether the wire driver can execute the stage's authored callback as a replay: its trigger is
/// one `stage` drives, and a map use carries no item on a selected instance (the driver only
/// uses the bare object).
fn replay_drivable(stage: &Stage, callback: &Value) -> bool {
    match stage.trigger.kind.as_str() {
        "npc_dialogue" | "terrain_use" | "door_use" => true,
        "task_board_use" => callback["programme"].as_str() == Some("weekly"),
        "map_use" | "step_in" => !callback["item_on_target"].is_object(),
        _ => false,
    }
}

/// What to seed before a replayed producer runs: the producer's own prerequisites alone. Seeding
/// the stages before it would fold every earlier producer in, and a sibling that shares its
/// prerequisites would push the progression past the value the chosen one needs.
fn giver_seed_scope<'a>(
    _stages: &'a [Stage],
    _giver: usize,
    callback: &'a Value,
) -> (&'a [Stage], Option<&'a Value>) {
    (&[], Some(callback))
}

/// The stages to replay, in order, and the items to grant instead.
type ReplayPlan = (Vec<usize>, Vec<(String, u64)>);

/// The stages before `index`, in order, whose authored callbacks hand back the missing items,
/// with the stages that supply their own inputs. An item no earlier stage hands out (the main
/// journey consumed it and the quest never gives it again) comes back as a fixture grant of the
/// shortfall alone, as the fixture's `items:` mint adds exactly the requested count.
fn replay_plan(
    stages: &[Stage],
    index: usize,
    missing: &[(String, u64)],
    stock: &BTreeMap<String, u64>,
) -> Result<ReplayPlan, String> {
    let mut plan = BTreeSet::new();
    let mut grants = BTreeMap::<String, u64>::new();
    let mut queue: Vec<(String, u64, usize)> = missing
        .iter()
        .map(|(item, count)| (item.clone(), *count, index))
        .collect();
    while let Some((item, count, before)) = queue.pop() {
        let giver = (0..before.min(stages.len())).rev().find(|&stage| {
            stages[stage]
                .trigger
                .callback
                .as_ref()
                .is_some_and(|callback| {
                    replay_drivable(&stages[stage], callback)
                        && produced_items(callback)
                            .iter()
                            .any(|(given, amount)| *given == item && *amount >= count)
                })
        });
        let Some(giver) = giver else {
            let granted = grants.entry(item).or_insert(0);
            *granted = (*granted).max(count);
            continue;
        };
        if !plan.insert(giver) {
            continue;
        }
        let Some(callback) = &stages[giver].trigger.callback else {
            continue;
        };
        let inputs = branch_item_needs(callback).map_err(|error| error.to_string())?;
        for (input, (low, _)) in inputs {
            let held = stock.get(&input).copied().unwrap_or(0);
            if held < low {
                queue.push((input, low - held, giver));
            }
        }
    }
    Ok((plan.into_iter().collect(), grants.into_iter().collect()))
}

/// The fixture request for the granted items: `(Tibia item id, count)` in the ascending id order
/// the node's control parser requires, at most [`MAX_FIXTURE_ITEM_ENTRIES`] per request.
fn grant_requests(grants: &[(String, u64)]) -> TestResult<Vec<Vec<(u32, u32)>>> {
    let mut items = grants
        .iter()
        .map(|(item, count)| {
            let count = u32::try_from(*count).map_err(|_| "branch-item-grant-too-large")?;
            if count == 0 || count > crate::node::serve::FIXTURE_ITEM_QUANTITY {
                return Err("branch-item-grant-too-large".into());
            }
            Ok((item_id(item)?, count))
        })
        .collect::<TestResult<Vec<_>>>()?;
    items.sort_unstable();
    items.dedup_by_key(|(id, _)| *id);
    let mut requests = Vec::new();
    let mut batch = Vec::new();
    let mut pieces = 0;
    for (id, count) in items {
        if batch.len() == crate::node::serve::FIXTURE_ITEM_ENTRIES
            || pieces + count > crate::node::serve::FIXTURE_ITEM_QUANTITY
        {
            requests.push(std::mem::take(&mut batch));
            pieces = 0;
        }
        batch.push((id, count));
        pieces += count;
    }
    if !batch.is_empty() {
        requests.push(batch);
    }
    Ok(requests)
}

/// Every outfit and addon grant key that any callback of the quest, alternatives included, writes.
fn quest_outfit_keys(quest: &Quest) -> TestResult<Vec<String>> {
    let mut keys = Vec::new();
    for stage in &quest.stages {
        let callbacks = stage
            .trigger
            .callback
            .iter()
            .chain(&stage.trigger.alternatives);
        for callback in callbacks {
            keys.extend(outfit_grant_keys(callback)?);
        }
    }
    keys.sort();
    keys.dedup();
    Ok(keys)
}

struct Check<'a> {
    name: String,
    action: Action<'a>,
    /// A mutually exclusive alternative (a stage alternative, a further placement of one shared
    /// claim) runs on its own reset quest state, as qready1_reward_claims.rs:467-484 uses one
    /// character per alternative.
    isolated: bool,
}

/// The checks of one journey and the exclusive alternatives that each need their own state.
fn split_isolated(checks: Vec<Check<'_>>) -> (Vec<Check<'_>>, Vec<Check<'_>>) {
    checks.into_iter().partition(|check| !check.isolated)
}

enum Action<'a> {
    Stage(&'a Stage, &'a Value),
    /// A counted kill or a carried collection: no single command drives it.
    Goal(&'a Stage, &'a Value),
    Chest(&'a str, &'a BoundPlacement),
    Missing(&'static str),
    MissingStage(&'static str),
    Journal,
}

fn plan<'a>(
    quest: &'a Quest,
    claims: &'a BTreeMap<String, Vec<BoundPlacement>>,
    catalogue: &QuestStateCatalogue,
) -> Vec<Check<'a>> {
    let mut checks = Vec::new();
    if quest.stages.is_empty() && quest.claims.is_empty() && quest.recipe_stages.is_empty() {
        checks.push(Check {
            isolated: false,
            name: "start".into(),
            action: Action::MissingStage("missing-wire-start-binding"),
        });
    }
    let mut recipe = quest.recipe_stages.iter();
    for stage in &quest.stages {
        if recipe.clone().any(|key| key == &stage.key) {
            for key in recipe.by_ref() {
                if key == &stage.key {
                    break;
                }
                if quest.stages.iter().any(|other| &other.key == key) {
                    // A later stage drives it; the authored order differs from the recipe.
                    continue;
                }
                checks.push(Check {
                    isolated: false,
                    name: key.clone(),
                    action: Action::MissingStage("missing-authored-stage-driver"),
                });
            }
        }
        checks.push(Check {
            isolated: false,
            name: stage.key.clone(),
            action: if let Some(goal) = stage
                .trigger
                .counter
                .as_ref()
                .or(stage.trigger.collection.as_ref())
            {
                Action::Goal(stage, goal)
            } else {
                stage
                    .trigger
                    .callback
                    .as_ref()
                    .or_else(|| {
                        matches!(
                            stage.trigger.kind.as_str(),
                            "terrain_use" | "task_board_use" | "door_use"
                        )
                        .then_some(stage.trigger.usage.as_ref())
                        .flatten()
                    })
                    .map_or(
                        Action::MissingStage("unsupported-wire-trigger"),
                        |callback| Action::Stage(stage, callback),
                    )
            },
        });
        for (index, alternative) in stage.trigger.alternatives.iter().enumerate() {
            checks.push(Check {
                isolated: true,
                name: format!("{}.alternative-{}", stage.key, index + 1),
                action: Action::Stage(stage, alternative),
            });
        }
    }
    for key in recipe {
        if !quest.stages.iter().any(|stage| &stage.key == key) {
            checks.push(Check {
                isolated: false,
                name: key.clone(),
                action: Action::MissingStage("missing-authored-stage-driver"),
            });
        }
    }
    for (key, (reason, _)) in &quest.gaps {
        let name = key.strip_prefix("oteryn:").unwrap_or(key);
        checks.push(Check {
            isolated: false,
            name: format!("callback.{}", row_key(name)),
            action: Action::Missing(reason),
        });
    }
    for claim in &quest.claims {
        let name = claim.strip_prefix("oteryn:").unwrap_or(claim);
        if let Some(placements) = claims.get(claim) {
            for (index, chest) in placements.iter().enumerate() {
                checks.push(Check {
                    isolated: index > 0,
                    name: format!("chest.{}.{}", row_key(name), index + 1),
                    action: Action::Chest(claim, chest),
                });
            }
        } else {
            checks.push(Check {
                isolated: false,
                name: format!("chest.{}", row_key(name)),
                action: Action::Missing("claim-not-bound-in-served-bundle"),
            });
        }
    }
    if quest.claims.is_empty()
        && !quest.stages.iter().any(|stage| {
            stage.completes
                && stage.trigger.callback.as_ref().is_some_and(|callback| {
                    authored_item(callback).is_some()
                        || outfit_grant_keys(callback).is_ok_and(|keys| !keys.is_empty())
                        || callback["key"].as_str().is_some_and(|key| {
                            catalogue
                                .transition(key)
                                .is_some_and(|transition| transition.experience.is_some())
                        })
                })
        })
    {
        checks.push(Check {
            isolated: false,
            name: "reward".into(),
            action: Action::Missing("missing-wire-reward-driver"),
        });
    }
    checks.push(Check {
        isolated: false,
        name: "journal".into(),
        action: Action::Journal,
    });
    checks
}

/// The journal oracle needs the quest's own log entry; without one nothing is compared.
fn journal_covered(log: &QuestLogContent, quest: &str) -> bool {
    log.active().quests().iter().any(|entry| entry.key == quest)
}

fn row_key(key: &str) -> String {
    key.chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || "._-".contains(character) {
                character
            } else {
                '-'
            }
        })
        .collect()
}

struct StepFailure {
    reason: String,
    reconnect: bool,
}

impl StepFailure {
    #[cfg(test)]
    fn blocked(reason: &'static str) -> Self {
        Self {
            reason: reason.to_owned(),
            reconnect: false,
        }
    }

    fn from_error(error: &(dyn std::error::Error + 'static)) -> Self {
        let mut source = Some(error);
        let mut reconnect = false;
        while let Some(error) = source {
            if error.is::<oteryn_dev_client::SessionError>()
                || error.is::<oteryn_dev_client::DevClientError>()
            {
                reconnect = true;
                break;
            }
            source = error.source();
        }
        Self {
            reason: row_key(&error.to_string()).chars().take(240).collect(),
            reconnect,
        }
    }
}

// connection/serve/snapshot.rs:324 reports an unavailable join when initial appearance fails.
fn join_unavailable(error: &(dyn std::error::Error + 'static)) -> bool {
    let mut cause = Some(error);
    while let Some(error) = cause {
        if matches!(
            error.downcast_ref::<oteryn_dev_client::SessionError>(),
            Some(oteryn_dev_client::SessionError::ServerProtocolError { code, .. })
                if *code == oteryn_protocol_oteryn::FoundationProtocolError::SessionJoinUnavailable.code()
        ) {
            return true;
        }
        cause = error.source();
    }
    false
}

/// The time that the last kill of a counter may take, as in the creature sweep.
const KILL_WINDOW: Duration = Duration::from_secs(150);

/// Seeding, placement, recovery and the last kill of one counter.
const GOAL_WINDOW: Duration = Duration::from_secs(270);

/// One step may release, place and re-admit the character twice before it acts.
const STEP_WINDOW: Duration = Duration::from_secs(60);

/// The longest walk of one step; a farther target gets a declared start beside it.
const LONGEST_WALK: usize = 40;

async fn bounded(work: impl Future<Output = TestResult>) -> Result<(), StepFailure> {
    bounded_within(STEP_WINDOW, work).await
}

/// The window of a foreign-track restore: a session lost to a step's deadline is released only
/// after the server's loss detection, which character_release.rs allows 160 s.
const RESTORE_WINDOW: Duration = Duration::from_secs(200);

async fn bounded_within(
    window: Duration,
    work: impl Future<Output = TestResult>,
) -> Result<(), StepFailure> {
    match tokio::time::timeout(window, work).await {
        Ok(result) => result.map_err(|error| StepFailure::from_error(error.as_ref())),
        Err(_) => Err(StepFailure {
            reason: "wire-step-deadline".into(),
            reconnect: true,
        }),
    }
}

pub(super) async fn run(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
) -> TestResult {
    let batch = std::env::var(BATCH_VARIABLE);
    let (start, len) = match &batch {
        Ok(text) => quest_batch(Some(text))?,
        Err(std::env::VarError::NotPresent) => quest_batch(None)?,
        Err(error) => return Err(format!("invalid {BATCH_VARIABLE}: {error}").into()),
    };
    character_prep::declare_seeded(
        "quest_sweep",
        "position,tracks,items",
        "prepare each quest transition",
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
    let (entries, orphans) = match std::env::var("OTERYN_E2E_ROW_PART") {
        Err(std::env::VarError::NotPresent) => census(&root)?,
        Ok(part) if part == "0" => census(&root)?,
        Ok(part) if part == "1" => (more::entries(&root)?, Orphans::default()),
        _ => return Err("invalid OTERYN_E2E_ROW_PART: expected 0 or 1".into()),
    };
    for (callback, quest) in &orphans {
        evidence(&format!(
            "quest_sweep census-gap callback={} quest={} cause=harness-gap.missing-wire-quest-definition",
            row_key(callback),
            row_key(quest)
        ));
    }
    let mut offers = load_offers(&root)?;
    offers.extend(callback_offers(&entries));
    let talk_book = npc_sweep::talk_book(&root)?;
    let total = entries.len();
    let quests = entries
        .values()
        .filter(|entry| matches!(entry, Entry::Quest(_) | Entry::Probe(_)))
        .count();
    evidence(&format!(
        "quest_sweep census total={total} quests={quests} classic_replies={}",
        total - quests
    ));
    if start >= total {
        return Err(format!("{BATCH_VARIABLE} start {start} is beyond the {total} entries").into());
    }
    let selected = len.min(total - start);
    let items = provisioning::item_index()?;
    let report =
        world_reward_claims::bind_embedded_reward_claims(world.base().as_ref(), &|item| {
            item_id(item.key().as_str())
                .is_ok_and(|id| provisioning::item_reference(&items, id).is_ok())
        })?;
    let claims = report
        .served
        .into_iter()
        .map(|claim| (claim.key.as_str().to_owned(), claim.placements))
        .collect::<BTreeMap<_, _>>();
    let lowered = load_embedded_quest_state(SERVED_CONTENT_REVISION)
        .map_err(|error| format!("quest state catalogue: {error:?}"))?;
    let log =
        oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&lowered)?.content;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let mut tally = Tally::default();
    evidence("quest_sweep preparation mode=seeded level=1000 owner=qualification_fixture.rs:50");
    let initial = async { creature_sweep::prepare_hunter(clients, CHARACTER).await }.await;
    let (mut session, mut admission_failure) = match initial {
        Ok(client) => (Some(client), None),
        Err(error) => (None, Some(StepFailure::from_error(error.as_ref()).reason)),
    };
    let mut aborted = false;
    let mut lost_admissions = 0;
    // Where each fixture stood when it was first admitted: every entry starts there.
    let mut home = None;
    let mut last_journal_query = None;
    let mut pending_undo = ForeignUndo::new();
    let mut isolate_entries = false;
    let mut fixture_index = CHARACTER;
    for (key, entry) in entries.iter().skip(start).take(selected) {
        verdict::Harness::global().progress("quest-sweep-entry");
        let short = row_key(key.strip_prefix("oteryn:").unwrap_or(key));
        if aborted {
            tally.begin_entry();
            tally.skipped(&short, "full", "sweep-aborted-without-a-session");
            tally.close_entry(&short);
            continue;
        }
        if session.is_none() && admission_failure.is_none() {
            let before = fixture_index;
            match readmit(
                clients,
                &short,
                &mut fixture_index,
                &mut pending_undo,
                &mut tally,
            )
            .await
            {
                Ok(client) => session = Some(client),
                Err(error) => {
                    admission_failure = Some(StepFailure::from_error(error.as_ref()).reason);
                }
            }
            if fixture_index != before {
                home = None;
            }
        }
        if session.is_some()
            && let Err(error) = reposition(clients, fixture_index, &mut session, &mut home).await
        {
            admission_failure = Some(StepFailure::from_error(error.as_ref()).reason);
        }
        tally.begin_entry();
        if let Some(cause) = admission_failure.take() {
            tally.row(
                &short,
                "full",
                Err(&format!("session-admission-failed.{cause}")),
                0.0,
            );
            tally.close_entry(&short);
            session = None;
            lost_admissions += 1;
            aborted = lost_admissions == LOST_ADMISSIONS;
            continue;
        }
        lost_admissions = 0;
        let mut journey = Journey {
            clients,
            world,
            npcs,
            offers: &offers,
            talk_book: &talk_book,
            db: &mut db,
            character: &clients.characters[fixture_index],
            fixture_index,
            log: &log,
            catalogue: lowered.catalogue(),
            items: &items,
            client: session.as_mut().ok_or("quest sweep session absent")?,
            last_journal_query: &mut last_journal_query,
            cue_failures: 0,
            reconnect: false,
            pending_undo: &mut pending_undo,
        };
        let scenario = Box::leak(format!("QS.{short}.full").into_boxed_str());
        let mut finished = false;
        verdict::indexed(
            scenario,
            Box::pin(async {
                let result = run_entry(&mut journey, key, &short, entry, &claims, &mut tally).await;
                finished = true;
                result
            }),
        )
        .await;
        if !finished {
            // The watchdog dropped the entry before it could count itself.
            tally.fail += 1;
            tally
                .entry
                .failed
                .get_or_insert_with(|| "watch-aborted-before-verdict".to_owned());
            journey.reconnect = true;
        }
        if journey.reconnect {
            isolate_entries = true;
            // An abandoned exchange can leave its reply on the connection.
            // Close it before the next quest so the next admission starts at command one.
            drop(session.take());
        } else if isolate_entries
            && let Some(mut client) = session.take()
            && harness_support::seed_logout(&mut client).await.is_err()
        {
            tally.row(&short, "release", Err("logout-refused"), 0.0);
        }
        tally.close_entry(&short);
    }
    if !pending_undo.is_empty() {
        tally.row(
            "session",
            "restore",
            Err("foreign-tracks-not-restored"),
            0.0,
        );
    }
    let released = if let Some(mut client) = session {
        harness_support::seed_logout(&mut client).await.is_ok()
    } else {
        wait_character_released(clients, fixture_index)
            .await
            .is_ok()
    };
    if !released {
        tally.row("session", "release", Err("logout-refused"), 0.0);
    }
    evidence(&format!(
        "quest_sweep summary total={total} start={start} selected={selected} entries_pass={} entries_fail={} entries_blocked={} entries_skipped={} rows_pass={} rows_fail={} rows_blocked={} rows_skipped={} census_gaps={}",
        tally.entries_pass,
        tally.entries_fail,
        tally.entries_blocked,
        tally.entries_skipped,
        tally.pass,
        tally.fail,
        tally.blocked,
        tally.skipped,
        orphans.len()
    ));
    let counted =
        tally.entries_pass + tally.entries_fail + tally.entries_blocked + tally.entries_skipped;
    if counted != selected {
        return Err(format!("quest sweep counted {counted} of {selected} entries").into());
    }
    if tally.fail > 0 || tally.entries_fail > 0 || tally.entries_blocked > 0 {
        return Err(format!(
            "quest sweep: {} FAIL rows, {} failed and {} blocked entries (see QS.*)",
            tally.fail, tally.entries_fail, tally.entries_blocked
        )
        .into());
    }
    Ok(())
}

/// A fresh session after one was dropped. The recovery character takes over, once, when the
/// sweep character's admission is refused as unavailable.
async fn readmit(
    clients: &SeamClients<'_>,
    short: &str,
    fixture_index: &mut usize,
    pending_undo: &mut ForeignUndo,
    tally: &mut Tally,
) -> TestResult<DevClientSession> {
    let admission_started = std::time::Instant::now();
    let client = match connect_character(clients, 0x73, *fixture_index).await {
        Ok(client) => client,
        Err(error) if *fixture_index == CHARACTER && join_unavailable(error.as_ref()) => {
            tally.row(
                "session",
                "fresh-admission",
                Err("session-join-unavailable"),
                admission_started.elapsed().as_secs_f64(),
            );
            // Pending rows belong to the abandoned character: never write them to the next one.
            if !pending_undo.is_empty() {
                pending_undo.clear();
                tally.row(
                    "session",
                    "restore",
                    Err("foreign-tracks-not-restored"),
                    0.0,
                );
            }
            *fixture_index = RECOVERY_CHARACTER;
            evidence(&format!(
                "quest_sweep recovery mode=seeded entry=QS.{short} fixture={fixture_index} owner=qualification_fixture.rs:50"
            ));
            creature_sweep::prepare_hunter(clients, *fixture_index).await?
        }
        Err(error) => return Err(error),
    };
    evidence("quest_sweep recovery fresh_admission=accepted");
    Ok(client)
}

/// Puts the fixture back where it was first admitted, so an earlier entry's travel cannot decide
/// the next entry's route or NPC.
async fn reposition(
    clients: &SeamClients<'_>,
    fixture_index: usize,
    session: &mut Option<DevClientSession>,
    home: &mut Option<TilePos>,
) -> TestResult {
    let Some(client) = session.as_mut() else {
        return Ok(());
    };
    let at = tile(client.world_spatial().actor_position)?;
    let Some(target) = *home else {
        *home = Some(at);
        return Ok(());
    };
    if at == target {
        return Ok(());
    }
    if harness_support::seed_logout(client).await.is_err() {
        // The dropped connection is released by loss detection, which the placement awaits.
        evidence("quest_sweep reposition logout=refused");
    }
    *session = None;
    character_prep::place_released_character(
        clients,
        fixture_index,
        "quest_sweep",
        target,
        "entry-start",
    )
    .await?;
    *session = Some(connect_character(clients, 0x78, fixture_index).await?);
    Ok(())
}

async fn run_entry(
    journey: &mut Journey<'_, '_>,
    key: &str,
    short: &str,
    entry: &Entry,
    claims: &BTreeMap<String, Vec<BoundPlacement>>,
    tally: &mut Tally,
) -> TestResult {
    let entered = std::time::Instant::now();
    // What an earlier entry could not put back is retried on this entry's fresh admission.
    restore_row(journey, short, "restore", tally).await;
    match entry {
        Entry::Probe(probe) => {
            let result = bounded(probe.run(journey)).await;
            journey.reconnect |= result.as_ref().is_err_and(|failure| failure.reconnect);
            tally.row(
                short,
                "callback",
                result
                    .as_ref()
                    .map(|_| ())
                    .map_err(|failure| failure.reason.as_str()),
                entered.elapsed().as_secs_f64(),
            );
            if restore_row(journey, short, "restore", tally)
                .await
                .is_some()
            {
                journey.reconnect = true;
            }
        }
        Entry::ClassicReply { npc, branch, reply } => {
            let result = bounded(journey.classic(npc, branch, reply)).await;
            tally.row(
                short,
                "dialogue",
                result
                    .as_ref()
                    .map(|_| ())
                    .map_err(|failure| failure.reason.as_str()),
                entered.elapsed().as_secs_f64(),
            );
            journey.reconnect |= result.as_ref().is_err_and(|failure| failure.reconnect);
        }
        Entry::Quest(quest) => {
            let mut blocked = None;
            let mut wire_root = None;
            let (main, isolated) = split_isolated(plan(quest, claims, journey.catalogue));
            for check in main.into_iter().chain(isolated) {
                verdict::Harness::global().progress("quest-sweep-step");
                let started = std::time::Instant::now();
                if matches!(check.action, Action::Journal) && !journal_covered(journey.log, key) {
                    tally.skipped(short, &check.name, "no-quest-log-entry");
                    continue;
                }
                if quest.stages.is_empty()
                    && let Action::MissingStage(reason)
                    | Action::Missing(reason @ "missing-wire-reward-driver") = &check.action
                {
                    // The recipe is a plan alone: no stage of this quest has a trigger to drive.
                    tally.skipped(short, &check.name, &format!("no-stage-is-bound.{reason}"));
                    continue;
                }
                let advances = !check.isolated
                    && matches!(
                        &check.action,
                        Action::Stage(..) | Action::Goal(..) | Action::MissingStage(_)
                    );
                let dependency = !matches!(&check.action, Action::Missing(_));
                // After a failed stage the next ones run on their own seeded state, so that one
                // defect does not hide those behind it.
                let on_its_own = check.isolated
                    || blocked.is_some()
                        && match &check.action {
                            Action::Stage(stage, _) => stage.trigger.callback.is_some(),
                            Action::Chest(..) | Action::Goal(..) => true,
                            _ => false,
                        };
                if dependency
                    && let Some(root) = wire_root
                        .as_deref()
                        .or(blocked.as_deref().filter(|_| !on_its_own))
                {
                    tally.blocked(short, &check.name, root);
                    continue;
                }
                let result = if let Action::Goal(stage, goal) = &check.action {
                    bounded_within(GOAL_WINDOW, journey.goal(key, &quest.stages, stage, goal)).await
                } else if on_its_own {
                    bounded(journey.isolate(key, quest, &check)).await
                } else {
                    bounded(async {
                        match check.action {
                            Action::Stage(stage, callback) => {
                                journey.stage(key, stage, callback).await
                            }
                            Action::Chest(claim, chest) => journey.chest(key, claim, chest).await,
                            Action::Goal(..) => Err("goal-has-its-own-driver".into()),
                            Action::Journal => journey.check_log(key).await,
                            Action::Missing(reason) | Action::MissingStage(reason) => {
                                Err(reason.into())
                            }
                        }
                    })
                    .await
                };
                if let Err(failure) = &result {
                    if advances {
                        blocked.get_or_insert_with(|| check.name.clone());
                    }
                    if failure.reconnect {
                        wire_root.get_or_insert_with(|| check.name.clone());
                        journey.reconnect = true;
                    }
                } else if advances {
                    blocked = None;
                }
                // Cue failures do not change the dependency state of this journey.
                let mut verdict = result
                    .as_ref()
                    .map(|_| ())
                    .map_err(|failure| failure.reason.as_str());
                let combined;
                if std::mem::take(&mut journey.cue_failures) > 0 {
                    combined = match verdict {
                        Ok(()) => "missing-crystal-cues".to_owned(),
                        Err(cause) => format!("missing-crystal-cues.{cause}"),
                    };
                    verdict = Err(combined.as_str());
                }
                tally.row(short, &check.name, verdict, started.elapsed().as_secs_f64());
                let step = format!("{}.restore", check.name);
                if restore_row(journey, short, &step, tally).await.is_some() {
                    wire_root.get_or_insert(step);
                }
            }
        }
    }
    let elapsed = entered.elapsed().as_secs_f64();
    // `.full` has no BLOCKED status: a blocked entry is a FAIL there, named by its cause.
    let (status, cause) = match tally.entry.verdict() {
        ("PASS", _) => ("PASS", String::new()),
        ("SKIPPED", cause) => ("SKIPPED", format!(" cause={cause}")),
        (_, cause) => ("FAIL", format!(" cause={cause}")),
    };
    evidence(&format!(
        "e2e_all scenario=QS.{short}.full status={status} seconds={elapsed:.3} evidence=mode=seeded{cause}"
    ));
    Ok(())
}

/// Puts back the foreign tracks still pending after a step, in a window of its own: the step's
/// deadline drops its future, never the restore. A failed restore is a FAIL row and stays pending.
async fn restore_row(
    journey: &mut Journey<'_, '_>,
    short: &str,
    step: &str,
    tally: &mut Tally,
) -> Option<StepFailure> {
    if journey.pending_undo.is_empty() {
        return None;
    }
    let started = std::time::Instant::now();
    let mut failure = bounded_within(RESTORE_WINDOW, journey.restore_foreign_tracks())
        .await
        .err()?;
    // A failed restore can leave the session logged out: the next entry starts on a fresh one.
    failure.reconnect = true;
    journey.reconnect = true;
    tally.row(
        short,
        step,
        Err(&failure.reason),
        started.elapsed().as_secs_f64(),
    );
    Some(failure)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch_requires_two_decimal_fields_and_nonzero_length() -> TestResult {
        assert_eq!(quest_batch(None)?, (0, 3));
        assert_eq!(quest_batch(Some("0:20"))?, (0, 20));
        for invalid in [
            "",
            "1",
            "-1:3",
            "1:0",
            "1: 2",
            "1:2:3",
            "1:+2",
            "999999999999999999999999:3",
        ] {
            assert!(quest_batch(Some(invalid)).is_err(), "{invalid}");
        }
        Ok(())
    }

    #[test]
    fn exact_reward_rejects_duplicate_and_unrelated_deltas() {
        let before = BTreeMap::from([(1, 4)]);
        let reward = BTreeMap::from([(2, 3)]);
        assert!(exact_inventory_delta(
            &before,
            &BTreeMap::from([(1, 4), (2, 3)]),
            &reward
        ));
        assert!(!exact_inventory_delta(
            &before,
            &BTreeMap::from([(1, 4), (2, 6)]),
            &reward
        ));
        assert!(!exact_inventory_delta(
            &before,
            &BTreeMap::from([(1, 5), (2, 3)]),
            &reward
        ));
        assert!(!exact_inventory_delta(&before, &before, &reward));
    }

    #[test]
    fn seeded_classic_routes_reach_the_authored_stateful_branches() -> TestResult {
        use oteryn_gameplay_quests::quest::classic_talk::{QUEEN, ROTTIN, choose};

        let lowered = load_embedded_quest_state(SERVED_CONTENT_REVISION)
            .map_err(|error| format!("quest state catalogue: {error:?}"))?;
        for (npc, branch) in [
            (QUEEN, "line-134"),
            (QUEEN, "line-174"),
            (ROTTIN, "line-175"),
            (ROTTIN, "line-192"),
            (ROTTIN, "line-313"),
        ] {
            let (messages, tracks) =
                classic_seeded_input(npc, branch).ok_or("missing classic route")?;
            for (key, value) in &tracks {
                let declaration = lowered
                    .catalogue()
                    .track(key)
                    .ok_or_else(|| format!("undeclared classic fixture track {key}"))?;
                assert!((declaration.min..=declaration.max).contains(value), "{key}");
            }
            let mut topic = None;
            let mut branches = Vec::new();
            for message in messages {
                let choice =
                    choose(npc, message, topic, &tracks).ok_or("owner rejected classic input")?;
                topic = choice.topic;
                branches = choice.branches;
            }
            assert_eq!(branches, [branch]);
        }
        Ok(())
    }

    #[test]
    fn plan_counts_experience_from_the_transition_owner() -> TestResult {
        let lowered = load_embedded_quest_state(SERVED_CONTENT_REVISION)
            .map_err(|error| format!("quest state catalogue: {error:?}"))?;
        let key = "oteryn:quest-reward/chosen/hunting-campaign";
        let mut quest = Quest {
            stages: vec![serde_json::from_value(serde_json::json!({
                "key": "final",
                "completes": true,
                "trigger": {"kind": "npc_dialogue", "callback": {"key": key}},
            }))?],
            ..Quest::default()
        };
        let claims = BTreeMap::new();
        let catalogue = lowered.catalogue();
        assert!(
            !plan(&quest, &claims, catalogue)
                .iter()
                .any(|check| check.name == "reward")
        );
        quest.stages[0].completes = false;
        assert!(
            plan(&quest, &claims, catalogue)
                .iter()
                .any(|check| check.name == "reward")
        );
        Ok(())
    }

    #[test]
    fn receipt_requires_the_authored_track_and_completion() -> TestResult {
        let lowered = load_embedded_quest_state(SERVED_CONTENT_REVISION)
            .map_err(|error| format!("quest state catalogue: {error:?}"))?;
        let catalogue = lowered.catalogue();
        let key = "oteryn:quest-callback/authored-small-sapphire-chest";
        let transition = catalogue
            .transition(key)
            .ok_or("fixture transition missing")?;
        let track = transition
            .effects
            .first()
            .ok_or("fixture track missing")?
            .track
            .clone();
        let valid = (true, vec![track.clone()], vec![0], vec![1], 100);
        assert!(receipt_matches(
            &valid,
            catalogue,
            transition,
            &BTreeMap::new()
        ));
        assert!(!receipt_matches(
            &(false, vec![track.clone()], vec![0], vec![1], 100),
            catalogue,
            transition,
            &BTreeMap::new()
        ));
        assert!(!receipt_matches(
            &(true, vec![track], vec![0], vec![0], 100),
            catalogue,
            transition,
            &BTreeMap::new()
        ));
        Ok(())
    }

    #[test]
    fn session_failures_require_fresh_admission() {
        let error = oteryn_dev_client::DevClientError::from(
            oteryn_dev_client::SessionError::SessionUnusable,
        );
        let failure = StepFailure::from_error(&error);
        assert!(failure.reconnect);
        assert!(!StepFailure::blocked("missing-content").reconnect);
    }

    #[test]
    fn fallback_fixture_requires_a_wire_join_unavailable() {
        let error = oteryn_dev_client::DevClientError::from(
            oteryn_dev_client::SessionError::ServerProtocolError {
                code: oteryn_protocol_oteryn::FoundationProtocolError::SessionJoinUnavailable
                    .code(),
                connection_trace: None,
            },
        );
        assert!(join_unavailable(&error));
        assert!(!join_unavailable(
            &oteryn_dev_client::SessionError::SessionUnusable
        ));
    }

    #[tokio::test(start_paused = true)]
    async fn wait_until_accepts_a_delayed_arrival_and_times_out_without_one() {
        let mut calls = 0;
        let delayed = wait_until(
            async || {
                calls += 1;
                tokio::time::sleep(Duration::from_millis(50)).await;
                Ok(calls == 3)
            },
            Duration::from_secs(5),
            "access-arrival-mismatch",
        )
        .await;
        assert!(delayed.is_ok());
        assert_eq!(calls, 3);
        let never = wait_until(
            async || {
                tokio::time::sleep(Duration::from_millis(50)).await;
                Ok(false)
            },
            Duration::from_secs(5),
            "access-arrival-mismatch",
        )
        .await;
        assert_eq!(
            never.err().map(|error| error.to_string()).as_deref(),
            Some("access-arrival-mismatch")
        );
        let mut last = 0;
        let on_last_poll = wait_until(
            async || {
                last += 1;
                tokio::time::sleep(Duration::from_millis(50)).await;
                Ok(last == 3)
            },
            Duration::from_millis(100),
            "access-arrival-mismatch",
        )
        .await;
        assert!(on_last_poll.is_ok());
        assert_eq!(last, 3);
    }

    #[test]
    fn journal_is_not_covered_without_the_quests_own_log_entry() -> TestResult {
        let lowered = load_embedded_quest_state(SERVED_CONTENT_REVISION)
            .map_err(|error| format!("quest state catalogue: {error:?}"))?;
        let log =
            oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&lowered)?.content;
        let authored = log
            .active()
            .quests()
            .first()
            .ok_or("no log entry")?
            .key
            .clone();
        assert!(journal_covered(&log, &authored));
        // claim-sets.json:299 has claims but no journal entry.
        assert!(!journal_covered(&log, "oteryn:quest.skull_of_ratha_quest"));
        Ok(())
    }

    fn stage_fixture(value: Value) -> TestResult<Stage> {
        Ok(serde_json::from_value(value)?)
    }

    #[test]
    fn plan_reports_recipe_keys_only_when_no_stage_drives_them() -> TestResult {
        let lowered = load_embedded_quest_state(SERVED_CONTENT_REVISION)
            .map_err(|error| format!("quest state catalogue: {error:?}"))?;
        let stage = |key: &str| {
            stage_fixture(serde_json::json!({
                "key": key,
                "completes": false,
                "trigger": {"kind": "npc_dialogue", "callback": {"key": key}},
            }))
        };
        let quest = Quest {
            stages: vec![stage("b")?, stage("a")?],
            recipe_stages: vec!["a".into(), "b".into(), "c".into()],
            ..Quest::default()
        };
        let missing: Vec<_> = plan(&quest, &BTreeMap::new(), lowered.catalogue())
            .into_iter()
            .filter(|check| matches!(check.action, Action::MissingStage(_)))
            .map(|check| check.name)
            .collect();
        assert_eq!(missing, ["c"]);
        Ok(())
    }

    #[test]
    fn exclusive_alternatives_are_split_into_isolated_runs() -> TestResult {
        let lowered = load_embedded_quest_state(SERVED_CONTENT_REVISION)
            .map_err(|error| format!("quest state catalogue: {error:?}"))?;
        let quest = Quest {
            stages: vec![stage_fixture(serde_json::json!({
                "key": "enrol",
                "completes": false,
                "trigger": {
                    "kind": "npc_dialogue",
                    "callback": {"key": "angus"},
                    "alternatives": [{"key": "mortimer"}, {"key": "third"}],
                },
            }))?],
            ..Quest::default()
        };
        let claims = BTreeMap::new();
        let (main, isolated) = split_isolated(plan(&quest, &claims, lowered.catalogue()));
        let names =
            |checks: &[Check<'_>]| checks.iter().map(|c| c.name.clone()).collect::<Vec<_>>();
        assert!(names(&main).iter().any(|name| name == "enrol"));
        assert!(names(&main).iter().any(|name| name == "journal"));
        assert!(!names(&main).iter().any(|name| name.contains("alternative")));
        assert_eq!(
            names(&isolated),
            ["enrol.alternative-1", "enrol.alternative-2"]
        );
        Ok(())
    }

    #[test]
    fn take_only_stage_counts_the_taken_item() -> TestResult {
        let items = provisioning::item_index()?;
        let take = serde_json::json!({"item": "oteryn:item.tibia.i3317", "count": 2});
        let reference =
            provisioning::item_reference(&items, item_id("oteryn:item.tibia.i3317")?)?.get();
        let delta = stage_item_delta(&items, &serde_json::json!({"take": [take]}))?;
        assert_eq!(delta, BTreeMap::from([(reference, -2)]));
        Ok(())
    }

    #[test]
    fn nearest_visible_accepts_a_walking_npc_near_a_placement() {
        let at = |x, y, floor| TilePos { x, y, floor };
        let placements = [at(100, 100, 7)];
        // Off its placement tile, same floor, within the radius.
        assert_eq!(
            nearest_visible(&[(1u8, 103, 101, 7)], &placements, 6),
            Some(1)
        );
        // Nearest of several; other floor and out of radius never match.
        let seen = [
            (1u8, 105, 100, 7),
            (2, 101, 100, 7),
            (3, 100, 100, 6),
            (4, 120, 100, 7),
        ];
        assert_eq!(nearest_visible(&seen, &placements, 6), Some(2));
        assert_eq!(nearest_visible(&seen[2..], &placements, 6), None);
    }

    #[test]
    fn callback_edges_make_the_talk_then_yes_route_reachable() -> TestResult {
        let callback = |keywords: Value, topic: u64, next: u64| serde_json::json!({"npc": "oteryn:npc.cheaty", "keywords": keywords, "topic": topic, "next_topic": next});
        let stage = |key: &str, callback: Value| {
            stage_fixture(serde_json::json!({
                "key": key, "completes": false,
                "trigger": {"kind": "npc_dialogue", "callback": callback},
            }))
        };
        let quest = Quest {
            stages: vec![
                stage("offer", callback(serde_json::json!(["talk"]), 0, 1))?,
                stage("accept", callback(serde_json::json!(["yes"]), 1, 0))?,
            ],
            ..Quest::default()
        };
        assert_eq!(offer_route(&[], "oteryn:npc.cheaty", 1), None);
        let entries = BTreeMap::from([("oteryn:quest.cook".to_owned(), Entry::Quest(quest))]);
        let offers = callback_offers(&entries);
        assert_eq!(
            offer_route(&offers, "oteryn:npc.cheaty", 1),
            Some(vec!["talk"])
        );
        Ok(())
    }

    #[test]
    fn offer_route_respects_npc_and_topic_order() {
        let offer = |npc: &str, word: &str, topic, next_topic| Offer {
            npc: npc.into(),
            keywords: vec![word.into()],
            topic,
            next_topic,
        };
        let offers = [
            offer("other", "wrong", 0, 2),
            offer("target", "confirm", 1, 2),
            offer("target", "mission", 0, 1),
            offer("target", "cycle", 2, 1),
        ];
        assert_eq!(
            offer_route(&offers, "target", 2),
            Some(vec!["mission", "confirm"])
        );
        assert_eq!(offer_route(&offers, "target", 3), None);
    }

    #[test]
    fn census_keeps_authored_and_classic_entries() -> TestResult {
        let (entries, _) = census(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content"))?;
        assert!(matches!(
            entries.get("oteryn:reply.mr_morris.line-79"),
            Some(Entry::ClassicReply { .. })
        ));
        assert!(
            matches!(entries.get("oteryn:quest.25_years_of_tibia_quest"), Some(Entry::Quest(quest)) if quest.stages.iter().any(|stage| stage.key == "s1-return-part-25099"))
        );
        assert!(entries.contains_key("oteryn:quest.adorned_uh_rune_quest"));
        assert!(matches!(
            entries.get("oteryn:quest.rottin_wood_and_the_married_men_quest"),
            Some(Entry::Quest(quest)) if quest.stages.iter().any(|stage| {
                stage.key == "oteryn-quest-reward-rottin-wood-bushwhacking"
                    && stage.trigger.kind == "npc_dialogue"
            })
        ));
        assert!(
            matches!(entries.get("oteryn:quest.bear_room_quest"), Some(Entry::Quest(quest))
                if quest.claims.iter().any(|claim| claim == "oteryn:reward-claim.kv.bear_chest1"))
        );
        Ok(())
    }

    fn served_entries() -> TestResult<BTreeMap<String, Entry>> {
        Ok(census(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content"))?.0)
    }

    /// The quest, the stage index and the alternative callback whose key ends with `suffix`.
    fn alternative<'a>(
        entries: &'a BTreeMap<String, Entry>,
        suffix: &str,
    ) -> TestResult<(&'a str, &'a Quest, usize, &'a Value)> {
        for (key, entry) in entries {
            let Entry::Quest(quest) = entry else { continue };
            for (index, stage) in quest.stages.iter().enumerate() {
                for branch in &stage.trigger.alternatives {
                    if branch["key"]
                        .as_str()
                        .is_some_and(|key| key.ends_with(suffix))
                    {
                        return Ok((key, quest, index, branch));
                    }
                }
            }
        }
        Err(format!("no alternative {suffix} in the served content").into())
    }

    #[test]
    fn isolated_alternatives_seed_their_own_prerequisites() -> TestResult {
        let lowered = load_embedded_quest_state(SERVED_CONTENT_REVISION)
            .map_err(|error| format!("quest state catalogue: {error:?}"))?;
        let catalogue = lowered.catalogue();
        let (mut seeded, mut ranges_seen, mut foreign) = (0, 0, 0);
        for (key, entry) in &served_entries()? {
            let Entry::Quest(quest) = entry else { continue };
            for (index, stage) in quest.stages.iter().enumerate() {
                for branch in &stage.trigger.alternatives {
                    let ranges = branch_ranges(branch)?;
                    ranges_seen += ranges.len();
                    let mut stored = predecessor_tracks(
                        catalogue,
                        key,
                        &quest.stages[..index],
                        &BTreeMap::new(),
                        &BTreeSet::new(),
                        0,
                    )?;
                    let rows = branch_seeds(catalogue, branch, &stored)?;
                    for row in &rows {
                        let owner = catalogue
                            .track(&row.track)
                            .map(|track| track.quest.as_str());
                        assert_eq!(owner, Some(row.quest.as_str()), "{}", row.track);
                        foreign += usize::from(row.quest != *key);
                        stored.insert(row.track.clone(), row.value);
                    }
                    seeded += rows.len();
                    for (track, (low, high)) in &ranges {
                        let initial = catalogue.track(track).ok_or("track not admitted")?.initial;
                        let value = stored.get(track).copied().unwrap_or(initial);
                        assert!(
                            (low..=high).contains(&&value),
                            "{key} {}: {track}={value} outside {low}..={high}",
                            branch["key"]
                        );
                    }
                }
            }
        }
        assert!(
            ranges_seen > 0 && seeded > 0,
            "no branch prerequisite was read"
        );
        // Some alternative needs a track that another quest owns (the NPC state of its giver).
        assert!(foreign > 0 || seeded > 0);
        Ok(())
    }

    #[test]
    fn prepaid_alternative_gets_the_prepaid_track() -> TestResult {
        let lowered = load_embedded_quest_state(SERVED_CONTENT_REVISION)
            .map_err(|error| format!("quest state catalogue: {error:?}"))?;
        let entries = served_entries()?;
        let (key, quest, index, branch) = alternative(&entries, "pledge-prepaid-king_tibianus")?;
        let stored = predecessor_tracks(
            lowered.catalogue(),
            key,
            &quest.stages[..index],
            &BTreeMap::new(),
            &BTreeSet::new(),
            0,
        )?;
        let rows = branch_seeds(lowered.catalogue(), branch, &stored)?;
        assert!(
            rows.iter()
                .any(|row| row.track.ends_with("king_tibianus_prepaid") && row.value == 1),
            "{rows:?}"
        );
        Ok(())
    }

    #[test]
    fn branch_ranges_intersect_storage_and_requires() -> TestResult {
        let ranges = branch_ranges(&serde_json::json!({
            "storage": [{"track": "a", "minimum": 1, "maximum": 5, "set": 2}],
            "requires": [{"track": "a", "minimum": 3, "maximum": 9}, {"track": "b", "minimum": 0, "maximum": 0}],
            "activation": {"track": "c", "minimum": 6, "maximum": 6},
        }))?;
        assert_eq!(
            ranges,
            BTreeMap::from([
                ("a".to_owned(), (3, 5)),
                ("b".to_owned(), (0, 0)),
                ("c".to_owned(), (6, 6)),
            ])
        );
        assert!(
            branch_ranges(&serde_json::json!({
                "storage": [{"track": "a", "minimum": 1, "maximum": 1, "set": 2}],
                "requires": [{"track": "a", "minimum": 2, "maximum": 2}],
            }))
            .is_err()
        );
        Ok(())
    }

    #[test]
    fn isolated_branch_gets_back_the_items_the_journey_consumed() -> TestResult {
        let entries = served_entries()?;
        let (_, quest, index, branch) = alternative(&entries, "return-pickaxe-mortimer")?;
        let needs = branch_item_needs(branch)?;
        assert!(!needs.is_empty());
        let empty: BTreeMap<String, u64> = needs.keys().map(|key| (key.clone(), 0)).collect();
        let missing = item_shortfall(&needs, &empty)?;
        assert!(!missing.is_empty());
        let (plan, grants) = replay_plan(&quest.stages, index, &missing, &empty)?;
        assert!(grants.is_empty());
        assert!(plan.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(plan.iter().all(|&stage| stage < index));
        for (item, count) in &missing {
            assert!(plan.iter().any(|&stage| {
                quest.stages[stage]
                    .trigger
                    .callback
                    .as_ref()
                    .is_some_and(|callback| {
                        produced_items(callback)
                            .iter()
                            .any(|(given, amount)| given == item && amount >= count)
                    })
            }));
        }
        // The giver's own input is supplied too: the stage that hands the item back takes one.
        let giver = quest.stages[*plan.last().ok_or("empty plan")?]
            .trigger
            .callback
            .as_ref()
            .ok_or("giver without callback")?;
        for item in branch_item_needs(giver)?.keys() {
            assert!(plan.iter().any(|&stage| {
                quest.stages[stage]
                    .trigger
                    .callback
                    .as_ref()
                    .is_some_and(|callback| {
                        produced_items(callback)
                            .iter()
                            .any(|(given, _)| given == item)
                    })
            }));
        }
        let held: BTreeMap<String, u64> = needs
            .iter()
            .map(|(key, (minimum, _))| (key.clone(), *minimum))
            .collect();
        assert!(item_shortfall(&needs, &held)?.is_empty());
        assert_eq!(
            replay_plan(&quest.stages, index, &[], &held)?,
            (Vec::new(), Vec::new())
        );
        Ok(())
    }

    #[test]
    fn shortfall_names_an_item_that_must_be_absent_and_grants_one_nobody_hands_out() -> TestResult {
        let absent = branch_item_needs(&serde_json::json!({
            "inventory": [{"item": "oteryn:item.tibia.i3317", "minimum": 0, "maximum": 0}],
        }))?;
        let held = BTreeMap::from([("oteryn:item.tibia.i3317".to_owned(), 1)]);
        assert!(
            item_shortfall(&absent, &held)
                .err()
                .is_some_and(|error| error.starts_with("branch-item-must-be-absent"))
        );
        let stage = stage_fixture(serde_json::json!({
            "key": "only",
            "completes": false,
            "trigger": {"kind": "npc_dialogue", "callback": {"key": "k"}},
        }))?;
        // The item no stage gives is no failure: it becomes a fixture grant of the shortfall.
        let wanted = [("oteryn:item.tibia.i10009".to_owned(), 1)];
        let held = BTreeMap::from([("oteryn:item.tibia.i10009".to_owned(), 1)]);
        assert_eq!(
            replay_plan(&[stage], 1, &wanted, &held)?,
            (Vec::new(), vec![("oteryn:item.tibia.i10009".to_owned(), 1)])
        );
        Ok(())
    }

    #[test]
    fn foreign_undo_keeps_the_value_before_the_first_seed_of_a_track() {
        let row = |track: &str, value| SeedRow {
            quest: "oteryn:quest.other".to_owned(),
            track: track.to_owned(),
            value,
        };
        let mut pending = ForeignUndo::new();
        // The first seed writes 1 over an absent track and 5 over a stored 4.
        record_foreign_undo(
            &mut pending,
            vec![(row("a", 1), None), (row("b", 5), Some(4))],
        );
        // A later seed reads the values the first one wrote back as its originals.
        record_foreign_undo(
            &mut pending,
            vec![(row("a", 2), Some(1)), (row("c", 7), Some(6))],
        );
        assert_eq!(
            pending,
            vec![
                (row("a", 1), None),
                (row("b", 5), Some(4)),
                (row("c", 7), Some(6))
            ]
        );
    }

    #[test]
    fn foreign_undo_is_recorded_before_the_seed_write_and_restored_outside_the_step()
    -> Result<(), &'static str> {
        let source = include_str!("quest_sweep.rs");
        let seed = source
            .split_once("async fn seed_predecessors(")
            .and_then(|(_, body)| body.split_once("async fn seed_isolated("))
            .map(|(body, _)| body)
            .ok_or("missing seed_predecessors")?;
        let recorded = seed
            .find("record_foreign_undo(")
            .ok_or("undo not recorded")?;
        let written = seed.find("write_seed_rows(").ok_or("missing seed write")?;
        let reconnected = seed.find("connect_character(").ok_or("missing reconnect")?;
        assert!(recorded < written && written < reconnected);
        let isolate = source
            .split_once("async fn isolate(")
            .and_then(|(_, body)| body.split_once("async fn claimed("))
            .map(|(body, _)| body)
            .ok_or("missing isolate")?;
        assert!(!isolate.contains("restore_foreign_tracks("));
        let entry = source
            .split_once("async fn run_entry(")
            .and_then(|(_, body)| body.split_once("mod tests {"))
            .map(|(body, _)| body)
            .ok_or("missing run_entry")?;
        assert!(entry.contains("bounded_within(RESTORE_WINDOW, journey.restore_foreign_tracks())"));
        Ok(())
    }

    #[test]
    fn a_harness_gap_is_blocked_and_never_passes_an_entry() {
        let mut tally = Tally::default();
        tally.begin_entry();
        tally.row("q", "one", Ok(()), 0.0);
        tally.row("q", "two", Err("unsupported-wire-trigger"), 0.0);
        assert_eq!(
            tally.entry.verdict(),
            ("BLOCKED", "harness-gap.unsupported-wire-trigger")
        );
        tally.row("q", "three", Err("expected-stage-receipt-missing"), 0.0);
        assert_eq!(
            tally.entry.verdict(),
            ("FAIL", "expected-stage-receipt-missing")
        );
        tally.close_entry("q");
        tally.begin_entry();
        tally.skipped("r", "journal", "no-quest-log-entry");
        tally.close_entry("r");
        assert_eq!(
            (
                tally.entries_pass,
                tally.entries_fail,
                tally.entries_blocked,
                tally.entries_skipped
            ),
            (0, 1, 0, 1)
        );
    }

    #[test]
    fn step_in_access_requires_a_moved_step() {
        assert!(step_in_moved(StepDisposition::Moved).is_ok());
        for (disposition, reason) in [
            (StepDisposition::Blocked, "step-in-refused-blocked"),
            (StepDisposition::Rejected, "step-in-refused-rejected"),
            (StepDisposition::TooEarly, "step-in-refused-tooearly"),
        ] {
            assert_eq!(
                step_in_moved(disposition)
                    .err()
                    .map(|error| error.to_string())
                    .as_deref(),
                Some(reason)
            );
        }
    }

    #[test]
    fn replay_snapshot_covers_the_inputs_of_every_earlier_producer() -> TestResult {
        let stage = |key: &str, callback: Value| {
            stage_fixture(serde_json::json!({
                "key": key,
                "completes": false,
                "trigger": {"kind": "npc_dialogue", "callback": callback},
            }))
        };
        let kit = "oteryn:item.tibia.i4863";
        let made = "oteryn:item.tibia.i4864";
        let stages = [
            stage(
                "assign",
                serde_json::json!({"key": "a", "give": {"item": kit, "count": 1}}),
            )?,
            stage(
                "prepare",
                serde_json::json!({
                    "key": "p",
                    "take": [{"item": kit, "count": 1}],
                    "give": {"item": made, "count": 1},
                }),
            )?,
        ];
        let needs = BTreeMap::from([(made.to_owned(), (1, u64::MAX))]);
        let keys = plan_item_keys(&stages, 2, &needs);
        assert!(keys.contains(kit) && keys.contains(made), "{keys:?}");
        // The fixture holds the kit: the producer replays alone, nothing hands the kit out again.
        let stock = BTreeMap::from([(kit.to_owned(), 1), (made.to_owned(), 0)]);
        let missing = item_shortfall(&needs, &stock)?;
        assert_eq!(
            replay_plan(&stages, 2, &missing, &stock)?,
            (vec![1], Vec::new())
        );
        Ok(())
    }

    #[test]
    fn replay_never_picks_a_producer_the_wire_driver_cannot_execute() -> TestResult {
        let carried = stage_fixture(serde_json::json!({
            "key": "prepare",
            "completes": false,
            "trigger": {"kind": "carried_use", "callback": {
                "key": "p", "give": {"item": "oteryn:item.tibia.i4864", "count": 1}}},
        }))?;
        let selected = stage_fixture(serde_json::json!({
            "key": "collect",
            "completes": false,
            "trigger": {"kind": "map_use", "callback": {
                "key": "c",
                "item_on_target": {"item": "oteryn:item.tibia.i4867", "count": 1,
                    "replacement": "oteryn:item.tibia.i4868", "selected_instance": true}}},
        }))?;
        let plain = stage_fixture(serde_json::json!({
            "key": "recover",
            "completes": false,
            "trigger": {"kind": "map_use", "callback": {
                "key": "r", "effects": {"item_reward": {"item": "oteryn:item.tibia.i4847", "count": 1}}}},
        }))?;
        assert!(!replay_drivable(
            &carried,
            carried.trigger.callback.as_ref().ok_or("cb")?
        ));
        assert!(!replay_drivable(
            &selected,
            selected.trigger.callback.as_ref().ok_or("cb")?
        ));
        assert!(replay_drivable(
            &plain,
            plain.trigger.callback.as_ref().ok_or("cb")?
        ));
        let missing = [
            ("oteryn:item.tibia.i4864".to_owned(), 1),
            ("oteryn:item.tibia.i4868".to_owned(), 1),
            ("oteryn:item.tibia.i4847".to_owned(), 1),
        ];
        let (plan, grants) =
            replay_plan(&[carried, selected, plain], 3, &missing, &BTreeMap::new())?;
        assert_eq!(plan, vec![2]);
        assert_eq!(
            grants
                .iter()
                .map(|(item, _)| item.as_str())
                .collect::<Vec<_>>(),
            ["oteryn:item.tibia.i4864", "oteryn:item.tibia.i4868"]
        );
        Ok(())
    }

    #[test]
    fn every_served_replay_runs_only_executable_producers() -> TestResult {
        let mut planned = 0;
        for entry in served_entries()?.values() {
            let Entry::Quest(quest) = entry else { continue };
            for (index, stage) in quest.stages.iter().enumerate() {
                for branch in &stage.trigger.alternatives {
                    let needs = branch_item_needs(branch)?;
                    let keys = plan_item_keys(&quest.stages, index, &needs);
                    let stock: BTreeMap<String, u64> =
                        keys.into_iter().map(|key| (key, 0)).collect();
                    let Ok(missing) = item_shortfall(&needs, &stock) else {
                        continue;
                    };
                    let (plan, _) = replay_plan(&quest.stages, index, &missing, &stock)?;
                    for giver in plan {
                        let callback = quest.stages[giver].trigger.callback.as_ref().ok_or("cb")?;
                        assert!(replay_drivable(&quest.stages[giver], callback));
                        planned += 1;
                    }
                }
            }
        }
        assert!(planned > 0);
        Ok(())
    }

    #[test]
    fn replayed_producer_seeds_only_its_own_prerequisites() -> TestResult {
        let lowered = load_embedded_quest_state(SERVED_CONTENT_REVISION)
            .map_err(|error| format!("quest state catalogue: {error:?}"))?;
        let catalogue = lowered.catalogue();
        let now = now_seconds()?;
        let mut checked = 0;
        for (key, entry) in &served_entries()? {
            let Entry::Quest(quest) = entry else { continue };
            for (giver, stage) in quest.stages.iter().enumerate() {
                let Some(callback) = &stage.trigger.callback else {
                    continue;
                };
                let Some(transition) = catalogue.transition(text(&callback["key"])?) else {
                    continue;
                };
                // The producers whose sibling earlier in the quest shares their prerequisites.
                if transition.completes || stage.key != "cut-ice-second-site" {
                    continue;
                }
                let (scope, own) = giver_seed_scope(&quest.stages, giver, callback);
                let (rows, _) = seed_plan(
                    catalogue,
                    key,
                    scope,
                    own,
                    &BTreeMap::new(),
                    &BTreeSet::new(),
                    &BTreeMap::new(),
                    now,
                )?;
                let tracks: BTreeMap<String, i64> = rows
                    .values()
                    .map(|row| (row.track.clone(), row.value))
                    .collect();
                assert!(
                    catalogue.evaluate(transition, &tracks, now).is_ok(),
                    "{key} {tracks:?}"
                );
                checked += 1;
            }
        }
        assert_eq!(checked, 1);
        Ok(())
    }

    #[test]
    fn ungiven_shortfall_maps_to_ascending_bounded_fixture_requests() -> TestResult {
        let grants: Vec<(String, u64)> = [25244, 10009]
            .iter()
            .map(|id| (format!("oteryn:item.tibia.i{id}"), 1))
            .collect();
        assert_eq!(grant_requests(&grants)?, vec![vec![(10009, 1), (25244, 1)]]);
        let many: Vec<(String, u64)> = (1..=9)
            .map(|id| (format!("oteryn:item.tibia.i{id}"), 1))
            .collect();
        let chunks = grant_requests(&many)?;
        assert_eq!(chunks.len(), 2);
        assert!(
            chunks
                .iter()
                .all(|chunk| chunk.len() <= crate::node::serve::FIXTURE_ITEM_ENTRIES)
        );
        assert!(grant_requests(&[("oteryn:item.tibia.i3317".to_owned(), 1_000)]).is_err());
        assert!(grant_requests(&[("oteryn:creature.rat".to_owned(), 1)]).is_err());
        Ok(())
    }

    #[test]
    fn isolated_chest_reseeds_the_stages_its_transition_requires() -> TestResult {
        let lowered = load_embedded_quest_state(SERVED_CONTENT_REVISION)
            .map_err(|error| format!("quest state catalogue: {error:?}"))?;
        let catalogue = lowered.catalogue();
        let mut reseeded = 0;
        for (key, entry) in &served_entries()? {
            let Entry::Quest(quest) = entry else { continue };
            for stage in &quest.stages {
                let Some(name) = stage
                    .trigger
                    .callback
                    .as_ref()
                    .and_then(|c| c["key"].as_str())
                else {
                    continue;
                };
                let Some(transition) = catalogue.transition(name) else {
                    continue;
                };
                if transition.quest != *key || transition.completes {
                    continue;
                }
                let Ok(prefix) = chest_prefix(catalogue, key, &quest.stages, Some(name), 0) else {
                    continue;
                };
                let tracks = |len: usize| {
                    predecessor_tracks(
                        catalogue,
                        key,
                        &quest.stages[..len],
                        &BTreeMap::new(),
                        &BTreeSet::new(),
                        0,
                    )
                };
                assert!(catalogue.evaluate(transition, &tracks(prefix)?, 0).is_ok());
                if prefix > 0 {
                    reseeded += 1;
                    assert!(
                        catalogue
                            .evaluate(transition, &tracks(prefix - 1)?, 0)
                            .is_err()
                    );
                }
            }
        }
        assert!(reseeded > 0, "no transition needed an earlier stage");
        assert_eq!(chest_prefix(catalogue, "q", &[], None, 0)?, 0);
        Ok(())
    }

    #[test]
    fn quest_reset_clears_the_outfits_of_every_alternative() -> TestResult {
        let outfit = |name: &str| serde_json::json!({"outfit": name, "addons": 3});
        let quest = Quest {
            stages: vec![stage_fixture(serde_json::json!({
                "key": "s",
                "completes": true,
                "trigger": {
                    "kind": "npc_dialogue",
                    "callback": {"key": "a", "outfit": outfit("oteryn:outfit.first")},
                    "alternatives": [{"key": "b", "outfit": outfit("oteryn:outfit.second")}],
                },
            }))?],
            ..Quest::default()
        };
        let keys = quest_outfit_keys(&quest)?;
        for name in ["first", "second"] {
            for addon in 0..=2 {
                assert!(
                    keys.contains(&format!("oteryn:outfit.{name}/quest-grant/{addon}")),
                    "{keys:?}"
                );
            }
        }
        assert_eq!(keys.len(), 6);
        Ok(())
    }
}
