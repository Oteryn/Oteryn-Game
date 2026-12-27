//! Plays the quest journey documents on the composed owner and PostgreSQL. A document
//! states what the player sees and gets; keys, receipts and refusals come from the
//! catalogue. The runner owns the ending, so that no document can leave it out.
#![allow(
    dead_code,
    reason = "the slice tests are mounted in only their PostgreSQL shard"
)]

use super::classic_quest_native_fixtures as native;
use super::fixture::{Harness, debug, id};
use super::l6_paradox_native_fixtures::at;
use super::qh_authored_cases_fixtures::{Turn, framed_talk_turns};
use super::quest_journey_document_fixtures::{
    Action, DIRECTORY, Document, Facts, Gift, Opening, Step, Tracks, beside, enters, load, names,
    slice_of, toward,
};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::content::world_reward_claims::bind_embedded_reward_claims;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::gameplay_transport::last_position::AdmissionPosition;
use crate::gameplay_transport::spell_character_facts::{CastFactsLoad, load_character_cast_facts};
use crate::map::overlay::TilePos;
use crate::map::view::placement_key;
use oteryn_gameplay_quests::quest::loader::load_embedded_quest_state;
use oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log;
use oteryn_gameplay_quests::quest::log::{QuestLogFacts, QuestLogState};
use oteryn_gameplay_quests::quest::world_callbacks::{Offering, Position, legacy_world_claim};
use oteryn_protocol_oteryn::item_view::ItemMoveOutcome;
use oteryn_protocol_oteryn::npc_service::{CAPABILITY_NPC_SERVICE_V1, NpcIntentDisposition};
use oteryn_protocol_oteryn::quest_log::{
    CAPABILITY_QUEST_LOG_V1, COMMAND_TYPE_QUEST_LOG_QUERY, QuestListEntry, QuestLogQuery,
    QuestLogView, decode_quest_log, encode_quest_log_query,
};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_spatial::{
    CAPABILITY_DIAGONAL_MOVEMENT_V1, CAPABILITY_PACED_MOVEMENT_V1, StepDirection, StepDisposition,
};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

/// Plays one document alone, without a rebuild after an edit.
const SELECTED: &str = "OTERYN_QUEST_JOURNEY";
/// The occurrences below are taken by other seeding fixtures.
const FIRST_SEED: u8 = 179;
/// The item causes from here on are taken by no other fixture.
const FIRST_CARRIED: u64 = 60_000;
const STACK: i64 = 100;
/// The hits of the kill steps from here on are taken by no other command of the session.
const FIRST_KILL: u64 = 70_000;
/// The one experience award that brings the Character to the level of the document.
const LEVEL_AWARD: u8 = 178;

fn has_database() -> bool {
    std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_some()
}

/// Every document of `slice` plays, so that one run reports all failures.
pub(super) fn run_slice(slice: u32) -> TestResult {
    if !has_database() || std::env::var_os(SELECTED).is_some() {
        return Ok(());
    }
    let failures = names()?
        .iter()
        .filter(|name| slice_of(name) == slice)
        .filter_map(|name| play(name).err())
        .map(|error| error.to_string())
        .collect::<Vec<_>>();
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n").into())
    }
}

pub(super) fn run_selected() -> TestResult {
    let Some(name) = std::env::var_os(SELECTED) else {
        return Ok(());
    };
    let name = name.to_string_lossy();
    if has_database() {
        play(&name)
    } else {
        load(&name).map(drop)
    }
}

fn play(name: &str) -> TestResult {
    let route = format!("classic-native-document-{name}");
    // The scenario loads the document, before it creates a database, and starts at its cell.
    let start = Position {
        x: 0,
        y: 0,
        floor: 0,
    };
    let started = std::time::Instant::now();
    // The same stack as the other journeys on this host.
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "quest-journey-document",
        256 << 20,
        move || super::quest_world_callbacks_fixtures::scenario(&route, start, false),
    )
    .map_err(|error| format!("{DIRECTORY}/{name}.json {error}"))?;
    println!(
        "POSTGRES_CASE_COMPLETED quest-journey-{name} duration={:?}",
        started.elapsed()
    );
    Ok(())
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    document: &Document,
) -> TestResult {
    let mut place = "set-up".to_owned();
    let (wall, steady) = (std::time::SystemTime::now(), std::time::Instant::now());
    let played = caught(play_through(owner, admitted, h, document, &mut place)).await;
    let Err(error) = played else {
        return Ok(());
    };
    let player = match at(owner, admitted).await {
        Ok(at) => format!("[{},{},{}]", at.x, at.y, at.floor),
        Err(_) => "an unknown position".to_owned(),
    };
    // A wall clock that steps back makes the server refuse a valid session as stale, and the
    // wire answer is only `Rejected`. Name both facts, so that the cause can be read here.
    let fence = match owner.current_quest_fence(admitted.game_session_id).await {
        Ok(Some(_)) => "current",
        Ok(None) => "absent",
        Err(()) => "refused",
    };
    let elapsed = steady.elapsed().as_secs_f64();
    let clock = match std::time::SystemTime::now().duration_since(wall) {
        Ok(passed) => passed.as_secs_f64() - elapsed,
        Err(back) => -back.duration().as_secs_f64() - elapsed,
    };
    Err(format!(
        "{place}: {error}; player at {player}; quest fence {fence}; wall clock moved {clock:+.3} s against the steady clock"
    )
    .into())
}

/// The shared helpers assert. Their panic becomes the error of the current step.
async fn caught(played: impl Future<Output = TestResult>) -> TestResult {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::task::Poll;
    let mut played = Box::pin(played);
    std::future::poll_fn(|context| {
        catch_unwind(AssertUnwindSafe(|| played.as_mut().poll(context))).unwrap_or_else(|panic| {
            let reason = panic
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| panic.downcast_ref::<&str>().copied())
                .unwrap_or("panicked");
            Poll::Ready(Err(reason.into()))
        })
    })
    .await
}

#[derive(Clone, Debug, PartialEq)]
struct Receipt {
    id: String,
    transition: String,
    quest: String,
    completes: bool,
    tracks: Tracks,
}

type ReceiptRow = (String, String, String, bool, Vec<String>, Vec<i64>);

/// Instance, parent, definition, quantity, key, text, fluid, charges and running timer.
type ItemRow = (
    String,
    String,
    String,
    i64,
    Option<i64>,
    Option<String>,
    Option<i64>,
    Option<i64>,
    bool,
);

/// Everything durable that a journey may change.
#[derive(Clone, Debug, PartialEq)]
struct State {
    tracks: Tracks,
    completed: BTreeSet<String>,
    receipts: Vec<Receipt>,
    items: Vec<ItemRow>,
    claims: Vec<String>,
    /// Claim and item of each reward-claim mint.
    mints: Vec<(String, String)>,
}

impl State {
    async fn read(h: &Harness) -> TestResult<Self> {
        let character = id(41);
        let tracks: Vec<(String, i64)> = sqlx::query_as(
            "SELECT track_key,value FROM game_character_quest_tracks
             WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(character.as_slice())
        .fetch_all(&h.pool)
        .await?;
        let completed: Vec<String> = sqlx::query_scalar(
            "SELECT quest_key FROM game_character_quest_states
             WHERE character_id=encode($1,'hex')::uuid AND completed_character_revision IS NOT NULL",
        )
        .bind(character.as_slice())
        .fetch_all(&h.pool)
        .await?;
        let receipts: Vec<ReceiptRow> = sqlx::query_as(
            "SELECT cause_id::text||':'||cause_ordinal::text||':'||transition_key,transition_key,
                quest_key,completes,track_keys,values_after
             FROM game_character_quest_receipts WHERE character_id=encode($1,'hex')::uuid
             ORDER BY committed_character_revision,1",
        )
        .bind(character.as_slice())
        .fetch_all(&h.pool)
        .await?;
        let items: Vec<ItemRow> = sqlx::query_as(
            "WITH RECURSIVE held(item,parent) AS (
                SELECT item_instance_id,parent_item_instance_id FROM game_item_container_entries
                WHERE character_id=encode($1,'hex')::uuid
                UNION ALL
                SELECT n.item_instance_id,n.parent_item_instance_id
                FROM game_item_nested_entries n JOIN held ON held.item=n.parent_item_instance_id)
             SELECT i.item_instance_id::text,held.parent::text,i.definition_production_key,i.quantity,
                k.key_number::bigint,x.text,f.fluid_subtype::bigint,t.charges::bigint,
                t.remaining_ms IS NOT NULL
             FROM held JOIN game_item_instances i ON i.item_instance_id=held.item
             LEFT JOIN game_item_keys k ON k.item_instance_id=held.item
             LEFT JOIN game_item_texts x ON x.item_instance_id=held.item
             LEFT JOIN game_item_fluid_states f ON f.item_instance_id=held.item
             LEFT JOIN game_item_timed_states t ON t.item_instance_id=held.item
             ORDER BY i.item_instance_id",
        )
        .bind(character.as_slice())
        .fetch_all(&h.pool)
        .await?;
        let claims: Vec<String> = sqlx::query_scalar(
            "SELECT claim_production_key FROM game_reward_claims
             WHERE character_id=encode($1,'hex')::uuid ORDER BY claim_production_key",
        )
        .bind(character.as_slice())
        .fetch_all(&h.pool)
        .await?;
        let mints: Vec<(String, String)> = sqlx::query_as(
            "SELECT claim_production_key,item_instance_id::text FROM game_reward_claim_mint_receipts
             WHERE character_id=encode($1,'hex')::uuid
             ORDER BY claim_production_key,item_instance_id",
        )
        .bind(character.as_slice())
        .fetch_all(&h.pool)
        .await?;
        Ok(Self {
            tracks: tracks.into_iter().collect(),
            completed: completed.into_iter().collect(),
            receipts: receipts
                .into_iter()
                .map(
                    |(id, transition, quest, completes, tracks, values)| Receipt {
                        id,
                        transition,
                        quest,
                        completes,
                        tracks: tracks.into_iter().zip(values).collect(),
                    },
                )
                .collect(),
            items,
            claims,
            mints,
        })
    }

    /// The items by kind, state and contents, with their total quantity.
    fn backpack(&self) -> TestResult<BTreeMap<Gift, i64>> {
        let held = self
            .items
            .iter()
            .map(|row| row.0.as_str())
            .collect::<BTreeSet<_>>();
        let top = self
            .items
            .iter()
            .filter(|row| !held.contains(row.1.as_str()))
            .map(|row| self.gift(row))
            .collect::<TestResult<Vec<_>>>()?;
        Ok(tally(top))
    }

    fn gift(&self, row: &ItemRow) -> TestResult<Gift> {
        let (item, _, definition, quantity, key, text, fluid, charges, timed) = row;
        if *timed {
            return Err(
                format!("{definition} has a running timer, which no document states").into(),
            );
        }
        let mut contents = self
            .items
            .iter()
            .filter(|child| child.1 == *item)
            .map(|child| self.gift(child))
            .collect::<TestResult<Vec<_>>>()?;
        contents.sort();
        Ok(Gift {
            item: definition.clone(),
            quantity: *quantity,
            contents,
            fluid: *fluid,
            charges: *charges,
            text: text.clone(),
            key: *key,
        })
    }

    fn completed(&self, document: &Document) -> bool {
        self.completed.contains(&document.quest)
    }
}

fn tally(gifts: Vec<Gift>) -> BTreeMap<Gift, i64> {
    let mut tally = BTreeMap::<Gift, i64>::new();
    for mut gift in gifts {
        let quantity = std::mem::take(&mut gift.quantity);
        *tally.entry(gift).or_default() += quantity;
    }
    tally
}

/// The elements that `after` has more often than `before`.
fn added<T: Clone + PartialEq>(before: &[T], after: &[T]) -> Vec<T> {
    let mut left = before.to_vec();
    after
        .iter()
        .filter(|new| match left.iter().position(|old| old == *new) {
            Some(index) => {
                left.remove(index);
                false
            }
            None => true,
        })
        .cloned()
        .collect()
}

/// What the map serves at the object of a claim step.
struct Claim {
    key: String,
    /// A plain reward claim. Otherwise a quest callback owns the reward.
    plain: bool,
}

impl Claim {
    fn refusal(&self) -> UseDisposition {
        if self.plain {
            UseDisposition::NothingToUse
        } else {
            UseDisposition::Rejected
        }
    }
}

type Claims = BTreeMap<(Position, u8), Claim>;

fn resolve_claims(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    document: &Document,
    facts: &Facts,
) -> TestResult<Claims> {
    let map = owner.bundle_map().ok_or("journey map")?;
    let served = bind_embedded_reward_claims(map.overlay.base().as_ref(), &|_| true)?.served;
    let mut claims = Claims::new();
    for step in &document.steps {
        let Action::Claim(cell, ordinal) = step.action else {
            continue;
        };
        let key = placement_key(tile(cell), ordinal).ok_or("claim placement")?;
        let bound = served.iter().find_map(|claim| {
            let placement = claim
                .placements
                .iter()
                .find(|placement| placement.bundle_placement_key == key)?;
            Some((claim.key.as_str(), placement.reward_callback.is_none()))
        });
        let claim = match bound {
            Some((key, plain)) if facts.owns(&document.quest, key) => Claim {
                key: key.to_owned(),
                plain,
            },
            Some((key, _)) => {
                return Err(format!("{} is {key} of another quest", step.label).into());
            }
            None => {
                let callback = facts
                    .reward_use(&document.quest, cell, ordinal)
                    .ok_or_else(|| format!("{} holds no reward on this map", step.label))?;
                let legacy = legacy_world_claim(callback)?;
                Claim {
                    key: legacy.map_or(&callback.key, |claim| &claim.key).clone(),
                    plain: false,
                }
            }
        };
        claims.insert((cell, ordinal), claim);
    }
    Ok(claims)
}

fn tile(at: Position) -> TilePos {
    TilePos {
        x: at.x,
        y: at.y,
        floor: at.floor,
    }
}

/// The host gives every player the live state of a Monk, but this Character has no vocation
/// in PostgreSQL. Logout would save the Monk's Harmony, and the next login refuses it. So
/// the document starts from the stored facts, as a first entry does.
pub(super) async fn durable_cast_state(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> TestResult {
    let session = admitted.game_session_id;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let character = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("quest fence absent")?
        .character_id;
    let facts = match load_character_cast_facts(owner.root, owner.character, character).await {
        CastFactsLoad::Ready { facts, .. } | CastFactsLoad::NoVocation { facts, .. } => facts,
        CastFactsLoad::Unavailable => return Err("stored cast facts".into()),
    };
    let monk = owner
        .root
        .read_character_monk_state(owner.character, character)
        .await
        .map_err(debug)?;
    let runtime = owner.runtime.lock().await;
    let mut states = owner.states.spell_states.lock().await;
    states
        .actors
        .retain(|(present, held, _)| (*present, *held) != (actor, session));
    states
        .initialize(
            &runtime,
            actor,
            session,
            facts,
            (monk.harmony(), monk.serene_forced_remaining_micros()),
            owner.owner_now(),
        )
        .ok_or("live state from the stored facts")?;
    Ok(())
}

/// The level that PostgreSQL holds for the Character of this session.
async fn at_least(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    level: u32,
) -> TestResult {
    let character = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("quest fence absent")?
        .character_id;
    let held = owner
        .root
        .read_character_progression(owner.character, character)
        .await
        .map_err(debug)?
        .ok_or("stored progression")?
        .level;
    if held >= level {
        Ok(())
    } else {
        Err(format!("level: expected at least {level}, got {held}").into())
    }
}

async fn play_through(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    document: &Document,
    place: &mut String,
) -> TestResult {
    // Before the live state is built from the stored facts, which depend on the level.
    if let Some(level) = document.level {
        super::questpc8_magic_sword_fixtures::raise_level(owner, admitted, level, LEVEL_AWARD)
            .await?;
        at_least(owner, admitted, level).await?;
    }
    durable_cast_state(owner, admitted).await?;
    let facts = Facts::load()?;
    let npcs = prepare(owner, admitted, document).await?;
    carry(owner, admitted, h, document).await?;
    let hunts = |step: &Step| matches!(step.action, Action::Kill(..));
    if document.steps.iter().any(hunts) {
        super::questpc7_native_deaths_fixtures::prepare_native_hunter(owner, admitted).await?;
    }
    let claims = resolve_claims(owner, document, &facts)?;
    let mut entered = !document.journey || !facts.has_entry(&document.quest);
    let mut seeds = FIRST_SEED;
    let mut kills = FIRST_KILL;
    let mut last_receipts = Vec::new();
    for (index, step) in document.steps.iter().enumerate() {
        *place = format!("step {} ({})", index + 1, step.label);
        let last = index + 1 == document.steps.len();
        let (from, before) = (at(owner, admitted).await?, State::read(h).await?);
        act(owner, admitted, h, step, &npcs, &mut seeds, &mut kills).await?;
        let (landed, after) = (at(owner, admitted).await?, State::read(h).await?);
        // Only a walk that stops near its target has no known landing; `walk_to` checks it.
        let expected = step.leaves(Some(from)).unwrap_or(landed);
        same("position", &landed, &expected)?;
        if matches!(
            step.action,
            Action::Step(_, StepDisposition::Blocked)
                | Action::Use(_, _, UseDisposition::Locked)
                | Action::Talk {
                    expected: NpcIntentDisposition::Rejected,
                    ..
                }
        ) {
            same("state after a refusal", &after, &before)?;
        }
        let (tracks, completed) = if last {
            (Some(&document.tracks), Some(document.completes))
        } else {
            (step.tracks.as_ref(), step.completed)
        };
        let receipts = check_progress(&facts, document, step, tracks, completed, &before, &after)?;
        check_gains(step, &claims, &receipts, &before, &after)?;
        if !entered {
            entered = check_entry(&facts, document, step, from, &before, &receipts)?;
        }
        if before.tracks != after.tracks {
            owner
                .refresh_quest_session(admitted.game_session_id, false)
                .await;
        }
        if let Action::Claim(cell, ordinal) = step.action {
            repeat_claim(owner, admitted, h, &claims, cell, ordinal, &after).await?;
        }
        last_receipts = receipts;
    }
    if !entered {
        return Err("no step ran the entry of the quest".into());
    }

    *place = "ending: repeat".to_owned();
    let end = State::read(h).await?;
    repeat_last(
        owner,
        admitted,
        document,
        &facts,
        &npcs,
        &claims,
        &last_receipts,
    )
    .await?;
    same("durable state", &State::read(h).await?, &end)?;
    let stood = at(owner, admitted).await?;
    let listed = journal(owner, admitted, document, &end).await?;

    *place = "ending: login".to_owned();
    login(owner, admitted, h, document).await?;
    if let Some(level) = document.level {
        at_least(owner, admitted, level).await?;
    }
    same("position", &at(owner, admitted).await?, &stood)?;
    same("durable state", &State::read(h).await?, &end)?;
    let relisted = journal(owner, admitted, document, &end).await?;
    same("journal", &relisted, &listed)?;

    *place = "ending: repeat after login".to_owned();
    repeat_last(
        owner,
        admitted,
        document,
        &facts,
        &npcs,
        &claims,
        &last_receipts,
    )
    .await?;
    same("durable state", &State::read(h).await?, &end)?;
    for (cell, ordinal) in claims.keys().filter(|(cell, _)| beside(*cell, stood)) {
        repeat_claim(owner, admitted, h, &claims, *cell, *ordinal, &end).await?;
    }
    Ok(())
}

fn same<T: PartialEq + std::fmt::Debug>(what: &str, found: &T, expected: &T) -> TestResult {
    if found == expected {
        Ok(())
    } else {
        Err(format!("{what}: expected {expected:?}, got {found:?}").into())
    }
}

/// Client capabilities, and the contacts at their published or stated cells.
async fn prepare(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    document: &Document,
) -> TestResult<BTreeMap<String, EntityRef>> {
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[
            4,
            6,
            11,
            CAPABILITY_PACED_MOVEMENT_V1,
            15,
            18,
            CAPABILITY_DIAGONAL_MOVEMENT_V1,
        ],
    )
    .ok_or("journey capabilities")?;
    let keys = document.talks_to().into_iter().collect::<Vec<_>>();
    let mut wanted = vec![CAPABILITY_QUEST_LOG_V1];
    if !keys.is_empty() {
        wanted.push(CAPABILITY_NPC_SERVICE_V1);
    }
    super::qd_world_fixtures::select_talk_capabilities(owner, admitted, &wanted)?;
    if keys.is_empty() {
        return Ok(BTreeMap::new());
    }
    let mut cells = Vec::new();
    for npc in &keys {
        let cell = document.npc_cell(npc)?;
        if !native::walkable(owner, cell) {
            return Err(format!("{npc} cannot stand at {cell:?}").into());
        }
        cells.push(cell);
    }
    let actors = super::classic_quests_fixtures::install_npcs(
        owner,
        admitted,
        &keys,
        Some(cells.as_slice()),
        |_| (0, 0),
    )
    .await?;
    Ok(keys.into_iter().map(str::to_owned).zip(actors).collect())
}

/// The items that the document states come through the mint and the transfer of the item
/// owner, before the first step.
async fn carry(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    document: &Document,
) -> TestResult {
    if document.carries.is_empty() {
        return Ok(());
    }
    let before = State::read(h).await?;
    let mut cause = FIRST_CARRIED;
    for gift in &document.carries {
        let mut left = gift.quantity;
        while left > 0 {
            let count = left.min(STACK);
            let fence = owner
                .current_quest_fence(admitted.game_session_id)
                .await
                .map_err(|()| "quest fence")?
                .ok_or("quest fence absent")?;
            super::quest_world_callbacks_fixtures::input_item(
                owner,
                fence.item_fence(),
                &Offering {
                    position: document.start,
                    item: gift.item.clone(),
                    count: u16::try_from(count)?,
                },
                cause,
                true,
            )
            .await?;
            cause += 1;
            left -= count;
        }
    }
    check_backpack(&before, &[], &document.carries, &State::read(h).await?)
}

/// The words of one talk on one connection, so that the topic of `after` is still open.
async fn say(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: EntityRef,
    after: &[Opening],
    text: &str,
    expected: NpcIntentDisposition,
    reply: Option<&String>,
) -> TestResult {
    let mut turns = after
        .iter()
        .map(|opening| Turn {
            words: &opening.say,
            disposition: NpcIntentDisposition::Ok,
            line: Some(&opening.reply),
        })
        .collect::<Vec<_>>();
    turns.push(Turn {
        words: text,
        disposition: expected,
        line: reply.map(String::as_str),
    });
    framed_talk_turns(owner, admitted, Some(npc), true, &turns).await
}

async fn act(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    step: &Step,
    npcs: &BTreeMap<String, EntityRef>,
    seeds: &mut u8,
    kills: &mut u64,
) -> TestResult {
    match &step.action {
        Action::Step(direction, expected) => {
            native::expect_step(owner, admitted, *direction, *expected).await?;
        }
        Action::Walk(to, reach) => {
            native::walk_to(owner, admitted, *to, *reach).await?;
        }
        Action::Use(cell, ordinal, expected) => {
            let disposition = native::use_object(owner, admitted, *cell, *ordinal).await?;
            same("answer", &disposition, expected)?;
        }
        Action::Take(cell) => {
            let [gift] = step.gives.as_slice() else {
                return Err("a take gives one item".into());
            };
            let appearance = gift
                .item
                .strip_prefix("oteryn:item.tibia.i")
                .ok_or("the map shows no such item")?
                .parse::<u16>()?;
            let command = admitted.continuity.next_command_id;
            let outcome = super::pressure_plate_sewer_fixtures::pick_up_visible_map_item(
                owner,
                admitted,
                command,
                tile(*cell),
                appearance,
            )
            .await?;
            same("answer", &outcome, &ItemMoveOutcome::Moved)?;
        }
        Action::Key(cell, number) => {
            native::use_carried_key(owner, admitted, h, *cell, *number).await?;
        }
        Action::Claim(cell, ordinal) => {
            let disposition = native::use_object(owner, admitted, *cell, *ordinal).await?;
            same("answer", &disposition, &UseDisposition::Committed)?;
        }
        Action::Talk {
            npc,
            after,
            text,
            expected,
            reply,
        } => {
            let actor = npcs.get(npc).copied().ok_or("placed NPC")?;
            say(owner, admitted, actor, after, text, *expected, Some(reply)).await?;
        }
        Action::Kill(creature, count) => {
            let cell = free_cell(owner, at(owner, admitted).await?)?;
            for _ in 0..*count {
                let target = super::qengine_kill_stories_fixtures::queue_death_at(
                    owner,
                    admitted,
                    creature,
                    *kills,
                    None,
                    Some(super::quest_world_callbacks_fixtures::local(cell)),
                )
                .await?;
                super::qengine_kill_stories_fixtures::drain_deaths(owner, admitted, &[target])
                    .await?;
                *kills += 1;
            }
        }
        Action::Seed(tracks) => {
            let values = tracks.clone().into_iter().collect::<Vec<_>>();
            super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
                h, owner, admitted, &values, *seeds,
            )
            .await?;
            *seeds = seeds.checked_add(1).ok_or("too many seeds")?;
        }
        Action::Travel(to) => {
            super::questpc8_mystery_geometry_fixtures::arrive(owner, admitted, tile(*to)).await?;
            owner
                .refresh_quest_session(admitted.game_session_id, false)
                .await;
        }
    }
    Ok(())
}

/// Where a creature can stand beside the player.
fn free_cell(owner: &ComposedFreshAdmission<'_, '_, '_>, from: Position) -> TestResult<Position> {
    [
        StepDirection::North,
        StepDirection::East,
        StepDirection::South,
        StepDirection::West,
    ]
    .into_iter()
    .filter_map(|direction| toward(from, direction))
    .find(|cell| native::walkable(owner, *cell))
    .ok_or_else(|| "no free cell beside the player".into())
}

/// Tracks, completion and receipts move together, and only as the step states. Returns the
/// new receipts.
fn check_progress(
    facts: &Facts,
    document: &Document,
    step: &Step,
    tracks: Option<&Tracks>,
    completed: Option<bool>,
    before: &State,
    after: &State,
) -> TestResult<Vec<Receipt>> {
    let mut expected = before.tracks.clone();
    if let Some(tracks) = tracks {
        expected.retain(|track, _| {
            facts
                .catalogue
                .track(track)
                .is_none_or(|own| own.quest != document.quest)
        });
        expected.extend(tracks.clone());
    }
    if let Action::Seed(tracks) = &step.action {
        expected.extend(tracks.clone());
    }
    same("tracks", &after.tracks, &expected)?;

    let was = before.completed(document);
    same(
        "completed",
        &after.completed(document),
        &completed.unwrap_or(was),
    )?;
    let mut quests = before.completed.clone();
    if after.completed(document) {
        quests.insert(document.quest.clone());
    }
    same("completed quests", &after.completed, &quests)?;

    if !after.receipts.starts_with(&before.receipts) {
        return Err("an earlier quest receipt changed".into());
    }
    let new = after.receipts[before.receipts.len()..].to_vec();
    if matches!(step.action, Action::Seed(_)) {
        same("receipts", &new, &Vec::new())?;
        return Ok(new);
    }
    // In order, each receipt changes something, and together they explain every change.
    let (mut values, mut done) = (before.tracks.clone(), was);
    for receipt in &new {
        let changes = receipt.completes && !done
            || receipt
                .tracks
                .iter()
                .any(|(track, value)| values.get(track) != Some(value));
        if !changes
            || receipt.quest != document.quest
            || !facts.may_write(&document.quest, &step.action, &receipt.transition)
        {
            return Err(format!("unexpected receipt: {receipt:?}").into());
        }
        values.extend(receipt.tracks.clone());
        done |= receipt.completes;
    }
    if let Action::Kill(_, count) = step.action
        && new.len() < usize::from(count)
    {
        return Err(format!("only {} of {count} kills count", new.len()).into());
    }
    same("tracks of the receipts", &values, &after.tracks)?;
    same(
        "completion of the receipts",
        &done,
        &after.completed(document),
    )?;
    Ok(new)
}

/// The backpack loses `takes` and gains `gives`, and nothing else.
fn check_backpack(before: &State, takes: &[Gift], gives: &[Gift], after: &State) -> TestResult {
    let mut expected = before.backpack()?;
    for (gift, quantity) in tally(takes.to_vec()) {
        let held = expected
            .get_mut(&gift)
            .filter(|held| **held >= quantity)
            .ok_or_else(|| format!("the backpack never held {quantity} of {gift:?}"))?;
        *held -= quantity;
    }
    expected.retain(|_, quantity| *quantity > 0);
    for (gift, quantity) in tally(gives.to_vec()) {
        *expected.entry(gift).or_default() += quantity;
    }
    let found = after.backpack()?;
    if found == expected {
        return Ok(());
    }
    let only = |left: &BTreeMap<Gift, i64>, right: &BTreeMap<Gift, i64>| {
        left.iter()
            .filter(|(gift, quantity)| right.get(*gift) != Some(*quantity))
            .map(|(gift, quantity)| (gift.clone(), *quantity))
            .collect::<Vec<_>>()
    };
    Err(format!(
        "backpack: expected {:?}, got {:?}",
        only(&expected, &found),
        only(&found, &expected)
    )
    .into())
}

/// The backpack changes as the step states, and a claim or an NPC gift adds exactly its own
/// claim and mint.
fn check_gains(
    step: &Step,
    claims: &Claims,
    receipts: &[Receipt],
    before: &State,
    after: &State,
) -> TestResult {
    check_backpack(before, &step.takes, &step.gives, after)?;
    let rows = added(&before.claims, &after.claims);
    let mints = added(&before.mints, &after.mints)
        .into_iter()
        .map(|(claim, _)| claim)
        .collect::<Vec<_>>();
    if let Action::Claim(cell, ordinal) = step.action {
        let claim = claims.get(&(cell, ordinal)).ok_or("resolved claim")?;
        let own = vec![claim.key.clone()];
        same("claims", &rows, &own)?;
        if claim.plain || !mints.is_empty() {
            same("reward mints", &mints, &own)?;
        }
    } else {
        // An NPC mints its gift under the claim of the transition that the talk commits.
        let own = if matches!(step.action, Action::Talk { .. }) && !step.gives.is_empty() {
            rows.clone()
        } else {
            Vec::new()
        };
        // One claim mints an item instance per gift; the backpack check compares the items.
        let mut claimed = mints;
        claimed.dedup();
        same("reward mints", &claimed, &own)?;
        if let Some(row) = rows
            .iter()
            .find(|row| !receipts.iter().any(|new| new.transition == **row))
        {
            return Err(format!("unstated claim {row}").into());
        }
    }
    Ok(())
}

/// Whether `step` is the entry of the quest. If it is, its receipt must carry the values of
/// the catalogue.
fn check_entry(
    facts: &Facts,
    document: &Document,
    step: &Step,
    from: Position,
    before: &State,
    receipts: &[Receipt],
) -> TestResult<bool> {
    let writers = facts.entries(&document.quest, step, Some(from));
    if writers.is_empty() {
        return Ok(false);
    }
    let entry = writers.iter().find_map(|writer| {
        let receipt = receipts
            .iter()
            .find(|receipt| receipt.transition == writer.key)?;
        Some((writer, receipt))
    });
    let Some((writer, receipt)) = entry else {
        return Err("the entry of the quest added no receipt".into());
    };
    for state in writer.storage {
        if state.read_only
            || state.preserve
            || state.at_least
            || state.set_if.is_some()
            || state.add.is_some()
        {
            continue;
        }
        let value = if state.increment {
            let initial = facts.catalogue.track(&state.track).map(|own| own.initial);
            let held = before.tracks.get(&state.track).copied().or(initial);
            held.ok_or("entry track")? + state.set
        } else {
            state.set
        };
        same(
            &state.track,
            &receipt.tracks.get(&state.track),
            &Some(&value),
        )?;
    }
    Ok(true)
}

async fn repeat_claim(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    claims: &Claims,
    cell: Position,
    ordinal: u8,
    held: &State,
) -> TestResult {
    let claim = claims.get(&(cell, ordinal)).ok_or("resolved claim")?;
    let disposition = native::use_object(owner, admitted, cell, ordinal).await?;
    same("answer to a second claim", &disposition, &claim.refusal())?;
    same("state after a second claim", &State::read(h).await?, held)
}

/// The last step once more, which must be refused, or answered by the line of the document.
async fn repeat_last(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    document: &Document,
    facts: &Facts,
    npcs: &BTreeMap<String, EntityRef>,
    claims: &Claims,
    receipts: &[Receipt],
) -> TestResult {
    match document.steps.last().map(|step| &step.action) {
        Some(Action::Claim(cell, ordinal)) => {
            let claim = claims.get(&(*cell, *ordinal)).ok_or("resolved claim")?;
            let disposition = native::use_object(owner, admitted, *cell, *ordinal).await?;
            same("answer", &disposition, &claim.refusal())
        }
        Some(Action::Talk {
            npc, after, text, ..
        }) => {
            let callback = facts
                .dialogue
                .iter()
                .find(|callback| receipts.iter().any(|new| new.transition == callback.key))
                .ok_or("the last talk has no receipt")?;
            let actor = npcs.get(npc).copied().ok_or("placed NPC")?;
            let (answer, line) = match &document.again {
                Some(line) => (NpcIntentDisposition::Ok, Some(line)),
                // The source may refuse without a line.
                None => (
                    NpcIntentDisposition::Rejected,
                    callback.failure_reply.first(),
                ),
            };
            say(owner, admitted, actor, after, text, answer, line).await
        }
        // The caller compares the durable state, so an answer without a change is enough.
        Some(Action::Use(cell, ordinal, _)) => {
            match native::use_object(owner, admitted, *cell, *ordinal).await? {
                UseDisposition::Committed
                | UseDisposition::NothingToUse
                | UseDisposition::Rejected => Ok(()),
                other => Err(format!("answer: expected a refusal, got {other:?}").into()),
            }
        }
        Some(Action::Step(..) | Action::Walk(..)) => enter_again(owner, admitted, facts).await,
        _ => Err("the last step must be able to end a journey".into()),
    }
}

/// Leaves the cell of the last step by one without a callback, and enters it again.
async fn enter_again(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    facts: &Facts,
) -> TestResult {
    let cell = at(owner, admitted).await?;
    let ways = [
        (StepDirection::North, StepDirection::South),
        (StepDirection::East, StepDirection::West),
        (StepDirection::South, StepDirection::North),
        (StepDirection::West, StepDirection::East),
    ];
    let (next, out, back) = ways
        .into_iter()
        .find_map(|(out, back)| {
            let next = toward(cell, out)?;
            let free = native::walkable(owner, next)
                && !facts.world.iter().any(|callback| enters(callback, next));
            free.then_some((next, out, back))
        })
        .ok_or("no free cell beside the last step")?;
    native::expect_step(owner, admitted, out, StepDisposition::Moved).await?;
    same("position", &at(owner, admitted).await?, &next)?;
    native::expect_step(owner, admitted, back, StepDisposition::Moved).await?;
    same("position", &at(owner, admitted).await?, &cell)
}

impl QuestLogFacts for State {
    fn track_value(&self, track: &str) -> Option<i64> {
        self.tracks.get(track).copied()
    }

    /// Without completion the log must resolve the quest in the active content.
    fn quest_state(&self, quest: &str) -> Option<QuestLogState<'_>> {
        self.completed.contains(quest).then_some(QuestLogState {
            pinned_content_revision: "content-1",
            completed: true,
        })
    }
}

/// The list that the client gets. It has the entry of the quest that the source journal
/// gives for the durable `state`, or none.
async fn journal(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    document: &Document,
    state: &State,
) -> TestResult<Vec<QuestListEntry>> {
    super::reward_journey_fixtures::wait_for_journal_query(admitted).await?;
    let command = admitted.continuity.next_command_id;
    let query = encode_quest_log_query(&QuestLogQuery::ListOnly).map_err(debug)?;
    let reply = super::quest_world_callbacks_fixtures::wire(
        owner,
        admitted,
        command,
        COMMAND_TYPE_QUEST_LOG_QUERY,
        query,
    )
    .await?;
    let Some(QuestLogView::List(listed)) = decode_quest_log(&reply).map_err(debug)?.view else {
        return Err("the quest log has no list".into());
    };
    let lowered = load_embedded_quest_state("content-1").map_err(debug)?;
    let source = load_embedded_quest_log(&lowered)?.content;
    let index = source
        .active()
        .quests()
        .iter()
        .position(|quest| quest.key == document.quest)
        .map(u32::try_from)
        .transpose()?;
    let expected = source
        .list(state)
        .into_iter()
        .find(|quest| Some(quest.index) == index)
        .map(|quest| quest.completed);
    let found = listed
        .iter()
        .find(|quest| Some(quest.quest_index) == index)
        .map(|quest| quest.completed);
    same("completion in the journal entry", &found, &expected)?;
    Ok(listed)
}

/// A real logout and a login with a new session.
async fn login(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    document: &Document,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("quest fence absent")?;
    assert!(owner.track_restored(
        admitted.game_session_id,
        actor,
        &AdmissionPosition::FirstLogin,
        fence
    ));
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(120))
        .ok_or("logout clock")?;
    super::reward_journey_fixtures::reconnect(owner, admitted, h).await?;
    let session = admitted.game_session_id;
    if document.premium {
        owner.admit_premium(id(40), session);
    }
    if !document.talks_to().is_empty() {
        let chat = &owner.states.chat;
        chat.admit(session, "Quest witness", owner.owner_now());
        chat.set_npc_service(session);
    }
    Ok(())
}
